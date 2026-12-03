//go:build unix

package run

import (
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

func TestDecisionRulesComeFromConfig(t *testing.T) {
	builtATM(t)
	t.Run("report_retries", decisionReportRetries)
	t.Run("rejection log failure", decisionRejectionLogFailure)
	t.Run("flaky_reruns and auto_fix_rows", decisionCheckRetries)
	t.Run("max_fix_rounds", decisionFixRounds)
	t.Run("answer_timeout", decisionAnswerTimeout)
	t.Run("answers", decisionAnswers)
	t.Run("askable_steps and resumable_steps", decisionResumeAgent)
	t.Run("skippable_steps", decisionSkipChecks)
	t.Run("invalid rules", decisionInvalidRules)
}

func decisionRejectionLogFailure(t *testing.T) {
	top := repo(t, "local", atmYAML+"decisions:\n  report_retries: 2\n")
	t.Setenv("FAKE_AGENT_WORK", `rm "$TMPDIR/../worker.jsonl"`)
	t.Setenv("FAKE_AGENT", "no-report")
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 1, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "failed"))
	if rep.FailedNode != "agent" || !strings.Contains(rep.Reason, "no such file or directory") {
		t.Fatalf("worker retried when it could not record the rejection: %+v", rep)
	}
}

func decisionReportRetries(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	writeFixture(t, defaults, "decisions:\n  report_retries: 0\n")
	cfg := atmYAML + "ponytail: false\ndecisions:\n  report_retries: 2\n"
	top := repo(t, "local", cfg)
	order := filepath.Join(t.TempDir(), "order")
	t.Setenv("FAKE_AGENT_ORDER", order)
	t.Setenv("FAKE_REPORT_1", "first invalid report")
	t.Setenv("FAKE_REPORT_2", validWorker)
	t.Setenv("FAKE_AGENT_WORK", strings.Replace(reportWork, `"$n" != 1`, `"$n" -gt 2`, 1))
	ponytailConfigServer(t, bin, top)
	path := issueFile(t, issue)

	followedRun(t, bin, top, 0, path)
	label := lastRun(t, top, "passed")
	rep := e2eReport(t, top, label)
	log := reader(t, runDir(top, label))("worker.jsonl")
	if workerCalls(t, order) != 3 || strings.Count(log, `"type":"report_rejected"`) != 2 ||
		rep.Units[0].TestFile != "a_test.sh" {
		t.Fatalf("third report was not accepted after exactly two rejections: %+v\n%s", rep.Units, log)
	}

	followedRun(t, bin, top, 0, "--set", "decisions.report_retries=0", path)
	rep = e2eReport(t, top, lastRun(t, top, "passed"))
	if workerCalls(t, order) != 4 || rep.node("agent").Report != "missing" {
		t.Fatalf("zero retries still returned the report: %+v", rep.node("agent"))
	}
	empty := filepath.Join(t.TempDir(), "empty")
	writeFixture(t, empty, "")
	followedRun(t, bin, top, 0, "--rejection-message", empty, path)
	rep = e2eReport(t, top, lastRun(t, top, "passed"))
	if workerCalls(t, order) != 5 || rep.node("agent").Report != "missing" {
		t.Fatalf("empty rejection message still retried the report: %+v", rep.node("agent"))
	}
}

func decisionCheckRetries(t *testing.T) {
	order := filepath.Join(t.TempDir(), "order")
	t.Setenv("FAKE_AGENT_ORDER", order)
	t.Setenv("CHECK_ATTEMPTS", filepath.Join(t.TempDir(), "test-attempts"))
	t.Setenv("FAKE_AGENT_WORK", fixWork+`; if test -f first-turn; then touch repaired; else touch first-turn; fi`)
	cfg := atmSet(atmYAML, "test", `echo run >> "$CHECK_ATTEMPTS"; `+
		`test "$(wc -l < "$CHECK_ATTEMPTS")" -gt 2 && sh a_test.sh`)
	cfg = atmSet(cfg, "typecheck", "test -f repaired")
	top := repo(t, "local", cfg+"ponytail: false\ndecisions:\n  flaky_reruns: 2\n  auto_fix_rows: [typecheck]\n")
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	var tests, types []string
	for _, cmd := range rep.Commands {
		switch cmd.Name {
		case "test":
			tests = append(tests, cmd.Result)
		case "typecheck":
			types = append(types, cmd.Result)
		}
	}
	if !slices.Equal(tests, []string{"failed", "failed", "passed", "passed"}) ||
		!slices.Equal(types, []string{"failed", "passed"}) || workerCalls(t, order) != 2 ||
		len(rep.Flaky) != 1 || len(rep.Decisions) != 0 {
		t.Fatalf("want two test reruns and one automatic typecheck fix: %+v", rep)
	}
}

func decisionFixRounds(t *testing.T) {
	top, bin, path := decisionRedCheck(t, "max_fix_rounds: 1")
	_, label := failedCheckQuestion(t, bin, top, "run", "--follow", path)
	decisionCommand(t, bin, top, "", "answer", label, "fix", "--by", "operator")
	decisionCommand(t, bin, top, "Answer: atm answer "+label+" approve|stop --by", "attach", label)
	decisionCommand(t, bin, top, "answer must be one of: approve, stop", "answer", label, "fix", "--by", "operator")
	decisionCommand(t, bin, top, "approve|stop --by", "run", path)
	answerFailedCheck(t, bin, top, label, "stop", 1)
	rep := e2eReport(t, top, label)
	if len(rep.Decisions) != 2 || rep.Decisions[0].Answer != "fix" || rep.Decisions[1].Answer != "stop" {
		t.Fatalf("fix limit did not leave the second question open for stop: %+v", rep.Decisions)
	}
}

func decisionAnswerTimeout(t *testing.T) {
	top, bin, path := decisionRedCheck(t, "answer_timeout: 2s")
	ev := configuredQuestion(t, startFollow(t, bin, top, false, "run", "--follow", path), "approve, fix, stop")
	label := ev["run"].(string)
	poll := time.NewTicker(25 * time.Millisecond)
	defer poll.Stop()
	deadline := time.NewTimer(10 * time.Second)
	defer deadline.Stop()
	for {
		select {
		case <-deadline.C:
			t.Fatal("run did not stop when the answer timed out")
		case <-poll.C:
			runs, err := RecordedRuns(top)
			if err != nil {
				t.Fatal(err)
			}
			if len(runs) == 1 && runs[0].Outcome == "failed" {
				rep := e2eReport(t, top, label)
				asked, err := time.Parse(time.RFC3339Nano, ev["ts"].(string))
				if len(rep.Decisions) != 1 || rep.Decisions[0].Answer != "stop" ||
					rep.Decisions[0].By != "decisions.answer_timeout" || !rep.Resumable ||
					err != nil || rep.Decisions[0].At.Sub(asked) < 2*time.Second {
					t.Fatalf("timeout did not record a stop after 2s: %+v", rep.Decisions)
				}
				decisionCommand(t, bin, top, "is not waiting for an answer", "answer", label, "approve", "--by", "operator")
				return
			}
		}
	}
}

func decisionAnswers(t *testing.T) {
	top, bin, path := decisionRedCheck(t, "answers: [fix, stop]")
	ev := configuredQuestion(t, startFollow(t, bin, top, false, "run", "--follow", path), "fix, stop")
	label := ev["run"].(string)
	decisionCommand(t, bin, top, "answer must be one of: fix, stop", "answer", label, "approve", "--by", "operator")
	answerFailedCheck(t, bin, top, label, "stop", 1)

	evs := followedRun(t, bin, top, 1, "--set", "decisions.answers=[]", path)
	for _, ev := range evs {
		if ev["step"] == "decision" {
			t.Fatalf("run asked with no answers configured: %v", ev)
		}
	}
	lastRun(t, top, "failed")
}

func decisionResumeAgent(t *testing.T) {
	cfg := atmYAML + `ponytail: false
decisions:
  askable_steps: [agent]
  resumable_steps: [agent]
  resume_any_unit: true
`
	top := repo(t, "local", cfg)
	script, prompt := filepath.Join(t.TempDir(), "worker.sh"), filepath.Join(t.TempDir(), "prompt")
	t.Setenv("REJECTION_SCRIPT", script)
	t.Setenv("RESUME_PROMPT_CAPTURE", prompt)
	writeFixture(t, script, `cat > "$RESUME_PROMPT_CAPTURE"
if ! test -f partial; then
  touch partial
  printf '%s\n' '{"type":"result","is_error":true,"result":"provider refused the turn"}'
  exit 0
fi
`+fixWork+`
if grep -q 'WITHHOLD REPORT' "$RESUME_PROMPT_CAPTURE"; then exit 0; fi
test_file=a_test.sh
if test -f c1_test.sh; then
  printf 'u2\n' >> a.txt
  test_file=c1_test.sh
fi
printf '%s[{"type":"text","text":"{\\"test_file\\":\\"%s\\"}"}]}}\n' \
  '{"type":"assistant","message":{"role":"assistant","content":' "$test_file"
`)
	bin := followUpsServer(t, top)
	path := issueFile(t, issue)
	followedRun(t, bin, top, 1, "--set", "decisions.askable_steps=[]", "--set", "decisions.resumable_steps=[]",
		"--harness", "cursor", path)
	if r := e2eReport(t, top, lastRun(t, top, "failed")); r.Resumable || len(r.Decisions) != 0 ||
		!strings.Contains(r.Reason, "provider refused the turn") {
		t.Fatalf("agent failure ignored empty ask/resume choices: %+v", r)
	}

	ev := configuredQuestion(t, startFollow(t, bin, top, false, "run", "--follow", "--harness", "cursor", path),
		"approve, fix, stop")
	label := ev["run"].(string)
	if ev["resumable"] != true || !strings.Contains(ev["finding"].(string), "provider refused the turn") {
		t.Fatalf("agent failure did not ask with saved work: %v", ev)
	}
	answerFailedCheck(t, bin, top, label, "stop", 1)
	assertAgentResumes(t, top, bin, label, prompt, "a_test.sh", "The previous agent turn failed.")

	legacyResumePoint(t, filepath.Join(runDir(top, label), "resume", "resume.json"))
	historicalBundle(t, top, label)
	decisionCommand(t, bin, top, "it stopped at unit 2", "run", "--resume", label,
		"--set", "decisions.resume_any_unit=false")
	resumePrompt := filepath.Join(t.TempDir(), "resume.md")
	writeFixture(t, resumePrompt, "CUSTOM RESUME PROMPT\n{{.Finding}}\n{{.Scratch}}\n")
	assertAgentResumes(t, top, bin, label, prompt, "c1_test.sh", "CUSTOM RESUME PROMPT", "--resume-prompt", resumePrompt)
	assertResumeWithoutReport(t, top, bin, label, resumePrompt)
	writeFixture(t, resumePrompt, "{{")
	followedRun(t, bin, top, 1, "--resume", label, "--resume-prompt", resumePrompt,
		"--set", "decisions.askable_steps=[]")
	if r := e2eReport(t, top, lastRun(t, top, "failed")); !strings.Contains(r.Reason, "resume-prompt:") {
		t.Fatalf("invalid template did not fail the resume turn: %+v", r)
	}
}

func assertResumeWithoutReport(t *testing.T, top, bin, label, prompt string) {
	t.Helper()
	writeFixture(t, prompt, "WITHHOLD REPORT")
	followedRun(t, bin, top, 0, "--resume", label, "--resume-prompt", prompt)
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	if rep.node("agent").Report != "missing" || rep.Units[0].TestFile != "" {
		t.Fatalf("resumed agent's invalid report was accepted: %+v", rep)
	}
}

func assertAgentResumes(t *testing.T, top, bin, label, prompt, test, marker string, args ...string) {
	t.Helper()
	followedRun(t, bin, top, 0, append([]string{"--resume", label}, args...)...)
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	got, err := os.ReadFile(prompt)
	if err != nil || !strings.Contains(string(got), marker) ||
		!strings.Contains(string(got), "provider refused the turn") ||
		rep.Units[0].ResumedFrom != label || rep.Units[0].TestFile != test {
		t.Fatalf("resume did not restore work and accept the resumed report: %+v, %v\n%s", rep.Units, err, got)
	}
}

func decisionSkipChecks(t *testing.T) {
	cfg := atmSet(atmYAML, "test", "echo must-not-run; exit 1") +
		"ponytail: false\ndecisions:\n  skippable_steps: [checks]\n"
	top := repo(t, "local", cfg)
	bin := followUpsServer(t, top)
	path := issueFile(t, issue)
	decisionCommand(t, bin, top, `--skip: unknown step "delivery"; it accepts: checks`, "run", "--skip", "delivery", path)
	followedRun(t, bin, top, 0, "--skip", "checks", path)
	rep := e2eReport(t, top, lastRun(t, top, "passed"))
	assertSkipNode(t, rep.node("checks"), "skipped by flag: --skip checks")
	if len(rep.Commands) != 0 || rep.Units[0].TestFile != "a_test.sh" {
		t.Fatalf("checks ran or skipping them dropped the worker report: %+v", rep)
	}
}

func decisionInvalidRules(t *testing.T) {
	top := repo(t, "local", atmYAML)
	path := issueFile(t, issue)
	for _, c := range []struct{ set, msg string }{
		{"decisions.flaky_reruns=-1", "decisions.flaky_reruns must be nonnegative"},
		{"decisions.answers=[skip]", `decisions.answers: unknown value "skip"`},
	} {
		decisionCommand(t, builtATM(t), top, c.msg, "run", "--set", c.set, path)
	}
}

func decisionRedCheck(t *testing.T, policy string) (top, bin, path string) {
	t.Helper()
	cfg := atmSet(atmYAML, "typecheck", "echo failed-check-finding; exit 1")
	top = repo(t, "local", cfg+"ponytail: false\ndecisions:\n  "+policy+"\n")
	return top, followUpsServer(t, top), issueFile(t, issue)
}

func decisionCommand(t *testing.T, bin, top, want string, args ...string) {
	t.Helper()
	cmd := exec.Command(bin, args...)
	cmd.Dir = top
	out, err := cmd.CombinedOutput()
	if (err != nil) != (want != "") || !strings.Contains(string(out), want) {
		t.Fatalf("atm %v: %v, want %q\n%s", args, err, want, out)
	}
}

func configuredQuestion(t *testing.T, f *followed, choices string) obj {
	t.Helper()
	timer := time.NewTimer(30 * time.Second)
	defer timer.Stop()
	for {
		select {
		case line, ok := <-f.lines:
			if !ok {
				t.Fatalf("run ended before its question: %s", f.errors())
			}
			var ev obj
			if json.Unmarshal([]byte(line), &ev) == nil && ev["step"] == "decision" && ev["state"] == "waiting" {
				if ev["choices"] != choices {
					t.Fatalf("choices = %v, want %s", ev["choices"], choices)
				}
				f.exit(1)
				return ev
			}
		case <-timer.C:
			t.Fatalf("no question for choices %s: %s", choices, f.errors())
		}
	}
}
