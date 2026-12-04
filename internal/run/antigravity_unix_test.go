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

// A run with harness: antigravity starts agy in print mode in its clone with the layers' model and effort, gives
// it the brief in --print, the slop detector's skill at the end of its brief, and shows its stream as the Agent box's
// events.
func TestAntigravityRunsAgyInPrintMode(t *testing.T) {
	t.Log("Protocol oracle: https://antigravity.google/docs/cli/headless/ and https://antigravity.google/docs/hooks")
	bin := builtATM(t)
	stream, err := os.ReadFile(filepath.Join("testdata", "antigravity.jsonl"))
	if err != nil {
		t.Fatal(err)
	}
	yaml := atmYAML + "harness: antigravity\nmodel: gemini-4-pro\n" + restrictWorkerWrites
	top := gitT(t, repo(t, "local", yaml), "rev-parse", "--show-toplevel")
	call := filepath.Join(t.TempDir(), "call.json")
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("FAKE_AGENT_STREAM", string(stream))
	t.Setenv("FAKE_WORKER_TMPDIR", "1")
	report, _ := json.Marshal(obj{"test_file": "a_test.sh", "changed_files": []string{"a.txt"}, "summary": "s",
		"commands_run": []string{}})
	final := "Hecho.\n" + string(report)
	t.Setenv("FAKE_AGENT_FINAL_STREAM", agyFinal(report))
	t.Setenv("FAKE_AGENT_WORK", fixWork+"; mkdir -p .atm; printf '%s\n' '"+final+"' > .atm/fake-report.json")
	ponytailConfigServer(t, bin, top)
	evs := followedRun(t, bin, top, 0, "--effort", "xhigh", issueFile(t, issue))

	worker := agentCall(t, call)
	brief, err := os.ReadFile(filepath.Join(runDir(top, lastRun(t, top, "passed")), "brief.md"))
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"--print=" + string(brief), "--output-format", "stream-json", "--dangerously-skip-permissions",
		"--model", "gemini-4-pro", "--effort", "xhigh"}
	if !slices.Equal(worker.Args, want) || worker.Stdin != "" {
		t.Fatalf("agy's arguments = %q, want %q; stdin = %q, want empty", worker.Args, want, worker.Stdin)
	}
	review := agentCall(t, call+".ponytail")
	skill := "## SKILL `ponytail-review`\n" + installed(t, "skills/ponytail-review/SKILL.md")
	if len(review.Args) != len(want) || !slices.Equal(review.Args[1:], want[1:]) ||
		!strings.HasPrefix(review.Args[0], "--print=") || !strings.HasSuffix(review.Args[0], skill) || review.Stdin != "" {
		t.Fatalf("the slop detector's agy got %q and a brief not ending with its skill:\n%s", review.Args, review.Stdin)
	}
	for _, ev := range []obj{
		{"step": "agent", "says": "Reading the issue."},
		{"step": "agent", "says": "Hecho."},
		{"step": "agent", "tool": "run_command", "detail": "sh a_test.sh", "result": "running"},
		{"step": "agent", "id": "2", "result": "passed", "summary": "ok"},
		{"step": "agent", "id": "3", "tool": "view_file", "detail": "/outside/missing", "result": "failed",
			"summary": "missing file"},
		{"step": "agent", "id": "7", "tool": "write_file", "detail": "a.txt", "result": "passed"},
		{"step": "agent", "id": "8", "tool": "edit_file", "detail": "a.txt", "result": "passed"},
		{"step": "agent", "id": "9", "tool": "read_file", "detail": "/outside/read", "result": "running"},
		{"step": "agent", "id": "9", "tool": "read_file", "detail": "/outside/read", "result": "passed",
			"summary": "read content"},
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

func TestAntigravityReturnsRejectedReportInPrintMode(t *testing.T) {
	bin := builtATM(t)
	top := repo(t, "local", atmYAML+"ponytail: false\nharness: antigravity\n")
	call := filepath.Join(t.TempDir(), "call.json")
	order := filepath.Join(t.TempDir(), "order")
	rejection := filepath.Join(t.TempDir(), "rejection.md")
	const prompt = "Return JSON only.\nKeep '$HOME', \"quotes\", and --flags literal.\n"
	writeFixture(t, rejection, prompt)
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("FAKE_AGENT_ORDER", order)
	t.Setenv("FAKE_AGENT_WORK", reportWork)
	t.Setenv("FAKE_REPORT_1", "not json")
	t.Setenv("FAKE_REPORT_2", validWorker)
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 0, "--rejection-message", rejection, issueFile(t, issue))
	retry := agentCall(t, call)
	want := []string{"--print=not json\n" + prompt, "--output-format", "stream-json", "--dangerously-skip-permissions"}
	if !slices.Equal(retry.Args, want) || retry.Stdin != "" || workerCalls(t, order) != 2 {
		t.Fatalf("agy did not retry once with --print: args %q, stdin %q", retry.Args, retry.Stdin)
	}
}

func TestAntigravityRejectsMissingPrintPrompt(t *testing.T) {
	bin := builtATM(t)
	repo(t, "local", atmYAML+"harness: antigravity\nharnesses: {antigravity: {args: [--print=]}}\n")
	out, err := exec.Command(bin, "doctor", "--agent").CombinedOutput()
	want := "FAIL agent: antigravity: exit code 2: agy requires --print=<prompt>"
	if err == nil || !strings.Contains(string(out), want) {
		t.Fatalf("doctor accepted a print flag without a prompt: %v\n%s", err, out)
	}
}

// agyFinal is agy's last answer streamed in three deltas, report split in two, and a checkpoint step after it.
func agyFinal(report []byte) string {
	var response strings.Builder
	for i, text := range []string{"Hecho.\n", string(report[:len(report)/2]), string(report[len(report)/2:])} {
		state := "ACTIVE"
		if i == 2 {
			state = "DONE"
		}
		b, _ := json.Marshal(obj{"event": "step_update", "step_update": obj{"step_index": 10,
			"state": state, "step_type": "agent_response", "text_delta": text}})
		fmt.Fprintln(&response, string(b))
	}
	b, _ := json.Marshal(obj{"event": "step_update", "step_update": obj{"step_index": 11, "state": "DONE",
		"step_type": "checkpoint"}})
	fmt.Fprintln(&response, string(b))
	return response.String()
}

// agy's write outside its clone, a shell call in its stream, fails its step as any harness's does.
func TestAntigravityWriteOutsideItsCloneFailsTheAgentStep(t *testing.T) {
	bin := builtATM(t)
	for _, tool := range []string{"run_command", "write_file", "edit_file", "write_to_file", "replace_file_content",
		"multi_replace_file_content"} {
		for _, state := range []string{"ACTIVE", "DONE"} {
			t.Run(tool+"/"+state, func(t *testing.T) {
				top := repo(t, "local", atmYAML+"ponytail: false\nharness: antigravity\n"+restrictWorkerWrites)
				file := filepath.Join(t.TempDir(), "worker-output")
				command := fmt.Sprintf("printf outside > %q", file)
				t.Setenv("FAKE_AGENT_WORK", command+" && "+fixWork)
				params := obj{"TargetFile": file, "CodeContent": "outside", "Overwrite": true}
				switch tool {
				case "run_command":
					params = obj{"CommandLine": command}
				case "write_file":
					params = obj{"Path": file, "Content": "outside", "Overwrite": true}
				case "edit_file":
					params = obj{"Path": file, "Target": "before", "Replacement": "outside"}
				case "replace_file_content":
					params = obj{"TargetFile": file, "TargetContent": "before", "ReplacementContent": "outside",
						"StartLine": 1, "EndLine": 1}
				case "multi_replace_file_content":
					params = obj{"TargetFile": file, "ReplacementChunks": []obj{
						{"TargetContent": "before", "ReplacementContent": "outside", "StartLine": 1, "EndLine": 1}}}
				}
				b, _ := json.Marshal(obj{"event": "step_update", "step_update": obj{"step_index": 2,
					"step_type": "tool", "state": state, "tool_name": tool,
					"tool_info": obj{"name": tool, "parameters": params}}})
				t.Setenv("FAKE_AGENT_STREAM", string(b)+"\n")
				rep := assertSandboxRun(t, bin, top, true)
				if !strings.Contains(rep.Reason, "the agent reached outside its clone: "+tool+" ") {
					t.Fatalf("want the run failed naming agy's call, got %q", rep.Reason)
				}
				if b, err := os.ReadFile(file); err != nil || string(b) != "outside" {
					t.Fatalf("worker's write outside the clone = %q, %v", b, err)
				}
			})
		}
	}
}

func TestAntigravityRejectsFailedResults(t *testing.T) {
	bin := builtATM(t)
	top := repo(t, "local", atmYAML+"ponytail: false\nharness: antigravity\n")
	script := filepath.Join(t.TempDir(), "failed.sh")
	report, _ := json.Marshal(obj{"test_file": "a_test.sh", "changed_files": []string{"a.txt"}, "summary": "s",
		"commands_run": []string{}})
	b, _ := json.Marshal(obj{"event": "result", "result": obj{"status": "ERROR",
		"response": "OK\n" + string(report), "error": "quota exhausted"}})
	writeFixture(t, script, "cat > /dev/null\ncat <<'EVENTS'\n"+string(b)+"\nEVENTS\n")
	t.Setenv("REJECTION_SCRIPT", script)
	out, err := exec.Command(bin, "doctor", "--agent").CombinedOutput()
	if err == nil || !strings.Contains(string(out), "FAIL agent: antigravity: quota exhausted") {
		t.Fatalf("doctor accepted a failed result containing OK: %v\n%s", err, out)
	}
	ponytailConfigServer(t, bin, top)
	followedRun(t, bin, top, 1, issueFile(t, issue))
	rep := e2eReport(t, top, lastRun(t, top, "failed"))
	if rep.FailedNode != "agent" || !strings.Contains(rep.Reason, "antigravity: quota exhausted") {
		t.Fatalf("run accepted a failed result containing a valid report: %+v", rep)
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
	want := []string{"--print=" + helloBrief, "--output-format", "stream-json", "--dangerously-skip-permissions",
		"--model", "m1"}
	if !slices.Equal(hello.Args, want) || hello.Stdin != "" {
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
