package cli

import (
	"bytes"
	"encoding/csv"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/buildinfo"
	"github.com/thellmwhisperer/agentic-team-member/internal/run"
	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// TestMain doubles as atm serve, the background process atm starts as this binary. The held fake codex exits
// with the test that owns it: the server can outlive the test, so it watches the test's PID, never its parent.
func TestMain(m *testing.M) {
	// ATM's code running in this process, or in this binary run again, reads the repository's texts.
	_, file, _, _ := runtime.Caller(0)
	share.Dir = func() (string, error) { return filepath.Join(filepath.Dir(file), "..", "..", "share", "atm"), nil }
	if filepath.Base(os.Args[0]) == "codex" && os.Getenv("FAKE_AGENT") == "fail" {
		ready := os.Getenv("FAKE_AGENT_BARRIER_READY")
		if ready != "" {
			_ = os.WriteFile(filepath.Join(ready, strconv.Itoa(os.Getpid())), nil, 0o600)
			owner, _ := strconv.Atoi(os.Getenv("ATM_FAKE_OWNER_PID"))
			for {
				if _, err := os.Stat(os.Getenv("FAKE_AGENT_BARRIER_RELEASE")); err == nil {
					os.Exit(1)
				}
				if p, err := os.FindProcess(owner); owner > 0 &&
					(err != nil || errors.Is(p.Signal(syscall.Signal(0)), os.ErrProcessDone)) {
					os.Exit(1)
				}
				time.Sleep(10 * time.Millisecond)
			}
		}
	}
	if len(os.Args) > 1 && os.Args[1] == "serve" {
		Execute()
	}
	if os.Getenv("ATM_FAKE_HELLO_HANG") != "1" {
		_ = os.Setenv("ATM_FAKE_OWNER_PID", strconv.Itoa(os.Getpid()))
	}
	// No git of the test process, or of the processes it starts, reads the machine's configuration, which could
	// ignore, convert or sign what a test commits: no global or system one, and no excludes or attributes file
	// from $XDG_CONFIG_HOME or ~/.config.
	for _, kv := range [][2]string{{"GIT_CONFIG_GLOBAL", os.DevNull}, {"GIT_CONFIG_NOSYSTEM", "1"},
		{"GIT_CONFIG_COUNT", "2"}, {"GIT_CONFIG_KEY_0", "core.excludesFile"}, {"GIT_CONFIG_VALUE_0", os.DevNull},
		{"GIT_CONFIG_KEY_1", "core.attributesFile"}, {"GIT_CONFIG_VALUE_1", os.DevNull}} {
		_ = os.Setenv(kv[0], kv[1])
	}
	os.Exit(m.Run())
}

// toonFields is a TOON object's keys and values, or a TOON table's rows as objects, the way JSON has them.
func toonFields(t *testing.T, text string) any {
	t.Helper()
	lines := strings.Split(strings.TrimSuffix(text, "\n"), "\n")
	if head, ok := strings.CutPrefix(lines[0], "runs["); ok {
		_, keys, _ := strings.Cut(strings.TrimSuffix(head, "}:"), "{")
		rows := []any{}
		for _, l := range lines[1:] {
			r := csv.NewReader(strings.NewReader(strings.TrimPrefix(l, "  ")))
			values, err := r.Read()
			if err != nil {
				t.Fatal(err)
			}
			row := map[string]any{}
			for i, k := range strings.Split(keys, ",") {
				row[k] = values[i]
			}
			rows = append(rows, row)
		}
		return map[string]any{"runs": rows}
	}
	fields := map[string]any{}
	for _, l := range lines {
		k, v, _ := strings.Cut(l, ": ")
		if strings.HasPrefix(v, `"`) {
			var err error
			if v, err = strconv.Unquote(v); err != nil {
				t.Fatalf("%q: %v", l, err)
			}
		}
		fields[k] = v
	}
	return fields
}

func TestAxiPrintsTheSameOutcomeAsTOONAndJSON(t *testing.T) {
	end := time.Date(2026, 10, 7, 5, 0, 0, 0, time.UTC)
	cases := map[string]func(w io.Writer, asJSON bool) error{
		"outcome-failed": func(w io.Writer, asJSON bool) error {
			return outcome(w, asJSON, run.Outcome{Outcome: "failed", Run: "retry-on-timeout-2", FailedNode: "checks",
				Reason: "test: exit status 1", Report: "/repo/.atm/runs/retry-on-timeout-2/report.json", Issue: "7",
				NextStep: "read why checks failed in the report, fix it, then run it again: atm run 7"})
		},
		// Empty fields are printed all the same: compaction hides none.
		"outcome-passed": func(w io.Writer, asJSON bool) error {
			return outcome(w, asJSON, run.Outcome{Outcome: "passed", Run: "7-1", Report: "/repo/.atm/runs/7-1/report.json",
				NextStep: "review the branch the delivery command got"})
		},
		"runs": func(w io.Writer, asJSON bool) error {
			return list(w, asJSON, false, []run.Outcome{
				{Outcome: "passed", Run: "7-1", Issue: "7", Report: "/repo/.atm/runs/7-1/report.json",
					Started: end.Add(-268 * time.Second), Ended: end},
				{Outcome: "failed", Run: "retry-2", Issue: "/repo/a, b.md", FailedNode: "checks",
					Report: "/repo/.atm/runs/retry-2/report.json", Started: end.Add(-900 * time.Millisecond), Ended: end},
			})
		},
		"axi-status": func(w io.Writer, asJSON bool) error {
			return list(w, asJSON, true, nil)
		},
	}
	for name, print := range cases {
		t.Run(name, func(t *testing.T) {
			var toonOut, jsonOut bytes.Buffer
			if err := errors.Join(print(&toonOut, false), print(&jsonOut, true)); err != nil {
				t.Fatal(err)
			}
			for out, golden := range map[*bytes.Buffer]string{&toonOut: name + ".toon", &jsonOut: name + ".json"} {
				if want := strings.ReplaceAll(read(t, filepath.Join("testdata", golden)), "\r\n", "\n"); out.String() != want {
					t.Fatalf("%s: got\n%s\nwant\n%s", golden, out, want)
				}
			}
			var fromJSON any
			if err := json.Unmarshal(jsonOut.Bytes(), &fromJSON); err != nil {
				t.Fatal(err)
			}
			if fromTOON := toonFields(t, toonOut.String()); !reflect.DeepEqual(fromTOON, fromJSON) {
				t.Fatalf("TOON and JSON differ:\n%v\n%v", fromTOON, fromJSON)
			}
		})
	}
}

func TestAxiRunPreservesJSONHarnessArgument(t *testing.T) {
	args, asJSON := axiRunArgs([]string{"--harness-arg", "--json", "issue.md"})
	if asJSON || !reflect.DeepEqual(args, []string{"--harness-arg", "--json", "issue.md"}) {
		t.Fatalf("axiRunArgs = %v, %t", args, asJSON)
	}
	args, asJSON = axiRunArgs([]string{"--harness-arg", "--json", "--json", "issue.md"})
	if !asJSON || !reflect.DeepEqual(args, []string{"--harness-arg", "--json", "issue.md"}) {
		t.Fatalf("axiRunArgs with format flag = %v, %t", args, asJSON)
	}
}

func TestDevNullIsNotATerminal(t *testing.T) {
	f, err := os.OpenFile(os.DevNull, os.O_WRONLY, 0)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = f.Close() }()
	if terminal(f) {
		t.Fatal("the null device was detected as a terminal")
	}
}

// atmIn runs atm with args, failing the test unless it exits with code.
func atmIn(t *testing.T, code int, args ...string) string {
	t.Helper()
	out, err := atm(t, args...)
	if run.ExitCode(err) != code {
		t.Fatalf("atm %v: exit %d (%v), want %d\n%s", args, run.ExitCode(err), err, code, out)
	}
	return out
}

// serveGrace is how long a background process has to end by itself, once its socket is gone, before it is killed.
var serveGrace = 7 * time.Second

// servePIDs are the processes the serve.log text says served.
func servePIDs(t *testing.T, log string) (pids []int) {
	t.Helper()
	for _, line := range strings.Split(log, "\n") {
		if pid, ok := strings.CutPrefix(line, "atm serve pid: "); ok {
			n, err := strconv.Atoi(pid)
			if err != nil {
				t.Fatalf("background process record %q: %v", line, err)
			}
			pids = append(pids, n)
		}
	}
	return pids
}

// gone waits up to d for the process pid to be gone: only its process id says so, never a file.
func gone(pid int, d time.Duration) bool {
	for deadline := time.Now().Add(d); ; time.Sleep(20 * time.Millisecond) {
		p, err := os.FindProcess(pid)
		if err != nil || errors.Is(p.Signal(syscall.Signal(0)), os.ErrProcessDone) {
			return true
		}
		if time.Now().After(deadline) {
			return false
		}
	}
}

// The background process is this test binary, as atm serve, which ends once its socket is gone with the test.
// The test ends when every process serve.log names is gone: one that outlives serveGrace is killed.
func cleanBackgroundServer(t *testing.T, dir string) {
	t.Helper()
	t.Cleanup(func() {
		if err := os.Remove(filepath.Join(dir, ".atm", "atm.sock")); err != nil && !os.IsNotExist(err) {
			t.Error(err)
		}
		log, _ := os.ReadFile(filepath.Join(dir, ".atm", "serve.log")) // none: nothing was started
		for _, pid := range servePIDs(t, string(log)) {
			if gone(pid, serveGrace) {
				continue
			}
			if p, err := os.FindProcess(pid); err == nil {
				_ = p.Kill()
			}
			if !gone(pid, 5*time.Second) {
				t.Errorf("background process %d is still alive", pid)
			}
		}
	})
}

func setupConcurrentRunRepo(t *testing.T) string {
	t.Helper()
	return setupRunRepo(t, "")
}

// setupRunRepo is a repository whose main commits retry.md and an .atm.yaml for codex that runs install.
func setupRunRepo(t *testing.T, install string) string {
	t.Helper()
	dir := repo(t, "https://example.com/o/r.git")
	cleanBackgroundServer(t, dir)
	if err := os.WriteFile(filepath.Join(dir, "retry.md"), []byte("# Retry\nType: fix\nRetry.\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	config := fmt.Sprintf("harness: codex\ninstall: %q\ntest: \"\"\ntypecheck: \"\"\nlint: \"\"\n"+
		"test_file: \"\"\ntest_patterns: []\ndocs_patterns: []\ndelivery: \"\"\n", install)
	if err := os.WriteFile(filepath.Join(dir, ".atm.yaml"), []byte(config), 0o600); err != nil {
		t.Fatal(err)
	}
	for _, args := range [][]string{
		{"config", "user.email", "atm@example.com"},
		{"config", "user.name", "atm"},
		{"add", "."},
		{"commit", "-m", "retry"},
		{"branch", "-M", "main"},
		{"update-ref", "refs/remotes/origin/main", "main"},
	} {
		cmd := exec.Command("git", append([]string{"-C", dir}, args...)...)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	cmd := exec.Command("git", "-C", dir, "remote", "set-url", "origin", dir)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git remote set-url: %v\n%s", err, out)
	}
	return dir
}

// codexOnPath puts this test binary first on PATH as codex.
func codexOnPath(t *testing.T) {
	t.Helper()
	bin := t.TempDir()
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(exe, filepath.Join(bin, "codex")); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
}

func setupBarrierAgent(t *testing.T) (string, string) {
	t.Helper()
	codexOnPath(t)
	barrier := t.TempDir()
	ready, release := filepath.Join(barrier, "ready"), filepath.Join(barrier, "release")
	if err := os.Mkdir(ready, 0o700); err != nil {
		t.Fatal(err)
	}
	t.Setenv("FAKE_AGENT_BARRIER_READY", ready)
	t.Setenv("FAKE_AGENT_BARRIER_RELEASE", release)
	t.Setenv("FAKE_AGENT", "fail")
	t.Cleanup(func() { _ = os.WriteFile(release, nil, 0o600) })
	return ready, release
}

// Two atm run at once, with no background process yet, each start one: one serves both runs, and numbers them,
// the other connects to it.
func TestTwoRunsAtOnceShareOneBackgroundProcess(t *testing.T) {
	dir := setupConcurrentRunRepo(t)
	ready, release := setupBarrierAgent(t)

	outs, errs := make([]string, 2), make([]error, 2)
	var wg sync.WaitGroup
	for i := range outs {
		wg.Go(func() { outs[i], errs[i] = atm(t, "run", "retry.md") })
	}
	wg.Wait()
	if err := errors.Join(errs...); err != nil || !reflect.DeepEqual(map[string]bool{outs[0]: true, outs[1]: true},
		map[string]bool{"retry-1\n": true, "retry-2\n": true}) {
		t.Fatalf("atm run twice at once: %q, %v", outs, err)
	}
	assertBothRunsServed(t, dir, ready)
	assertBothRunsFinish(t, release)
}

func assertBothRunsServed(t *testing.T, dir, ready string) {
	t.Helper()
	barrierReached := false
	for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		entries, err := os.ReadDir(ready)
		if err != nil {
			t.Fatal(err)
		}
		if len(entries) == 2 {
			barrierReached = true
			break
		}
	}
	if !barrierReached {
		entries, _ := os.ReadDir(ready)
		t.Fatalf("only %d fake agents reached the barrier", len(entries))
	}
	var runs struct{ Runs []map[string]string }
	if err := json.Unmarshal([]byte(atmIn(t, 0, "axi", "runs", "--json")), &runs); err != nil || len(runs.Runs) != 2 {
		t.Fatalf("atm axi runs --json while both run: %+v, %v", runs, err)
	}
	for _, r := range runs.Runs {
		if r["outcome"] != "running" {
			t.Fatalf("atm axi runs --json while both run: %+v", runs)
		}
	}
	out := atmIn(t, 0, "status")
	if !strings.Contains(out, "retry-1  agent  ") ||
		!strings.Contains(out, "retry-2  agent  ") {
		t.Fatalf("atm status while both run: %q", out)
	}
	assertOneBackgroundProcess(t, dir)
}

func assertOneBackgroundProcess(t *testing.T, dir string) {
	t.Helper()
	served := servePIDs(t, read(t, filepath.Join(dir, ".atm", "serve.log")))
	if len(served) != 1 || served[0] <= 0 {
		t.Fatalf("background process pids = %v, want one serving process", served)
	}
}

func assertBothRunsFinish(t *testing.T, release string) {
	t.Helper()
	if err := os.WriteFile(release, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	var runs struct{ Runs []map[string]string }
	for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		if err := json.Unmarshal([]byte(atmIn(t, 0, "axi", "runs", "--json")), &runs); err != nil {
			t.Fatal(err)
		}
		if len(runs.Runs) == 2 && runs.Runs[0]["outcome"] == "waiting" && runs.Runs[1]["outcome"] == "waiting" {
			return
		}
	}
	t.Fatalf("both runs did not finish after release: %+v", runs)
}

func setupRetryRepo(t *testing.T) string {
	t.Helper()
	return setupRunRepo(t, "echo broken >&2; exit 3") // every run fails at once, at its clone
}

func TestRunGoesToTheBackgroundAndEveryCommandSeesIt(t *testing.T) {
	dir := setupRetryRepo(t)

	if out := atmIn(t, 0, "run", "retry.md"); out != "retry-1\n" {
		t.Fatalf("atm run off a terminal prints the run's label, got %q", out)
	}
	atmIn(t, 2, "attach", "retry-1")
	if out := atmIn(t, 0, "status"); out != "nothing runs\n" {
		t.Fatalf("atm status: %q", out)
	}
	if out := atmIn(t, 0, "runs"); !strings.HasPrefix(out, "retry-1  failed at clone  ") ||
		!strings.Contains(out, " s  codex default  "+filepath.Join(dir, "retry.md")+"  ") ||
		!strings.HasSuffix(out, filepath.Join(".atm", "runs", "retry-1", "report.json")+"  "+buildinfo.String()+"\n") {
		t.Fatalf("atm runs: %q", out)
	}

	out := atmIn(t, 2, "axi", "run", "retry.md")
	if !strings.HasPrefix(out, "outcome: failed\nrun: retry-2\nfailed_node: clone\nreason: \"install: exit status 3") ||
		!strings.Contains(out, "retry-2/report.json\nnext_step: ") {
		t.Fatalf("atm axi run:\n%s", out)
	}
	var runs struct{ Runs []map[string]string }
	if err := json.Unmarshal([]byte(atmIn(t, 0, "axi", "runs", "--json")), &runs); err != nil || len(runs.Runs) != 2 ||
		runs.Runs[1]["run"] != "retry-2" || runs.Runs[1]["outcome"] != "failed" {
		t.Fatalf("atm axi runs --json: %+v, %v", runs, err)
	}
	if out := atmIn(t, 0, "axi", "status"); out != "runs[0]{run,issue,step,duration,agent}:\n" {
		t.Fatalf("atm axi status: %q", out)
	}
}
