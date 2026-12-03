package config

import (
	"io"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"slices"
	"strings"
	"testing"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// repoShare is the repository's share/atm, the texts an atm install puts beside the binary.
var repoShare = func() string {
	_, file, _, _ := runtime.Caller(0)
	return filepath.Join(filepath.Dir(file), "..", "..", "share", "atm")
}()

// TestMain points the installed texts at the repository's share/atm.
func TestMain(m *testing.M) {
	share.Dir = func() (string, error) { return repoShare, nil }
	os.Exit(m.Run())
}

// FactoryPolicy is the policy share/atm installs: the harness flags and environment main compiled in before them.
func FactoryPolicy() Policy {
	var p Policy
	tools := "Read,Edit,Write,Bash,Glob,Grep,Skill"
	p.Harnesses = HarnessPolicy{
		Claude: HarnessOptions{Args: []string{"--setting-sources", "project", "--strict-mcp-config",
			"--permission-mode", "acceptEdits", "--tools", tools, "--allowedTools", tools,
			"--thinking-display", "summarized"}, Env: []string{"CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1"}},
		Codex:       HarnessOptions{Args: []string{"--sandbox", "workspace-write"}, Env: []string{}},
		Opencode:    HarnessOptions{Args: []string{"--standalone", "--auto"}, Env: []string{}},
		Cursor:      HarnessOptions{Args: []string{"--trust", "--force"}, Env: []string{}},
		Antigravity: HarnessOptions{Args: []string{"--dangerously-skip-permissions"}, Env: []string{}},
		Pi: HarnessOptions{Args: []string{"--no-extensions", "--no-skills", "--no-prompt-templates",
			"--no-context-files"}, Env: []string{}},
		Hermes:         HarnessOptions{Args: []string{"--ignore-rules"}, Env: []string{}},
		ACPPermissions: "by_path",
	}
	p.Checks, p.PonytailRules, p.Decisions = DefaultChecks(), DefaultPonytailRules(), DefaultDecisions()
	p.Sandbox.From = filepath.Join(repoShare, "defaults.yaml")
	return p
}

const complete = `install: npm ci
test: npm test
typecheck: ""
lint:
test_file: npx vitest run {file}
test_patterns: ["**/*.test.ts"]
docs_patterns: []
delivery: ""
`

func write(t *testing.T, path, text string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestLoadLayersEachOverrideTheOneBefore(t *testing.T) {
	root, home := t.TempDir(), t.TempDir()
	write(t, filepath.Join(home, ".config", "atm", "config.yaml"), "harness: codex\nmodel: gpt-6\neffort: high\n")
	write(t, filepath.Join(root, ".atm.yaml"), complete+"model: gpt-6-mini\n")

	c, err := Load(root, home, Agent{Effort: "low"})
	if err != nil {
		t.Fatal(err)
	}
	want := Config{
		Policy:  FactoryPolicy(),
		Limits:  DefaultLimits(),
		Agent:   Agent{Harness: "codex", Model: "gpt-6-mini", Effort: "low"},
		Install: "npm ci", Test: "npm test", RetiredTestFile: "npx vitest run {file}",
		TestPatterns: []string{"**/*.test.ts"}, DocsPatterns: []string{}, Ponytail: true,
	}
	want.DeliveryRules = BuiltInDelivery()
	if !reflect.DeepEqual(c, want) {
		t.Fatalf("got %+v\nwant %+v", c, want)
	}
}

func TestLoadDefaultsWithoutGlobalFile(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	c, err := Load(root, t.TempDir(), Agent{})
	if err != nil {
		t.Fatal(err)
	}
	if c.Harness != "claude" || c.Model != "" || c.Effort != "" {
		t.Fatalf("defaults: got %+v", c.Agent)
	}
}

func TestLoadMissingKeyIsConfigIncomplete(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), strings.Replace(complete, "lint:\n", "", 1))
	_, err := Load(root, t.TempDir(), Agent{})
	if err == nil || !strings.Contains(err.Error(), "config incomplete") || !strings.Contains(err.Error(), "lint") {
		t.Fatalf("want config incomplete naming lint, got %v", err)
	}
}

func TestLoadWithoutProjectFileIsConfigIncomplete(t *testing.T) {
	_, err := Load(t.TempDir(), t.TempDir(), Agent{})
	if err == nil || !strings.Contains(err.Error(), "config incomplete") {
		t.Fatalf("want config incomplete, got %v", err)
	}
}

func TestLoadRejectsUnknownKeysAndProjectKeysInGlobalFile(t *testing.T) {
	root, home := t.TempDir(), t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete+"runner: pytest\n")
	if _, err := Load(root, home, Agent{}); err == nil || !strings.Contains(err.Error(), "runner") {
		t.Fatalf("unknown project key: got %v", err)
	}
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	write(t, filepath.Join(home, ".config", "atm", "config.yaml"), "test: pytest\n")
	if _, err := Load(root, home, Agent{}); err == nil || !strings.Contains(err.Error(), "test") {
		t.Fatalf("project key in global file: got %v", err)
	}
}

func TestConfigIgnoresAnUnknownMachineKeyNamingItOnce(t *testing.T) {
	root, home := t.TempDir(), t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	write(t, filepath.Join(home, ".config", "atm", "config.yaml"), "harness: codex\nretired_key: ATM\n")
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	stderr := os.Stderr
	os.Stderr = w
	c, err := Load(root, home, Agent{})
	os.Stderr = stderr
	_ = w.Close()
	b, _ := io.ReadAll(r)
	if err != nil || c.Harness != "codex" {
		t.Fatalf("config with an unknown key: %+v, %v", c.Agent, err)
	}
	if string(b) != "config: ignored key retired_key\n" {
		t.Fatalf("stderr %q, want the ignored key named once", b)
	}
}

// test_file is retired: any value loads, and so does a file without it.
func TestLoadTestFileIsRetired(t *testing.T) {
	for _, project := range []string{strings.Replace(complete, "{file}", "", 1),
		strings.Replace(complete, "test_file: npx vitest run {file}\n", "", 1)} {
		root := t.TempDir()
		write(t, filepath.Join(root, ".atm.yaml"), project)
		if _, err := Load(root, t.TempDir(), Agent{}); err != nil {
			t.Fatalf("want test_file retired, got %v", err)
		}
	}
}

func TestLoadRejectsEffortForCursor(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	if _, err := Load(root, t.TempDir(), Agent{Harness: "cursor", Model: "m"}); err != nil {
		t.Fatalf("cursor without effort: %v", err)
	}
	_, err := Load(root, t.TempDir(), Agent{Harness: "cursor", Effort: "high"})
	want := "cursor has no effort flag: put it in the model, as '<model>[effort=high]'"
	if err == nil || err.Error() != want {
		t.Fatalf("got %v, want %s", err, want)
	}
}

func TestLoadAcceptsAntigravityWithModelAndEffort(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete+"harness: antigravity\n")
	c, err := Load(root, t.TempDir(), Agent{Model: "gemini-4-pro", Effort: "xhigh"})
	if err != nil || c.Harness != "antigravity" || c.Model != "gemini-4-pro" || c.Effort != "xhigh" {
		t.Fatalf("got %+v, %v", c.Agent, err)
	}
	if got := c.Harnesses.For("antigravity").Args; !slices.Equal(got, []string{"--dangerously-skip-permissions"}) {
		t.Fatalf("antigravity's shipped args = %q", got)
	}
	_, err = Load(root, t.TempDir(), Agent{Harness: "gemini"})
	want := `harness "gemini" unknown, want claude, codex, opencode, pi, cursor, antigravity or hermes`
	if err == nil || err.Error() != want {
		t.Fatalf("got %v, want %s", err, want)
	}
}

func TestLoadRejectsOpenCodeEffortWithoutModel(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	if _, err := Load(root, t.TempDir(), Agent{Harness: "opencode", Model: "p/m", Effort: "high"}); err != nil {
		t.Fatalf("opencode with model and effort: %v", err)
	}
	_, err := Load(root, t.TempDir(), Agent{Harness: "opencode", Effort: "high"})
	want := "opencode sets effort through the model: use '<provider/model>#high'"
	if err == nil || err.Error() != want {
		t.Fatalf("got %v, want %s", err, want)
	}
}

func TestLoadRejectsUnknownHarness(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	if _, err := Load(root, t.TempDir(), Agent{Harness: "aider"}); err == nil || !strings.Contains(err.Error(), "aider") {
		t.Fatalf("want an unknown harness error, got %v", err)
	}
}

func TestLoadWithoutShippedHarnessDefaultsNamesTheFileAndInstallSh(t *testing.T) {
	dir := t.TempDir()
	share.Dir = func() (string, error) { return dir, nil }
	t.Cleanup(func() { share.Dir = func() (string, error) { return repoShare, nil } })
	write(t, filepath.Join(dir, "defaults.yaml"), "sandbox:\n  write_allowed: any\n")
	root := t.TempDir()
	write(t, filepath.Join(root, ".atm.yaml"), complete)
	_, err := Load(root, t.TempDir(), Agent{})
	if err == nil || !strings.Contains(err.Error(), filepath.Join(dir, "harness-defaults.yaml")) ||
		!strings.Contains(err.Error(), "install.sh") {
		t.Fatalf("want an error naming the missing harness-defaults.yaml and install.sh, got %v", err)
	}
}
