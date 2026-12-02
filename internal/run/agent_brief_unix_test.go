//go:build unix

package run

import (
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func TestAgentBriefOver128KiB(t *testing.T) {
	builtATM(t)
	body := strings.Repeat("  café '$HOME' \"diff\"\n", 8192) + "fin\n\n"
	for _, harness := range []string{"codex", "opencode", "cursor"} {
		t.Run(harness+"/start", func(t *testing.T) {
			longAgentPrompt(t, harness, "brief-template", body)
		})
		t.Run(harness+"/return", func(t *testing.T) {
			t.Setenv("FAKE_AGENT_WORK", reportWork)
			t.Setenv("FAKE_REPORT_1", "not json")
			t.Setenv("FAKE_REPORT_2", validWorker)
			t.Setenv("FAKE_AGENT_STREAM", "{\"session_id\":\"long-brief-session\",\"thread_id\":\"long-brief-session\"}\n")
			longAgentPrompt(t, harness, "rejection-message", body)
		})
	}
}

func longAgentPrompt(t *testing.T, harness, flag, body string) {
	t.Helper()
	top := repo(t, "local", atmYAML)
	fixture := t.TempDir()
	call, input := filepath.Join(fixture, "call"), filepath.Join(fixture, "prompt.md")
	t.Setenv("FAKE_AGENT_CALL", call)
	writeFixture(t, input, body)
	bin := followUpsServer(t, top)
	label, end := promptRun(t, bin, top, "--harness", harness, "--"+flag, input, issueFile(t, issue))
	if end.Outcome != "passed" {
		t.Fatalf("atm run %s: %+v", label, end)
	}
	got := agentCall(t, call)
	if harness == "codex" && (len(got.Args) == 0 || got.Args[len(got.Args)-1] != "-") {
		t.Fatalf("codex did not get the stdin prompt marker: %v", got.Args)
	}
	if flag == "rejection-message" {
		if harness == "opencode" {
			body = "not json\n" + body
		} else if !slices.Contains(got.Args, "long-brief-session") {
			t.Fatalf("agent did not resume its session: %v", got.Args)
		}
	}
	if prompt := sentPrompt(harness, got); prompt != body {
		t.Fatalf("received different prompt: %d bytes, want %d", len(prompt), len(body))
	}
}
