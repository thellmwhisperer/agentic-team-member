//go:build unix

package run

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// The worker's brief is the brief.md.tmpl installed beside atm, read when the run starts: no flag names it.
func TestWorkerBriefComesFromInstalledFile(t *testing.T) {
	prefix := t.TempDir()
	bin, brief := filepath.Join(prefix, "bin", "atm"), filepath.Join(prefix, "share", "atm", "brief.md.tmpl")
	b, err := os.ReadFile(builtATM(t))
	if err == nil {
		err = os.MkdirAll(filepath.Dir(bin), 0o755)
	}
	if err == nil {
		err = os.WriteFile(bin, b, 0o755)
	}
	if err == nil { // a copy, the test's to change, never a link to the repository's texts
		err = os.CopyFS(filepath.Dir(brief), os.DirFS(repoShare))
	}
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, brief, "INSTALLED BRIEF MARKER\n"+installed(t, "brief.md.tmpl"))

	// Only the worker's call matters: it is awaited on its own, before the shortened run's end.
	f, call := followIssue(t, bin, "# Retry\nRetry once.\n\nType: fix\n", "--skip", "ponytail", "--skip", "delivery")
	until(t, "the worker's call", func() bool {
		b, err := os.ReadFile(call)
		return err == nil && json.Valid(b)
	})
	f.exit(0)
	worker := agentCall(t, call).Stdin
	if !strings.Contains(worker, "INSTALLED BRIEF MARKER\n") {
		t.Fatalf("worker stdin lacks the installed brief's marker:\n%s", worker)
	}
	if !strings.Contains(worker, "Retry once.") {
		t.Fatalf("worker stdin lacks the issue:\n%s", worker)
	}
	t.Logf("worker stdin begins: %q", strings.SplitN(worker, "\n", 2)[0])
}
