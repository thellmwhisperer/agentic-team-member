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
)

// agyStream is what the fake agy says in print mode beside its final result: its init, a thought, a shell call and
// that call's result.
const agyStream = `{"type":"system","subtype":"init","model":"gemini-4-pro","session_id":"conv-1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"Reading the issue."},` +
	`{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"sh a_test.sh"}}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}
`

// A run with harness: antigravity starts agy in print mode in its clone with the layers' model and effort, gives
// it the brief on stdin, the slop detector's skill at the end of its brief, and shows its stream as the Agent box's
// events.
func TestAntigravityRunsAgyInPrintMode(t *testing.T) {
	bin := builtATM(t)
	top := gitT(t, repo(t, "local", atmYAML+"harness: antigravity\nmodel: gemini-4-pro\n"), "rev-parse",
		"--show-toplevel")
	call := filepath.Join(t.TempDir(), "call.json")
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("FAKE_AGENT_STREAM", agyStream)
	report, _ := json.Marshal(obj{"test_file": "a_test.sh", "changed_files": []string{"a.txt"}, "summary": "s",
		"commands_run": []string{}})
	final := "Hecho.\n" + string(report)
	says, _ := json.Marshal(obj{"type": "assistant", "message": obj{"role": "assistant",
		"content": []obj{{"type": "text", "text": final}}}})
	t.Setenv("FAKE_AGENT_FINAL_STREAM", string(says)+"\n")
	t.Setenv("FAKE_AGENT_WORK", fixWork+"; mkdir -p .atm; cat > .atm/fake-report.json <<'REPORT'\n"+final+"\nREPORT\n")
	ponytailConfigServer(t, bin, top)
	evs := followedRun(t, bin, top, 0, "--effort", "xhigh", issueFile(t, issue))

	worker := agentCall(t, call)
	want := []string{"-p", "--output-format", "stream-json", "--dangerously-skip-permissions",
		"--model", "gemini-4-pro", "--effort", "xhigh"}
	if !slices.Equal(worker.Args, want) {
		t.Fatalf("agy's arguments = %q, want %q", worker.Args, want)
	}
	brief, err := os.ReadFile(filepath.Join(runDir(top, lastRun(t, top, "passed")), "brief.md"))
	if err != nil || worker.Stdin != string(brief) {
		t.Fatalf("agy's stdin = %q, want the brief %q (%v)", worker.Stdin, brief, err)
	}
	review := agentCall(t, call+".ponytail")
	skill := "## SKILL `ponytail-review`\n" + installed(t, "skills/ponytail-review/SKILL.md")
	if !slices.Equal(review.Args, want) || !strings.HasSuffix(review.Stdin, skill) {
		t.Fatalf("the slop detector's agy got %q and a brief not ending with its skill:\n%s", review.Args, review.Stdin)
	}
	for _, ev := range []obj{
		{"step": "agent", "thinking": "Reading the issue."},
		{"step": "agent", "says": "Hecho."},
		{"step": "agent", "tool": "Bash", "detail": "sh a_test.sh", "result": "running"},
		{"step": "agent", "id": "t1", "result": "passed", "summary": "ok"},
		{"step": "agent", "state": "passed", "agent_model": "gemini-4-pro"},
	} {
		if !has(evs, ev) {
			t.Errorf("no event with %v in the run's events", ev)
		}
	}
	for _, ev := range evs {
		if says, _ := ev["says"].(string); strings.Contains(says, "test_file") {
			t.Errorf("the Agent box showed agy's report: %v", ev)
		}
	}
}

// agy's write outside its clone, a shell call in its stream, fails its step as any harness's does.
func TestAntigravityWriteOutsideItsCloneFailsTheAgentStep(t *testing.T) {
	bin := builtATM(t)
	top := repo(t, "local", atmYAML+"ponytail: false\nharness: antigravity\n"+restrictWorkerWrites)
	file := filepath.Join(t.TempDir(), "worker-output")
	command := fmt.Sprintf("printf outside > %q", file)
	t.Setenv("FAKE_AGENT_WORK", command+" && "+fixWork)
	t.Setenv("FAKE_AGENT_STREAM", bashEvent("antigravity", command, ""))
	rep := assertSandboxRun(t, bin, top, true)
	if !strings.Contains(rep.Reason, "the agent reached outside its clone: Bash "+command) {
		t.Fatalf("want the run failed naming agy's call, got %q", rep.Reason)
	}
}

// atm doctor --agent says hello to agy, the antigravity harness's binary, with a run's command line.
func TestDoctorSaysHelloToAntigravity(t *testing.T) {
	bin := builtATM(t)
	repo(t, "local", atmYAML+"harness: antigravity\nmodel: m1\n")
	call := filepath.Join(t.TempDir(), "call.json")
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("FAKE_AGENT_WORK", "mkdir -p .atm; printf OK > .atm/fake-report.json")
	out, err := exec.Command(bin, "doctor", "--agent").CombinedOutput()
	ls := strings.Split(strings.TrimSpace(string(out)), "\n")
	if err != nil || !slices.ContainsFunc(ls, func(l string) bool { return strings.HasPrefix(l, "ok agy: ") }) ||
		!strings.HasPrefix(ls[len(ls)-1], "ok agent: antigravity m1 answered in ") {
		t.Fatalf("atm doctor --agent: %v\n%s", err, out)
	}
	hello := agentCall(t, call)
	want := []string{"-p", "--output-format", "stream-json", "--dangerously-skip-permissions", "--model", "m1"}
	if !slices.Equal(hello.Args, want) || hello.Stdin != helloBrief {
		t.Fatalf("doctor called agy with %q and %q", hello.Args, hello.Stdin)
	}
}

// A harness atm does not know fails atm doctor --agent naming antigravity among those it knows.
func TestDoctorNamesAntigravityAmongTheHarnesses(t *testing.T) {
	bin := builtATM(t)
	repo(t, "local", atmYAML+"harness: gemini\n")
	out, err := exec.Command(bin, "doctor", "--agent").CombinedOutput()
	want := `FAIL agent: gemini: harness "gemini" unknown, want claude, codex, opencode, pi, cursor, antigravity or hermes`
	if err == nil || !slices.Contains(strings.Split(string(out), "\n"), want) {
		t.Fatalf("atm doctor --agent: %v, want a line %q\n%s", err, want, out)
	}
}
