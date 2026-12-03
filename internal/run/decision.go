package run

import (
	"encoding/json"
	"errors"
	"fmt"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"
)

// Decision keeps the finding and the launcher's answer in report.json. An empty answer is pending.
type Decision struct {
	Node    string    `json:"node"`
	Finding string    `json:"finding"`
	Answer  string    `json:"answer"`
	By      string    `json:"by"`
	At      time.Time `json:"at"`
}

type decisionAnswer struct {
	answer string
	by     string
	saved  chan error
}

type questionOptions struct {
	choices []string
	reply   chan decisionAnswer
}

func answerCommand(run string, answers []string) string {
	return "atm answer " + run + " " + strings.Join(answers, "|") + " --by <who>"
}

// ask parks the run with its stack and clone intact. Attached clients receive the question and may leave.
func (w *screen) ask(r *verdict, choices []string, timeout time.Duration) string {
	q := &questionOptions{choices, make(chan decisionAnswer, 1)}
	w.s.Lock()
	w.r.answer = q
	w.s.Unlock()
	r.Decisions = append(r.Decisions, Decision{Node: r.FailedNode, Finding: r.Reason})
	d := &r.Decisions[len(r.Decisions)-1]
	r.emit("decision", map[string]any{"state": "waiting", "run": w.r.Run,
		"finding": d.Finding, "choices": strings.Join(choices, ", "), "resumable": r.Resumable,
		"message": map[string]string{
			"checks": "Check", "agent": "Agent", "ponytail": "Ponytail", "delivery": "Delivery",
		}[r.FailedNode] + " failed: " + d.Finding +
			"\nAnswer: " + answerCommand(w.r.Run, choices)})
	if timeout > 0 {
		timer := time.AfterFunc(timeout, func() {
			w.s.Lock()
			defer w.s.Unlock()
			if w.r.answer == q {
				w.r.answer = nil
				q.reply <- decisionAnswer{answer: "stop", by: "answer timeout", saved: make(chan error, 1)}
			}
		})
		defer timer.Stop()
	}
	reply := <-q.reply
	d.Answer = reply.answer
	d.By, d.At = reply.by, time.Now().UTC()
	err := r.write()
	answer := "stop"
	if err == nil {
		answer = d.Answer
		r.emit("decision", map[string]any{"state": "answered", "answer": d.Answer, "finding": d.Finding,
			"by": d.By, "at": d.At, "node": d.Node,
			"message": "Answer: " + d.Answer})
	}
	reply.saved <- err
	return answer
}

// decision updates the background outcome before the question frame wakes an attached client.
func (r *bgRun) decision(line string) string {
	var ev struct {
		State, Finding, Message, Answer string
		Choices                         string
		Resumable                       bool
	}
	_ = json.Unmarshal([]byte(line), &ev)
	if ev.State == "waiting" {
		r.Outcome.Outcome = "waiting"
		r.Reason = ev.Finding
		r.NextStep = answerCommand(r.Run, strings.Split(ev.Choices, ", "))
		if ev.Resumable {
			r.NextStep += "; recovery: atm run --resume " + r.Run
		}
	} else {
		r.Outcome.Outcome, r.Ended = "running", time.Time{}
		if ev.Answer != "stop" {
			r.FailedNode, r.Reason = "", ""
		}
		r.NextStep = ""
	}
	return ev.Message
}

func (s *server) answerRun(label, answer, by string) error {
	by = strings.TrimSpace(by)
	if by == "" {
		return errors.New("--by is required: name who is answering")
	}
	r := s.find(label)
	s.Lock()
	if r == nil || r.answer == nil {
		s.Unlock()
		return fmt.Errorf("run %s is not waiting for an answer", label)
	}
	q := r.answer
	if !slices.Contains(q.choices, answer) {
		s.Unlock()
		return fmt.Errorf("answer must be one of: %s", strings.Join(q.choices, ", "))
	}
	r.answer = nil        // only one caller can consume this question
	r.Ended = time.Time{} // the continuation is active before another request can prune history
	s.Unlock()
	reply := decisionAnswer{answer: answer, by: by, saved: make(chan error)}
	q.reply <- reply
	return <-reply.saved
}

// Answer gives a waiting run its launcher's decision and waits until the answer is on disk.
func Answer(root, label, answer, by string) error {
	return call(root, request{Cmd: "answer", Run: label, Answer: answer, By: by}, nil, func(reply) {})
}

// afterCheck gives the worker exactly one turn with the finding, using its session when supported.
func (a agent) afterCheck(clone, text string, keep *resumePoint, finding string, attempt int) (map[string]any, error) {
	name := "worker-fix-" + strconv.Itoa(attempt)
	path := filepath.Join(a.dir, name+".jsonl")
	final := filepath.Join(a.dir, name+".final.md")
	ev := map[string]any{"log": path}
	skill, err := placeSkill(clone, a.Harness, "", "")
	if err == nil {
		_, err = a.reviewScratch("worker")
	}
	if err == nil {
		prompt := text + "\n\nThe launcher chose fix. Fix this failure in one turn:\n" + finding
		if replacement := a.texts["fix-brief-template"]; replacement != nil {
			prompt, err = renderBrief(replacement.Text, struct{ Title, Body, Failure string }{
				keep.Original.Title, keep.Original.Body, finding,
			})
			if err != nil {
				return ev, fmt.Errorf("--fix-brief-template: %w", err)
			}
		}
		argv, stdin, ok := a.resumeArgv(clone, skill, final, keep.Session, prompt)
		if keep.Session == "" || !ok {
			argv, stdin = a.argv(clone, skill, final, prompt)
		}
		var stream *stream
		var exit, cause string
		stream, exit, cause, err = a.exec(clone, path, argv, stdin, false)
		var invalid error
		invalid, err = a.reported(name, path, final, exit, cause, err, stream, testFile, ev)
		if invalid != nil {
			ev["report"], err = "missing", nil
			delete(ev, "exit")
			delete(ev, "tail")
		}
	}
	return ev, err
}

// checkDecision asks the launcher about the failure of the step that just ran, when it is one they answer, and
// returns their answer. A run the operator stopped asks nothing: it fails as stopped, and no step runs after.
func (a agent) checkDecision(r *verdict, fixes int) string {
	if runCtx(a.dir).Err() != nil {
		r.err, r.Reason = errStopped, errStopped.Error()
		return ""
	}
	q, ok := r.out.(*screen)
	hung := r.FailedNode == "agent" && strings.HasPrefix(r.Reason, "hung: ")
	if !ok || r.err == nil || !slices.Contains(a.decisions.AskableSteps, r.FailedNode) &&
		!errors.As(r.err, new(askError)) && !hung {
		return ""
	}
	choices := a.decisions.Answers
	if a.decisions.MaxFixRounds > 0 && fixes >= a.decisions.MaxFixRounds {
		choices = slices.DeleteFunc(slices.Clone(choices), func(answer string) bool { return answer == "fix" })
	}
	if len(choices) == 0 {
		return ""
	}
	r.resumable(a.dir, a.decisions.ResumableSteps)
	answer := q.ask(r, choices, a.decisions.AnswerTimeout)
	if answer != "stop" {
		r.err, r.FailedNode, r.Reason = nil, "", ""
		r.Resumable, r.ResumableUnit = false, 0
	}
	return answer
}

func (a agent) fixCheck(r *verdict, dir, text string, keep *resumePoint) (report map[string]any) {
	a.Agent, a.args, a.env = keep.Agent, keep.Args, keep.Env
	r.step("agent", func() (map[string]any, error) {
		ev, err := a.afterCheck(dir, text, keep, r.Decisions[len(r.Decisions)-1].Finding, len(r.Decisions))
		report, _ = ev["report"].(map[string]any)
		keep.worker(a, ev)
		return ev, err
	})
	return report
}
