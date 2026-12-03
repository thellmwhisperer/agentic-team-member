//go:build unix

package run

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

func TestDecisionRulesComeFromConfig(t *testing.T) {
	bin := builtATM(t)
	t.Run("report_retries", testDecisionReportRetries)
	t.Run("report_retry_log_failure", func(t *testing.T) { testDecisionRetryLogFailure(t, bin) })
	t.Run("flaky_reruns", func(t *testing.T) { testDecisionFlakyReruns(t, bin) })
	t.Run("auto_fix_rows", func(t *testing.T) { testDecisionAutoFix(t, bin) })
	t.Run("max_fix_rounds", func(t *testing.T) { testDecisionMaxFixes(t, bin) })
	t.Run("answer_timeout", func(t *testing.T) { testDecisionTimeout(t, bin) })
	t.Run("answers", func(t *testing.T) { testDecisionAnswers(t, bin) })
	for _, unit := range []int{1, 2} {
		t.Run(fmt.Sprintf("askable_steps/resumable_steps/resume_any_unit_%d", unit),
			func(t *testing.T) { testDecisionAgentResume(t, bin, unit) })
	}
	t.Run("askable_steps_excludes_checks", func(t *testing.T) { testDecisionNoQuestion(t, bin) })
	t.Run("askable_steps_excludes_agent_failures", func(t *testing.T) { testDecisionNoAgentQuestion(t, bin) })
	t.Run("skippable_steps", func(t *testing.T) { testDecisionSkip(t, bin) })
	t.Run("skippable_steps_rejects_agent", func(t *testing.T) {
		top := decisionRepo(t, atmYAML, "skippable_steps: [agent, checks]")
		f := startFollow(t, bin, top, false, "run", "--skip", "agent", issueFile(t, issue))
		f.exit(2)
		if !strings.Contains(f.errors(), `unknown step "agent"; it accepts: checks`) {
			t.Fatalf("want --skip agent rejected: %s", f.errors())
		}
		if _, err := os.Stat(runDir(top, "issue-1")); !os.IsNotExist(err) {
			t.Fatalf("the rejected skip started a run: %v", err)
		}
	})
	t.Run("skipped_steps_on_screen", func(t *testing.T) { testDecisionSkipScreen(t, bin) })
	t.Run("resume_message", func(t *testing.T) { testDecisionResumeMessage(t, bin) })
	for _, policy := range []string{"answer_timeout: -2s", "answers: [unknown]"} {
		t.Run(policy, func(t *testing.T) {
			top := decisionRepo(t, atmYAML, policy)
			f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
			f.exit(2)
			if !strings.Contains(f.errors(), "decisions") {
				t.Fatalf("want decision policy error, got %s", f.errors())
			}
		})
	}
}

func decisionRepo(t *testing.T, cfg, policy string) string {
	t.Helper()
	return gitT(t, repo(t, "local", cfg+"ponytail: false\ndecisions:\n  "+policy+"\n"),
		"rev-parse", "--show-toplevel")
}

func testDecisionReportRetries(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	for _, tc := range []struct {
		name, policy, installed, session string
		calls                            int
	}{
		{"repository adds retries", "report_retries: 2", "decisions: {report_retries: 0}\n", "report-session", 3},
		{"installed disables retries", "answers: [stop]", "decisions: {report_retries: 0}\n", "", 1},
		{"legacy defaults", "answers: [stop]", allowWorkerWrites, "", 2},
	} {
		t.Run(tc.name, func(t *testing.T) {
			writeFixture(t, defaults, tc.installed)
			top := decisionRepo(t, atmYAML, tc.policy)
			order := filepath.Join(t.TempDir(), "order")
			t.Setenv("FAKE_AGENT_ORDER", order)
			t.Setenv("FAKE_AGENT_STREAM", fmt.Sprintf("{\"session_id\":%q}\n", tc.session))
			t.Setenv("FAKE_AGENT_WORK", fixWork+`; mkdir -p .atm
if [ "$(wc -l < "$FAKE_AGENT_ORDER")" -lt 3 ]; then
	echo invalid > .atm/fake-report.json
else
	echo '{"test_file":"a_test.sh","summary":"third report"}' > .atm/fake-report.json
fi`)
			ponytailConfigServer(t, bin, top)
			evs := followedRun(t, bin, top, 0, issueFile(t, issue))
			report := e2eReport(t, top, lastRun(t, top, "passed"))
			if got := workerCalls(t, order); got != tc.calls {
				t.Fatalf("got %d agent calls, want %d", got, tc.calls)
			}
			if tc.calls == 3 && !slices.ContainsFunc(evs, func(ev obj) bool {
				r, _ := ev["report"].(map[string]any)
				return ev["step"] == "agent" && r["summary"] == "third report"
			}) {
				t.Fatalf("third report did not reach the run events: %+v", report)
			}
			if tc.calls < 3 && report.node("agent").Report != "missing" {
				t.Fatalf("want the rejected report marked missing: %+v", report.node("agent"))
			}
		})
	}
}

func testDecisionRetryLogFailure(t *testing.T, bin string) {
	top := decisionRepo(t, atmYAML, "report_retries: 2")
	t.Setenv("ATM_TEST_WORKER_LOG", filepath.Join(runDir(top, "issue-1"), "worker.jsonl"))
	t.Setenv("FAKE_AGENT_WORK", `mkdir -p .atm; echo invalid > .atm/fake-report.json; rm "$ATM_TEST_WORKER_LOG"`)
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 1, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "failed"))
	if rep.FailedNode != "agent" || !strings.Contains(rep.Reason, "no such file or directory") {
		t.Fatalf("want failure opening the rejection log, got %s at %s", rep.Reason, rep.FailedNode)
	}
}

func testDecisionFlakyReruns(t *testing.T, bin string) {
	count := filepath.Join(t.TempDir(), "runs")
	t.Setenv("ATM_TEST_RUNS", count)
	cfg := atmSet(atmYAML, "test", `echo x >> "$ATM_TEST_RUNS"; test "$(wc -l < "$ATM_TEST_RUNS")" -eq 3`)
	top := decisionRepo(t, cfg, "flaky_reruns: 2")
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	if got := reader(t, filepath.Dir(count))("runs"); got != "x\nx\nx" || len(rep.Flaky) != 1 || len(rep.Decisions) != 0 {
		t.Fatalf("want two reruns then a flaky pass, got %q, flaky=%v, decisions=%v", got, rep.Flaky, rep.Decisions)
	}
}

func testDecisionAutoFix(t *testing.T, bin string) {
	cfg := atmSet(atmYAML, "typecheck", "test -f repaired || { echo typecheck-finding; exit 1; }")
	top := decisionRepo(t, cfg, "flaky_reruns: 0\n  auto_fix_rows: [typecheck]")
	t.Setenv("FAKE_AGENT_WORK", "if test -f first-turn; then touch repaired; else "+fixWork+"; touch first-turn; fi")
	call := filepath.Join(t.TempDir(), "call")
	t.Setenv("FAKE_AGENT_CALL", call)
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	got := agentCall(t, call)
	if len(rep.Decisions) != 0 || !strings.Contains(got.Stdin, "typecheck-finding") ||
		rep.node("checks").Result != "passed" {
		t.Fatalf("typecheck was not automatically repaired: %+v, %+v", rep.Decisions, got)
	}
}

func testDecisionMaxFixes(t *testing.T, bin string) {
	top := decisionRepo(t, atmSet(atmYAML, "typecheck", "exit 1"), "max_fix_rounds: 1")
	ponytailConfigServer(t, bin, top)
	f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
	label := decisionQuestion(t, f, "approve, fix, stop", "typecheck")
	decisionReply(t, bin, top, label, "fix", "")
	next := startFollow(t, bin, top, false, "attach", label)
	// Plain attach replays the first question before reaching the new one.
	decisionQuestion(t, next, "approve, stop", "typecheck")
	decisionReply(t, bin, top, label, "fix", "answer must be one of: approve, stop")
	decisionReply(t, bin, top, label, "stop", "")
	startFollow(t, bin, top, false, "attach", label).exit(1)
	rep := e2eReport(t, top, label)
	if len(rep.Decisions) != 2 || rep.Decisions[0].Answer != "fix" || rep.Decisions[1].Answer != "stop" {
		t.Fatalf("want one fix and one stop, got %+v", rep.Decisions)
	}
}

func testDecisionTimeout(t *testing.T, bin string) {
	top := decisionRepo(t, atmSet(atmYAML, "typecheck", "exit 1"), "answer_timeout: 2s")
	ponytailConfigServer(t, bin, top)
	f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
	label := decisionQuestion(t, f, "approve, fix, stop", "typecheck")
	ticker := time.NewTicker(50 * time.Millisecond)
	defer ticker.Stop()
	deadline := time.NewTimer(10 * time.Second)
	defer deadline.Stop()
	for {
		select {
		case <-ticker.C:
			runs, err := RecordedRuns(top)
			if err == nil && len(runs) == 1 && runs[0].Outcome == "failed" {
				rep := e2eReport(t, top, label)
				if len(rep.Decisions) != 1 || rep.Decisions[0].Answer != "stop" || rep.Decisions[0].By != "answer timeout" {
					t.Fatalf("want a saved timeout stop, got %+v", rep.Decisions)
				}
				return
			}
		case <-deadline.C:
			t.Fatal("run is still waiting for an answer")
		}
	}
}

func testDecisionAnswers(t *testing.T, bin string) {
	top := decisionRepo(t, atmSet(atmYAML, "typecheck", "exit 1"), "answers: [fix, stop]")
	ponytailConfigServer(t, bin, top)
	path := issueFile(t, issue)
	f := startFollow(t, bin, top, false, "run", "--follow", path)
	label := decisionQuestion(t, f, "fix, stop", "typecheck")
	decisionReply(t, bin, top, label, "approve", "answer must be one of: fix, stop")
	duplicate := startFollow(t, bin, top, false, "run", "--follow", path)
	duplicate.exit(2)
	if !strings.Contains(duplicate.errors(), "fix|stop --by") {
		t.Fatalf("duplicate run did not print the configured answers: %s", duplicate.errors())
	}
	decisionReply(t, bin, top, label, "stop", "")
	startFollow(t, bin, top, false, "attach", label).exit(1)
	rep := e2eReport(t, top, label)
	if len(rep.Decisions) != 1 || rep.Decisions[0].Answer != "stop" {
		t.Fatalf("the refused answer consumed the question: %+v", rep.Decisions)
	}
}

func testDecisionAgentResume(t *testing.T, bin string, unit int) {
	policy := "askable_steps: [agent]\n  resumable_steps: [agent]\n  resume_any_unit: true"
	top := decisionRepo(t, atmYAML+"harness: cursor\n", policy)
	t.Setenv("FAKE_AGENT_STREAM", "{\"session_id\":\"agent-session\"}\n"+
		"{\"type\":\"result\",\"is_error\":true,\"result\":\"provider unavailable\"}\n")
	t.Setenv("FAKE_AGENT_WORK", fixWork+"; echo preserved > partial")
	call := filepath.Join(t.TempDir(), "call")
	t.Setenv("FAKE_AGENT_CALL", call)
	restart := ponytailConfigServer(t, bin, top)
	f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
	label := decisionQuestion(t, f, "approve, fix, stop", "provider unavailable")
	if rep := e2eReport(t, top, label); !rep.Resumable || rep.FailedNode != "agent" {
		t.Fatalf("agent failure was not ready to resume: %+v", rep)
	}
	decisionReply(t, bin, top, label, "stop", "")
	startFollow(t, bin, top, false, "attach", label).exit(1)

	if unit > 1 {
		editResumePoint(t, top, label, func(p obj) { p["unit"] = unit })
	}
	t.Setenv("FAKE_AGENT_STREAM", "")
	t.Setenv("FAKE_AGENT_WORK", "grep -qx preserved partial")
	restart()
	followedRun(t, bin, top, 0, "--resume", label)
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	if len(rep.Units) != 1 || rep.Units[0].Unit != unit || rep.Units[0].ResumedFrom != label ||
		rep.Units[0].TestFile != "a_test.sh" || !slices.Contains(agentCall(t, call).Args, "agent-session") {
		t.Fatalf("did not continue the saved agent in unit %d: %+v", unit, rep.Units)
	}
}

func testDecisionNoQuestion(t *testing.T, bin string) {
	cfg := atmSet(atmYAML, "typecheck", "exit 1")
	for _, policy := range []string{"askable_steps: [agent]", "answers: []"} {
		t.Run(policy, func(t *testing.T) {
			top := decisionRepo(t, cfg, policy)
			ponytailConfigServer(t, bin, top)
			followedRun(t, bin, top, 1, issueFile(t, issue))
			rep := e2eReport(t, top, lastRun(t, top, "failed"))
			if rep.FailedNode != "checks" || len(rep.Decisions) != 0 {
				t.Fatalf("a checks failure asked with policy %s: %+v", policy, rep.Decisions)
			}
		})
	}
}

func testDecisionNoAgentQuestion(t *testing.T, bin string) {
	for _, tc := range []struct {
		name, mode, work, ponytail, failed, finding string
		code                                        int
	}{
		{name: "exit", work: "exit 1", failed: "agent", finding: "exit code 1", code: 1},
		{name: "outside", work: fixWork, failed: "agent", finding: "the agent reached outside its clone", code: 1},
		{name: "hung", mode: "silent", failed: "agent", finding: "hung: no output", code: 1},
		{name: "ponytail", work: fixWork, ponytail: "exit 1", failed: "ponytail", finding: "exit code 1", code: 2},
	} {
		t.Run(tc.name, func(t *testing.T) {
			cfg := atmYAML + restrictWorkerWrites + "decisions:\n  askable_steps: []\n"
			if tc.name == "hung" {
				cfg += hangConfig
			}
			top := gitT(t, repo(t, "local", cfg), "rev-parse", "--show-toplevel")
			t.Setenv("FAKE_AGENT", tc.mode)
			t.Setenv("FAKE_AGENT_WORK", tc.work)
			t.Setenv("FAKE_PONYTAIL_WORK", tc.ponytail)
			if tc.name == "outside" {
				t.Setenv("FAKE_AGENT_STREAM", bashEvent("claude", "touch "+filepath.Join(t.TempDir(), "outside"), ""))
			}
			ponytailConfigServer(t, bin, top)
			followedRun(t, bin, top, tc.code, issueFile(t, issue))
			rep := e2eReport(t, top, lastRun(t, top, "failed"))
			if rep.FailedNode != tc.failed || !strings.Contains(rep.Reason, tc.finding) || len(rep.Decisions) != 0 {
				t.Fatalf("want %s failure without a question, got %+v", tc.failed, rep)
			}
		})
	}
}

func testDecisionSkip(t *testing.T, bin string) {
	cfg := atmSet(atmYAML, "test", "echo should-not-run; exit 1")
	top := decisionRepo(t, cfg, "skippable_steps: [checks]")
	restart := ponytailConfigServer(t, bin, top)
	path := issueFile(t, issue)
	followedRun(t, bin, top, 0, "--skip", "checks", path)
	label := lastRun(t, top, "passed")
	rep := e2eReport(t, top, label)
	assertSkipNode(t, rep.node("checks"), "skipped by flag: --skip checks")
	if len(rep.Commands) != 0 {
		t.Fatalf("skipped checks ran commands: %+v", rep.Commands)
	}
	f := startFollow(t, bin, top, false, "run", "--skip", "delivery", path)
	f.exit(2)
	if !strings.Contains(f.errors(), "it accepts: checks") {
		t.Fatalf("want only checks to be skippable: %s", f.errors())
	}
	restart()
	shown := coldDeliveryAttach(t, bin, top, label)
	assertDecisionSkippedScreen(t, shown, "Checks")
}

func testDecisionSkipScreen(t *testing.T, bin string) {
	cfg := atmSet(atmYAML, "delivery", "echo delivery-finding; exit 1")
	top := decisionRepo(t, cfg, "skippable_steps: [checks]")
	t.Setenv("TERM", "xterm-256color")
	t.Setenv("NO_COLOR", "")
	ponytailConfigServer(t, bin, top)
	path := issueFile(t, issue)
	f := startFollow(t, bin, top, true, "run", "--skip", "checks", path)
	shown := leftAtDecision(t, f)
	assertDecisionSkippedScreen(t, shown, "Checks")
	decisionReply(t, bin, top, "issue-1", "stop", "")
	startFollow(t, bin, top, false, "attach", "issue-1").exit(4)
}

func assertDecisionSkippedScreen(t *testing.T, shown, step string) {
	t.Helper()
	if !slices.ContainsFunc(strings.Split(shown, "\n"), func(line string) bool {
		return strings.Contains(line, step) && strings.Contains(line, "skipped")
	}) {
		t.Fatalf("screen did not show %s skipped:\n%s", step, shown)
	}
}

func testDecisionResumeMessage(t *testing.T, bin string) {
	top, call, _, path := e2eFixture(t, e2eResumeCase{harness: "claude", repair: "touch reached"})
	prompt := filepath.Join(t.TempDir(), "resume-message.md")
	writeFixture(t, prompt, "Repair the coverage from this run.")
	ponytailConfigServer(t, bin, top)
	_, label := question(t, bin, top, "uncovered.go:42", 1, "run", "--follow", "--resume-message", prompt, path)
	decisionReply(t, bin, top, label, "stop", "")
	startFollow(t, bin, top, false, "attach", label).exit(1)
	if err := os.Remove(prompt); err != nil {
		t.Fatal(err)
	}
	followedRun(t, bin, top, 0, "--resume", label)
	got := agentCall(t, call).Stdin
	if !strings.Contains(got, "Repair the coverage from this run.") ||
		!strings.Contains(got, "uncovered.go:42") || !strings.Contains(got, "worker-scratch") ||
		strings.Contains(got, "Checks failed at e2e:") {
		t.Fatalf("want the saved replacement with output and scratch directory: %q", got)
	}
}

func decisionQuestion(t *testing.T, f *followed, choices, finding string) string {
	t.Helper()
	timer := time.NewTimer(20 * time.Second)
	defer timer.Stop()
	for {
		select {
		case line, ok := <-f.lines:
			if !ok {
				t.Fatalf("missing decision with %s: %s", choices, f.errors())
			}
			var ev struct{ State, Step, Choices, Finding, Run string }
			if json.Unmarshal([]byte(line), &ev) == nil && ev.Step == "decision" && ev.State == "waiting" &&
				ev.Choices == choices && strings.Contains(ev.Finding, finding) {
				return ev.Run
			}
			if f.cmd.Args[1] == "attach" && strings.Contains(line, "Answer: atm answer ") &&
				strings.Contains(line, strings.ReplaceAll(choices, ", ", "|")+" --by") {
				_, tail, _ := strings.Cut(line, "Answer: atm answer ")
				label, _, _ := strings.Cut(tail, " ")
				return label
			}
		case <-timer.C:
			t.Fatalf("no decision with %s and finding %s: %s", choices, finding, f.errors())
		}
	}
}

func decisionReply(t *testing.T, bin, top, label, answer, refusal string) {
	t.Helper()
	cmd := exec.Command(bin, "answer", label, answer, "--by", "operator")
	cmd.Dir = top
	out, err := cmd.CombinedOutput()
	if refusal == "" && err != nil || refusal != "" && (err == nil || !strings.Contains(string(out), refusal)) {
		t.Fatalf("answer %s = %s, %v, want refusal %q", answer, out, err, refusal)
	}
}
