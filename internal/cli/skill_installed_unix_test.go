//go:build unix

package cli

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"testing"
)

var installBuild struct {
	once sync.Once
	bin  []byte
	err  error
}

// installedATM is a real atm installed in a new prefix, bin/atm beside a copy of the repository's texts in
// share/atm, which the test may change.
func installedATM(t *testing.T) (bin, texts string) {
	t.Helper()
	installBuild.once.Do(func() {
		dir, err := os.MkdirTemp("", "atm-installed-")
		if err != nil {
			installBuild.err = err
			return
		}
		defer func() { _ = os.RemoveAll(dir) }()
		args := []string{"build", "-o", filepath.Join(dir, "atm")}
		if os.Getenv("GOCOVERDIR") != "" {
			args = append(args, "-cover", "-coverpkg=./...")
		}
		build := exec.Command("go", append(args, "./cmd/atm")...)
		_, file, _, _ := runtime.Caller(0)
		build.Dir = filepath.Join(filepath.Dir(file), "..", "..")
		if out, err := build.CombinedOutput(); err != nil {
			installBuild.err = fmt.Errorf("build atm: %v\n%s", err, out)
			return
		}
		installBuild.bin, installBuild.err = os.ReadFile(filepath.Join(dir, "atm"))
	})
	if installBuild.err != nil {
		t.Fatal(installBuild.err)
	}
	// atm resolves its own symlinks before looking beside itself, so the prefix is physical too: on macOS the
	// temporary directory is under /var, a symlink to /private/var.
	prefix, err := filepath.EvalSymlinks(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	bin, texts = filepath.Join(prefix, "bin", "atm"), filepath.Join(prefix, "share", "atm")
	if err := os.MkdirAll(filepath.Dir(bin), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(bin, installBuild.bin, 0o755); err != nil {
		t.Fatal(err)
	}
	_, file, _, _ := runtime.Caller(0)
	if err := os.CopyFS(texts, os.DirFS(filepath.Join(filepath.Dir(file), "..", "..", "share", "atm"))); err != nil {
		t.Fatal(err)
	}
	return bin, texts
}

// The real atm prints and installs the driving skill installed beside it, and fails naming the file when that
// skill is not installed.
func TestSkillComesFromInstalledFile(t *testing.T) {
	bin, texts := installedATM(t)
	skill := filepath.Join(texts, "skills", "atm", "SKILL.md")
	const marker = "INSTALLED SKILL MARKER\n"
	if err := os.WriteFile(skill, []byte(marker), 0o644); err != nil {
		t.Fatal(err)
	}
	home := t.TempDir()
	atm := func(args ...string) (string, error) {
		cmd := exec.Command(bin, args...)
		cmd.Dir, cmd.Env = t.TempDir(), append(os.Environ(), "HOME="+home)
		out, err := cmd.CombinedOutput()
		return string(out), err
	}
	if out, err := atm("skill"); err != nil || out != marker {
		t.Fatalf("atm skill: %q, %v", out, err)
	}
	if out, err := atm("skill", "install"); err != nil {
		t.Fatalf("atm skill install: %v\n%s", err, out)
	}
	if got := read(t, filepath.Join(home, ".claude", "skills", "atm", "SKILL.md")); got != marker {
		t.Fatalf("installed skill: %q", got)
	}
	if out, _ := atm("doctor"); !strings.Contains(out, "\nskill: ok\n") {
		t.Fatalf("doctor does not find the installed skill current:\n%s", out)
	}
	if err := os.Remove(skill); err != nil {
		t.Fatal(err)
	}
	out, err := atm("skill", "install", "--dir", t.TempDir())
	if err == nil || !strings.Contains(out, skill) || !strings.Contains(out, "install.sh") {
		t.Fatalf("atm skill install without an installed skill: %q, %v", out, err)
	}
	if out, _ := atm("doctor"); !strings.Contains(out, "\nskill: open "+skill+": ") {
		t.Fatalf("doctor does not name the missing installed skill:\n%s", out)
	}
}

// The real atm doctor --agent says hello with the SYSTEM.md installed beside it.
func TestDoctorAgentSaysHelloWithInstalledSystemPrompt(t *testing.T) {
	bin, texts := installedATM(t)
	const marker = "INSTALLED SYSTEM MARKER"
	if err := os.WriteFile(filepath.Join(texts, "SYSTEM.md"), []byte(marker+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	dir, call := helloRepo(t, "ok")
	cmd := exec.Command(bin, "doctor", "--agent")
	cmd.Dir = dir
	b, err := cmd.CombinedOutput()
	assertHelloSucceeded(t, string(b), err, "claude")
	if got := read(t, call); !strings.Contains(got, "--append-system-prompt "+marker) {
		t.Fatalf("hello call lacks the installed SYSTEM.md:\n%s", got)
	}
}
