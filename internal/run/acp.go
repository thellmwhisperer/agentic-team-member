package run

import (
	"cmp"
	"encoding/json"
	"io"
	"os/exec"
	"path/filepath"
	"strings"

	"github.com/thellmwhisperer/agentic-team-member/internal/config"
)

// acpUpdate is an ACP session/update's update, and the tool call a permission request names.
type acpUpdate struct {
	SessionUpdate, MessageID, ToolCallID, Kind, Title, Status string
	Content                                                   json.RawMessage // a chunk's block, a tool call's list
	Locations                                                 []struct{ Path string }
	RawInput                                                  json.RawMessage
}

// acp is what one line of an ACP agent tells the screen: its thought and message chunks joined by message, one
// line each, and its tool calls by toolCallId, named by kind with their title. The final message is the message
// chunks after the last tool call.
func (s *stream) acp(line []byte) (evs []map[string]any) {
	var m struct {
		Method string
		Params struct{ Update acpUpdate }
	}
	if json.Unmarshal(line, &m) != nil || m.Method != "session/update" {
		return nil
	}
	u := m.Params.Update
	var text struct{ Text string }
	_ = json.Unmarshal(u.Content, &text)
	chunk := u.SessionUpdate == "agent_thought_chunk" || u.SessionUpdate == "agent_message_chunk"
	if of := u.SessionUpdate + " " + u.MessageID; !chunk || of != s.chunkOf {
		evs, s.chunkOf = s.chunkEnd(), of
	}
	if s.restrictWrites {
		s.reach = cmp.Or(s.reach, outside(u.calls(), s.clone, s.scratch))
	}
	r := map[string]string{"completed": "passed", "failed": "failed"}[u.Status]
	switch u.SessionUpdate {
	case "agent_message_chunk":
		s.final += text.Text
		s.chunk += text.Text
	case "agent_thought_chunk":
		s.chunk += text.Text
	case "tool_call":
		s.final = ""
		evs = append(evs, toolCall(u.ToolCallID, u.Kind, u.Title, cmp.Or(r, "running")))
	case "tool_call_update":
		if r != "" {
			evs = append(evs, toolCall(u.ToolCallID, "", "", r))
		}
	}
	return evs
}

// chunkEnd is the chunks joined since the last, as one thought or message.
func (s *stream) chunkEnd() []map[string]any {
	text, of := s.chunk, s.chunkOf
	s.chunk, s.chunkOf = "", ""
	switch {
	case strings.HasPrefix(of, "agent_message_chunk"):
		return says(text)
	case strings.HasPrefix(of, "agent_thought_chunk") && strings.TrimSpace(text) != "":
		return []map[string]any{{"thinking": text}}
	}
	return nil
}

// calls is u's tool call as the reach check reads it: its rawInput, its locations and each of its commands.
func (u acpUpdate) calls() []use {
	cs := []use{toolUse(u.Kind, u.RawInput)}
	for _, l := range u.Locations {
		cs = append(cs, use{tool: u.Kind, paths: []string{l.Path}})
	}
	for _, c := range u.commands() {
		cs = append(cs, use{tool: u.Kind, command: c})
	}
	return cs
}

// commands is u's rawInput command and each command in its content, which hermes shows as "$ <command>".
func (u acpUpdate) commands() (cs []string) {
	var in struct{ Command string }
	_ = json.Unmarshal(u.RawInput, &in)
	var content []struct{ Content struct{ Type, Text string } }
	_ = json.Unmarshal(u.Content, &content)
	for _, c := range content {
		if command, ok := strings.CutPrefix(c.Content.Text, "$ "); ok && c.Content.Type == "text" {
			cs = append(cs, command)
		}
	}
	if in.Command != "" {
		cs = append(cs, in.Command)
	}
	return cs
}

// answer is what ATM writes back to one line of an ACP agent, nil for nothing: the conversation's next call once
// the agent replies to one, the answer to a permission request, method not found to any other request. A
// failed call or the prompt's reply ends the conversation, stop its stopReason or the call and its error.
func (s *stream) answer(line []byte) []byte {
	var m struct {
		ID     json.RawMessage
		Method string
		Params json.RawMessage
		Result struct{ SessionID, StopReason string }
		Error  *struct{ Message string }
	}
	if json.Unmarshal(line, &m) != nil || m.ID == nil {
		return nil
	}
	switch id := string(m.ID); {
	case m.Method == "session/request_permission":
		return jsonLine(map[string]any{"id": m.ID, "result": s.permit(m.Params)})
	case m.Method != "":
		return jsonLine(map[string]any{"id": m.ID, "error": map[string]any{"code": -32601, "message": "method not found"}})
	case m.Error != nil:
		s.stop = map[string]string{"1": "initialize", "2": "session/new", "3": "session/prompt"}[id] + ": " +
			m.Error.Message
	case id == "1":
		return jsonLine(map[string]any{"id": 2, "method": "session/new",
			"params": map[string]any{"cwd": s.clone, "mcpServers": []any{}}})
	case id == "2":
		return jsonLine(map[string]any{"id": 3, "method": "session/prompt", "params": map[string]any{
			"sessionId": m.Result.SessionID, "prompt": []any{map[string]any{"type": "text", "text": s.prompt}}}})
	case id == "3":
		s.stop = cmp.Or(m.Result.StopReason, "no stopReason")
	}
	return nil
}

// talk makes cmd's stdin ATM's ACP conversation when harness is an ACP agent, prompt its prompt, and opens it
// with initialize: protocol version 1, and neither fs nor terminal for the agent.
// For pi, in RPC mode, it opens it with prompt as its prompt command.
func (s *stream) talk(cmd *exec.Cmd, log io.Writer, harness, prompt string) (err error) {
	_, acp := config.ACP[harness]
	if !acp && harness != "pi" {
		return nil
	}
	cmd.Stdin, s.log = nil, log
	s.rpc, err = cmd.StdinPipe() // the pipe holds it until the agent starts
	switch {
	case err == nil && !acp: // a brief longer than the pipe waits for pi to read it; nothing else is written before it
		line := piLine(map[string]any{"type": "prompt", "message": prompt})
		s.mu.Lock()
		go func() {
			defer s.mu.Unlock()
			s.say(cmd, log, line)
		}()
	case err == nil:
		s.prompt = prompt
		s.say(cmd, log, jsonLine(map[string]any{"id": 1, "method": "initialize",
			"params": map[string]any{"protocolVersion": 1, "clientCapabilities": map[string]any{}}}))
	}
	return err
}

// say writes msg, if any, to the agent cmd runs, and to log; once the conversation ends, ATM stops the ACP agent
// and closes pi's stdin, which ends it.
func (s *stream) say(cmd *exec.Cmd, log io.Writer, msg []byte) {
	if msg != nil {
		_, _ = s.rpc.Write(msg) // a dead agent's failure is its own
		_, _ = log.Write(msg)
	}
	if s.stop != "" || s.settled {
		_ = s.rpc.Close()
		s.rpc = nil
	}
	if s.stop != "" {
		_ = cmd.Cancel()
	}
}

// acpEnded is how an ACP agent ended, from how its process did: at its prompt's reply, which ATM stopped it at,
// end_turn passes and any other stopReason or failed call fails; without one, even exit code 0 fails.
func (s *stream) acpEnded(exit, cause string, err error) (*stream, string, string, error) {
	switch {
	case s.stop != "":
		return s, s.stop, map[bool]string{false: s.stop}[s.stop == "end_turn"], nil
	case s.prompt != "" && cause == "" && exit != "":
		cause = exit + "; the agent never replied to its prompt"
	}
	return s, exit, cause, err
}

func jsonLine(m map[string]any) []byte {
	m["jsonrpc"] = "2.0"
	b, _ := json.Marshal(m)
	return append(b, '\n')
}

// permit selects the first option of the configured kind, or checks the write policy when set to by_path.
func (s *stream) permit(params json.RawMessage) map[string]any {
	var p struct {
		ToolCall acpUpdate
		Options  []struct{ OptionID, Kind string }
	}
	_ = json.Unmarshal(params, &p)
	kind := s.acpPermissions
	if kind == "" || kind == "by_path" {
		inside := p.ToolCall.inside(s.clone, s.scratch, s.restrictWrites)
		kind = map[bool]string{true: "allow_once", false: "reject_once"}[inside]
	}
	for _, o := range p.Options {
		if o.Kind == kind {
			return map[string]any{"outcome": map[string]any{"outcome": "selected", "optionId": o.OptionID}}
		}
	}
	return map[string]any{"outcome": map[string]any{"outcome": "cancelled"}}
}

// inside applies the clone and scratch boundary to paths and command destinations unless writes are unrestricted.
func (u acpUpdate) inside(clone, scratch string, restrictWrites bool) bool {
	if !restrictWrites && changesFile(u.Kind) {
		return true
	}
	for _, p := range u.paths() {
		if !filepath.IsAbs(p) {
			p = filepath.Join(clone, p)
		}
		p = filepath.Clean(p)
		if scratch != "" && (p == scratch || strings.HasPrefix(p, scratch+string(filepath.Separator))) {
			continue
		}
		rel, err := filepath.Rel(clone, p)
		if err != nil || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
			return false
		}
	}
	var cs []use
	for _, c := range u.commands() {
		cs = append(cs, use{tool: u.Kind, command: c})
	}
	return !restrictWrites || outside(cs, clone, scratch) == ""
}

// paths is u's locations and every value of a rawInput key naming a path, as path, file_path or cwd.
func (u acpUpdate) paths() (ps []string) {
	for _, l := range u.Locations {
		ps = append(ps, l.Path)
	}
	var in map[string]any
	_ = json.Unmarshal(u.RawInput, &in)
	for k, v := range in {
		if !strings.Contains(strings.ToLower(k), "path") && k != "cwd" {
			continue
		}
		vs, _ := v.([]any)
		for _, v := range append(vs, v) {
			if p, ok := v.(string); ok {
				ps = append(ps, p)
			}
		}
	}
	return ps
}

// withSkill is brief with skill in it, for an ACP agent, which has no skill directory: the installed acp-skill
// template ends it.
func (a agent) withSkill(brief, skill string) (string, error) {
	data := struct{ Name, Text string }{skill, a.installedText(skill + "-skill")}
	text, err := renderBrief(a.installed["acp-skill"], data)
	return brief + text, err
}
