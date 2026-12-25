use super::context::{Codex, Context};
use super::process::Steer;
use super::*;

#[derive(Default)]
pub(super) struct Stream {
    pub final_text: String,
    pub model: String,
    pub session: String,
    pub failure: String,
    pub reach: String,
    pub tail: Vec<String>,
    pub exit: String,
    pub cause: String,
    pub last: Value,
    pub stop: String,
    pub settled: bool,
    pub steer_n: u64,
    pub steers: Vec<Steer>,
    pub compactions: u64,
    pub codex: Codex,
    context: Context,
    prompt: String,
    retrying: bool,
    answering: bool,
    pending: String,
    thought: String,
    chunk: String,
    chunk_of: String,
    kept: guard::Kept,
}

type Live<'a> = dyn FnMut(Value) + 'a;
fn result(failed: bool) -> &'static str {
    if failed { "failed" } else { "passed" }
}
fn detail(v: &Value) -> &str {
    [
        "command",
        "file_path",
        "filePath",
        "path",
        "pattern",
        "skill",
        "url",
        "query",
    ]
    .iter()
    .find_map(|&k| v[k].as_str())
    .unwrap_or("")
    .split('\n')
    .next()
    .unwrap()
}
fn content(v: &Value) -> String {
    if let Some(t) = v.as_str() {
        return t.into();
    }
    arr(v).iter().map(|b| s(&b["text"])).collect()
}
fn tool(id: &str, name: &str, detail: &str, result: &str, output: &str) -> Value {
    let mut v = json!({"detail":detail,"id":id,"result":result,"tool":name});
    let summary = output.split('\n').next().unwrap().trim();
    if !summary.is_empty() {
        v["summary"] = json!(summary)
    }
    v
}
fn relative(input: &str, root: &str) -> String {
    if root.is_empty() {
        return input.to_owned();
    }
    let word = |c: char| c.is_alphanumeric() || "_-.\\/".contains(c);
    let mut out = String::new();
    let mut start = 0;
    while let Some(off) = input[start..].find(root) {
        let i = start + off;
        let end = i + root.len();
        let next = input[end..].chars().next();
        let slash = matches!(next, Some('/' | '\\'));
        out.push_str(&input[start..i]);
        start = end;
        if input[..i].chars().next_back().is_some_and(word) || (!slash && next.is_some_and(word)) {
            out.push_str(root)
        } else if i == 0 && slash {
            start += 1;
            if start == input.len() {
                out.push('.')
            }
        } else {
            out.push('.')
        }
    }
    out.push_str(&input[start..]);
    out
}
fn cursor_tool(e: &Value) -> Option<(&str, &Value)> {
    e["tool_call"]
        .as_object()?
        .iter()
        .find_map(|(k, v)| Some((k.strip_suffix("ToolCall")?, v)))
}
fn model(h: &str, e: &Value) -> String {
    match (h, s(&e["type"])) {
        ("claude" | "cursor", "system") if e["subtype"] == "init" => s(&e["model"]).into(),
        ("codex" | "opencode", _) => s(&e["model"]).into(),
        ("antigravity", _) if e["event"] == "init" => s(&e["init"]["model"]).into(),
        ("pi", "message_end") if e["message"]["role"] == "assistant" => {
            let m = s(&e["message"]["model"]);
            let p = s(&e["message"]["provider"]);
            if m.is_empty() || p.is_empty() {
                m.into()
            } else {
                format!("{p}/{m}")
            }
        }
        _ => String::new(),
    }
}
impl Stream {
    pub fn new(args: &[String], call: &Call, prompt: &str) -> Self {
        Self {
            context: Context::new(args, call),
            kept: guard::Kept::new(call),
            prompt: prompt.into(),
            ..Default::default()
        }
    }
    fn live(&mut self, mut ev: Value, live: &mut Live) {
        if self.answering && (ev.get("says").is_some() || ev.get("thinking").is_some()) {
            ev["answers"] = json!(true);
            self.answering = false;
        }
        live(ev)
    }
    fn flush(&mut self, report: bool, live: &mut Live) {
        let mut text = std::mem::take(&mut self.pending);
        if text.is_empty() {
            return;
        }
        if report
            && self.final_text.trim().ends_with(text.trim())
            && let Some((at, _)) = last_object(&text)
        {
            text = text[..at].trim().into()
        }
        if !text.is_empty() {
            self.live(json!({"says":text}), live)
        }
    }
    fn show(&mut self, mut ev: Value, call: &Call, live: &mut Live) {
        if let Some(text) = ev.get("says").and_then(Value::as_str) {
            let text = text.trim();
            if text.is_empty() {
                return;
            }
            self.flush(false, live);
            if last_object(text).is_some() {
                self.pending = text.into();
                return;
            }
            ev["says"] = json!(text)
        } else {
            self.flush(false, live);
        }
        if let Some(text) = ev.get("detail").and_then(Value::as_str) {
            ev["detail"] = json!(relative(text, shown(call.clone)));
        }
        self.live(ev, live)
    }
    fn end_chunk(&mut self, call: &Call, live: &mut Live) {
        let text = std::mem::take(&mut self.chunk);
        let of = std::mem::take(&mut self.chunk_of);
        if text.trim().is_empty() {
            return;
        }
        if of.starts_with("agent_message_chunk") {
            self.show(json!({"says":text}), call, live)
        }
        if of.starts_with("agent_thought_chunk") {
            self.show(json!({"thinking":text}), call, live)
        }
    }
    pub fn finish(&mut self, call: &Call, live: &mut Live) {
        self.end_chunk(call, live);
        self.flush(true, live)
    }
    pub fn observe(&mut self, call: &Call, e: &Value, live: &mut Live) {
        let h = call.harness;
        let ty = s(&e["type"]);
        if self.session.is_empty() {
            self.session = first(&[
                s(&e["session_id"]),
                s(&e["thread_id"]),
                if ty == "session" { s(&e["id"]) } else { "" },
            ])
            .into()
        }
        let was = self.model.is_empty();
        if was {
            self.model = model(h, e)
        }
        if self.reach.is_empty() && call.cfg["sandbox"]["write_allowed"].is_array() {
            self.reach = guard::check(call, e, cursor_tool(e), &mut self.kept)
        }
        match h {
            "hermes" => self.acp(call, e, live),
            "antigravity" => self.antigravity(call, e, live),
            _ => self.native(call, e, live),
        }
        if call.name != "hello"
            && let Some(ctx) = self.context.used(call, e, &self.model)
        {
            self.last = ctx;
            live(json!({"context":self.last}))
        }
        if was && !self.model.is_empty() {
            live(json!({"agent_model":self.model}))
        }
    }
    fn native(&mut self, call: &Call, e: &Value, live: &mut Live) {
        let h = call.harness;
        let ty = s(&e["type"]);
        let sub = s(&e["subtype"]);
        let msg = &e["message"];
        let part = &e["part"];
        let item = &e["item"];
        match (h, ty) {
            ("claude", "result") => self.final_text = s(&e["result"]).into(),
            ("opencode", "text") => self.final_text = s(&part["text"]).into(),
            ("pi", "message_end") | ("cursor", "assistant") if msg["role"] == "assistant" => {
                self.final_text = arr(&msg["content"])
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .map(|b| s(&b["text"]))
                    .collect::<Vec<_>>()
                    .join("\n");
                if h == "pi" {
                    match s(&msg["stopReason"]) {
                        "error" => self.failure = s(&msg["errorMessage"]).into(),
                        "stop" | "length" | "toolUse" => self.failure.clear(),
                        _ => {}
                    }
                }
            }
            ("cursor", "result") if e["is_error"] == true && self.failure.is_empty() => {
                self.failure = first(&[s(&e["result"]), "error result"]).into();
            }
            _ => {}
        }
        if !matches!(
            (h, ty),
            ("codex", "turn.completed") | ("pi", "agent_end" | "response")
        ) {
            self.flush(ty == "result" && matches!(h, "claude" | "cursor"), live)
        }
        let ev = match (h, ty) {
            ("claude", _) | ("pi", "message_end") | ("cursor", "assistant") => {
                for b in arr(&msg["content"]) {
                    let evt = match s(&b["type"]) {
                        "text" if ty == "assistant" || msg["role"] == "assistant" => {
                            json!({"says":s(&b["text"])})
                        }
                        "thinking" if !s(&b["thinking"]).trim().is_empty() => {
                            json!({"thinking":b["thinking"]})
                        }
                        "tool_use" | "toolCall" => tool(
                            s(&b["id"]),
                            s(&b["name"]),
                            detail(if b["type"] == "tool_use" {
                                &b["input"]
                            } else {
                                &b["arguments"]
                            }),
                            "running",
                            "",
                        ),
                        "tool_result" => tool(
                            s(&b["tool_use_id"]),
                            "",
                            "",
                            result(b["is_error"] == true),
                            &content(&b["content"]),
                        ),
                        _ => continue,
                    };
                    self.show(evt, call, live)
                }
                return;
            }
            ("pi", "tool_execution_start") => tool(
                s(&e["toolCallId"]),
                s(&e["toolName"]),
                detail(&e["args"]),
                "running",
                "",
            ),
            ("pi", "tool_execution_end") => tool(
                s(&e["toolCallId"]),
                s(&e["toolName"]),
                "",
                result(e["isError"] == true || e["result"]["isError"] == true),
                &content(&e["result"]["content"]),
            ),
            ("cursor", "thinking") if sub == "delta" => {
                self.thought.push_str(s(&e["text"]));
                return;
            }
            ("cursor", "thinking") if sub == "completed" => {
                let text = std::mem::take(&mut self.thought);
                if text.trim().is_empty() {
                    return;
                }
                json!({"thinking":text})
            }
            ("cursor", "tool_call") if matches!(sub, "started" | "completed") => {
                let Some((kind, t)) = cursor_tool(e) else {
                    return;
                };
                let ok = &t["result"]["success"];
                let fail = &t["result"]["failure"];
                let out = first(&[
                    s(&fail["stderr"]),
                    s(&fail["stdout"]),
                    s(&ok["stdout"]),
                    s(&ok["content"]),
                ]);
                tool(
                    s(&e["call_id"]),
                    kind,
                    detail(&t["args"]),
                    if sub == "started" {
                        "running"
                    } else {
                        result(ok.is_null())
                    },
                    out,
                )
            }
            ("codex", "item.completed") if item["type"] == "reasoning" => {
                json!({"thinking":s(&item["text"])})
            }
            ("codex", "item.completed") if item["type"] == "agent_message" => {
                json!({"says":s(&item["text"])})
            }
            ("codex", _) if item["type"] == "command_execution" => {
                let failed =
                    item["status"] == "failed" || item["exit_code"].as_i64().unwrap_or(0) != 0;
                let started = ty == "item.started";
                tool(
                    s(&item["id"]),
                    "shell",
                    s(&item["command"]),
                    if started { "running" } else { result(failed) },
                    if started {
                        ""
                    } else {
                        s(&item["aggregated_output"])
                    },
                )
            }
            ("opencode", "reasoning") => json!({"thinking":s(&part["text"])}),
            ("opencode", "text") => json!({"says":s(&part["text"])}),
            ("opencode", "tool_use") => {
                let state = &part["state"];
                let status = match s(&state["status"]) {
                    "completed" => "passed",
                    "error" => "failed",
                    _ => "running",
                };
                tool(
                    s(&part["callID"]),
                    s(&part["tool"]),
                    detail(&state["input"]),
                    status,
                    first(&[s(&state["output"]), s(&state["error"])]),
                )
            }
            _ => return,
        };
        self.show(ev, call, live)
    }
    fn acp(&mut self, call: &Call, e: &Value, live: &mut Live) {
        if e["method"] != "session/update" {
            return;
        }
        let u = &e["params"]["update"];
        let kind = s(&u["sessionUpdate"]);
        let of = format!("{kind} {}", s(&u["messageId"]));
        if !matches!(kind, "agent_message_chunk" | "agent_thought_chunk") || of != self.chunk_of {
            self.end_chunk(call, live);
            self.chunk_of = of;
        }
        let status = match s(&u["status"]) {
            "completed" => "passed",
            "failed" => "failed",
            _ => "running",
        };
        let text = s(&u["content"]["text"]);
        let id = s(&u["toolCallId"]);
        match kind {
            "agent_message_chunk" => {
                self.final_text.push_str(text);
                self.chunk.push_str(text);
            }
            "agent_thought_chunk" => self.chunk.push_str(text),
            "tool_call" => {
                self.final_text.clear();
                self.show(
                    tool(id, s(&u["kind"]), s(&u["title"]), status, ""),
                    call,
                    live,
                )
            }
            "tool_call_update" if status != "running" => {
                self.show(tool(id, "", "", status, ""), call, live)
            }
            _ => {}
        }
    }
    fn antigravity(&mut self, call: &Call, e: &Value, live: &mut Live) {
        let u = &e["step_update"];
        match s(&e["event"]) {
            "result" => {
                let r = &e["result"];
                self.final_text = s(&r["response"]).into();
                if r["status"] != "SUCCESS" {
                    self.failure =
                        first(&[s(&r["error"]), s(&r["status"]), "no result status"]).into()
                }
                self.finish(call, live)
            }
            "step_update" => {
                let id = u["step_index"].as_i64().unwrap_or(0).to_string();
                let of = format!("agent_message_chunk {id}");
                if u["step_type"] != "agent_response" || of != self.chunk_of {
                    self.end_chunk(call, live)
                }
                match s(&u["step_type"]) {
                    "agent_response" => {
                        self.chunk_of = of;
                        self.chunk.push_str(s(&u["text_delta"]));
                        if u["state"] == "DONE" {
                            self.end_chunk(call, live)
                        }
                    }
                    "tool" => {
                        let t = &u["tool_info"];
                        let err = &t["error"];
                        let status = if u["state"] == "DONE" {
                            result(!err.is_null())
                        } else {
                            "running"
                        };
                        let output = first(&[s(&err["message"]), s(&err["type"]), s(&t["output"])]);
                        self.show(
                            tool(&id, s(&u["tool_name"]), guard::agy_path(u), status, output),
                            call,
                            live,
                        )
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    pub fn reply(&mut self, call: &Call, e: &Value, live: &mut Live) -> Option<Value> {
        if call.harness == "pi" {
            return self.pi_reply(e, live);
        }
        let id = e.get("id")?;
        let mut reply = match s(&e["method"]) {
            "session/request_permission" => {
                json!({"id":id,"result":guard::permit(call,&e["params"])})
            }
            "" => {
                let n = id.as_u64().unwrap_or_default();
                if !e["error"].is_null() {
                    let method = match n {
                        1 => "initialize",
                        2 => "session/new",
                        3 => "session/prompt",
                        _ => "",
                    };
                    self.stop = format!("{method}: {}", s(&e["error"]["message"]));
                    return None;
                }
                match n {
                    1 => {
                        json!({"id":2,"method":"session/new","params":{"cwd":call.clone,"mcpServers":[]}})
                    }
                    2 => {
                        json!({"id":3,"method":"session/prompt","params":{"sessionId":s(&e["result"]["sessionId"]),"prompt":[{"type":"text","text":self.prompt}]}})
                    }
                    3 => {
                        self.stop = first(&[s(&e["result"]["stopReason"]), "no stopReason"]).into();
                        return None;
                    }
                    _ => return None,
                }
            }
            _ => json!({"id":id,"error":{"code":-32601,"message":"method not found"}}),
        };
        reply["jsonrpc"] = json!("2.0");
        Some(reply)
    }
    fn pi_reply(&mut self, e: &Value, live: &mut Live) -> Option<Value> {
        let ty = s(&e["type"]);
        if ty == "auto_compaction_end" && !e["result"].is_null() {
            self.compactions += 1
        }
        match ty {
            "auto_retry_start" => self.retrying = true,
            "auto_compaction_end" if e["willRetry"] == true => {}
            "auto_retry_end" | "agent_end" | "auto_compaction_end" => {
                if ty == "auto_retry_end" {
                    self.retrying = false
                }
                return Some(json!({"id":"atm-settled","type":"get_state"}));
            }
            "message_end" if e["message"]["role"] == "user" => {
                let text = content(&e["message"]["content"]);
                if let Some(i) = self.steers.iter().position(|w| w.message == text) {
                    let _ = self.steers.remove(i).done.send(Ok(()));
                    live(json!({"steer":text}));
                    self.answering = true;
                }
            }
            "response" => {
                let why = first(&[s(&e["error"]), "failed"]);
                match s(&e["command"]) {
                    "prompt" if e["success"] != true => {
                        self.failure = format!("prompt: {why}");
                        self.settled = true
                    }
                    "steer" if e["success"] != true => {
                        if let Some(i) = self.steers.iter().position(|w| e["id"] == w.id) {
                            let _ = self
                                .steers
                                .remove(i)
                                .done
                                .send(Err(format!("pi refused the message: {why}")));
                        }
                    }
                    _ if e["id"] == "atm-settled" => {
                        let data = &e["data"];
                        if self.session.is_empty() {
                            self.session = s(&data["sessionId"]).into()
                        }
                        self.settled = data["isStreaming"] != true
                            && data["isCompacting"] != true
                            && !self.retrying;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod screen;
