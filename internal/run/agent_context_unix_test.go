//go:build unix

package run

import (
	"encoding/json"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"github.com/charmbracelet/x/ansi"
)

// A pi worker's last model call used 10012 tokens of its 262K window. Once the Agent step passes, its last event,
// the row atm attach draws and report.json keep the context used, the window and how many times pi compacted the
// conversation: 0, or the one compaction pi made after its agent ended.
func TestAgentRowKeepsContextAfterTheStep(t *testing.T) {
	models, err := filepath.Abs(filepath.Join("testdata", "pi-agent"))
	if err != nil {
		t.Fatal(err)
	}
	call := func(input, cacheRead int) string {
		b, _ := json.Marshal(obj{"type": "message_end", "message": obj{"role": "assistant", "content": []obj{},
			"provider": "llama-cpp", "model": "qwen3.6-27b",
			"usage": obj{"input": input, "output": 0, "cacheRead": cacheRead, "cacheWrite": 0}}})
		return string(b) + "\n"
	}
	for _, c := range []struct {
		name, fake  string
		compactions int
		row         string
	}{
		{"no compaction", "", 0, `Agent  10K / 262K · 0 compactions  [0-9.]+ s`},
		{"report returned to pi", "no-report", 0, `Agent  10K / 262K · 0 compactions  [0-9.]+ s`}, // a second call
		{"compacted", "pi-compact", 1, `Agent  10K / 262K · 1 compaction  [0-9.]+ s`},
	} {
		t.Run(c.name, func(t *testing.T) {
			bin := builtATM(t)
			top := atmRepo(t)
			t.Setenv("FAKE_AGENT", c.fake)
			// the worker's calls: an early one, then its last, which is the one the step keeps
			t.Setenv("FAKE_AGENT_STREAM", call(5000, 100)+call(12, 10000))
			f := startFollow(t, followUpsServer(t, top), top, false, "run", "--follow", "--harness", "pi",
				"--env", "PI_CODING_AGENT_DIR="+models, issueFile(t, issue))
			var last obj
			for line := range f.lines {
				var ev obj
				if json.Unmarshal([]byte(line), &ev) == nil && ev["step"] == "agent" && ev["state"] == "passed" {
					last = ev
				}
			}
			f.exit(0)
			want := obj{"used": 10012.0, "window": 262144.0, "compactions": float64(c.compactions)}
			if got, _ := last["context"].(map[string]any); !equalObj(got, want) {
				t.Fatalf("the Agent step's last event has context %v, want %v: %v", last["context"], want, last)
			}
			report := readReport(t, filepath.Join(top, ".atm", "runs", "issue-1", "report.json"))
			if got, _ := reportNode(t, report, "agent")["context"].(map[string]any); !equalObj(got, want) {
				t.Fatalf("report.json's agent node has context %v, want %v", got, want)
			}
			screen := func() string {
				a := &attached{t: t, chunks: make(chan string, 64), rows: 55}
				a.attach(bin, top, 160, 55, "issue-1")
				a.exits() // an ended run's screen stays after atm attach quits
				_, final, _ := strings.Cut(a.raw.String(), "\x1b[?1049l")
				return ansi.Strip(final)
			}
			s := screen() // from the serve that ran it
			killServeProcesses(t, top)
			for _, s := range []string{s, screen()} { // and from report.json alone, once no serve remembers the run
				if !regexp.MustCompile(c.row).MatchString(s) || !strings.Contains(s, "passed") {
					t.Fatalf("the Agent row after the step lost its context, want %q:\n%s", c.row, s)
				}
			}
		})
	}
}

func equalObj(a, b map[string]any) bool {
	x, _ := json.Marshal(a)
	y, _ := json.Marshal(b)
	return string(x) == string(y)
}
