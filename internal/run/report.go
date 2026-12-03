package run

import (
	"bytes"
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/buildinfo"
	"github.com/thellmwhisperer/agentic-team-member/internal/config"
)

// verdict is report.json, written at every node's start and end: why the run stopped, then each node's result,
// each unit's result, the checks the slop detector re-ran and each command's result.
type verdict struct {
	FailedNode string         `json:"failed_node"`
	Reason     string         `json:"reason"`
	Agent      *AgentSettings `json:"agent,omitempty"`
	Limits     *config.Limits `json:"limits,omitempty"`
	Nodes      []*node        `json:"nodes"`
	Units      []unitResult   `json:"units"`
	Reproofs   []unitResult   `json:"reproofs"`
	Commands   []cmdResult    `json:"commands"`
	Decisions  []Decision     `json:"decisions,omitempty"`
	Flaky      []string       `json:"flaky,omitempty"`    // a red test row's finding that its second run passed
	HeadSHA    string         `json:"head_sha,omitempty"` // the delivered branch's
	Serve      string         `json:"serve,omitempty"`    // buildinfo.String() of the serve that wrote it
	path       string
	out        io.Writer // the log: each node's start and end, one JSON object a line
	err        error     // the failed node's
	at         string    // the node that runs
	row        string    // the row that runs inside it, whose command prints the output events

	SystemPromptFile   string `json:"system_prompt_file,omitempty"`
	SystemPromptSHA256 string `json:"system_prompt_sha256,omitempty"`

	checkCommands []cmdResult
	retried       bool // Checks gave its own red its one turn

	CloneCleanup []map[string]string `json:"clone_cleanup,omitempty"`

	// Resumable says atm run --resume picks the run up, from ResumableUnit's checks: it failed after its agent.
	Resumable     bool `json:"resumable"`
	ResumableUnit int  `json:"resumable_unit,omitempty"`
	saved         int  // the last unit whose agent's work is kept for atm run --resume, 0 for none
}

type node struct {
	Name       string  `json:"name"`
	ClonePath  string  `json:"clone,omitempty"`
	AgentModel *string `json:"agent_model,omitempty"`
	Result     string  `json:"result"`
	Exit       string  `json:"exit,omitempty"` // how its agent ended, when it failed after it ran
	Tail       *string `json:"tail,omitempty"` // checks.agent_tail_lines: the last lines that agent wrote
	span
	Kept          *bool          `json:"kept,omitempty"` // the ponytail decision, absent until it decides
	Reason        *string        `json:"reason,omitempty"`
	NetLines      *[2]int        `json:"net_lines,omitempty"`
	Findings      any            `json:"findings,omitempty"`
	RejectedFiles []rejectedFile `json:"rejected_files,omitzero"`
	Rows          []partResult   `json:"rows,omitempty"`
	Report        string         `json:"report,omitempty"`  // missing when the agent's report never came
	Context       *agentContext  `json:"context,omitempty"` // the agent's last model call's, as its last event says
}

type partResult struct {
	Name   string `json:"name"`
	Result string `json:"result"`
	span
}

type rejectedFile struct {
	Path   string `json:"path"`
	Reason string `json:"reason"`
}

// span is when a node, trial or command started, in UTC to the millisecond, and how long it took: "" and 0 when
// it never ran. StartedAt is also empty when the start time is unknown.
type span struct {
	StartedAt  string `json:"started_at,omitempty"`
	DurationMS int64  `json:"duration_ms"`
}

// timed runs fn and returns its span.
func timed(fn func()) span {
	start := time.Now()
	fn()
	return span{start.UTC().Format("2006-01-02T15:04:05.000Z07:00"), time.Since(start).Milliseconds()}
}

// unitResult records the unit, its base commit, reported test and check result.
type unitResult struct {
	Unit       int     `json:"unit"`
	AgentModel *string `json:"agent_model,omitempty"`
	Base       string  `json:"base"`
	TestFile   string  `json:"test_file"`
	Result     string  `json:"result"`
	span
	// ResumedFrom is the run whose agent's work the unit picked up, instead of a new agent call.
	ResumedFrom string `json:"resumed_from,omitempty"`
}

type cmdResult struct {
	Name    string `json:"name"`
	Command string `json:"command"`
	Result  string `json:"result"`
	Tail    string `json:"tail"` // the last checks.failure_tail_lines lines of its output
	span
}

// verdict starts the report with the effective requested agent, before its first node is emitted.
func (a agent) verdict(out io.Writer) *verdict {
	r := newVerdict(a.dir, out)
	r.Agent = &AgentSettings{Harness: a.Harness, Model: a.Model, Effort: a.Effort,
		HarnessArgs: append([]string{}, a.args...)}
	if a.systemPrompt != nil {
		r.SystemPromptFile, r.SystemPromptSHA256 = a.systemPrompt.File, a.systemPrompt.SHA256
	}
	return r
}

// newVerdict is the report of a run in its directory dir, every node not run yet.
func newVerdict(dir string, out io.Writer) *verdict {
	r := &verdict{path: filepath.Join(dir, "report.json"), out: out, Serve: buildinfo.String()}
	for _, name := range []string{"issue", "clone", "contract", "agent", "checks", "ponytail", "delivery"} {
		r.Nodes = append(r.Nodes, &node{Name: name, Result: "not run"})
	}
	for _, name := range []string{"agent", "ponytail"} {
		r.node(name).AgentModel = new(string)
	}
	return r
}

func (r *verdict) node(name string) *node {
	for _, n := range r.Nodes {
		if n.Name == name {
			return n
		}
	}
	panic("no node " + name)
}

// step writes name's start event, runs fn, and writes its end event with fn's fields, its error if any, and
// its duration; fn's "commands" go to the report. After a failed node, it does nothing: name is not run.
func (r *verdict) step(name string, fn func() (map[string]any, error)) {
	if r.err != nil {
		return
	}
	n := r.node(name)
	if n.AgentModel != nil {
		n.AgentModel = new(string)
	}
	n.Result, r.at = "running", name
	start := time.Now()
	n.StartedAt = start.UTC().Format("2006-01-02T15:04:05.000Z07:00")
	r.emit(name, map[string]any{"state": "started"})
	ev, err := fn()
	n.DurationMS = time.Since(start).Milliseconds()
	if ev == nil {
		ev = map[string]any{}
	}
	cmds, _ := ev["commands"].([]cmdResult)
	r.Commands = append(r.Commands, cmds...)
	if name == "checks" {
		r.checkCommands = cmds
		for _, cmd := range cmds {
			if cmd.Name == "e2e" {
				n.Rows = append(n.Rows, partResult{Name: cmd.Name, Result: cmd.Result, span: cmd.span})
			}
		}
	}
	n.Exit, _ = ev["exit"].(string)
	n.Context, _ = ev["context"].(*agentContext)
	if model, ok := ev["agent_model"].(string); ok {
		n.AgentModel = &model
	}
	if tail, ok := ev["tail"].(string); ok {
		n.Tail = &tail
	}
	if name == "ponytail" {
		if kept, ok := ev["kept"].(bool); ok {
			reason, _ := ev["reason"].(string)
			n.Kept, n.Reason = &kept, &reason
		}
		if lines, ok := ev["net_lines"].([2]int); ok {
			n.NetLines = &lines
		}
		n.RejectedFiles, _ = ev["rejected_files"].([]rejectedFile)
		report, _ := ev["report"].(map[string]any)
		n.Findings = report["findings"]
	}
	n.Result = outcome(err)
	ev["state"], ev["duration_ms"] = n.Result, n.DurationMS
	if err != nil {
		ev["error"], r.FailedNode, r.Reason, r.err = err.Error(), name, err.Error(), err
	}
	r.emit(name, ev)
}

func (r *verdict) emit(name string, ev map[string]any) {
	if name == "issue" && ev["state"] == "started" {
		ev["agent"] = r.Agent
	}
	ev["ts"], ev["step"] = time.Now().UTC().Format(time.RFC3339Nano), name
	b, _ := json.Marshal(ev)
	_ = r.write() // persist the question before its event lets the launcher read the report
	_, _ = r.out.Write(append(b, '\n'))
}

// eventSink is a log a screen reads: it takes the live events inside a node too, which the log leaves out.
type eventSink interface{ watch(ev []byte) }

// live hands ev, an event inside the node that runs, to the screen that watches the log, if one does. Output
// from a command row names that row; delivery command output names delivery.
func (r *verdict) live(ev map[string]any) {
	name, _ := ev["check"].(string)
	if _, out := ev["output"]; out && r.at == "delivery" {
		ev["check"] = "delivery"
	} else if out && r.row != "" {
		ev["check"] = r.row
	} else if name != "" {
		r.row = ""
		if ev["state"] == "started" {
			r.row = name
		}
	}
	if r.at == "delivery" && name != "" {
		switch name {
		case "commit", "command":
		default:
			return
		}
		n := r.node("delivery")
		if ev["state"] == "started" {
			n.Rows = append(n.Rows, partResult{Name: name, Result: "running",
				span: span{StartedAt: time.Now().UTC().Format("2006-01-02T15:04:05.000Z07:00")}})
		} else {
			for j := len(n.Rows) - 1; j >= 0; j-- {
				if n.Rows[j].Name == name && n.Rows[j].Result == "running" {
					n.Rows[j].Result, _ = ev["state"].(string)
					n.Rows[j].DurationMS, _ = ev["duration_ms"].(int64)
					break
				}
			}
		}
		_ = r.write()
	}
	if w, ok := r.out.(eventSink); ok {
		ev["ts"], ev["step"] = time.Now().UTC().Format(time.RFC3339Nano), r.at
		b, _ := json.Marshal(ev)
		w.watch(b)
	}
}

// byClone is each run's verdict by its clone, which every node from clone on runs in. ponytail: what runs in a
// clone finds its run's screen by it; the verdict down every call is the upgrade.
var byClone sync.Map

// liveIn is the live events of the run in clone dir, none when no run is there.
func liveIn(dir string) func(map[string]any) {
	if r, ok := byClone.Load(dir); ok {
		return r.(*verdict).live
	}
	return func(map[string]any) {}
}

// lineWriter hands fn each line written to it, without its newline; flush hands it what is left.
type lineWriter struct {
	fn  func(string)
	buf []byte
}

func (w *lineWriter) Write(p []byte) (int, error) {
	w.buf = append(w.buf, p...)
	for {
		i := bytes.IndexByte(w.buf, '\n')
		if i < 0 {
			return len(p), nil
		}
		line := string(bytes.TrimSuffix(w.buf[:i], []byte("\r")))
		w.buf = w.buf[i+1:]
		w.fn(line)
	}
}

func (w *lineWriter) flush() {
	if len(w.buf) > 0 {
		w.fn(string(w.buf))
		w.buf = nil
	}
}

func (r *verdict) write() error {
	b, err := json.MarshalIndent(r, "", "  ")
	if err == nil {
		err = os.MkdirAll(filepath.Dir(r.path), 0o755)
	}
	if err == nil {
		err = os.WriteFile(r.path, append(b, '\n'), 0o644)
	}
	return err
}

// finish writes report.json a last time and the summary to summary, and gives err, the run's, its exit code.
func (r *verdict) finish(err error, summary io.Writer) error {
	err = errors.Join(err, r.write())
	r.print(summary)
	if r.FailedNode != "" {
		return exitError{cmp.Or(codes[r.FailedNode], 2), err}
	}
	return err
}

// print writes the summary to w: each node, how it ended and its duration, then the result.
func (r *verdict) print(w io.Writer) {
	for _, n := range r.Nodes {
		if n.Name == "ponytail" && n.Result == "skipped" {
			continue
		}
		mark, how := map[string]string{"passed": "✓", "failed": "✗"}[n.Result], n.Result
		if mark != "" {
			how = Human(time.Duration(n.DurationMS) * time.Millisecond)
		}
		_, _ = fmt.Fprintf(w, "%-9s %s %s\n", n.Name, cmp.Or(mark, "–"), how)
	}
	result := "PASS"
	if r.FailedNode != "" {
		why, _, _ := strings.Cut(r.Reason, "\n")
		result = fmt.Sprintf("FAIL at %s: %s", r.FailedNode, why)
	}
	_, _ = fmt.Fprintf(w, "RESULT  %s\nreport  %s\n", result, r.path)
}

func outcome(err error) string {
	if err != nil {
		return "failed"
	}
	return "passed"
}

// Human is d as ATM prints every time: 0.9 s, 4 min 28 s, 1 h 02 min.
func Human(d time.Duration) string {
	switch {
	case d < time.Minute:
		return fmt.Sprintf("%.1f s", d.Truncate(100*time.Millisecond).Seconds())
	case d < time.Hour:
		return fmt.Sprintf("%d min %02d s", int(d.Minutes()), int(d.Seconds())%60)
	}
	return fmt.Sprintf("%d h %02d min", int(d.Hours()), int(d.Minutes())%60)
}

// exitError is a run's error with the exit code its failed node means.
type exitError struct {
	code int
	err  error
}

func (e exitError) Error() string { return e.err.Error() }
func (e exitError) Unwrap() error { return e.err }

// codes is the exit code of a failed node: 1 a unit failed, 4 Delivery failed, 2 any other.
var codes = map[string]int{"agent": 1, "checks": 1, "delivery": 4}

// ExitCode is atm's exit code for Run's error: 0 none, the failed node's code, or 2 when the run never started.
func ExitCode(err error) int {
	var e exitError
	switch {
	case err == nil:
		return 0
	case errors.As(err, &e):
		return e.code
	}
	return 2
}
