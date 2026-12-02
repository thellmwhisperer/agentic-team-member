//go:build unix

package run

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Two steers sent to a working pi agent show on the run screen, each as its own row in the Agent box marked
// "✉ steer", and the agent's next message after each as the row "↩ answer", whether pi thought it or said it; the run's
// events have them too. Each row folds to one line, its mark and the start of its text, and a click unfolds its whole
// text, a second one folds it back.
func TestSteerShownOnTheRunScreen(t *testing.T) {
	checks := filepath.Join(t.TempDir(), "checks")
	held(t, checks)
	cfg := atmSet(atmYAML, "typecheck", fmt.Sprintf(`cat "%s" >/dev/null`, checks)) // holds the run for its screen
	top := gitT(t, repo(t, "https://example.com/owner/repo.git", cfg), "rev-parse", "--show-toplevel")
	if err := os.MkdirAll(filepath.Join(top, ".atm"), 0o755); err != nil {
		t.Fatal(err)
	}
	ready, release := heldWork(t)
	t.Cleanup(release)
	steers := []string{"write the notes file before the patch\nSTEER-1-TAIL read install.sh once and move on",
		"and name it after the issue\nSTEER-2-TAIL then run the tests"}
	thought := "Got it, I will write the notes file first.\nANSWER-1-TAIL then I go on with the patch"
	said := "Named after the issue.\nANSWER-2-TAIL the tests come last"
	answers, _ := json.Marshal([][]obj{{{"type": "thinking", "thinking": thought}, {"type": "text", "text": "Working."}},
		{{"type": "text", "text": said}}})
	t.Setenv("FAKE_PI_STEERS", "2")
	t.Setenv("FAKE_PI_ANSWERS", string(answers))
	bin := followUpsServer(t, top)
	f := startFollow(t, bin, top, false, "run", "--follow", "--harness", "pi", issueFile(t, issue))
	waitFor(t, "the pi worker to start its work", exists(ready))
	log := filepath.Join(top, ".atm", "runs", "issue-1", "worker.jsonl")
	done := make(chan string, len(steers))
	for i, message := range steers {
		go func() {
			out, err := steer(bin, top, "issue-1", message)
			if err != nil {
				out += err.Error()
			}
			done <- out
		}()
		waitFor(t, fmt.Sprintf("ATM to send steer %d", i+1), func() bool {
			b, _ := os.ReadFile(log)
			return strings.Count(string(b), `"type":"steer"`) == i+1
		})
	}
	release()
	for range steers {
		if out := <-done; out != "the agent of issue-1 took the message\n" {
			t.Fatalf("atm steer: %q", out)
		}
	}
	assertSteerEvents(t, f.lines, thought, said)
	a := &attached{t: t, chunks: make(chan string, 64), rows: 50}
	a.attach(bin, top, 120, 50, "issue-1")
	folded := a.drawn(func(s string) bool { // the Log box of the held checks shares the column: rows stay where they are
		return strings.Contains(s, "↩ answer ✎") && strings.Contains(s, "Hallazgos") && strings.Contains(s, "╭─ Log")
	})
	for _, c := range []struct{ folded, tail string }{
		{"▸ ✉ steer: write the notes file before the patch", "STEER-1-TAIL read install.sh once and move on"},
		{"▸ ↩ answer ∴ Got it, I will write the notes file first.", "ANSWER-1-TAIL then I go on with the patch"},
		{"▸ ✉ steer: and name it after the issue", "STEER-2-TAIL then run the tests"},
		{"▸ ↩ answer ✎ Named after the issue.", "ANSWER-2-TAIL the tests come last"},
	} {
		a.foldsAndUnfolds(folded, c.folded, c.tail)
	}
	a.key("q") // atm attach quits by itself, so the counters of a covered build are written
	a.exits()
	free(t, checks)
	f.exit(0)
}

// assertSteerEvents reads the followed run's events until both steers are answered and checks each steer's event is
// followed by the agent's next message marked as its answer, thought for the first steer and said for the second,
// and that no other event is marked.
func assertSteerEvents(t *testing.T, lines <-chan string, thought, said string) {
	t.Helper()
	var events []obj
	for answered := 0; answered < 2; {
		select {
		case line, open := <-lines:
			var ev obj
			if !open || json.Unmarshal([]byte(line), &ev) != nil {
				t.Fatalf("the run's events ended before every answer: %v", events)
			}
			events = append(events, ev)
			if ev["answers"] == true {
				answered++
			}
		case <-time.After(time.Minute):
			t.Fatalf("not every steer was answered in the run's events: %v", events)
		}
	}
	steers := 0
	for i, ev := range events {
		if _, ok := ev["steer"].(string); ok {
			steers++
			if events[i+1]["answers"] != true {
				t.Fatalf("want the steer's event followed by the agent's next message marked as its answer: %v", events)
			}
		} else if ev["answers"] == true && events[i-1]["steer"] == nil {
			t.Fatalf("an answer that follows no steer: %v", events)
		}
	}
	n := len(events)
	if steers != 2 || events[n-1]["says"] != said || events[n-4]["thinking"] != thought {
		t.Fatalf("want both steers, the thought answering the first and the message the second: %v", events)
	}
}

// foldsAndUnfolds checks the folded screen has the row folded and no tail of any text; a click on it unfolds its whole
// text, tail, and no other, and a second click folds it back.
func (a *attached) foldsAndUnfolds(screen, folded, tail string) {
	a.t.Helper()
	unfolded := strings.Replace(folded, "▸", "▾", 1)
	if !strings.Contains(screen, folded) || strings.Contains(screen, "TAIL") {
		a.t.Fatalf("want the folded row %q and none of the tails:\n%s", folded, screen)
	}
	a.click(rowOf(screen, folded))
	open := a.drawn(func(s string) bool { return strings.Contains(s, tail) })
	if strings.Count(open, "TAIL") != 1 || !strings.Contains(open, unfolded) {
		a.t.Fatalf("a click on %q must unfold its whole text, and only that row:\n%s", folded, open)
	}
	a.click(rowOf(open, unfolded))
	a.drawn(func(s string) bool { return !strings.Contains(s, "TAIL") && strings.Contains(s, folded) })
}
