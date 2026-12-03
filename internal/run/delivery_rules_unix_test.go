//go:build unix

package run

import (
	"cmp"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// deliveryRulesCase is one run under a delivery area: what .atm.yaml and the installed defaults add, the worker's
// and the environment's part, and what the delivered clone must show.
type deliveryRulesCase struct {
	name, rules, defaults, work string
	set                         func(cfg string) string // what else the case changes in .atm.yaml
	env                         []string                // name=value pairs the run gets after repo sets its own
	branch                      string                  // its pattern, "" for today's
	log                         []string                // git log's lines above the base commit
	hooked                      bool                    // the repository's commit-msg hook ran
	refused                     string                  // the preflight config error, "" to deliver
	foreign                     string                  // the delivery's refusal of a commit, "" to deliver
}

// commitLine is a line of the delivery's git log: subject, author and committer, who both.
func commitLine(subject, who string) string { return subject + "|" + who + "|" + who }

// The delivery area of the installed defaults file, overridden by .atm.yaml, decides how a real atm run commits
// and delivers (#746): one case per key, each from its value today to another.
func TestDeliveryRulesComeFromConfig(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	const repoID, second = "atm <atm@example.com>", "Second <second@example.com>"
	unit := []string{commitLine("chore: Retry on timeout", repoID)}
	commitAs := func(who string) string {
		name, email, _ := strings.Cut(strings.TrimSuffix(who, ">"), " <")
		return fixWork + "; GIT_AUTHOR_NAME=" + name + " GIT_AUTHOR_EMAIL=" + email + " GIT_COMMITTER_NAME=" + name +
			" GIT_COMMITTER_EMAIL=" + email + " git commit -qam 'agent commit'"
	}
	for _, c := range []deliveryRulesCase{
		{name: "installed defaults", log: unit},
		{name: "installed defaults file changed", defaults: "delivery:\n  commit_message: 'build: {title}'\n",
			log: []string{commitLine("build: Retry on timeout", repoID)}},
		{name: "branch and commit message", rules: "branch: 'work/{slug40}-at-{time}'\ncommit_message: 'fix: {title}'",
			branch: `work/retry-on-timeout-at-\d{8}-\d{6}`, log: []string{commitLine("fix: Retry on timeout", repoID)}},
		{name: "commit hooks run", rules: "commit_hooks: run", hooked: true, log: unit},
		{name: "agent may commit", rules: "agent_may_commit: true", work: commitAs(repoID),
			log: []string{commitLine("agent commit", repoID)}},
		{name: "checks may commit", rules: "checks_may_commit: true",
			set: func(cfg string) string { return atmSet(cfg, "lint", "git commit -q --allow-empty -m check-commit") },
			log: append(unit, commitLine("check-commit", repoID))},
		{name: "checks commit, then run again", rules: "checks_may_commit: true",
			set: func(cfg string) string {
				return atmSet(cfg, "test", "git commit -q --allow-empty -m check-commit && "+
					`{ test -e "$(git rev-parse --git-dir)/flaked" || { touch "$(git rev-parse --git-dir)/flaked"; exit 1; }; }`+
					" && sh a_test.sh")
			},
			log: append(unit, commitLine("check-commit", repoID), commitLine("check-commit", repoID))},
		{name: "allowed authors", work: commitAs(second),
			rules: "agent_may_commit: true\nallowed_authors: [repository, '" + second + "']",
			log:   []string{commitLine("agent commit", second)}},
		{name: "allowed authors default", rules: "agent_may_commit: true", work: commitAs(second),
			foreign: "is by " + second + ", " + second + ", not the repository's identity " + repoID},
		{name: "localhost identity allowed", rules: "refuse_localhost_identity: false",
			env: []string{"GIT_AUTHOR_EMAIL=atm@localhost", "GIT_COMMITTER_EMAIL=atm@localhost"},
			log: []string{commitLine("chore: Retry on timeout", "atm <atm@localhost>")}},
		{name: "unknown commit hooks", rules: "commit_hooks: maybe", refused: "delivery.commit_hooks: want skip or run"},
		{name: "command in installed defaults", defaults: "delivery:\n  command: 'true'\n",
			refused: "delivery.command is a project key: put it in .atm.yaml"},
	} {
		t.Run(c.name, func(t *testing.T) { deliveryRulesRun(t, bin, defaults, c) })
	}
	t.Run("no-mistakes attach", func(t *testing.T) { deliveryRulesAttach(t, bin) })
}

func deliveryRulesRun(t *testing.T, bin, defaults string, c deliveryRulesCase) {
	if c.defaults != "" {
		installed, err := os.ReadFile(defaults)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { writeFixture(t, defaults, string(installed)) })
		writeFixture(t, defaults, c.defaults)
	}
	got := t.TempDir()
	top := deliveryRulesRepo(t, got, c)
	if c.refused != "" {
		out, code := preflightLaunch(t, bin, top, issueFile(t, issue))
		assertStopped(t, top, out, code, "config", c.refused)
		return
	}
	if c.foreign != "" {
		deliveryRulesForeign(t, bin, top, c.foreign)
		return
	}
	rep := assertSandboxRun(t, bin, top, false) // a passed run, its agent step passed
	for _, step := range []string{"checks", "delivery"} {
		if got := rep.node(step).Result; got != "passed" {
			t.Fatalf("%s step = %q, want passed: %+v", step, got, rep)
		}
	}
	assertDeliveredByRules(t, got, c)
}

// deliveryRulesRepo is the repository of case c, the working directory, with a commit-msg hook and a delivery
// command that write to got, and the environment of its worker.
func deliveryRulesRepo(t *testing.T, got string, c deliveryRulesCase) string {
	t.Helper()
	script := filepath.Join(got, "deliver.sh")
	writeFixture(t, script, `git rev-parse --abbrev-ref HEAD > "$ATM_TEST_OUT/branch"
git log --format='%s|%an <%ae>|%cn <%ce>' > "$ATM_TEST_OUT/log"
`)
	rules := "delivery:\n  command: sh " + script + "\n"
	for line := range strings.SplitSeq(c.rules, "\n") {
		if line != "" {
			rules += "  " + line + "\n"
		}
	}
	cfg := strings.Replace(atmYAML, "delivery: \"\"\n", rules, 1) + "ponytail: false\n"
	if c.set != nil {
		cfg = c.set(cfg)
	}
	top := repo(t, "local", cfg)
	for _, pair := range c.env {
		name, value, _ := strings.Cut(pair, "=")
		t.Setenv(name, value)
	}
	hook := "#!/bin/sh\ncp \"$1\" '" + filepath.Join(got, "hooked") + "'\n"
	writeFixture(t, filepath.Join(top, ".git", "hooks", "commit-msg"), hook, 0o755)
	t.Setenv("ATM_TEST_OUT", got)
	t.Setenv("FAKE_AGENT_WORK", cmp.Or(c.work, fixWork))
	return top
}

// assertDeliveredByRules checks what the delivery command and the hook of case c wrote to got.
func assertDeliveredByRules(t *testing.T, got string, c deliveryRulesCase) {
	t.Helper()
	read := reader(t, got)
	pattern := cmp.Or(c.branch, `atm/retry-on-timeout-\d{8}-\d{6}`)
	if branch := read("branch"); !regexp.MustCompile("^" + pattern + "$").MatchString(branch) {
		t.Fatalf("delivered branch = %q, want %s", branch, pattern)
	}
	want := strings.Join(append(c.log, commitLine("init", "atm <atm@example.com>")), "\n")
	if log := read("log"); log != want {
		t.Fatalf("delivered commits:\n%s\nwant:\n%s", log, want)
	}
	hook, err := os.ReadFile(filepath.Join(got, "hooked"))
	if c.hooked && (err != nil || string(hook) != "chore: Retry on timeout\n") {
		t.Fatalf("the repository's commit-msg hook did not run on the unit commit: %q, %v", hook, err)
	}
	if !c.hooked && !os.IsNotExist(err) {
		t.Fatalf("the repository's commit-msg hook ran with commit_hooks skipped: %q, %v", hook, err)
	}
	t.Logf("delivered %s:\n%s", read("branch"), read("log"))
}

// A delivery command that runs no-mistakes attach loads and runs: the refusal belonged to one operator's setup.
func deliveryRulesAttach(t *testing.T, bin string) {
	tools := t.TempDir()
	called := filepath.Join(tools, "called")
	writeFixture(t, filepath.Join(tools, "no-mistakes"), "#!/bin/sh\necho \"$@\" > '"+called+"'\n", 0o755)
	top := repo(t, "local", atmSet(atmYAML, "delivery", "no-mistakes attach")+"ponytail: false\n")
	t.Setenv("PATH", tools+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv("FAKE_AGENT_WORK", fixWork)
	if rep := assertSandboxRun(t, bin, top, false); rep.node("delivery").Result != "passed" {
		t.Fatalf("delivery = %q, want passed", rep.node("delivery").Result)
	}
	if b, err := os.ReadFile(called); err != nil || string(b) != "attach\n" {
		t.Fatalf("the delivery did not run no-mistakes attach: %q, %v", b, err)
	}
}

// deliveryRulesForeign runs atm at top, served by bin, to its question on delivery's refusal naming why, and stops.
func deliveryRulesForeign(t *testing.T, bin, top, why string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Join(top, ".atm"), 0o755); err != nil {
		t.Fatal(err)
	}
	defer endServe(bin, top, startVersionServe(t, bin, top))
	_, label := question(t, bin, top, why, 4, "run", "--follow", issueFile(t, issue)) // 4: Delivery failed
	if rep := e2eReport(t, top, label); rep.FailedNode != "delivery" || !strings.Contains(rep.Reason, why) {
		t.Fatalf("want delivery to refuse the commit, %q, got %s: %s", why, rep.FailedNode, rep.Reason)
	}
	answerFailedCheck(t, bin, top, label, "stop", 4)
	t.Logf("delivery refused: %s", why)
}
