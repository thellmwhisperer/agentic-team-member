//go:build unix

package cli

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

func TestInitDeliveryClosesIssue(t *testing.T) {
	bin, _ := installedATM(t)
	projectScript, err := filepath.Abs("../../scripts/deliver.sh")
	if err != nil {
		t.Fatal(err)
	}
	dir := repo(t, "https://example.com/o/r.git")
	if out, err := exec.Command(bin, "init").CombinedOutput(); err != nil {
		t.Fatalf("atm init: %v\n%s", err, out)
	}

	stubs := t.TempDir()
	const recordArgs = "#!/bin/sh\nprintf '%s\\n' \"$@\"\n"
	if err := os.WriteFile(filepath.Join(stubs, "no-mistakes"), []byte(recordArgs), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", stubs+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv("ATM_INTENT", "Deliver the fix")
	const baseArgs = "init\naxi\nrun\n--intent\nDeliver the fix\n--wait\n24h\n"
	for _, script := range []struct{ name, path string }{
		{"generated", filepath.Join(dir, "scripts", "deliver.sh")},
		{"project", projectScript},
	} {
		t.Run(script.name, func(t *testing.T) {
			for _, tc := range []struct{ name, issue, args string }{
				{"numbered", "733", baseArgs + "--closes\n733\n"},
				{"file", "", baseArgs},
			} {
				t.Run(tc.name, func(t *testing.T) {
					t.Setenv("ATM_ISSUE", tc.issue)
					out, err := exec.Command("sh", script.path).CombinedOutput()
					if err != nil {
						t.Fatalf("deliver.sh: %v\n%s", err, out)
					}
					if got := string(out); got != tc.args {
						t.Errorf("no-mistakes arguments = %q, want %q", got, tc.args)
					}
				})
			}
		})
	}
}
