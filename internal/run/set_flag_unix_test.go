//go:build unix

package run

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestSetFlagOverridesThePolicyForOneRun(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	installed, err := filepath.EvalSymlinks(defaults) // atm names the file it found through its resolved path
	if err != nil {
		t.Fatal(err)
	}
	top := repo(t, "local", atmYAML+"ponytail: false\n"+restrictWorkerWrites+askAgentFailures)
	file := outsideWriter(t)

	t.Run("the flag wins over .atm.yaml", func(t *testing.T) {
		const set = "sandbox.write_allowed=any"
		rep := assertSandboxRun(t, bin, top, false, "--set", set)
		want := "sandbox.write_allowed: any, from --set " + set
		if got := rep.node("agent").Reason; got == nil || *got != want {
			t.Fatalf("agent step's recorded write policy = %v, want %s", got, want)
		}
		if b, err := os.ReadFile(file); err != nil || string(b) != "outside" {
			t.Fatalf("worker's file outside its clone and scratch = %q, %v", b, err)
		}
	})
	t.Run("the next run without it keeps .atm.yaml", func(t *testing.T) {
		rep := assertSandboxRun(t, bin, top, true)
		if got := rep.node("agent").Reason; got == nil || !strings.HasSuffix(*got, ":.atm.yaml") {
			t.Fatalf("agent step's recorded write policy = %v, want it from .atm.yaml", got)
		}
	})
	for _, tc := range []struct{ name, set, want string }{
		{"a key the defaults file lacks", "sandbox.read_allowed=any",
			"--set sandbox.read_allowed: " + installed + " has no key sandbox.read_allowed"},
		{"a value its key refuses", "sandbox.write_allowed=anywhere",
			"--set sandbox.write_allowed=anywhere: sandbox.write_allowed: want any or [clone, scratch]"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			top := repo(t, "local", atmYAML)
			f := startFollow(t, bin, top, false, "run", "--follow", "--set", tc.set, issueFile(t, issue))
			f.exit(2)
			if got := f.errors(); !strings.Contains(got, tc.want) {
				t.Fatalf("want the run stopped naming the key, %q, got %s", tc.want, got)
			}
			if runs, err := RecordedRuns(top); err != nil || len(runs) != 0 {
				t.Fatalf("want no run, got %+v, %v", runs, err)
			}
			if entries, _ := os.ReadDir(filepath.Join(top, ".atm", "clones")); len(entries) != 0 {
				t.Fatalf("want no clone, got %v", entries)
			}
		})
	}
}
