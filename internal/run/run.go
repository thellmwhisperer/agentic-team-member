// Package run is atm run, from inside the repository it works on: the repository root comes from git,
// the GitHub repository from origin, and everything ATM writes lives under .atm/.
package run

import (
	"bytes"
	"cmp"
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/config"
)

var githubURL = regexp.MustCompile(`^(?:[a-z][a-z0-9+.-]*://)?(?:[^/@]+@)?github\.com[:/]([^/]+/[^/]+?)(\.git)?/?$`)

// Usage is atm run's command line.
const Usage = "usage: atm run [--follow] [--base-ref r] [--harness h] [--model m] [--effort e] " +
	"[--system-prompt file] [--system-md file] [--brief-template file] [--ponytail-brief-template file] " +
	"[--ponytail-skill file] [--ponytail-review-skill file] [--rejection-message file] [--resume-prompt file] " +
	"[--harness-arg a]... [--env KEY=VALUE]... [--set key=value]... [--skip step]... " +
	"<issue.md | issue number | --resume run>"

// runAt is atm run with args, its flags and the issue: a file, or an issue number of origin's repository.
// Its report, briefs and logs go to .atm/runs/<label>/ (runDir): each node's start and end go to out, one JSON
// object a line, and to report.json there; the summary goes to summary. ExitCode turns its error into atm's
// exit code. With --resume, it picks up the work a failed run kept.
func runAt(label, ref string, args []string, limits *config.Limits, out, summary io.Writer) (err error) {
	args, base, resume, a, skips, err := parseArgs(args)
	if err != nil {
		return err
	}
	root, err := git("", "rev-parse", "--show-toplevel")
	if err != nil {
		return fmt.Errorf("not in a git repository: %w", err)
	}
	from, start, err := resuming(root, *resume, base)
	if err != nil {
		return err
	}
	if from == nil {
		start = ref
	} else {
		a.systemPrompt, a.texts = from.SystemPrompt, from.TextOverrides
	}
	if err := a.readPrompts(); err != nil {
		return err
	}
	repo := GitHubRepo()
	c, err := configureAgent(root, start, label, a, limits)
	if err != nil {
		return err
	}
	c, r := prepareSkippedRun(a, c, skips, out)
	var dir, sha string
	defer func() {
		r.resumable(a.dir, c.Decisions)
		err = r.finish(err, summary)
		byClone.CompareAndDelete(dir, r)
	}()
	var i Issue
	r.step("issue", func() (map[string]any, error) {
		i, err = theIssue(from, args[len(args)-1], repo)
		return issueEvent(i, c, skips), err
	})
	defer func() { err = errors.Join(err, leave(r, root, dir, repo)) }()
	r.step("clone", func() (ev map[string]any, err error) {
		r.sweep(root, repo)
		var install []cmdResult
		dir, sha, install, err = clone(root, start, c.Install, repo, r.live, c.Limits.HelperTimeout)
		r.node("clone").ClonePath = dir
		return map[string]any{"clone": dir, "sha": sha, "commands": install}, err
	})
	var text string
	r.step("contract", func() (ev map[string]any, err error) {
		text, ev, err = writeBrief(filepath.Join(a.dir, "brief.md"), i, c, a.installedText("brief-template"))
		return ev, err
	})
	byClone.Store(dir, r)
	keep := resumePoint{Issue: args[len(args)-1], Original: &i, BaseRef: *base, Base: sha}
	a.unit(r, root, dir, sha, text, c, &keep, from, a.ponytailStep(r, root, dir, sha, i, c, &keep),
		func(proof) {
			deliver(r, root, dir, sha, *base, c.Delivery, c.DeliveryRules, i, c.PonytailRules, summary)
		})
	return r.err
}

// issueEvent is the issue step's event: the issue's title and number, and which of ponytail and delivery are skipped.
func issueEvent(i Issue, c config.Config, skips []string) map[string]any {
	ev := map[string]any{"title": i.Title, "ponytail_skipped": !c.Ponytail,
		"delivery_skipped": skipsStep(skips, "delivery")}
	if i.Number != 0 {
		ev["number"] = i.Number
	}
	return ev
}

func validateRunRules(from *resumePoint, d config.Decisions, skips []string) error {
	if from != nil && from.Unit > 1 && !d.ResumeAnyUnit {
		return fmt.Errorf("cannot resume run %s: it stopped at unit %d, a follow-up unit; follow-ups were "+
			"retired, so launch the issue again", from.run, from.Unit)
	}
	for _, step := range skips {
		if !slices.Contains(d.SkippableSteps, step) {
			return fmt.Errorf("--skip: unknown step %q; it accepts: %s", step, strings.Join(d.SkippableSteps, ", "))
		}
	}
	return nil
}

func skipReason(step string) string { return "skipped by flag: --skip " + step }

func skipsStep(skips []string, step string) bool { return slices.Contains(skips, step) }

func prepareSkippedRun(a *agent, c config.Config, skips []string, out io.Writer) (config.Config, *verdict) {
	c = skipping(c, skips)
	r := a.verdict(out)
	r.Agent.TextOverrides = a.textMetadata()
	r.Limits = &c.Limits
	policy := "sandbox.write_allowed: any"
	if c.Sandbox.RestrictWrites {
		policy = "sandbox.write_allowed: [clone, scratch]"
	}
	policy += ", from " + cmp.Or(c.Sandbox.From, "the built-in default")
	r.node("agent").Reason = &policy
	recordSkipped(r, skips)
	return c, r
}

// skipping is c with the steps --skip names off, for this run only, whatever .atm.yaml says.
func skipping(c config.Config, skips []string) config.Config {
	c.Ponytail = c.Ponytail && !skipsStep(skips, "ponytail")
	if skipsStep(skips, "delivery") {
		c.Delivery = ""
	}
	return c
}

// recordSkipped records every step --skip skips before the run can stop at an earlier step.
func recordSkipped(r *verdict, skips []string) {
	for _, step := range skips {
		n := r.node(step)
		if n.Result == "not run" {
			reason := skipReason(step)
			n.Result, n.Reason = "skipped", &reason
		}
	}
}

// ponytailStep is the ponytail step of the run r, which records each cut it makes in keep.
func (a *agent) ponytailStep(r *verdict, root, dir, sha string, i Issue, c config.Config,
	keep *resumePoint) func(proof) {
	if !c.Ponytail {
		if n := r.node("ponytail"); n.Result != "skipped" {
			reason := "skipped by configuration: ponytail: false"
			n.Result, n.Reason = "skipped", &reason
		}
		return func(proof) {}
	}
	return func(p proof) {
		r.step("ponytail", func() (map[string]any, error) {
			ev, err := a.ponytail(root, dir, sha, []proof{p}, i, c)
			r.Reproofs, _ = ev["reproofs"].([]unitResult)
			if commits, _ := ev["commits"].([]string); err == nil && len(commits) == 2 {
				keep.Cuts = append(keep.Cuts, commits[1])
			}
			return ev, err
		})
	}
}

func configureAgent(root, ref, label string, a *agent, limits *config.Limits) (config.Config, error) {
	home, err := os.UserHomeDir()
	if err != nil {
		return config.Config{}, err
	}
	c, _, err := BaseConfig(root, ref, home, a.Agent) // the steps after the issue take the config from here
	if err != nil {
		return config.Config{}, err
	}
	a.Agent, a.root, a.dir = c.Agent, root, runDir(root, label)
	a.restrictWrites, a.checks = bool(c.Sandbox.RestrictWrites), c.Checks
	a.harnesses = c.Harnesses
	c.Limits = *cmp.Or(limits, &c.Limits)
	a.limits = c.Limits
	a.decisions = &c.Decisions
	return c, nil
}

// theIssue is the issue of run from, as it first read it, or else arg's, read from the GitHub repository repo
// when a number.
func theIssue(from *resumePoint, arg, repo string) (Issue, error) {
	if from != nil {
		return *from.Original, nil
	}
	return readIssue(arg, repo)
}

func leave(r *verdict, root, dir, repo string) error {
	defer r.sweep(root, repo)
	if dir != "" && r.node("delivery").Result == "skipped" {
		r.CloneCleanup = append(r.CloneCleanup, map[string]string{"path": dir, "result": "kept"})
	} else if r.err != nil && len(r.Decisions) > 0 {
		return nil
	}
	return release(dir, repo)
}

// parseArgs is atm run's command line: its flags and the issue, in any order. It returns them as flags, then the
// issue, last.
func parseArgs(args []string) (ordered []string, base, resume *string, a *agent, skips []string, err error) {
	fs := flag.NewFlagSet("atm run", flag.ContinueOnError)
	base = new(string)
	fs.Func("base-ref", "origin branch to start from (defaults to .atm.yaml base_ref, then main)", func(ref string) error {
		if ref == "" {
			return errors.New("want a branch name")
		}
		*base = ref
		return nil
	})
	resume = fs.String("resume", "", "a resumable run: its issue again, from its saved work")
	a = &agent{}
	fs.Usage = func() {
		_, _ = fmt.Fprintln(fs.Output(), Usage+"\n\n"+preflightHelp+"\n\nFlags:")
		fs.PrintDefaults()
	}
	fs.BoolVar(&a.follow, "follow", false, "print the run's events as JSON until it ends")
	fs.Func("skip", "a step allowed by decisions.skippable_steps; repeatable", func(v string) error {
		skips = append(skips, v)
		return nil
	})
	a.flags(fs)
	// flag stops at the first argument that is not one: the issue, after which the flags go on.
	for err = fs.Parse(args); err == nil && fs.NArg() > 0; err = fs.Parse(fs.Args()[1:]) {
		if ordered != nil {
			return nil, nil, nil, nil, nil, errors.New(Usage)
		}
		i := len(args) - fs.NArg()
		ordered = append(append(args[:i:i], args[i+1:]...), args[i])
	}
	fs.Visit(func(f *flag.Flag) {
		a.ModelOrEffortSet = a.ModelOrEffortSet || f.Name == "model" || f.Name == "effort"
	})
	switch {
	case err == nil && ordered == nil && *resume != "": // the issue comes from the run it resumes
		ordered = args
	case err == nil && ordered == nil:
		err = errors.New(Usage)
	}
	return ordered, base, resume, a, skips, err
}

// proof records a unit's base and reported test content for the ponytail test guard.
type proof struct {
	base, test, testContent string
	missing                 bool
}

// unit runs the run's one unit in clone dir, from base commit sha, under config c, on brief text, then its
// checks and the steps after, each given the checks' proof. The unit goes to the report, and its agent's work to
// keep, for atm run --resume. A run that resumes from puts the work it kept back in dir, in place of its unit's
// agent. A failure of the checks or a step after asks the launcher; after a fix turn the checks run again.
func (a agent) unit(r *verdict, root, dir, sha, text string, c config.Config, keep *resumePoint,
	from *resumePoint, after ...func(proof)) {
	checkHead := sha
	var report map[string]any
	test, resumed := "", ""
	r.step("agent", func() (map[string]any, error) {
		var err error
		var ev map[string]any
		if from != nil {
			resumed, keep.Cuts = from.run, from.Cuts
			checkHead, ev, err = a.resumeUnit(r, root, dir, text, *from, keep)
		} else {
			ev, err = a.runUnit(dir, text, keep)
		}
		ev["unit"] = 1
		report, _ = ev["report"].(map[string]any)
		r.node("agent").Report, _ = ev["report"].(string)
		test, _ = report["test_file"].(string)
		return ev, err
	})
	var p proof
	steps := append([]func(proof){func(proof) {
		a.resolve(r, dir, text, keep, &report, func() {
			test, _ = report["test_file"].(string)
			p = checkUnit(r, a.dir, dir, checkHead, sha, test, keep.Original.Text, report, c, keep.Cuts...)
			checkHead, p.base = p.base, sha
		})
	}}, after...)
	for n := 0; n < len(steps); n++ {
		if n == 0 {
			r.keep(a.dir, dir, *keep, 1, report, c.Decisions)
		}
		if r.err == nil {
			steps[n](p)
		}
		failed := r.FailedNode
		answer := a.checkDecision(r)
		if answer == "fix" {
			if failed == "delivery" && !r.captureDeliveryHead(dir, &checkHead) {
				break
			}
			if next := a.fixCheck(r, dir, text, keep); next != nil {
				report = next
				test, _ = report["test_file"].(string)
			}
			n = -1 // repaired work must pass Checks and Ponytail before delivery
			continue
		}
		if n == 0 {
			r.Units = nil // the checks of the last fix
			r.recordUnit(1, sha, test, resumed)
		}
		if answer == "stop" || r.err != nil {
			break
		}
		if failed == "agent" { // approved agent failure still needs Checks
			n = -1
		}
	}
}

// redRow says whether Checks failed on one of rows.
func redRow(r *verdict, rows ...string) bool {
	return r.FailedNode == "checks" && slices.ContainsFunc(rows, func(row string) bool {
		return strings.HasPrefix(r.Reason, row+": ")
	})
}

// rerunFlaky reruns a red test row up to reruns times, recording each failure a later pass shows was flaky.
func rerunFlaky(r *verdict, reruns int, ctx context.Context, check func()) {
	for n := 0; n < reruns && redRow(r, "test") && ctx.Err() == nil; n++ {
		flaky := r.Reason
		r.err, r.FailedNode, r.Reason = nil, "", ""
		check()
		if slices.ContainsFunc(r.checkCommands, func(cmd cmdResult) bool {
			return cmd.Name == "test" && cmd.Result == "passed"
		}) {
			r.Flaky = append(r.Flaky, flaky)
		}
	}
}

// resolve tries automatic recovery once per run: rerun a red test, then give the worker a fix on an eligible row.
func (a agent) resolve(r *verdict, dir, text string, keep *resumePoint, report *map[string]any, check func()) {
	check()
	d, ctx := a.decisions, runCtx(a.dir)
	canRerun := d.FlakyReruns > 0 && redRow(r, "test")
	if r.retried || ctx.Err() != nil || !canRerun && !redRow(r, d.AutoFixRows...) {
		return
	}
	r.retried = true
	rerunFlaky(r, d.FlakyReruns, ctx, check)
	if finding := r.Reason; redRow(r, d.AutoFixRows...) && ctx.Err() == nil {
		r.err, r.FailedNode, r.Reason = nil, "", ""
		a.Agent, a.args, a.env = keep.Agent, keep.Args, keep.Env
		r.step("agent", func() (map[string]any, error) {
			ev := map[string]any{}
			var err error
			if a.checks.RestoreIgnoredFiles {
				err = unmade(dir)
			}
			if err == nil {
				ev, err = a.afterCheck(dir, text, keep, finding, 0) // worker-fix-0: a fix answer's are 1 on
				keep.worker(a, ev)
			}
			if next, ok := ev["report"].(map[string]any); ok {
				*report = next
			}
			return ev, err
		})
		r.keep(a.dir, dir, *keep, 1, *report, *d)
		check()
	}
}

func (r *verdict) captureDeliveryHead(dir string, head *string) bool {
	var err error
	*head, err = git(dir, "--git-dir=.git", "rev-parse", "--verify", "HEAD^{commit}")
	if err == nil {
		return true
	}
	r.err = err
	r.FailedNode, r.Reason = "delivery", err.Error()
	r.emit("delivery", map[string]any{"state": "failed", "error": r.Reason})
	return false
}

func (r *verdict) recordUnit(n int, head, test, resumed string) {
	r.Units = append(r.Units, unitResult{Unit: n, Base: head, TestFile: test,
		Result: outcome(r.err), ResumedFrom: resumed, span: r.node("checks").span,
		AgentModel: r.node("agent").AgentModel})
}

// checkUnit runs configured checks with issue exemptions and accepted cut history, and records the reported
// test for the ponytail guard, its proof's base the HEAD the checks leave.
func checkUnit(r *verdict, runDir, dir, head, base, test, issue string, report map[string]any,
	c config.Config, cuts ...string) (p proof) {
	if r.node("checks").Result == "skipped" {
		p, _ = readProof(dir, head, test, report)
		return p
	}
	p.base = head
	r.step("checks", func() (map[string]any, error) {
		ev := map[string]any{"unit": 1}
		result, next, err := checks(dir, runDir, head, base, test, &issue, true, c, cuts...)
		for key, value := range result {
			ev[key] = value
		}
		var readErr error
		p, readErr = readProof(dir, next, test, report)
		return ev, cmp.Or(err, readErr)
	})
	return p
}

func readProof(dir, base, test string, report map[string]any) (proof, error) {
	var testContent []byte
	var err error
	if test != "" {
		testContent, err = readTest(dir, test)
	}
	return proof{base, test, string(testContent), report == nil && test == ""}, err
}

func (a agent) runUnit(dir, text string, keep *resumePoint) (map[string]any, error) {
	w := a // its scratch stays out of what keep saves
	ev := map[string]any{}
	_, err := w.reviewScratch("worker") // the one writeBrief names
	if err == nil {
		ev, err = w.run(dir, "worker", "", text, a.reportCheck())
	}
	// A diff never goes for its report's format: without one, the unit goes to Checks with no test file.
	if errors.As(err, &reportError{}) {
		ev["report"], err = "missing", nil
		delete(ev, "exit")
		delete(ev, "tail")
	}
	keep.worker(a, ev)
	return ev, err
}

// deliver runs the delivery command line in clone, ATM_REPORT naming report.json, which is on disk already.
var nonSlug = regexp.MustCompile(`[^a-z0-9]+`)

// deliver puts the run's work in clone, at base commit sha, on the branch rules name (onBranch),
// rewrites report.json with its SHA and runs the delivery command line in clone, its output on screen and in
// delivery-output.txt next to report.json. ATM never pushes: that is line's business.
// The policy deadline, SIGINT and SIGTERM cancel its process group. Its exit status is the delivery result.
// ponytail: line gets the clone after the slop detector, whose commits and tombstones ponytail names.
func deliver(r *verdict, root, clone, sha, base, line string, rules config.Delivery, i Issue,
	ponytail config.PonytailRules, screen io.Writer) {
	if line == "" {
		if r.err == nil {
			r.node("delivery").Result = "skipped"
		}
		return
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	r.step("delivery", func() (map[string]any, error) {
		branch, cuts, tombs, err := prepareDelivery(r, root, clone, sha, rules, i, ponytail)
		ev := map[string]any{"branch": branch}
		if err != nil {
			return ev, err
		}
		f, err := os.Create(filepath.Join(filepath.Dir(r.path), "delivery-output.txt"))
		if err != nil {
			return ev, err
		}
		defer func() { _ = f.Close() }()
		issue := ""
		if i.Number != 0 {
			issue = strconv.Itoa(i.Number)
		}
		var tail string
		// The screen keeps the terminal: the command runs below it, its output on the Delivery row's own lines.
		// Its sub-row carries state and time only: emitting the output in a nested check event would duplicate it.
		r.live(map[string]any{"check": "command", "state": "started"})
		took := timed(func() {
			ctx, cancel := withLimit(ctx, r.Limits.DeliveryTimeout, "delivery_timeout")
			defer cancel()
			tail, _, err = teeRun(ctx, io.MultiWriter(f, screen), clone, line, outputTail, "ATM_TITLE="+i.Title,
				"ATM_ISSUE="+issue, "ATM_ISSUE_TEXT="+i.Text, "ATM_INTENT="+intent(i.Text, tombs), "ATM_BRANCH="+branch,
				"ATM_CLONE="+clone, "ATM_REPORT="+r.path, "ATM_PONYTAIL="+cuts)
		})
		r.live(map[string]any{"check": "command", "state": outcome(err), "duration_ms": took.DurationMS})
		ev["commands"] = []cmdResult{{"delivery", line, outcome(err), tail, took}}
		// Record the delivered branch before deciding whether this run can remove its clone.
		return ev, errors.Join(wrap(err, "delivery"), os.WriteFile(clone+".delivered", []byte(branch+" "+base+"\n"),
			0o644))
	})
}

func prepareDelivery(r *verdict, root, clone, sha string, rules config.Delivery, i Issue,
	ponytail config.PonytailRules) (branch, cuts,
	tombs string, err error) {
	s := nonSlug.ReplaceAllString(strings.ToLower(i.Title), "-")
	branch = strings.NewReplacer("{slug40}", cmp.Or(strings.Trim(s[:min(len(s), 40)], "-"), "run"),
		"{time}", strings.TrimPrefix(filepath.Base(clone), "atm-run-"), // the clone's timestamp, as unique
	).Replace(rules.Branch)
	_, err = row(r.live, "commit", func() error {
		cuts, tombs, err = onBranch(root, clone, sha, branch, rules, i, ponytail)
		if err == nil {
			err = foreign(root, clone, sha, rules)
		}
		if err == nil {
			r.HeadSHA, err = git(clone, "rev-parse", "HEAD")
		}
		return err
	})
	if err == nil {
		err = r.write()
	}
	return branch, cuts, tombs, err
}

// unitMessage is the commit message rules give the unit of issue i, without classifying it.
func unitMessage(rules config.Delivery, i Issue) string {
	return strings.ReplaceAll(rules.CommitMessage, "{title}", i.Title)
}

// onBranch puts clone, at base commit sha, on a new branch name, what is left uncommitted committed as the
// unit of issue i under the identity of the repository at root, its hooks run or skipped as rules say, and points
// clone's origin at root's. cuts are the slop detector's findings, one a line, and tombs the tombstones it
// committed, when it committed a cut: a commit whose title is ponytail's commit message.
func onBranch(root, clone, sha, name string, rules config.Delivery, i Issue,
	ponytail config.PonytailRules) (cuts, tombs string, err error) {
	origin, err := git(root, "remote", "get-url", "origin")
	if err != nil {
		return "", "", fmt.Errorf("no origin to deliver to: %w", err)
	}
	title := strings.Split(ponytail.CommitMessage, "{n}")
	for n := range title {
		title[n] = regexp.QuoteMeta(title[n])
	}
	kept := "--grep=^" + strings.Join(title, "[0-9][0-9]*") + "$"
	cuts, err = git(clone, "log", "--reverse", "-E", "--format=%b", kept, sha+"..HEAD")
	cuts = strings.ReplaceAll(cuts, "\n\n", "\n")
	if err == nil {
		tombs, err = git(clone, "log", "--reverse", "-E", "--name-only", "--format=", "--diff-filter=A", kept,
			sha+"..HEAD", "--", ponytail.TombstonesDir)
		tombs = strings.Join(strings.Fields(tombs), "\n")
	}
	if err == nil {
		_, err = git(clone, "checkout", "-q", "-B", name) // again after a fix
	}
	var left string
	if err == nil {
		left, err = git(clone, "status", "--porcelain")
	}
	if err == nil && left != "" {
		var args []string
		if args, err = committer(root, rules); err == nil {
			_, err = git(clone, "add", "-A")
		}
		if err == nil {
			_, err = git(clone, append(args, "-m", unitMessage(rules, i))...)
		}
	}
	if err == nil {
		_, err = git(clone, "remote", "set-url", "origin", origin)
	}
	return cuts, tombs, err
}

// committer is git's arguments, before the message, to commit the index of a clone of the repository at root
// under the repository's identity, its hooks run or skipped as rules say.
func committer(root string, rules config.Delivery) ([]string, error) {
	args, err := identity(root, rules)
	if err != nil {
		return nil, err
	}
	verify := "--no-verify"
	if rules.RunHooks { // the repository's, which its clone does not have
		hooks, err := git(root, "rev-parse", "--path-format=absolute", "--git-path", "hooks")
		if err != nil {
			return nil, err
		}
		args, verify = append(args, "-c", "core.hooksPath="+hooks), "--verify"
	}
	return append(args, "commit", "-q", verify, "--cleanup=verbatim"), nil
}

// intent is the issue text for the delivery's reviewer, followed, when the slop detector committed tombs, one
// path a line, by a section naming them as ATM's own record, outside the issue's scope.
func intent(text, tombs string) string {
	if tombs == "" {
		return text
	}
	return strings.TrimRight(text, "\n") + "\n\n## Files ATM adds\n\n`" + strings.ReplaceAll(tombs, "\n", "`, `") +
		"`: ATM's slop detector records each cut it kept here, as slopslint tombstones. They are not part of the " +
		"issue's scope surface and never a split trigger."
}

// foreign is an error naming the first commit from base commit sha to HEAD in clone whose author or committer
// is not one of rules' allowed authors, where "repository" is the identity of the repository at root.
func foreign(root, clone, sha string, rules config.Delivery) error {
	log, err := git(clone, "log", "--format=%h %an <%ae>%x00%cn <%ce>", sha+"..HEAD")
	if err != nil || log == "" {
		return err
	}
	id, err := identity(root, rules)
	if err != nil {
		return err
	}
	v := func(n int) string { _, s, _ := strings.Cut(id[n], "="); return s } // id is -c key=value pairs
	want := []string{v(1) + " <" + v(3) + ">", v(5) + " <" + v(7) + ">"}
	allowed := slices.DeleteFunc(slices.Clone(rules.AllowedAuthors), func(a string) bool { return a == "repository" })
	if len(allowed) < len(rules.AllowedAuthors) {
		allowed = append(allowed, want...)
	}
	for _, line := range strings.Split(log, "\n") {
		h, who, _ := strings.Cut(line, " ")
		author, committer, _ := strings.Cut(who, "\x00")
		if line != "" && (!slices.Contains(allowed, author) || !slices.Contains(allowed, committer)) {
			return fmt.Errorf("commit %s is by %s, %s, not the repository's identity %s, %s or another of "+
				"delivery.allowed_authors", h, author, committer, want[0], want[1])
		}
	}
	return nil
}

// GitHubRepo is the owner/name of the GitHub repository origin names, "" when it names none. No origin is not
// an error: the repository just has no GitHub issues.
func GitHubRepo() string {
	url, err := git("", "remote", "get-url", "origin")
	if m := githubURL.FindStringSubmatch(url); err == nil && m != nil {
		return m[1]
	}
	return ""
}

// writeBrief writes at path the brief for issue i under config c. Its scratch is the worker's, next to path, in
// the run's directory.
func writeBrief(path string, i Issue, c config.Config, text string) (string, map[string]any, error) {
	b, err := brief(i, c, filepath.Join(filepath.Dir(path), "worker-scratch"), text)
	if err == nil {
		err = os.MkdirAll(filepath.Dir(path), 0o755)
	}
	if err == nil {
		err = os.WriteFile(path, []byte(b), 0o644)
	}
	return b, map[string]any{"brief": path}, err
}

// runDir is the directory of run label in the repository at root, which nothing removes.
func runDir(root, label string) string { return filepath.Join(root, ".atm", "runs", label) }

// helperLimit finds the policy of the run owning dir, or the installed policy for bootstrap commands.
func helperLimit(dir string) time.Duration {
	if r, ok := byClone.Load(dir); ok && r.(*verdict).Limits != nil {
		return r.(*verdict).Limits.HelperTimeout
	}
	limits, err := config.InstalledLimits()
	if err != nil {
		return config.DefaultLimits().HelperTimeout // the config preflight reports the read error
	}
	return limits.HelperTimeout
}

// command runs name in dir, "" for the working directory, and returns its trimmed stdout; a failure or a
// timeout carries stderr.
func command(dir, name string, args ...string) (string, error) {
	out, err := commandIn(nil, dir, name, args...)
	return strings.TrimSpace(out), err
}

// commandIn is command with stdin, nil for none, and its stdout as it came.
func commandIn(stdin io.Reader, dir, name string, args ...string) (string, error) {
	return commandWithLimit(stdin, dir, helperLimit(dir), name, args...)
}

func commandWithLimit(stdin io.Reader, dir string, limit time.Duration, name string, args ...string) (string, error) {
	return limited(stdin, dir, limit, false, name, args...)
}

// shellWithLimit runs script with sh -c, args its positional parameters, as commandWithLimit does, in a process
// group of its own that the limit kills whole.
func shellWithLimit(dir string, limit time.Duration, script string, args ...string) (string, error) {
	return limited(nil, dir, limit, true, "sh", append([]string{"-c", script, "sh"}, args...)...)
}

func limited(stdin io.Reader, dir string, limit time.Duration, group bool, name string, args ...string) (
	string, error) {
	ctx, cancel := withLimit(context.Background(), limit, "helper_timeout")
	defer cancel()
	cmd := exec.CommandContext(ctx, name, args...)
	var stderr bytes.Buffer
	cmd.Dir, cmd.Stdin, cmd.Stderr, cmd.WaitDelay = dir, stdin, &stderr, time.Second
	if group {
		_, closeGroup, _ := ownGroup(cmd)
		defer closeGroup()
	}
	out, err := helperOutput(ctx, cmd)
	if err != nil {
		return "", fmt.Errorf("%s %s: %w: %s", name, strings.Join(args, " "), err, strings.TrimSpace(stderr.String()))
	}
	return string(out), nil
}

func helperOutput(ctx context.Context, cmd *exec.Cmd) ([]byte, error) {
	out, err := cmd.Output()
	if ctx.Err() != nil {
		err = context.Cause(ctx)
	}
	return out, err
}

func git(dir string, args ...string) (string, error) {
	return command(dir, "git", args...)
}

func gitRaw(dir string, args ...string) (string, error) {
	return commandIn(nil, dir, "git", args...)
}
