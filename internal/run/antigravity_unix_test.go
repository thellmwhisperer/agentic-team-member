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

const agyStream = `{"event":"step_update","step_update":{"step_index":0,"state":"DONE","step_type":"user_input"}}
{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"Reading "}}
{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"the issue."}}
{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"sh a_test.sh"}}}}
{"event":"step_update","step_update":{"step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"sh a_test.sh"},"output":"ok\r\n"}}}
{"event":"step_update","step_update":{"step_index":3,"state":"DONE","step_type":"tool","tool_name":"view_file","tool_info":{"name":"view_file","parameters":{"AbsolutePath":"/outside/missing"},"error":{"type":"NOT_FOUND","message":"missing file"}}}}
{"event":"step_update","step_update":{"step_index":4,"state":"DONE","step_type":"tool","tool_name":"write_to_file","tool_info":{"name":"write_to_file","parameters":{"TargetFile":"a.txt","CodeContent":"/outside/content"}}}}
{"event":"step_update","step_update":{"step_index":5,"state":"DONE","step_type":"tool","tool_name":"replace_file_content","tool_info":{"name":"replace_file_content","parameters":{"TargetFile":"a.txt","TargetContent":"/outside/old","ReplacementContent":"/outside/new"}}}}
{"event":"step_update","step_update":{"step_index":6,"state":"DONE","step_type":"tool","tool_name":"multi_replace_file_content","tool_info":{"name":"multi_replace_file_content","parameters":{"TargetFile":"a.txt","ReplacementChunks":[{"TargetContent":"/outside/old","ReplacementContent":"/outside/new"}]}}}}
{"event":"step_update","step_update":{"step_index":7,"state":"DONE","step_type":"tool","tool_name":"write_file","tool_info":{"name":"write_file","parameters":{"Path":"<clone>/a.txt","Content":"/outside/content","Append":true}}}}
{"event":"step_update","step_update":{"step_index":8,"state":"DONE","step_type":"tool","tool_name":"edit_file","tool_info":{"name":"edit_file","parameters":{"Path":"<clone>/a.txt","Target":"/outside/old","Replacement":"/outside/new"}}}}
{"event":"step_update","step_update":{"step_index":9,"state":"ACTIVE","step_type":"tool","tool_name":"read_file","tool_info":{"name":"read_file","parameters":{"Path":"/outside/read"}}}}
{"event":"step_update","step_update":{"step_index":9,"state":"DONE","step_type":"tool","tool_name":"read_file","tool_info":{"name":"read_file","parameters":{"Path":"/outside/read"},"output":"read content"}}}
`

// A run with harness: antigravity starts agy in print mode in its clone with the layers' model and effort, gives
// it the brief on stdin, the slop detector's skill at the end of its brief, and shows its stream as the Agent box's
// events.
func TestAntigravityRunsAgyInPrintMode(t *testing.T) {
	t.Log("Protocol oracle: https://antigravity.google/docs/cli/headless/ and https://antigravity.google/docs/hooks")
	bin := builtATM(t)
	top := gitT(t, repo(t, "local", atmYAML+"harness: antigravity\nmodel: gemini-4-pro\n"+restrictWorkerWrites), "rev-parse",
		"--show-toplevel")
	call := filepath.Join(t.TempDir(), "call.json")
	t.Setenv("FAKE_AGENT_CALL", call)
	t.Setenv("FAKE_AGENT_STREAM", agyStream)
	t.Setenv("FAKE_WORKER_TMPDIR", "1")
	report, _ := json.Marshal(obj{"test_file": "a_test.sh", "changed_files": []string{"a.txt"}, "summary": "s",
		"commands_run": []string{}})
	final := "Hecho.\n" + string(report)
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
	response.WriteString("{\"event\":\"step_update\",\"step_update\":{\"step_index\":11,\"state\":\"DONE\",\"step_type\":\"checkpoint\"}}\n")
	t.Setenv("FAKE_AGENT_FINAL_STREAM", response.String())
	t.Setenv("FAKE_AGENT_WORK", fixWork+"; mkdir -p .atm; printf '%s\n' '"+final+"' > .atm/fake-report.json")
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
		{"step": "agent", "says": "Reading the issue."},
		{"step": "agent", "says": "Hecho."},
		{"step": "agent", "tool": "run_command", "detail": "sh a_test.sh", "result": "running"},
		{"step": "agent", "id": "2", "result": "passed", "summary": "ok"},
		{"step": "agent", "id": "3", "tool": "view_file", "detail": "/outside/missing", "result": "failed", "summary": "missing file"},
		{"step": "agent", "id": "7", "tool": "write_file", "detail": "a.txt", "result": "passed"},
		{"step": "agent", "id": "8", "tool": "edit_file", "detail": "a.txt", "result": "passed"},
		{"step": "agent", "id": "9", "tool": "read_file", "detail": "/outside/read", "result": "running"},
		{"step": "agent", "id": "9", "tool": "read_file", "detail": "/outside/read", "result": "passed", "summary": "read content"},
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
	for _, tool := range []string{"run_command", "write_file", "edit_file", "write_to_file", "replace_file_content", "multi_replace_file_content"} {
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
