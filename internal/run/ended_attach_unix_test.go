//go:build unix

package run

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/x/ansi"
)

const endedGateNM = `#!/bin/sh
echo "$PWD $*" >>"$FAKE_NM/log"
case "$*" in
"axi status --run archived-gate"|"axi status")
	if [ -f "$FAKE_NM/absent" ]; then printf 'run: null\n'; exit 0; fi
	if [ "$*" = "axi status --run archived-gate" ]; then
		printf 'current_branch: main\n'
		sed '1s/^run:/other_branch_run:/' "$FAKE_NM/status"
	else
		cat "$FAKE_NM/status"
	fi ;;
"axi logs --step "*" --full --run archived-gate"|"axi logs --step "*" --full")
	printf 'log[2]{line}:\n  %s summary\n  %s details\n' "$4" "$4" ;;
*) exit 2 ;;
esac
`

// A real atm attach restores the whole ended run after its clone is removed, using only the saved report and
// no-mistakes' explicit run id. Its gate logs remain clickable and the same results also work without a terminal.
func TestRealAttachEndedRunWithoutClone(t *testing.T) {
	bin := builtATM(t)
	for _, mode := range []string{"completed", "missing run", "missing id", "missing output"} {
		t.Run(mode, func(t *testing.T) {
			top, reportPath, nm := endedAttachFixture(t, mode)
			a := &attached{t: t, chunks: make(chan string, 64), rows: 55}
			a.attach(bin, top, 120, 55, "ended-run")
			state := "passed"
			if mode != "completed" {
				state = "unknown"
			}
			s := a.drawn(func(s string) bool { return strings.Contains(s, "q close") && strings.Contains(s, state) })
			assertEndedAttachRows(t, s, state, true)
			if mode == "completed" {
				openEndedGateLogs(t, a)
			}
			a.key("q")
			a.exits()

			plain := exec.Command(bin, "attach", "ended-run")
			plain.Dir = top
			out, err := plain.CombinedOutput()
			if err != nil {
				t.Fatalf("plain attach: %v\n%s", err, out)
			}
			assertEndedAttachRows(t, string(out), state, false)
			if lines := strings.Split(strings.TrimSpace(string(out)), "\n"); len(lines) != 18 ||
				lines[16] != "RESULT  passed" || lines[17] != "report  "+reportPath {
				t.Fatalf("plain attach must print sixteen steps, RESULT and report path:\n%s", out)
			}
			assertEndedGateCalls(t, nm, filepath.Dir(reportPath), mode)
			if _, err := os.Stat(socket(top)); !os.IsNotExist(err) {
				t.Fatalf("reading an ended run must not need a daemon: %v", err)
			}
			t.Logf("ended screen after clone removal:\n%s\nplain attach:\n%s", s, out)
		})
	}
}

func TestRealAttachEndedRunReadsAGateOfAnotherBranch(t *testing.T) {
	bin := builtATM(t)
	top, _, _ := endedAttachFixture(t, "completed")
	a := &attached{t: t, chunks: make(chan string, 64), rows: 55}
	a.attach(bin, top, 95, 55, "ended-run")
	s := a.drawn(func(s string) bool { return strings.Contains(s, "q close") })
	assertEndedAttachRows(t, s, "passed", true)
	if strings.Contains(s, "unknown") {
		t.Fatalf("the gate shows an unknown step:\n%s", s)
	}
	a.key("q")
	a.exits()
	t.Logf("ended screen with a gate from another branch:\n%s", s)
}

func TestRealAttachEndedRunFitsNarrowScreen(t *testing.T) {
	bin := builtATM(t)
	for _, mode := range []string{"completed", "missing id"} {
		t.Run(mode, func(t *testing.T) {
			top, _, _ := endedAttachFixture(t, mode)
			a := &attached{t: t, chunks: make(chan string, 64), rows: 50}
			a.attach(bin, top, 60, 50, "ended-run")
			state := "passed"
			if mode != "completed" {
				state = "unknown"
			}
			s := a.drawn(func(s string) bool { return strings.Contains(s, "q close") })
			assertEndedAttachRows(t, s, state, true)
			a.key("q")
			a.exits()
		})
	}
}

func TestRealAttachEndedATMRunKeepsItsGateLive(t *testing.T) {
	bin := builtATM(t)
	nm, _, status, a := liveGateFixture(t, bin)
	writeFixture(t, filepath.Join(nm, "status"), string(status))
	a.exits()
}

// liveGateFixture opens the screen of a delivered run whose gate is running in its clone and waits until the
// screen polls it there. It returns the no-mistakes and clone directories, the gate's original status, and
// the screen, for the test to end the gate or remove the clone.
func liveGateFixture(t *testing.T, bin string) (nm, clone string, status []byte, a *attached) {
	t.Helper()
	top, reportPath, nm := endedAttachFixture(t, "completed")
	clone = t.TempDir()
	data, err := os.ReadFile(reportPath)
	if err != nil {
		t.Fatal(err)
	}
	var report obj
	if err := json.Unmarshal(data, &report); err != nil {
		t.Fatal(err)
	}
	reportNode(t, report, "clone")["clone"] = clone
	data, err = json.Marshal(report)
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, reportPath, string(data))
	status, err = os.ReadFile(filepath.Join(nm, "status"))
	if err != nil {
		t.Fatal(err)
	}
	live := strings.Replace(string(status), "status: completed", "status: running", 1)
	live = strings.Replace(live, "review,completed", "review,running", 1)
	writeFixture(t, filepath.Join(nm, "status"), live)
	a = &attached{t: t, chunks: make(chan string, 64), rows: 55}
	a.attach(bin, top, 120, 55, "ended-run")
	a.drawn(func(s string) bool { return strings.Contains(s, "review summary") && strings.Contains(s, "running") })
	until(t, "the ongoing gate is polled in its clone", func() bool {
		log, _ := os.ReadFile(filepath.Join(nm, "log"))
		return strings.Contains(string(log), clone+" axi status\n") &&
			strings.Contains(string(log), clone+" axi logs --step review --full\n")
	})
	return nm, clone, status, a
}

// The screen of a delivered run whose gate runs outlives its clone: once the clone directory is removed while
// the screen is open, the screen asks no-mistakes by the gate run's id from the run directory, shows the gate's
// real state, and quits when the gate ends, as it does with the clone in place. When the gate cannot be read by
// id either, no-mistakes having forgotten it, its steps show unknown and no clock counts, until the operator
// closes the screen.
func TestRealRunScreenOutlivesItsClone(t *testing.T) {
	bin := builtATM(t)
	nm, status, a, logBefore := outlivesCloneSetup(t, bin)
	writeFixture(t, filepath.Join(nm, "status"), string(status))
	a.exits()
	last := finalScreen(t, a)
	if !regexp.MustCompile(`│ ✓ review  2\.4 s +passed │`).MatchString(last) {
		t.Fatalf("the screen lost the state the gate ended in:\n%s", last)
	}
	if strings.Contains(last, "running") {
		t.Fatalf("a step keeps counting after the gate ended:\n%s", last)
	}
	assertAskedGateByID(t, nm, logBefore)

	// And when the gate cannot be read by id either, no-mistakes having forgotten it, its steps show unknown and
	// no clock counts, until the operator closes the screen.
	nm, _, a, logBefore = outlivesCloneSetup(t, bin)
	writeFixture(t, filepath.Join(nm, "absent"), "")
	a.drawn(func(s string) bool { return strings.Contains(s, "? review") && strings.Contains(s, "unknown") })
	a.key("q")
	a.exits()
	last = finalScreen(t, a)
	if strings.Contains(last, "running") {
		t.Fatalf("a step keeps counting after the gate cannot be read:\n%s", last)
	}
	assertAskedGateByID(t, nm, logBefore)
}

// outlivesCloneSetup is liveGateFixture with the clone removed, and the no-mistakes log as it stood before
// the removal, for asserting what the screen asked once the clone was gone.
func outlivesCloneSetup(t *testing.T, bin string) (nm string, status []byte, a *attached, logBefore []byte) {
	t.Helper()
	nm, clone, status, a := liveGateFixture(t, bin)
	logBefore, _ = os.ReadFile(filepath.Join(nm, "log"))
	if err := os.RemoveAll(clone); err != nil {
		t.Fatal(err)
	}
	return nm, status, a, logBefore
}

// finalScreen strips the last frame the screen drew after it left the alternate screen.
func finalScreen(t *testing.T, a *attached) string {
	t.Helper()
	_, final, _ := strings.Cut(a.raw.String(), "\x1b[?1049l")
	return ansi.Strip(final)
}

// assertAskedGateByID checks that, after the clone was removed, the screen asked no-mistakes by the gate run's id.
func assertAskedGateByID(t *testing.T, nm string, logBefore []byte) {
	t.Helper()
	log, _ := os.ReadFile(filepath.Join(nm, "log"))
	if !strings.Contains(string(log[len(logBefore):]), " axi status --run archived-gate\n") {
		t.Fatalf("after the clone was removed the screen did not ask no-mistakes by the gate run's id:\n%s", log)
	}
}

func TestRealAttachGateStepsNameTheirAgent(t *testing.T) {
	bin := builtATM(t)
	top, config, label := runWithGateAgents(t, bin)
	show := func() string {
		t.Helper()
		a := &attached{t: t, chunks: make(chan string, 64), rows: 55}
		a.attach(bin, top, 95, 55, label)
		s := a.drawn(func(s string) bool { return strings.Contains(s, "▸ ✓ push") && strings.Contains(s, "q close") })
		a.key("q")
		a.exits()
		return s
	}
	shown := show()
	for _, want := range []string{
		"▸ ✓ review · reviewer: claude opus high · fixer: codex gpt-5.4 xhigh",
		"▸ ✓ rebase · claude opus medium", "▸ ✓ test · claude opus medium",
		"▸ ✓ document · claude opus medium", "▸ ✓ lint · claude opus medium",
	} {
		if !strings.Contains(shown, want) {
			t.Errorf("Gate lacks %q:\n%s", want, shown)
		}
	}
	t.Logf("Gate with its original config:\n%s", shown)

	writeFixture(t, config, strings.ReplaceAll(gateAgentsYAML, "opus", "sonnet"))
	setGateConfigTime(t, config, gateAgentsStarted.Add(time.Second))
	shown = show()
	for _, name := range strings.Fields("review rebase test document lint") {
		if !strings.Contains(shown, "▸ ✓ "+name+" · config changed") {
			t.Errorf("Gate lacks the config change for %s:\n%s", name, shown)
		}
	}
	if strings.Contains(shown, "opus") || strings.Contains(shown, "sonnet") || strings.Contains(shown, "gpt-5.4") {
		t.Fatalf("Gate names a model after the config changed:\n%s", shown)
	}
	t.Logf("Gate after its config changed:\n%s", shown)

	for _, contents := range []string{"agent: [", "agent_config: {}"} {
		writeFixture(t, config, contents)
		setGateConfigTime(t, config, gateAgentsStarted.Add(-time.Second))
		if shown := show(); strings.Contains(shown, "▸ ✓ review · ") || strings.Contains(shown, "▸ ✓ test · ") {
			t.Fatalf("Gate names agents for config %q:\n%s", contents, shown)
		}
	}
}

const gateAgentsYAML = `agent: claude
agent_config:
  claude: {model: opus, effort: medium}
review_agents:
  reviewer: {agent: claude, model: opus, effort: high}
  fixer: {agent: codex, model: gpt-5.4, effort: xhigh}
`

// The timestamp in the no-mistakes run ID in gateAgentsStatus.
var gateAgentsStarted = time.Date(2026, 10, 20, 16, 2, 40, 532_000_000, time.UTC)

const gateAgentsStatus = `run:
  id: "01M5D0SWRMZ44NM79H2NNC3YZ8"
  status: completed
  steps[6]{step,status,findings,duration_ms}:
    rebase,completed,0,1200
    review,completed,0,1200
    test,completed,0,1200
    document,completed,0,1200
    lint,completed,0,1200
    push,completed,0,1200
`

const gateAgentsNM = `#!/bin/sh
case "$*" in
"axi run")
	touch "$FAKE_NM/launched"
	cat "$FAKE_NM/status" ;;
"axi status --run 01M5D0SWRMZ44NM79H2NNC3YZ8")
	test -f "$FAKE_NM/launched" && cat "$FAKE_NM/status" ;;
"axi logs --step "*" --full --run 01M5D0SWRMZ44NM79H2NNC3YZ8") exit 0 ;;
*) exit 2 ;;
esac
`

func runWithGateAgents(t *testing.T, bin string) (top, config, label string) {
	t.Helper()
	top = repo(t, t.TempDir(), atmSet(atmYAML, "delivery", "no-mistakes axi run"))
	top = gitT(t, top, "rev-parse", "--show-toplevel")
	config = filepath.Join(os.Getenv("HOME"), ".no-mistakes", "config.yaml")
	if err := os.MkdirAll(filepath.Dir(config), 0o700); err != nil {
		t.Fatal(err)
	}
	writeFixture(t, config, gateAgentsYAML)
	setGateConfigTime(t, config, gateAgentsStarted.Add(-time.Second))
	nm := t.TempDir()
	writeFixture(t, filepath.Join(nm, "status"), gateAgentsStatus)
	writeFixture(t, filepath.Join(nm, "no-mistakes"), gateAgentsNM, 0o755)
	t.Setenv("FAKE_NM", nm)
	t.Setenv("PATH", nm+string(os.PathListSeparator)+os.Getenv("PATH"))
	stopServing(t, top)
	cmd := exec.Command(bin, "run", "--follow", issueFile(t, issue))
	cmd.Dir = top
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("atm run: %v\n%s", err, out)
	}
	runs, err := RecordedRuns(top)
	if err != nil || len(runs) != 1 || runs[0].Outcome != "passed" {
		t.Fatalf("run did not deliver: %+v, %v", runs, err)
	}
	return top, config, runs[0].Run
}

func setGateConfigTime(t *testing.T, config string, at time.Time) {
	t.Helper()
	if err := os.Chtimes(config, at, at); err != nil {
		t.Fatal(err)
	}
}

func endedAttachFixture(t *testing.T, mode string) (top, reportPath, nm string) {
	t.Helper()
	top, nm = atmRepo(t), t.TempDir()
	dir := filepath.Join(top, ".atm", "runs", "ended-run")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	clone := t.TempDir()
	if err := os.RemoveAll(clone); err != nil {
		t.Fatal(err)
	}
	var nodes []obj
	for i, name := range []string{"issue", "clone", "contract", "agent", "checks", "ponytail", "delivery"} {
		nodes = append(nodes, obj{"name": name, "result": "passed", "duration_ms": i * 1100, "clone": clone})
	}
	data, err := json.Marshal(obj{"nodes": nodes})
	if err != nil {
		t.Fatal(err)
	}
	reportPath = filepath.Join(dir, "report.json")
	writeFixture(t, reportPath, string(data))
	data, err = json.Marshal(Outcome{Run: "ended-run", Outcome: "passed", Report: reportPath,
		Started: time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC), Ended: time.Date(2026, 1, 1, 0, 1, 0, 0, time.UTC)})
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, filepath.Join(top, ".atm", "runs.jsonl"),
		"{\"run\":\"other-run\",\"outcome\":\"failed\",\"ended\":\"2025-01-01T00:00:00Z\"}\n"+string(data)+"\n")
	if mode != "missing output" {
		output := "delivery finished without an id\n"
		if mode != "missing id" {
			output = "delivery output\nrun:\n  id: \"archived-gate\"\n  status: completed\n"
		}
		writeFixture(t, filepath.Join(dir, "delivery-output.txt"), output)
	}
	status := "run:\n  id: \"archived-gate\"\n  status: completed\n  steps[9]{step,status,findings,duration_ms}:\n"
	for i, name := range strings.Fields("intent rebase review test document lint push pr ci") {
		status += fmt.Sprintf("    %s,completed,0,%d\n", name, i*1200)
	}
	writeFixture(t, filepath.Join(nm, "status"), status)
	writeFixture(t, filepath.Join(nm, "no-mistakes"), endedGateNM, 0o755)
	if mode == "missing run" {
		writeFixture(t, filepath.Join(nm, "absent"), "")
	}
	t.Setenv("FAKE_NM", nm)
	t.Setenv("PATH", nm+string(os.PathListSeparator)+os.Getenv("PATH"))
	return top, reportPath, nm
}

func assertEndedAttachRows(t *testing.T, shown, gateState string, terminal bool) {
	t.Helper()
	for i, label := range []string{"Issue", "Clone", "Contract", "Agent", "Checks", "Slop detector", "Delivery"} {
		assertEndedAttachRow(t, shown, label, "passed", Human(time.Duration(i)*1100*time.Millisecond), terminal)
	}
	for i, name := range strings.Fields("intent rebase review test document lint push pr ci") {
		took := ""
		if gateState == "passed" {
			took = Human(time.Duration(i) * 1200 * time.Millisecond)
		}
		assertEndedAttachRow(t, shown, name, gateState, took, terminal)
	}
	if strings.Contains(shown, "pending") {
		t.Fatalf("an ended run must not invent pending steps:\n%s", shown)
	}
}

func assertEndedAttachRow(t *testing.T, shown, label, state, took string, terminal bool) {
	t.Helper()
	icon := map[string]string{"passed": "✓", "unknown": "?"}[state]
	pattern := regexp.QuoteMeta(icon+" "+label) + ` +` + regexp.QuoteMeta(took) + ` +` + state + ` │`
	if !terminal {
		if took == "" {
			took = "-"
		}
		pattern = `(?m)^` + regexp.QuoteMeta(strings.ToLower(label)+"  "+icon+"  "+took+"  "+state) + `$`
	}
	if !regexp.MustCompile(pattern).MatchString(shown) {
		t.Fatalf("ended attach lacks %s (%s, %s):\n%s", label, state, took, shown)
	}
}

func openEndedGateLogs(t *testing.T, a *attached) {
	t.Helper()
	for _, name := range strings.Fields("intent rebase review test document lint push pr ci") {
		s := a.drawn(func(s string) bool { return strings.Contains(s, "▸ ✓ "+name) })
		if strings.Contains(s, name+" details") {
			t.Fatalf("%s log starts unfolded:\n%s", name, s)
		}
		a.click(rowOf(s, "▸ ✓ "+name))
		s = a.drawn(func(s string) bool { return strings.Contains(s, name+" details") })
		a.click(rowOf(s, "▾ ✓ "+name))
		a.drawn(func(s string) bool { return !strings.Contains(s, name+" details") })
	}
}

func assertEndedGateCalls(t *testing.T, nm, dir, mode string) {
	t.Helper()
	log, err := os.ReadFile(filepath.Join(nm, "log"))
	if mode == "missing id" || mode == "missing output" {
		if !os.IsNotExist(err) {
			t.Fatalf("without an id attach must not guess another gate: %v\n%s", err, log)
		}
		return
	}
	want := dir + " axi status --run archived-gate\n"
	if mode == "completed" {
		for _, name := range strings.Fields("intent rebase review test document lint push pr ci") {
			want += dir + " axi logs --step " + name + " --full --run archived-gate\n"
		}
	}
	if err != nil || string(log) != want+want {
		t.Fatalf("terminal and plain attach must ask from the run directory by id: %v\n%s", err, log)
	}
}

func assertUnknownGatePipeline(t *testing.T, screen string) {
	t.Helper()
	delivery := regexp.MustCompile(`(?m)^│ \S+ Delivery\b`).FindStringIndex(screen)
	if delivery == nil {
		t.Fatalf("the screen lacks Delivery:\n%s", screen)
	}
	previous := delivery[0]
	for _, name := range strings.Fields("intent rebase review test document lint push pr ci") {
		rows := regexp.MustCompile(`(?m)^│ \? `+name+` +unknown │`).FindAllStringIndex(screen, -1)
		if len(rows) != 1 || rows[0][0] <= previous {
			t.Fatalf("the screen lacks one unknown %s row after the previous step:\n%s", name, screen)
		}
		previous = rows[0][0]
	}
}
