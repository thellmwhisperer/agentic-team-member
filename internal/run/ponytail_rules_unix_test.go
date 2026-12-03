//go:build unix

package run

import (
	"bytes"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"gopkg.in/yaml.v3"

	"github.com/thellmwhisperer/agentic-team-member/internal/config"
)

// ruleCase is a real run whose .atm.yaml ends with config and whose atm run takes args, the ponytail agent cutting
// with work and reporting report, under lint. kept is whether the cut holds; delivered holds what the delivery saw
// of the last commit, ATM_PONYTAIL and ATM_INTENT.
type ruleCase struct {
	name, config, work, report, lint string
	args                             []string
	kept                             bool
	delivered                        []string
}

// What counts as a valid ponytail cut, how often it re-checks and where its record goes come from the ponytail
// area of the policy, whose defaults install.sh writes.
func TestPonytailRulesComeFromConfig(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	assertInstalledPonytailDefaults(t, defaults)
	installed, err := filepath.EvalSymlinks(defaults) // atm names the file it found through its resolved path
	if err != nil {
		t.Fatal(err)
	}
	thirteenth := "    families: [" + strings.Join(append(config.DefaultPonytailRules().Families,
		"invented_abstraction"), ", ") + "]\n"
	const lint = `printf x >> "$ATM_TEST_OUT.checks"; ! grep -q broken b.txt || { echo "b.txt:1: broken"; exit 1; }`
	for _, c := range []ruleCase{
		{name: "require_shorter_diff", config: "ponytail:\n  require_shorter_diff: false\n",
			work: "printf 'fixed\\nextra\\nmore\\nlonger\\n' > a.txt", report: cut, kept: true,
			delivered: []string{"ponytail: 1 cuts\n", "M\ta.txt\n"}},
		{name: "require_finding", config: "ponytail:\n  require_finding: false\n",
			work: "echo fixed > a.txt", report: `{"findings": [], "summary": "s"}`, kept: true,
			delivered: []string{"ponytail: 0 cuts\n", "M\ta.txt\n"}},
		{name: "may_add_files", config: "ponytail:\n  may_add_files: true\n",
			work: "echo fixed > a.txt; echo helper > helper.txt", report: cut, kept: true,
			delivered: []string{"ponytail: 1 cuts\n", "M\ta.txt\n", "A\thelper.txt\n"}},
		{name: "may_delete_files", config: "ponytail:\n  may_delete_files: true\n",
			work: "echo fixed > a.txt; rm b.txt", report: dependentCuts("a.txt", "b.txt"), kept: true,
			delivered: []string{"ponytail: 2 cuts\n", "M\ta.txt\n", "D\tb.txt\n"}},
		{name: "families", config: "ponytail:\n" + thirteenth, work: "echo fixed > a.txt",
			report: strings.Replace(cut, "speculative_feature", "invented_abstraction", 1), kept: true,
			delivered: []string{"ponytail: 1 cuts\n", "- a.txt: dropped two lines (invented_abstraction)\n"}},
		{name: "max_rechecks", args: []string{"--set", "ponytail.max_rechecks=0"}, lint: lint,
			work: "echo fixed > a.txt; echo broken > b.txt", report: dependentCuts("a.txt", "b.txt")},
		{name: "tombstones_dir and commit_message",
			config: "ponytail:\n  tombstones_dir: docs/cuts\n  commit_message: 'slop(cut): {n} things.'\n",
			work:   "echo fixed > a.txt", report: cut, kept: true,
			delivered: []string{"slop(cut): 1 things.\n", "M\ta.txt\n", "A\tdocs/cuts/T-PONYTAIL-",
				"- a.txt: dropped two lines (speculative_feature)\n", "## Files ATM adds\n\n`docs/cuts/T-PONYTAIL-"}},
	} {
		t.Run(c.name, func(t *testing.T) { assertPonytailRule(t, bin, c) })
	}
	for _, c := range []struct{ name, config, set, want string }{
		{"an unknown key of the area", "ponytail:\n  require_findings: false\n", "",
			"ponytail has no key require_findings"},
		{"--set on the whole area", "", "ponytail=false",
			"--set ponytail: ponytail is an area of " + installed + ": set one of its keys"},
	} {
		t.Run(c.name, func(t *testing.T) {
			top := repo(t, "local", atmYAML+c.config)
			args := []string{"run", "--follow"}
			if c.set != "" {
				args = append(args, "--set", c.set)
			}
			f := startFollow(t, bin, top, false, append(args, issueFile(t, issue))...)
			f.exit(2)
			if got := f.errors(); !strings.Contains(got, c.want) {
				t.Fatalf("want the run stopped with %q, got %s", c.want, got)
			}
		})
	}
}

// assertPonytailRule runs c with the real atm bin and checks the cut and what the delivery saw of it.
func assertPonytailRule(t *testing.T, bin string, c ruleCase) {
	t.Helper()
	n, delivered, runDir := ponytailRuleRun(t, bin, c)
	if n["kept"] != c.kept {
		t.Fatalf("want the cut kept %t, got %v", c.kept, n)
	}
	for _, want := range c.delivered {
		if !strings.Contains(delivered, want) {
			t.Errorf("the delivery saw no %q:\n%s", want, delivered)
		}
	}
	assertPonytailRuleCase(t, c, n, delivered, runDir)
}

// assertPonytailRuleCase checks what is particular to c's key: the brief, the re-checks or the tombstones.
func assertPonytailRuleCase(t *testing.T, c ruleCase, n obj, delivered, runDir string) {
	t.Helper()
	switch c.name {
	case "require_shorter_diff", "may_add_files":
		lifted := map[string]string{"require_shorter_diff": "does not get shorter", "may_add_files": "no new files"}
		if b, err := os.ReadFile(filepath.Join(runDir, "brief-ponytail.md")); err != nil ||
			strings.Contains(string(b), lifted[c.name]) {
			t.Errorf("the ponytail brief still says %q: %v\n%s", lifted[c.name], err, b)
		}
	case "families":
		if b, err := os.ReadFile(filepath.Join(runDir, "brief-ponytail.md")); err != nil ||
			!strings.Contains(string(b), "invented_abstraction") {
			t.Errorf("the ponytail brief does not offer the 13th family: %v\n%s", err, b)
		}
	case "max_rechecks":
		// one run of lint for the unit's checks, one for the cut's: the cut that fails is not checked again
		checks, err := os.ReadFile(os.Getenv("ATM_TEST_OUT") + ".checks")
		if err != nil || string(checks) != "xx" || n["reason"] != "lint: exit status 1\nb.txt:1: broken" {
			t.Fatalf("want lint run twice and the cut rejected by it, got %q, %v, %v", checks, err, n)
		}
	case "tombstones_dir and commit_message":
		if strings.Contains(delivered, ".slop/") {
			t.Errorf("a tombstone went to .slop:\n%s", delivered)
		}
	}
}

// assertInstalledPonytailDefaults checks the defaults file install.sh wrote holds today's ponytail rules.
func assertInstalledPonytailDefaults(t *testing.T, defaults string) {
	t.Helper()
	b, err := os.ReadFile(defaults)
	if want, e := os.ReadFile(filepath.Join(repoShare, "defaults.yaml")); err != nil || e != nil || !bytes.Equal(b, want) {
		t.Fatalf("installed defaults = %q, %v; want %q, %v", b, err, want, e)
	}
	today := config.PonytailRules{RequireShorterDiff: true, RequireFinding: true, Families: []string{
		"agent_artifact_in_repo", "documented_as_convention", "environment_layout_coupling", "format_churn",
		"inline_foreign_language", "mock_heavy_test", "runtime_dependency", "self_validating_test",
		"speculative_feature", "speculative_hardening", "subprocess_foreign_interpreter", "test_weakening"},
		MaxRechecks: 2, TombstonesDir: ".slop/tombstones", CommitMessage: "ponytail: {n} cuts"}
	var file struct{ Ponytail config.PonytailRules }
	if err := yaml.Unmarshal(b, &file); err != nil || !reflect.DeepEqual(file.Ponytail, today) {
		t.Fatalf("installed ponytail area = %+v, %v; want today's %+v", file.Ponytail, err, today)
	}
}

// ponytailRuleRun runs c through the real atm bin and its own serve, which it ends gracefully, checks the run
// passed, and returns report.json's ponytail node, what the delivery saw and the run's directory.
func ponytailRuleRun(t *testing.T, bin string, c ruleCase) (n obj, delivered, runDir string) {
	t.Helper()
	out := filepath.Join(t.TempDir(), "delivered")
	for k, v := range map[string]string{"ATM_TEST_OUT": out, "FAKE_PONYTAIL_WORK": c.work,
		"FAKE_PONYTAIL_REPORT": c.report,
		"FAKE_AGENT_WORK":      "printf 'fixed\\nextra\\nmore\\n' > a.txt; printf 'v1\\nextra\\n' > b.txt" + fixTest} {
		t.Setenv(k, v)
	}
	atm := atmSet(atmSet(atmYAML, "lint", c.lint), "delivery", `{ git log -1 --format=%s; `+
		`git show --name-status --format= HEAD; printf "%s\n" "$ATM_PONYTAIL" "$ATM_INTENT"; } > "$ATM_TEST_OUT"`)
	top := gitT(t, repo(t, "https://example.com/owner/repo.git", atm+c.config), "rev-parse", "--show-toplevel")
	assertSandboxRun(t, bin, top, false, c.args...) // its own serve, ended gracefully, and a passed run
	label := lastRun(t, top, "passed")
	runDir = filepath.Join(top, ".atm", "runs", label)
	n = reportNode(t, readReport(t, filepath.Join(runDir, "report.json")), "ponytail")
	b, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	t.Logf("atm run %s: ponytail kept=%v", label, n["kept"])
	return n, string(b), runDir
}
