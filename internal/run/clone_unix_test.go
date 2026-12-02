//go:build unix

package run

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func TestRunStartsFromTheBaseRefTheRepositoryNames(t *testing.T) {
	bin := builtATM(t)
	for _, c := range []struct {
		name, setting, remoteHead, want string
		args                            []string
	}{
		{name: "configured", setting: "base_ref: integration\n", remoteHead: "main", want: "integration"},
		{name: "flag wins", setting: "base_ref: integration\n", remoteHead: "main", want: "main",
			args: []string{"--base-ref", "main"}},
		{name: "defaults to main", remoteHead: "integration", want: "main", args: []string{"--"}},
	} {
		t.Run(c.name, func(t *testing.T) {
			observed := filepath.Join(t.TempDir(), "clone-head")
			t.Setenv("ATM_TEST_OUT", observed)
			config := atmInstall(`git rev-parse HEAD > "$ATM_TEST_OUT"`) + "ponytail: false\n"
			root := repo(t, "local", config)
			remote := filepath.Join(t.TempDir(), "remote")
			gitT(t, root, "clone", "-q", root, remote)
			gitT(t, root, "remote", "set-url", "origin", remote)
			gitT(t, remote, "checkout", "-q", "-b", "integration")
			writeConfig(t, remote, config+"# integration tree\n")
			gitT(t, remote, "add", ".atm.yaml")
			gitT(t, remote, "commit", "-qm", "integration tree")
			gitT(t, remote, "checkout", "-q", "main")
			writeConfig(t, remote, config+c.setting)
			gitT(t, remote, "add", ".atm.yaml")
			gitT(t, remote, "commit", "-qm", "main tree", "--allow-empty")
			gitT(t, remote, "checkout", "-q", c.remoteHead)
			if c.setting != "" {
				writeConfig(t, root, config+"base_ref: main\n")
			}
			want := gitT(t, remote, "rev-parse", c.want)
			end := preflightFinished(t, bin, root, append(c.args, issueFile(t, issue))...)
			if end.Outcome != "passed" {
				t.Fatalf("want a passed run, got %+v", end)
			}
			if got, err := os.ReadFile(observed); err != nil || strings.TrimSpace(string(got)) != want {
				t.Fatalf("clone HEAD = %q, %v, want %s", got, err, want)
			}
			units := readReport(t, end.Report)["units"].([]any)
			if len(units) != 1 || units[0].(obj)["base"] != want {
				t.Fatalf("report.json units = %v, want one unit with base %s", units, want)
			}
		})
	}
}

func TestRunRejectsInvalidBaseRef(t *testing.T) {
	bin := builtATM(t)
	t.Run("invalid configuration value", func(t *testing.T) {
		root := repo(t, "local", atmYAML+"base_ref: [integration]\n")
		out, code := preflightLaunch(t, bin, root, issueFile(t, issue))
		assertStopped(t, root, out, code, "config", "origin/HEAD:.atm.yaml: yaml: unmarshal errors")
	})
	t.Run("empty flag", func(t *testing.T) {
		root := repo(t, "local", atmYAML+"base_ref: main\n")
		if out, err := exec.Command(bin, "doctor").CombinedOutput(); err != nil {
			t.Fatalf("atm doctor rejected base_ref: %v\n%s", err, out)
		}
		out, code := preflightLaunch(t, bin, root, "--base-ref", "", issueFile(t, issue))
		if code != 2 || !strings.Contains(out, "want a branch name") {
			t.Fatalf("exit %d, want invalid --base-ref, got:\n%s", code, out)
		}
	})
}
