package main

import (
	"bufio"
	"encoding/json"
	"os"
	"path/filepath"
	"strconv"
	"sync/atomic"
	"time"
)

// piRPC plays pi in RPC mode, as pi 1.5.2 does: its stdin's first line is the prompt command; each steer is
// answered as queued and kept until the worker's work ends, but one whose message is $FAKE_PI_REFUSE, which it
// refuses; each get_state is answered as idle, but while it compacts; it exits once its stdin closes.
type piRPC struct {
	steers            chan string
	closed, compacted chan struct{}
	compacting        atomic.Bool
}

var pi *piRPC

// piPrompt reads pi's prompt command and starts serving the rest of its stdin. With $FAKE_AGENT pi-prompt-fail,
// the prompt is refused, as pi refuses one it cannot send.
func piPrompt() (prompt string, line []byte) {
	in := bufio.NewReader(os.Stdin)
	line, _ = in.ReadBytes('\n')
	var c struct{ Type, Message string }
	_ = json.Unmarshal(line, &c)
	pi = &piRPC{steers: make(chan string, 16), closed: make(chan struct{}), compacted: make(chan struct{}, 1)}
	if os.Getenv("FAKE_AGENT") == "pi-prompt-fail" {
		emit(obj{"type": "response", "command": "prompt", "success": false, "error": "No API key for fake"})
	} else {
		emit(obj{"type": "response", "command": "prompt", "success": true})
	}
	go pi.serve(in)
	return c.Message, line
}

func (p *piRPC) serve(in *bufio.Reader) {
	defer close(p.closed)
	for {
		line, err := in.ReadBytes('\n')
		if err != nil {
			return
		}
		var c struct{ ID, Type, Message string }
		_ = json.Unmarshal(line, &c)
		switch c.Type {
		case "steer":
			if c.Message == os.Getenv("FAKE_PI_REFUSE") {
				emit(obj{"id": c.ID, "type": "response", "command": "steer", "success": false,
					"error": "steering is off"})
				continue
			}
			emit(obj{"id": c.ID, "type": "response", "command": "steer", "success": true})
			p.steers <- c.Message
		case "get_state":
			compacting := p.compacting.Swap(false)
			emit(obj{"id": c.ID, "type": "response", "command": "get_state", "success": true,
				"data": obj{"sessionId": "pi-rpc-session", "isStreaming": false, "isCompacting": compacting}})
			if overflow := os.Getenv("FAKE_AGENT") == "pi-overflow"; compacting {
				emit(obj{"type": "auto_compaction_end", "aborted": false, "willRetry": overflow,
					"result": obj{"summary": "the conversation so far", "firstKeptEntryId": "e1", "tokensBefore": 200000}})
				p.compacted <- struct{}{}
			}
		}
	}
}

// deliver waits for $FAKE_PI_STEERS steers and delivers each as a user message, after the worker's work and
// before its final message. $FAKE_PI_ANSWERS, a JSON array, has for each steer the content of the message of pi
// that follows it.
func (p *piRPC) deliver() {
	n, _ := strconv.Atoi(os.Getenv("FAKE_PI_STEERS"))
	var answers [][]obj
	_ = json.Unmarshal([]byte(os.Getenv("FAKE_PI_ANSWERS")), &answers)
	for i := range n {
		emit(obj{"type": "message_end", "message": obj{"role": "user",
			"content": []obj{{"type": "text", "text": <-p.steers}}}})
		if i < len(answers) {
			emit(obj{"type": "message_end", "message": obj{"role": "assistant", "stopReason": "toolUse",
				"content": answers[i]}})
		}
	}
}

// retry plays, with $FAKE_AGENT pi-retry, a model call that fails and that pi retries after its agent_end. With
// pi-overflow, the model call overflows its context: pi compacts, says so at the next get_state, ends the
// compaction to retry and, 100 ms later, goes on unless its stdin closed, which ends it.
func (p *piRPC) retry() {
	switch os.Getenv("FAKE_AGENT") {
	case "pi-overflow":
		p.compacting.Store(true)
		emit(obj{"type": "message_end", "message": obj{"role": "assistant", "stopReason": "error",
			"errorMessage": "prompt is too long"}})
		_, _ = os.Stdout.WriteString(`{"type":"agent_end","messages":[]}` + "\n" +
			`{"type":"auto_compaction_start","reason":"overflow"}` + "\n")
		<-p.compacted
		time.Sleep(100 * time.Millisecond)
		select {
		case <-p.closed:
			os.Exit(0)
		default:
		}
		emit(obj{"type": "agent_start"})
		return
	case "pi-retry":
	default:
		return
	}
	emit(obj{"type": "message_end", "message": obj{"role": "assistant", "stopReason": "error",
		"errorMessage": "The model is currently at capacity"}})
	_, _ = os.Stdout.WriteString(`{"type":"agent_end","messages":[]}` + "\n" +
		`{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"delayMs":0}` + "\n")
	emit(obj{"type": "agent_start"})
}

// end ends the agent's run and waits until ATM closes pi's stdin. With $FAKE_AGENT pi-compact, pi then compacts,
// as pi does past its threshold, says so at the next get_state, then ends the compaction and stays idle. A worker
// with $FAKE_PI_LINGER, a directory, then stays alive, as pi may for a moment: it says so in its file ready and
// ends once a line comes on its FIFO go.
func (p *piRPC) end(worker bool) {
	end := `{"type":"agent_end","messages":[]}` + "\n"
	switch os.Getenv("FAKE_AGENT") {
	case "pi-retry":
		end += `{"type":"auto_retry_end","success":true,"attempt":1}` + "\n"
	case "pi-compact":
		p.compacting.Store(true)
		end += `{"type":"auto_compaction_start","reason":"threshold"}` + "\n"
	}
	if os.Getenv("FAKE_AGENT") != "pi-prompt-fail" {
		_, _ = os.Stdout.WriteString(end)
	}
	<-p.closed
	if dir := os.Getenv("FAKE_PI_LINGER"); worker && dir != "" {
		_ = os.WriteFile(filepath.Join(dir, "ready"), nil, 0o600)
		_, _ = os.ReadFile(filepath.Join(dir, "go"))
	}
}
