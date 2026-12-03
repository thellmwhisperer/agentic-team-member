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

const limitsRepoConfig = atmYAML + "ponytail: false\n"

func TestLimitsComeFromConfig(t *testing.T) {
	bin := builtATM(t)
	t.Run("hang", func(t *testing.T) { testHangPolicy(t) })
	for _, c := range []struct{ key, command, node string }{
		{"helper_timeout", "install", "clone"},
		{"checks_timeout", "typecheck", "checks"},
		{"delivery_timeout", "delivery", "delivery"},
		{"agent_timeout", "", "agent"},
	} {
		t.Run(c.key, func(t *testing.T) { testCommandLimit(t, c.key, c.command, c.node) })
	}
	t.Run("scratch_per_call", testScratchPerCall)
	t.Run("scratch_retention", testScratchRetention)
	t.Run("history_runs", testHistoryLimit)
	t.Run("server_idle", func(t *testing.T) { testServerIdle(t, bin) })
	t.Run("server startup", testServerStartupLimits)
	t.Run("removed executable", testRemovedLimitsBinary)
	t.Run("preflight compile", func(t *testing.T) { testPreflightHelperLimit(t, bin) })
	t.Run("hello_limit", func(t *testing.T) { testHelloLimit(t, bin) })
	for _, key := range []string{"plan_poll", "plan_remind", "plan_depends_heading", "hold_owner"} {
		t.Run(key, func(t *testing.T) { testPlanLimit(t, key) })
	}
	t.Run("installed defaults", testInstalledLimits)
	t.Run("invalid limits", func(t *testing.T) { testInvalidLimits(t, bin) })
}

func testHangPolicy(t *testing.T) {
	for _, c := range []struct{ name, yaml string }{
		{"short", "limits:\n  hang: 2s\n" + askAgentFailures},
		{"default", ""},
	} {
		t.Run(c.name, func(t *testing.T) {
			h := holdOnFIFO(t)
			t.Setenv("FAKE_AGENT_WORK", h.hold+"; "+fixWork)
			top := repo(t, "local", limitsRepoConfig+c.yaml)
			bin := followUpsServer(t, top)
			path := issueFile(t, issue)
			if c.yaml != "" {
				_, label := question(t, bin, top, "hung: no output and no child process working for 2s (limits.hang)",
					1, "run", "--follow", path)
				assertLimitReport(t, top, label, "hang", 2*time.Second)
				answerFailedCheck(t, bin, top, label, "stop", 1)
				lastRun(t, top, "failed")
				return
			}
			f := startFollow(t, bin, top, false, "run", "--follow", path)
			waitFor(t, "the worker to block on its FIFO", func() bool { return len(h.held(t)) != 0 })
			select {
			case <-time.After(5 * time.Second):
				h.release(t)
			case line := <-agentDecision(f):
				t.Fatalf("the default cut the silent worker: %s", line)
			}
			f.exit(0)
			assertLimitReport(t, top, lastRun(t, top, "passed"), "hang", 10*time.Minute)
		})
	}
}

func agentDecision(f *followed) <-chan string {
	found := make(chan string, 1)
	go func() {
		for line := range f.lines {
			if strings.Contains(line, `"step":"decision"`) {
				found <- line
				return
			}
		}
	}()
	return found
}

func testCommandLimit(t *testing.T, key, command, node string) {
	h := holdOnFIFO(t)
	const limit = time.Second
	cfg := limitsRepoConfig + "limits:\n  hang: 0s\n  " + key + ": 1s\n"
	if command == "" {
		t.Setenv("FAKE_AGENT_WORK", h.hold+"; "+fixWork)
	} else {
		cfg = atmSet(cfg, command, "true; "+h.hold)
	}
	if key == "checks_timeout" {
		// Checks also invokes Git inside the clone with the helper policy.
		cfg += "  helper_timeout: 8s\n"
	}
	top := repo(t, "local", cfg)
	bin := followUpsServer(t, top)
	path := issueFile(t, issue)
	var label string
	switch node {
	case "checks", "delivery":
		code := map[string]int{"checks": 1, "delivery": 4}[node]
		_, label = question(t, bin, top, "(limits."+key+")", code, "run", "--follow", path)
		answerFailedCheck(t, bin, top, label, "stop", code)
	default:
		followedRun(t, bin, top, map[string]int{"clone": 2, "agent": 1}[node], path)
		label = lastRun(t, top, "failed")
	}
	rep := assertLimitReport(t, top, label, key, limit)
	if rep["failed_node"] != node || !strings.Contains(fmt.Sprint(rep["reason"]), "(limits."+key+")") {
		t.Fatalf("want the %s timeout in the report: %v", node, rep)
	}
	held := h.held(t)
	if len(held) != 1 {
		t.Fatalf("the command never reached the FIFO: %v", held)
	}
	for _, pids := range held {
		dead(t, pids[0])
	}
}

func assertLimitReport(t *testing.T, top, label, key string, want any) obj {
	t.Helper()
	rep := readReport(t, filepath.Join(runDir(top, label), "report.json"))
	limits, _ := rep["limits"].(map[string]any)
	if d, ok := want.(time.Duration); ok {
		want = float64(d)
	}
	if limits[key] != want {
		t.Fatalf("report limits.%s = %v, want %v", key, limits[key], want)
	}
	return rep
}

func testScratchPerCall(t *testing.T) {
	t.Setenv("FAKE_AGENT_WORK", `if test -f first-call; then
test -f "$TMPDIR/receipt" || exit 3
touch reached
else
touch first-call "$TMPDIR/receipt"
fi
`+fixWork)
	top := repo(t, "local", limitsRepoConfig+"e2e: test -f reached\nlimits:\n  scratch_per_call: false\n")
	bin := followUpsServer(t, top)
	_, label := question(t, bin, top, "e2e", 1, "run", "--follow", issueFile(t, issue))
	answerFailedCheck(t, bin, top, label, "fix", 0)
	lastRun(t, top, "passed")
	assertLimitReport(t, top, label, "scratch_per_call", false)
}

func testScratchRetention(t *testing.T) {
	top := atmRepoWithLimits(t, "scratch_retention: 1m")
	label := "previous-1"
	dir := filepath.Join(runDir(top, label), "worker-scratch")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	writeFixture(t, filepath.Join(dir, "receipt"), "old")
	writeLimitHistory(t, top, Outcome{Run: label, Outcome: "failed", Ended: time.Now().Add(-time.Hour)})
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	assertScratchRemoved(t, dir)
	exist(t, filepath.Join(runDir(top, label), "scratch-cleanup.log"))
	assertLimitReport(t, top, lastRun(t, top, "passed"), "scratch_retention", time.Minute)
}

func atmRepoWithLimits(t *testing.T, keys string) string {
	t.Helper()
	top := repo(t, "local", limitsRepoConfig+"limits:\n  "+keys+"\n")
	if err := os.MkdirAll(filepath.Join(top, ".atm"), 0o755); err != nil {
		t.Fatal(err)
	}
	return top
}

func writeLimitHistory(t *testing.T, top string, o Outcome) {
	t.Helper()
	b, err := json.Marshal(o)
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, filepath.Join(top, ".atm", "runs.jsonl"), string(b)+"\n")
}

func testHistoryLimit(t *testing.T) {
	top := atmRepoWithLimits(t, "history_runs: 1")
	writeLimitHistory(t, top, Outcome{Run: "previous-1", Outcome: "passed", Ended: time.Now()})
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	label := lastRun(t, top, "passed")
	out := limitCommand(t, bin, top, 0, "axi", "runs", "--json")
	if strings.Contains(out, "previous-1") || !strings.Contains(out, label) {
		t.Fatalf("want only %s in history: %s", label, out)
	}
	assertLimitReport(t, top, label, "history_runs", 1.0)
}

func testServerIdle(t *testing.T, bin string) {
	top := atmRepoWithLimits(t, "server_idle: 250ms")
	server := startVersionServe(t, bin, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	assertLimitReport(t, top, lastRun(t, top, "passed"), "server_idle", 250*time.Millisecond)
	waited := make(chan error, 1)
	go func() { waited <- server.Wait() }()
	select {
	case err := <-waited:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(4 * time.Second):
		t.Fatal("the server outlived limits.server_idle")
	}
}

func testServerStartupLimits(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	writeFixture(t, defaults, "limits:\n  server_idle: 100ms\n")
	top := atmRepoWithLimits(t, "server_idle: 1s")
	held, err := lock(filepath.Join(top, ".atm", "atm.lock"))
	if err != nil || held == nil {
		t.Fatalf("hold server lock: %v", err)
	}
	defer func() { _ = held.Close() }()
	f := startFollow(t, bin, top, false, "serve")
	f.exit(2)
	if out := f.errors(); !strings.Contains(out, "holds .atm/atm.lock does not answer") {
		t.Fatalf("want idle limit while waiting for the server lock: %s", out)
	}
	writeFixture(t, defaults, "limits:\n  server_idle: malformed\n")
	f = startFollow(t, bin, top, false, "serve")
	f.exit(2)
	if out := f.errors(); !strings.Contains(out, "malformed") {
		t.Fatalf("want invalid installed limits rejected at server startup: %s", out)
	}
	path := filepath.Join(t.TempDir(), "plan.json")
	writeFixture(t, path, `{"version":1,"max_active":2,"tickets":[]}`)
	f = startFollow(t, bin, top, false, "axi", "plan", "--json", path)
	f.exit(2)
	if out := f.errors(); !strings.Contains(out, "malformed") {
		t.Fatalf("want invalid installed limits rejected by the plan: %s", out)
	}
}

func testRemovedLimitsBinary(t *testing.T) {
	top := repo(t, "local", limitsRepoConfig)
	bin := filepath.Join(t.TempDir(), "atm")
	buildATM(t, bin, "follow-test")
	t.Setenv("ATM_TEST_BIN", bin)
	path := filepath.Join(t.TempDir(), "plan.json")
	writeFixture(t, path, `{"version":1,"max_active":2,"tickets":[]}`)
	fakeGitScript(t, `#!/bin/sh
rm -f "$ATM_TEST_BIN"
exec "$ATM_TEST_GIT" "$@"
`)
	f := startFollow(t, bin, top, false, "axi", "plan", "--json", path)
	f.exit(2)
	if out := f.errors(); !strings.Contains(out, bin) || !strings.Contains(out, "no such file") {
		t.Fatalf("want the missing executable reported while locating defaults: %s", out)
	}
}

func testHelloLimit(t *testing.T, bin string) {
	cfg := atmSet(limitsRepoConfig, "delivery", "true")
	top := repo(t, "local", cfg+"limits:\n  hello_limit: 400ms\n")
	serving := followUpsServer(t, top)
	followedRun(t, serving, top, 0, issueFile(t, issue))
	assertLimitReport(t, top, lastRun(t, top, "passed"), "hello_limit", 400*time.Millisecond)
	h := holdOnFIFO(t)
	t.Setenv("FAKE_AGENT_WORK", h.hold+"; "+fixWork)
	out := limitCommand(t, bin, top, 2, "doctor", "--agent")
	if !strings.Contains(out, "timed out after") || !strings.Contains(out, "(limits.hello_limit)") {
		t.Fatalf("want the configured doctor deadline on screen: %s", out)
	}
}

func limitCommand(t *testing.T, bin, top string, code int, args ...string) string {
	t.Helper()
	f := startFollow(t, bin, top, false, args...)
	var out strings.Builder
	for line := range f.lines {
		fmt.Fprintln(&out, line)
	}
	f.exit(code)
	return out.String()
}

func testPlanLimit(t *testing.T, key string) {
	settings := map[string]string{
		"plan_poll":            "  plan_poll: 250ms\n",
		"plan_remind":          "  plan_poll: 100ms\n  plan_remind: 700ms\n",
		"plan_depends_heading": "  plan_depends_heading: Requires (ATM)\n",
	}
	cfg := limitsRepoConfig
	if value := settings[key]; value != "" {
		cfg += "limits:\n" + value
	}
	top := repo(t, "https://github.com/o/r.git", cfg)
	dir := t.TempDir()
	t.Setenv("PATH", dir+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv("ATM_TEST_PLAN_CLOSED", filepath.Join(dir, "closed"))
	writeFixture(t, filepath.Join(dir, "gh"), `#!/bin/sh
case "$1:$2:$3" in
run:list:*) echo '[{"workflowName":"ci","conclusion":"success"}]' ;;
issue:view:1) printf '%s\n' '{"state":"OPEN","body":"## Requires (ATM)\n#2\n"}' ;;
issue:view:*) if test -f "$ATM_TEST_PLAN_CLOSED"; then
  echo '{"state":"CLOSED"}'
else
  echo '{"state":"OPEN"}'
fi ;;
*) exit 3 ;;
esac
`, 0o755)
	path := filepath.Join(dir, "plan.json")
	tickets := map[string]string{
		"plan_depends_heading": `{"issue":1}`,
		"hold_owner": `{"issue":1,"hold":"waiting","hold_owner":"someone-else"},` +
			`{"issue":2,"hold":true,"hold_owner":"javi"}`,
	}
	ticket := tickets[key]
	if ticket == "" {
		ticket = `{"issue":2}`
	}
	writeFixture(t, path, `{"version":1,"max_active":2,"tickets":[`+ticket+`]}`)
	bin := followUpsServer(t, top)
	followedRun(t, bin, top, 0, issueFile(t, issue))
	switch key {
	case "plan_depends_heading", "hold_owner":
		out := limitCommand(t, bin, top, 0, "axi", "plan", "--json", path)
		want := `"open":[1],"ready":[],"holds":[]`
		if key == "hold_owner" {
			want = `"open":[1,2],"ready":[],"holds":[1,2]`
			if screen := limitCommand(t, bin, top, 0, "axi", "plan", path); !strings.Contains(screen, "holds[2]: 1,2") {
				t.Fatalf("both owners should appear as held: %s", screen)
			}
		}
		if !strings.Contains(out, want) {
			t.Fatalf("want %s in plan: %s", want, out)
		}
	default:
		assertPlanFollowLimit(t, bin, top, path, key)
	}
}

func assertPlanFollowLimit(t *testing.T, bin, top, path, key string) {
	t.Helper()
	f := startFollow(t, bin, top, false, "axi", "plan", "--follow", path)
	line := readPlanLine(t, f)
	if !strings.Contains(line, `"ready":[2]`) {
		t.Fatalf("want issue 2 ready: %s", line)
	}
	start := time.Now()
	if key == "plan_remind" {
		if repeated := readPlanLine(t, f); repeated != line || time.Since(start) < 650*time.Millisecond {
			t.Fatalf("plan reminder after %s was %s, want the same status after 700ms", time.Since(start), repeated)
		}
	}
	writeFixture(t, os.Getenv("ATM_TEST_PLAN_CLOSED"), "closed")
	if closed := readPlanLine(t, f); closed != `{"event":"plan_closed"}` {
		t.Fatalf("want plan closure after the next poll, got %s", closed)
	}
	if key == "plan_poll" && time.Since(start) < 180*time.Millisecond {
		t.Fatalf("plan closure after %s, want a 250ms poll", time.Since(start))
	}
	f.exit(0)
}

func readPlanLine(t *testing.T, f *followed) string {
	t.Helper()
	select {
	case line, ok := <-f.lines:
		if !ok {
			t.Fatalf("plan ended unexpectedly: %s", f.errors())
		}
		return line
	case <-time.After(5 * time.Second):
		t.Fatalf("no plan update within five seconds: %s", f.errors())
		return ""
	}
}

func testInstalledLimits(t *testing.T) {
	bin, defaults := installSandboxTestATM(t)
	writeFixture(t, defaults, "limits:\n  helper_timeout: 1s\n  checks_timeout: 17s\n")
	h := holdOnFIFO(t)
	cfg := atmSet(limitsRepoConfig, "install", h.hold)
	top := repo(t, "local", cfg)
	stopServing(t, top)
	path := issueFile(t, issue)
	followedRun(t, bin, top, 2, path)
	label := lastRun(t, top, "failed")
	assertLimitReport(t, top, label, "helper_timeout", time.Second)
	assertLimitReport(t, top, label, "checks_timeout", 17*time.Second)
	commitBase(t, top, ".atm.yaml", limitsRepoConfig+"limits:\n  helper_timeout: 9s\n")
	followedRun(t, bin, top, 0, path)
	label = lastRun(t, top, "passed")
	assertLimitReport(t, top, label, "helper_timeout", 9*time.Second)
	assertLimitReport(t, top, label, "checks_timeout", 17*time.Second)
}

func testInvalidLimits(t *testing.T, bin string) {
	for _, c := range []struct{ yaml, key string }{
		{"agent_timeout: -1s", "agent_timeout"},
		{"history_runs: 0", "history_runs"},
		{"plan_poll: 0s", "plan_poll"},
		{"plan_depends_heading: ''", "plan_depends_heading"},
	} {
		t.Run(c.key, func(t *testing.T) {
			top := repo(t, "local", limitsRepoConfig+"limits:\n  "+c.yaml+"\n")
			f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
			f.exit(2)
			if err := f.errors(); !strings.Contains(err, "limits."+c.key) {
				t.Fatalf("want invalid limits.%s rejected, got %s", c.key, err)
			}
		})
	}
}

func testPreflightHelperLimit(t *testing.T, bin string) {
	h := holdOnFIFO(t)
	top := repo(t, "local", limitsRepoConfig+"limits:\n  helper_timeout: 1s\ncompile: '"+h.hold+"'\n")
	f := startFollow(t, bin, top, false, "run", "--follow", issueFile(t, issue))
	f.exit(2)
	if err := f.errors(); !strings.Contains(err, "preflight: compile") ||
		!strings.Contains(err, "limits.helper_timeout") {
		t.Fatalf("want compile timing out in preflight: %s", err)
	}
	for _, pids := range h.held(t) {
		dead(t, pids[0])
	}
}
