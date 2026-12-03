package run

import (
	"cmp"
	"encoding/json"
	"strconv"
)

// agyStep is one step_update of agy's stream.
type agyStep struct {
	Index int    `json:"step_index"`
	Type  string `json:"step_type"`
	State string
	Text  string `json:"text_delta"`
	Tool  string `json:"tool_name"`
	Info  struct {
		Parameters struct{ CommandLine, Path, TargetFile, AbsolutePath string }
		Output     string
		Error      *struct{ Type, Message string }
	} `json:"tool_info"`
}

func (s *stream) antigravity(line []byte) {
	var e struct {
		Event  string
		Init   struct{ Model string }
		Result struct{ Status, Response, Error string }
		Step   agyStep `json:"step_update"`
	}
	_ = json.Unmarshal(line, &e)
	switch e.Event {
	case "init":
		if s.model == "" {
			s.model = e.Init.Model
		}
	case "result":
		s.final = e.Result.Response
		if e.Result.Status != "SUCCESS" {
			s.failure = cmp.Or(e.Result.Error, e.Result.Status, "no result status")
		}
		s.show(s.chunkEnd())
		s.flush(true)
	case "step_update":
		u := e.Step
		id := strconv.Itoa(u.Index)
		of := "agent_message_chunk " + id
		if u.Type != "agent_response" || of != s.chunkOf {
			s.show(s.chunkEnd())
		}
		switch u.Type {
		case "agent_response":
			s.chunkOf = of
			s.chunk += u.Text
			if u.State == "DONE" {
				s.show(s.chunkEnd())
			}
		case "tool":
			s.agyTool(id, u)
		}
	}
}

// agyTool shows agy's tool call and checks where it reaches.
func (s *stream) agyTool(id string, u agyStep) {
	name := u.Tool
	file := cmp.Or(u.Info.Parameters.Path, u.Info.Parameters.TargetFile, u.Info.Parameters.AbsolutePath)
	c := use{tool: name, paths: []string{file}}
	if name == "run_command" {
		c.command = u.Info.Parameters.CommandLine
	}
	if s.restrictWrites {
		s.reach = cmp.Or(s.reach, outside([]use{c}, s.clone, s.scratch))
	}
	r, output := "running", u.Info.Output
	if u.State == "DONE" {
		r = result(u.Info.Error != nil)
	}
	if u.Info.Error != nil {
		output = cmp.Or(u.Info.Error.Message, u.Info.Error.Type, output)
	}
	s.show([]map[string]any{summed(toolCall(id, name,
		cmp.Or(c.command, file), r), output)})
}
