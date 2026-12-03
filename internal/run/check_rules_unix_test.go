//go:build unix

package run

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// checkRulesYAML is a .atm.yaml without test_file, the retired key: every case below loads it.
const checkRulesYAML = `install: ""
test: sh a_test.sh
typecheck: ""
lint: ""
test_patterns: ["**/*_test.sh", "**/*_test.go"]
docs_patterns: ["**/*.md"]
delivery: ""
ponytail: false
`

// twoCases is a Go test file on the base with two subtests, which a worker may drop one of.
const twoCases = "package b\n\nfunc TestB(t *testing.T) {\n\tt.Run(\"first case\", func(t *testing.T) {})\n" +
	"\tt.Run(\"second case\", func(t *testing.T) {})\n}\n"

// TestCheckRulesComeFromConfig: how a change is judged green, before the run and after it, comes from the checks
// area of the configuration, each key over today's rule, by the real atm (#748).
func TestCheckRulesComeFromConfig(t *testing.T) {
	for name, check := range map[string]func(*testing.T){
		"order, stop_on_first_red and extra": checkRulesOrder, "require_change": checkRulesRequireChange,
		"resume first red": checkRulesResumeFirstRed,
		"test count":       checkRulesTestCount, "require_test_file": checkRulesRequireTestFile,
		"tail lines": checkRulesTails, "restore_ignored_files and coverage_env": checkRulesIgnoredAndCoverage,
		"preflight and base_green_workflows": checkRulesPreflight, "invalid values": checkRulesInvalid,
		"preflight order": checkRulesPreflightOrder, "no test_file": checkRulesNoTestFile,
	} {
		t.Run(name, check)
	}
}

// checkRulesRun is the report of a real atm run --follow on issue in a repository whose .atm.yaml is config,
// base files committed on its one commit, after checking it exits code.
func checkRulesRun(t *testing.T, config, issue string, code int, base map[string]string) *verdict {
	t.Helper()
	top := gitT(t, repo(t, "https://example.com/owner/repo.git", config), "rev-parse", "--show-toplevel")
	for name, text := range base {
		writeFixture(t, filepath.Join(top, name), text)
		gitT(t, top, "add", name)
	}
	gitT(t, top, "commit", "--amend", "--no-edit", "-q")
	gitT(t, top, "update-ref", "refs/remotes/origin/main", "main")
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, code, issueFile(t, "# Retry\nType: fix\n"+issue))
	outcome := map[int]string{0: "passed", 1: "failed"}[code]
	rep := e2eReport(t, top, lastRun(t, top, outcome))
	t.Logf("atm report: outcome=%s failed_node=%s reason=%s", outcome, rep.FailedNode, rep.Reason)
	return rep
}

// rows is each command of Checks' last run, as name=result.
func rows(r *verdict) string {
	var got []string
	for _, c := range r.Commands {
		got = append(got, c.Name+"="+c.Result)
	}
	return strings.Join(got, " ")
}

func checkRulesOrder(t *testing.T) {
	config := atmSet(checkRulesYAML, "lint", "echo lint-red; exit 1") +
		"checks:\n  order: [lint, test]\n  stop_on_first_red: false\n  extra: {spell: echo spelled}\n"
	rep := checkRulesRun(t, config, "Retry once.\n", 1, nil)
	// A red lint row gives the worker its fix turn, then Checks runs again.
	const once = "lint=failed test=passed spell=passed"
	if got := rows(rep); rep.FailedNode != "checks" || !strings.HasPrefix(rep.Reason, "lint: ") ||
		got != once+" "+once {
		t.Fatalf("want lint red, then test and spell run, got %s: %s", got, rep.Reason)
	}
}

func checkRulesResumeFirstRed(t *testing.T) {
	builtATM(t)
	for _, first := range []string{"e2e", "lint"} {
		t.Run(first+" first", func(t *testing.T) {
			order, output, wantTurns := "e2e, lint", "e2e-red", 1
			if first == "lint" {
				order, output, wantTurns = "lint, e2e", "", 0
			}
			cfg := atmSet(checkRulesYAML, "lint", "echo lint-red; exit 1") +
				"e2e: 'echo e2e-red; exit 1'\nchecks: {order: [" + order + "], stop_on_first_red: false}\n"
			top := gitT(t, repo(t, "local", cfg), "rev-parse", "--show-toplevel")
			call := filepath.Join(t.TempDir(), "call")
			t.Setenv("FAKE_AGENT_CALL", call)
			t.Setenv("FAKE_AGENT_STREAM", `{"type":"system","subtype":"init","session_id":"sess-1"}`+"\n")
			t.Setenv("FAKE_AGENT_WORK", fixWork)
			bin := followUpsServer(t, top)
			followedRun(t, bin, top, 1, issueFile(t, issue))
			label := lastRun(t, top, "failed")
			assertLatestAttemptSaved(t, top, label, first, output)
			rep := e2eReport(t, top, label)
			if !strings.HasPrefix(rep.Reason, first+": ") ||
				!strings.Contains(rows(rep), "e2e=failed") || !strings.Contains(rows(rep), "lint=failed") {
				t.Fatalf("want both rows failed with %s reported first: %+v", first, rep)
			}
			evs := followedRun(t, bin, top, 1, "--resume", label)
			turns := 0
			for _, ev := range evs {
				if ev["step"] == "agent turn after e2e" && ev["state"] == "started" {
					turns++
				}
			}
			if turns != wantTurns {
				t.Fatalf("%s first: want %d e2e repair turns, got %d", first, wantTurns, turns)
			}
			if first == "e2e" {
				prompt := sentPrompt("claude", agentCall(t, call))
				if !strings.Contains(prompt, "\ne2e-red\n") || strings.Contains(prompt, "lint-red") {
					t.Fatalf("e2e repair received the wrong failure output: %s", prompt)
				}
			}
			assertLatestAttemptSaved(t, top, lastRun(t, top, "failed"), first, output)
		})
	}
}

func checkRulesRequireChange(t *testing.T) {
	t.Setenv("FAKE_AGENT_WORK", ":")
	rep := checkRulesRun(t, checkRulesYAML+"checks: {require_change: false}\n", "Retry once.\n", 0, nil)
	if got := rep.node("checks").Result; got != "passed" || rows(rep) != "test=passed" {
		t.Fatalf("empty diff: checks %s, rows %s, want passed on test", got, rows(rep))
	}
}

func checkRulesTestCount(t *testing.T) {
	const drop = "sed '/second case/d' b_test.go > b && mv b b_test.go"
	for _, c := range []struct{ name, keys, issue string }{
		{"guard_test_count", "checks: {guard_test_count: false}\n", "Retry once.\n"},
		{"test_count_languages", "checks: {test_count_languages: []}\n", "Retry once.\n"},
		{"removal_phrases", "checks: {removal_phrases: [elimina el subtest]}\n",
			"Elimina el subtest `second case`.\n"},
	} {
		t.Run(c.name, func(t *testing.T) {
			t.Setenv("FAKE_AGENT_WORK", fixWork+"; "+drop)
			rep := checkRulesRun(t, checkRulesYAML+c.keys, c.issue, 0, map[string]string{"b_test.go": twoCases})
			if got := rep.node("checks").Result; got != "passed" {
				t.Fatalf("a removed test: checks %s, want passed", got)
			}
		})
	}
}

func checkRulesRequireTestFile(t *testing.T) {
	order := filepath.Join(t.TempDir(), "order")
	t.Setenv("FAKE_AGENT", "no-test-file")
	t.Setenv("FAKE_AGENT_ORDER", order)
	rep := checkRulesRun(t, checkRulesYAML+"checks: {require_test_file: false}\n", "Retry once.\n", 0, nil)
	calls, _ := os.ReadFile(order)
	if got := rep.node("checks").Result; got != "passed" || strings.Count(string(calls), "\n") != 1 ||
		rep.node("agent").Report == "missing" {
		t.Fatalf("a report with no test_file: checks %s, agent calls %q, report %q", got, calls,
			rep.node("agent").Report)
	}
}

func checkRulesTails(t *testing.T) {
	const keys = "checks: {failure_tail_lines: 5, agent_tail_lines: 5}\n"
	t.Run("failure_tail_lines", func(t *testing.T) {
		rep := checkRulesRun(t, atmSet(checkRulesYAML, "typecheck", "seq 1 10; exit 1")+keys, "Retry once.\n", 1, nil)
		last := rep.Commands[len(rep.Commands)-1]
		if last.Name != "typecheck" || last.Tail != "6\n7\n8\n9\n10" {
			t.Fatalf("typecheck row %+v, want its last five lines", last)
		}
	})
	t.Run("agent_tail_lines", func(t *testing.T) {
		t.Setenv("FAKE_AGENT", "fail")
		t.Setenv("FAKE_AGENT_STREAM", "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\n")
		rep := checkRulesRun(t, checkRulesYAML+keys, "Retry once.\n", 1, nil)
		if tail := rep.node("agent").Tail; tail == nil || strings.Count(*tail, "\n") != 4 {
			t.Fatalf("agent tail %v, want five lines", tail)
		}
	})
}

func checkRulesIgnoredAndCoverage(t *testing.T) {
	config := atmSet(atmSet(checkRulesYAML, "install", "test -f cache.txt || echo base > cache.txt"), "test",
		`grep -q worker cache.txt && test -n "$GOCOVERDIR" && sh a_test.sh`) +
		"checks: {restore_ignored_files: false, coverage_env: always}\n"
	t.Setenv("FAKE_AGENT_WORK", "echo worker > cache.txt; "+fixWork)
	rep := checkRulesRun(t, config, "Retry once.\n", 0, map[string]string{".gitignore": "cache.txt\n"})
	if got := rep.node("checks").Result; got != "passed" {
		t.Fatalf("test saw the worker's ignored file and GOCOVERDIR: checks %s, want passed", got)
	}
	for _, row := range []string{"test", "lint"} {
		t.Run(row+" repair", func(t *testing.T) {
			cfg := config
			want := "install=passed install=passed test=passed lint=failed install=passed test=passed lint=passed"
			if row == "test" {
				cfg = atmSet(cfg, "test", `test -f repaired && grep -q worker cache.txt && test -n "$GOCOVERDIR" && sh a_test.sh`)
				want = "install=passed install=passed test=failed install=passed test=failed install=passed test=passed"
			} else {
				cfg = atmSet(cfg, "lint", "test -f repaired")
			}
			t.Setenv("FAKE_AGENT_WORK", "if test -f first-turn; then touch repaired; else echo worker > cache.txt; "+
				fixWork+"; touch first-turn; fi")
			rep := checkRulesRun(t, cfg, "Retry once.\n", 0, map[string]string{".gitignore": "cache.txt\n"})
			if got := rows(rep); got != want || rep.node("checks").Result != "passed" {
				t.Fatalf("ignored file across %s repair: rows %s, want %s and passed checks", row, got, want)
			}
		})
	}
}

func checkRulesPreflight(t *testing.T) {
	bin := builtATM(t)
	for _, c := range []struct{ name, keys, runs, why string }{
		{"preflight", "checks: {preflight: [worker_files, delivery, compile]}\n",
			`[{"workflowName":"Go","conclusion":"failure"}]`, ""},
		{"base_green_workflows", "checks: {base_green_workflows: [Go]}\n",
			`[{"workflowName":"Docs","conclusion":"failure"},{"workflowName":"Go","conclusion":"success"}]`, ""},
		{"all requested completed", "checks: {base_green_workflows: [Build, Integration]}\n",
			`[{"workflowName":"Docs","conclusion":"failure"},{"workflowName":"Build","conclusion":"success"},` +
				`{"workflowName":"Integration","conclusion":"skipped"},{"workflowName":"Build","conclusion":"failure"}]`, ""},
		{"Integration pending", "checks: {base_green_workflows: [Build, Integration]}\n",
			`[{"workflowName":"Build","conclusion":"success"}]`, "no completed CI run for Integration on "},
		{"Build pending", "checks: {base_green_workflows: [Build, Integration]}\n",
			`[{"workflowName":"Integration","conclusion":"success"}]`, "no completed CI run for Build on "},
		{"requested workflow red", "checks: {base_green_workflows: [Build, Integration]}\n",
			`[{"workflowName":"Build","conclusion":"success"},{"workflowName":"Integration","conclusion":"failure"}]`,
			"Integration on "},
		{"none requested completed", "checks: {base_green_workflows: [Build, Integration]}\n",
			`[{"workflowName":"Docs","conclusion":"success"}]`, "no completed CI run on "},
	} {
		t.Run(c.name, func(t *testing.T) {
			root := repo(t, "git@github.com:owner/repo.git", checkRulesYAML+c.keys)
			fakeGH(t, c.runs, false)
			if c.why != "" {
				out, code := preflightLaunch(t, bin, root, issueFile(t, issue))
				assertStopped(t, root, out, code, "base green", c.why)
				return
			}
			if end := preflightFinished(t, bin, root, issueFile(t, issue)); end.Outcome != "passed" {
				t.Fatalf("a base red on another workflow: %+v, want the run launched and passed", end)
			}
		})
	}
}

func checkRulesPreflightOrder(t *testing.T) {
	bin := builtATM(t)
	for _, c := range []struct{ name, order, why string }{
		{"compile", "compile, base_green, worker_files, delivery", "compile-red"},
		{"delivery", "delivery, compile, base_green, worker_files", "no-such-delivery"},
		{"worker_files", "worker_files, delivery, compile, base_green", "missing-skill.md"},
		{"base_green", "base_green, worker_files, delivery, compile", "Go on "},
	} {
		t.Run(c.name, func(t *testing.T) {
			cfg := atmSet(checkRulesYAML, "delivery", "no-such-delivery") + "compile: 'echo compile-red; exit 1'\n" +
				"checks: {preflight: [" + c.order + "]}\n"
			root := repo(t, "git@github.com:owner/repo.git", cfg)
			fakeGH(t, `[{"workflowName":"Go","conclusion":"failure"}]`, false)
			out, code := preflightLaunch(t, bin, root, "--harness-arg", "--skill=missing-skill.md", issueFile(t, issue))
			assertStopped(t, root, out, code, strings.ReplaceAll(c.name, "_", " "), c.why)
		})
	}
}

func checkRulesInvalid(t *testing.T) {
	bin := builtATM(t)
	for keys, why := range map[string]string{
		"checks: {order: [spell]}\n":               `checks.order: "spell": want one of [test, e2e, typecheck, lint]`,
		"checks: {extra: {lint: x}}\n":             "checks.extra: lint is a command of .atm.yaml",
		"checks: {test_count_languages: [rust]}\n": `checks.test_count_languages: "rust": want one of [go]`,
		"checks: {coverage_env: sometimes}\n":      `checks.coverage_env: "sometimes": want one of [e2e, always, never]`,
		"checks: {preflight: [config]}\n":          `checks.preflight: "config": want one of`,
		"checks: {failure_tail_lines: -1}\n":       "checks: failure_tail_lines and agent_tail_lines want 0 or more",
	} {
		root := repo(t, "local", checkRulesYAML+keys)
		out, code := preflightLaunch(t, bin, root, issueFile(t, issue))
		assertStopped(t, root, out, code, "config", why)
	}
}

func checkRulesNoTestFile(t *testing.T) {
	if rep := checkRulesRun(t, checkRulesYAML, "Retry once.\n", 0, nil); rep.node("checks").Result != "passed" {
		t.Fatalf(".atm.yaml without test_file: checks %s, want passed", rep.node("checks").Result)
	}
}
