//go:build unix

package run

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestFixBriefTemplateReplacesTheFixTurnsBrief(t *testing.T) {
	const finding = "test: exit status 1\nrepair-needed"
	const template = "Repair {{.Title}}\n\n{{.Body}}\n\nFailure:\n{{.Failure}}\n"
	for _, name := range []string{"default", "override", "invalid"} {
		t.Run(name, func(t *testing.T) {
			root, capture := textOverrideSetup(t, false, true)
			t.Setenv("ATM_TEXT_FIX", "yes")
			bin := followUpsServer(t, root)
			args := []string{"--harness", "claude", "--skip", "ponytail", issueFile(t, issue)}
			paths, texts := map[string]string{}, map[string]string{}
			if name != "default" {
				path, contents := filepath.Join(root, "fix template.md"), template
				if name == "invalid" {
					contents = "{{.Missing}}"
				}
				writeFixture(t, path, contents)
				args = append(args, "--fix-brief-template", filepath.Base(path))
				paths["fix-brief-template"], texts["fix-brief-template"] = path, contents
			}
			label, end := promptRun(t, bin, root, args...)
			assertTextOverridesReport(t, root, label, paths, texts)
			if name == "invalid" {
				if end.FailedNode != "agent" || !strings.Contains(end.Reason, "template: brief:") {
					t.Fatalf("invalid fix template: %+v", end)
				}
				if _, err := os.Stat(filepath.Join(capture, "2.stdin")); !os.IsNotExist(err) {
					t.Fatalf("invalid template started a fix turn: %v", err)
				}
				return
			}
			if end.Outcome != "passed" {
				t.Fatalf("run: %+v", end)
			}
			agent := readTextCapture(t, capture, 1, "stdin")
			if !strings.Contains(agent, "# Brief") {
				t.Fatalf("initial turn did not receive the Agent brief: %q", agent)
			}
			want := agent + "\n\nThe launcher chose fix. Fix this failure in one turn:\n" + finding
			if name == "override" {
				want = "Repair Retry on timeout\n\nType: fix\nRetry once.\n\nFailure:\n" + finding + "\n"
			}
			if got := readTextCapture(t, capture, 2, "stdin"); got != want {
				t.Fatalf("fix turn received %q, want %q", got, want)
			}
		})
	}
}
