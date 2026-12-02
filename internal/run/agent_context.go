package run

import "cmp"

// agentContext is what the Agent step keeps of its worker's context once it ends, in its last event and in
// report.json: the tokens the worker's last model call used, its window, 0 when no harness says it, and how many
// times the harness compacted the conversation, 0 included. Only pi's compactions are counted: for another
// harness the field is absent.
type agentContext struct {
	Used        int  `json:"used"`
	Window      int  `json:"window"`
	Compactions *int `json:"compactions,omitempty"`
}

// newStream is the stream of a worker in clone with env, whose live events the step remembers the context of.
func (a agent) newStream(clone string, env []string) *stream {
	live := relative(clone, liveIn(clone))
	s := &stream{clone: clone, scratch: a.scratch, env: env, asked: askedOpenCodeModel(a.Model, a.args)}
	s.live = func(ev map[string]any) {
		s.remember(ev)
		live(ev)
	}
	return s
}

// remember keeps the context ev, a live event, says the worker's last model call used.
func (s *stream) remember(ev map[string]any) {
	if c, ok := ev["context"].(map[string]any); ok {
		used, _ := c["used"].(int)
		window, _ := c["window"].(int)
		s.last = &agentContext{Used: used, Window: window}
	}
}

// keepContext puts in ev the context of the worker's last model call. A step that returns its report to a worker
// runs a second call: its compactions add to the first's, and its context is the first's when it says none.
func (a agent) keepContext(s *stream, ev map[string]any) {
	prev, _ := ev["context"].(*agentContext)
	last := cmp.Or(s.last, prev)
	if last == nil {
		return
	}
	kept := &agentContext{Used: last.Used, Window: last.Window}
	if a.Harness == "pi" {
		n := s.compactions
		if prev != nil && prev.Compactions != nil {
			n += *prev.Compactions
		}
		kept.Compactions = &n
	}
	ev["context"] = kept
}
