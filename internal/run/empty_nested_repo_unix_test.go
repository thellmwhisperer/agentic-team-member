//go:build unix

package run

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

// A real run whose check leaves, in an ignored folder, a nested git repository with no commit, as a failed
// download does, goes through checks, ponytail and delivery without a decision, whether ponytail finds nothing,
// keeps its cut, which sweeps, or undoes it, which restores; and the folder is as the check left it.
func TestRunPassesWithAnEmptyNestedRepository(t *testing.T) {
	builtATM(t) // before repo moves HOME, where go build would fill a module cache
	kept := strings.Replace(cut, `"issue_sentence": ""`, `"issue_sentence": "Retry once."`, 1)
	const changed = "echo changed > .tmp/llama.cpp/f; rm .tmp/llama.cpp/g; echo new > .tmp/llama.cpp/new; "
	for _, c := range []struct{ name, work, report, commit string }{
		{"no finding", "", "", "chore: Retry on timeout\n"},
		{"cut kept", "echo fixed > a.txt", kept, "ponytail: 1 cuts\n"},
		{"cut undone", "echo broken > a.txt", cut, "chore: Retry on timeout\n"},
		{"nested files changed without a cut", changed, "", "chore: Retry on timeout\n"},
		{"cut kept with nested changes", changed + "echo fixed > a.txt", kept, "ponytail: 1 cuts\n"},
		{"cut undone with nested changes", changed + "echo broken > a.txt", cut, "chore: Retry on timeout\n"},
	} {
		t.Run(c.name, func(t *testing.T) {
			out := filepath.Join(t.TempDir(), "delivered")
			t.Setenv("ATM_TEST_OUT", out)
			t.Setenv("FAKE_AGENT_WORK", "printf 'fixed\\nextra\\nmore\\n' > a.txt"+fixTest)
			t.Setenv("FAKE_PONYTAIL_WORK", c.work)
			t.Setenv("FAKE_PONYTAIL_REPORT", c.report)
			check := `test -d .tmp/llama.cpp || { git init -q .tmp/llama.cpp && echo partial > .tmp/llama.cpp/f && ` +
				`printf "old\r\n\000\377\n" > .tmp/llama.cpp/g && cp -R .tmp/llama.cpp "$ATM_TEST_OUT.before"; }` +
				` && sh a_test.sh`
			atm := atmSet(atmSet(atmYAML, "test", check), "delivery", `diff -r "$ATM_TEST_OUT.before" .tmp/llama.cpp && `+
				`{ git log -1 --format=%s; `+
				`ls -A .tmp/llama.cpp; cat .tmp/llama.cpp/f; `+
				`git --git-dir=.tmp/llama.cpp/.git rev-parse -q --verify HEAD || echo no commit; } > "$ATM_TEST_OUT"`)
			top := gitT(t, repo(t, "https://example.com/owner/repo.git", atm), "rev-parse", "--show-toplevel")
			writeFixture(t, filepath.Join(top, ".gitignore"), "/.tmp/\n")
			gitT(t, top, "add", ".gitignore")
			gitT(t, top, "commit", "-qm", "ignore downloads")
			_, source, _, _ := runtime.Caller(0)
			realPonytailConfig(t, top, source)
			startFollow(t, versionServer(t, top, "follow-test"), top, false, "run", "--follow",
				issueFile(t, issue)).exit(0)
			runs, err := RecordedRuns(top)
			if err != nil || len(runs) != 1 {
				t.Fatalf("want one run, got %+v, %v", runs, err)
			}
			// A decision would be the operator answering the run past a failed step.
			rep := readReport(t, filepath.Join(runDir(top, runs[0].Run), "report.json"))
			if n := reportNode(t, rep, "ponytail"); runs[0].Outcome != "passed" || rep["decisions"] != nil ||
				n["kept"] != strings.HasPrefix(c.name, "cut kept") {
				t.Fatalf("want the run passed with no decision and the cut kept %t, got %s, %v, %v",
					strings.HasPrefix(c.name, "cut kept"), runs[0].Outcome, rep["decisions"], n)
			}
			b, err := os.ReadFile(out)
			if want := c.commit + ".git\nf\ng\npartial\nno commit\n"; err != nil || string(b) != want {
				t.Fatalf("want delivery to see %q, got %q, %v", want, b, err)
			}
		})
	}
}
