package run

import (
	"cmp"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"
	"unicode"

	"github.com/thellmwhisperer/agentic-team-member/internal/config"
)

// preflightHelp is what atm run checks before it hands a run to the background process (#506).
const preflightHelp = `Before the run, atm run checks what it stands on and exits 2 at the first check that fails,
with no clone, no run directory and no agent. config runs first; checks.preflight lists the others in run order:
  config        .atm.yaml as the base ref has it, which the run uses; a working tree's that differs gets a warning
  base green    the latest completed CI run of each workflow on the base ref's head passed or was skipped,
                as GitHub says; only checks.base_green_workflows when it names some;
                skipped when origin is not on GitHub
  worker files  each file a --harness-arg flag names, as --settings or --skill, exists in the base tree
                (saved base on resume) or is an absolute readable file
                --system-prompt is a readable file, relative to the launching directory or absolute,
                and the harness takes a system prompt: hermes does not
  delivery      the first word of delivery is a command sh finds: on PATH, or sh's own, as if or cd
  compile       the compile command of .atm.yaml, if it has one, exits 0 on the base tree
                (saved base on resume), on this machine`

// fileFlags are the harness flags whose value is a file the agent reads. A value that starts with { is inline JSON.
var fileFlags = []string{"--settings", "--skill"}

// preflight checks, in the repository at root, what a run from base ref ref stands on, its agent a with the
// harness arguments args, and what the run it resumes, from, kept: the first check that fails is the error,
// which names it.
func preflight(root string, ref *string, from resumePoint, a *agent, args, skips []string) (string, error) {
	var c config.Config
	var sha, configBase string
	home, err := os.UserHomeDir()
	if err == nil && *ref == "" && from.run == "" {
		var named string
		named, err = repositoryBaseRef(root)
		*ref = cmp.Or(named, "main")
	}
	if err == nil {
		_, err = git(root, "fetch", "-q", "origin", "+refs/heads/"+*ref+":refs/remotes/origin/"+*ref)
	}
	if err == nil {
		sha, err = git(root, "rev-parse", "--verify", "refs/remotes/origin/"+*ref+"^{commit}")
	}
	var b string
	if err == nil {
		configBase = cmp.Or(from.Base, sha)
		c, b, err = BaseConfig(root, configBase, home, a.Agent)
		a.limits = c.Limits
		if err == nil {
			err = validateRunRules(&from, c.Decisions, skips)
		}
	}
	if err != nil {
		return "", fmt.Errorf("preflight: config: %w", err)
	}
	if wt, _ := os.ReadFile(filepath.Join(root, ".atm.yaml")); string(wt) != b {
		fmt.Fprintf(os.Stderr, "preflight: config: warning: the working tree's .atm.yaml differs from %s's, "+
			"which the run uses\n", cmp.Or(from.Base, *ref))
	}
	for _, name := range c.Checks.Preflight {
		if err := preflightCheck(name, root, sha, configBase, from, a, c, args, skips); err != nil {
			return "", fmt.Errorf("preflight: %s: %w", strings.ReplaceAll(name, "_", " "), err)
		}
	}
	if err := a.readPrompts(); err != nil { // the run sends them, whatever checks.preflight says
		return "", fmt.Errorf("preflight: worker files: %w", err)
	}
	return configBase, nil
}

// preflightCheck runs the preflight check name, of checks.preflight, on base sha and config c.
func preflightCheck(name, root, sha, configBase string, from resumePoint, a *agent, c config.Config,
	args, skips []string) error {
	switch name {
	case "base_green":
		return baseGreen(sha, c.Checks.BaseGreenWorkflows, c.Limits.HelperTimeout)
	case "worker_files":
		if err := workerFiles(root, configBase, args); err != nil {
			return err
		}
		return textFlags(a, from, c)
	case "delivery":
		return deliveryOnPath(skipping(c, skips).Delivery, c.Limits.HelperTimeout)
	case "compile":
		return compile(root, configBase, c.Compile, c.Limits.HelperTimeout)
	}
	return nil
}

func repositoryBaseRef(root string) (string, error) {
	head, err := git(root, "ls-remote", "--", "origin", "HEAD")
	var sha, b string
	for line := range strings.SplitSeq(head, "\n") {
		if oid, name, _ := strings.Cut(line, "\t"); name == "HEAD" {
			sha = oid
			break
		}
	}
	if sha != "" {
		if _, err = git(root, "fetch", "-q", "origin", "--no-write-fetch-head", sha); err == nil {
			b, _, err = baseYAML(root, sha)
		}
	}
	if err != nil {
		return "", err
	}
	return config.ProjectBaseRef("origin/HEAD:.atm.yaml", []byte(b))
}

// textFlags is why the text flags of agent a, or of the run it resumes, from, name a text a run on config c
// never sends.
func textFlags(a *agent, from resumePoint, c config.Config) error {
	has := func(name string) bool { _, ok := a.textFiles[name]; return ok || from.TextOverrides[name] != nil }
	if has("ponytail-skill") {
		return fmt.Errorf("--ponytail-skill: atm run sends no ponytail skill")
	}
	for _, name := range []string{"ponytail-brief-template", "ponytail-review-skill"} {
		if has(name) && !c.Ponytail {
			return fmt.Errorf("--%s: ponytail: false runs no ponytail step", name)
		}
	}
	return systemFlags(a.systemPromptFile != "" || from.SystemPrompt != nil, has("system-md"),
		from.Agent.Harness, c.Harness)
}

// systemFlags is why --system-prompt, when appended, or --system-md, when systemMD, names a text that one of
// harnesses never receives.
func systemFlags(appended, systemMD bool, harnesses ...string) error {
	for _, harness := range harnesses {
		_, acp := config.ACP[harness]
		if acp && appended {
			return fmt.Errorf("--system-prompt: harness %s takes no system prompt", harness)
		}
		if systemMD && acp {
			return fmt.Errorf("--system-md: harness %s takes no SYSTEM.md", harness)
		}
		if systemMD && !appended && (harness == "opencode" || harness == "cursor") {
			return fmt.Errorf("--system-md: harness %s takes SYSTEM.md only with --system-prompt", harness)
		}
	}
	return nil
}

// deliveryOnPath checks that the first word of the delivery line is a command sh finds. An empty line passes.
func deliveryOnPath(line string, limit time.Duration) error {
	word := deliveryWord(line)
	if strings.TrimSpace(line) == "" {
		word = "true"
	}
	if _, err := shellWithLimit("", limit, `command -v "$1"`, word); err != nil {
		return fmt.Errorf("%q is not on PATH nor a word of sh: %w", word, err)
	}
	return nil
}

// compile is why line, the repository's compile command, fails on commit sha's tree in a scratch directory
// removed after: its output, whatever stream it writes to, is the reason. An empty line passes.
func compile(root, sha, line string, limit time.Duration) error {
	if strings.TrimSpace(line) == "" {
		return nil
	}
	dir, err := os.MkdirTemp("", "atm-compile-")
	if err == nil {
		defer func() { _ = os.RemoveAll(dir) }()
		_, err = shellWithLimit(root, limit, `git archive "$1" | tar -x -C "$2"`, sha, dir)
	}
	if err == nil {
		_, err = shellWithLimit(dir, limit, `eval "$1" >&2`, line)
	}
	return err
}

func deliveryWord(line string) string {
	var quote rune
	var first strings.Builder
	for _, r := range strings.TrimLeftFunc(line, unicode.IsSpace) {
		if quote != 0 {
			if r == quote {
				quote = 0
			} else {
				first.WriteRune(r)
			}
		} else if r == '\'' || r == '"' {
			quote = r
		} else if unicode.IsSpace(r) || strings.ContainsRune(";&|<>()", r) {
			break
		} else {
			first.WriteRune(r)
		}
	}
	return first.String()
}

// BaseConfig is the configuration of the repository at root with .atm.yaml as base ref ref has it, whatever
// the working tree's says, and that file. If absent there, it uses the machine's repository override.
func BaseConfig(root, ref, home string, flags config.Agent) (config.Config, string, error) {
	b, found, err := baseYAML(root, ref)
	if err != nil {
		return config.Config{}, "", fmt.Errorf("base ref %q: %w", ref, err)
	}
	if !found {
		c, err := config.MachineRepo(root, home, flags)
		if err != nil {
			return c, "", fmt.Errorf("base ref %q: %w", ref, err)
		}
		return c, "", nil
	}
	c, err := config.Parse(ref+":.atm.yaml", []byte(b), home, flags)
	return c, b, err
}

func baseYAML(root, ref string) (string, bool, error) {
	b, err := gitRaw(root, "show", ref+":.atm.yaml")
	if err == nil {
		return b, true, nil
	}
	if files, listErr := git(root, "ls-tree", "--name-only", ref, "--", ".atm.yaml"); listErr == nil && files == "" {
		err = nil
	}
	return "", false, err
}

// baseGreen is why commit sha is not green: the latest completed run of one of its workflows, of workflows when
// it names some, did not pass, or none completed, as GitHub says in one call. A repository whose origin is not on
// GitHub skips it, saying so.
func baseGreen(sha string, workflows []string, limit time.Duration) error {
	repo := GitHubRepo()
	if repo == "" {
		fmt.Fprintln(os.Stderr, "preflight: base green: skipped, origin is not on GitHub")
		return nil
	}
	out, err := commandWithLimit(nil, "", limit, "gh", "run", "list", "--repo", repo, "--commit", sha,
		"--status", "completed", "--json", "workflowName,conclusion")
	var runs []struct{ WorkflowName, Conclusion string }
	if err == nil {
		err = json.Unmarshal([]byte(out), &runs)
	}
	runs = slices.DeleteFunc(runs, func(r struct{ WorkflowName, Conclusion string }) bool {
		return len(workflows) > 0 && !slices.Contains(workflows, r.WorkflowName)
	})
	if err == nil && len(runs) == 0 {
		err = fmt.Errorf("no completed CI run on %s", sha)
	}
	seen := map[string]bool{}
	for _, r := range runs { // newest first: each workflow's first is its latest
		if !seen[r.WorkflowName] && r.Conclusion != "success" && r.Conclusion != "skipped" {
			return fmt.Errorf("%s on %s: %s", r.WorkflowName, sha, r.Conclusion)
		}
		seen[r.WorkflowName] = true
	}
	if err == nil {
		for _, name := range workflows {
			if !seen[name] {
				return fmt.Errorf("no completed CI run for %s on %s", name, sha)
			}
		}
	}
	return err
}

// workerFiles is why a file one of the harness arguments args names after a file flag, as --settings f or
// --settings=f, cannot be read.
func workerFiles(root, ref string, args []string) error {
	for i, arg := range args {
		name, path, inline := strings.Cut(arg, "=")
		if !inline && i+1 < len(args) {
			path = args[i+1]
		}
		if !slices.Contains(fileFlags, name) || name == "--settings" && strings.HasPrefix(path, "{") {
			continue
		}
		if !filepath.IsAbs(path) {
			if _, err := git(root, "cat-file", "-e", ref+":"+filepath.ToSlash(filepath.Clean(path))); err != nil {
				return fmt.Errorf("%s: %w", name, err)
			}
			continue
		}
		f, err := os.Open(path)
		if err != nil {
			return fmt.Errorf("%s: %w", name, err)
		}
		_ = f.Close()
	}
	return nil
}
