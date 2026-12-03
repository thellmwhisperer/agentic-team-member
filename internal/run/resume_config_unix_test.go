//go:build unix

package run

import (
	"path/filepath"
	"testing"
)

func TestResumeReadsConfigAtSavedBase(t *testing.T) {
	builtATM(t)
	markers := t.TempDir()
	ready := filepath.Join(markers, "ready")
	t.Setenv("ATM_TEST_READY", ready)
	t.Setenv("ATM_TEST_COMPILED", filepath.Join(markers, "compiled"))
	t.Setenv("FAKE_AGENT_WORK", fixWork)
	baseConfig := atmSet(atmSet(atmYAML, "typecheck", `test -f "$ATM_TEST_READY"`), "delivery", "echo saved-delivery")
	baseConfig += `compile: 'echo saved >> "$ATM_TEST_COMPILED"'` + "\n"
	top := gitT(t, repo(t, "local", baseConfig), "rev-parse", "--show-toplevel")
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 1, issueFile(t, issue))
	failed := lastRun(t, top, "failed")

	writeConfig(t, top, atmSet(atmYAML, "delivery", "sh deliver.sh"))
	writeFixture(t, filepath.Join(top, "deliver.sh"), "echo current-delivery\n")
	gitT(t, top, "add", ".atm.yaml", "deliver.sh")
	gitT(t, top, "commit", "-qm", "change delivery")
	writeFixture(t, ready, "")

	followedRun(t, bin, top, 0, "--resume", failed)
	resumed := lastRun(t, top, "passed")
	if got := reader(t, runDir(top, resumed))("delivery-output.txt"); got != "saved-delivery" {
		t.Fatalf("resumed delivery output = %q, want saved-delivery", got)
	}
	if got := reader(t, markers)("compiled"); got != "saved\nsaved" {
		t.Fatalf("compile output after original run and resume = %q, want saved twice", got)
	}
}
