// The same rows back a replay, a live screen and plain "attach" output.
use super::*;
use std::collections::HashSet;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Default, Clone)]
pub(super) struct Row {
    pub step: String,
    pub label: String,
    pub state: String,
    pub note: String,
    pub by: String,
    pub model: String,
    pub context: Value,
    pub child: bool,
    pub elapsed: Option<u64>,
    pub started: Option<i64>,
}

impl Row {
    pub fn new(step: &str, label: &str) -> Self {
        Self {
            step: step.into(),
            label: label.into(),
            state: "pending".into(),
            ..Self::default()
        }
    }

    pub fn duration(&self, now: i64) -> u64 {
        if self.state == "running"
            && let Some(start) = self.started
        {
            return (now - start).max(0) as u64;
        }
        self.elapsed.unwrap_or(0)
    }
}

pub(super) fn human(ms: u64) -> String {
    crate::human(Duration::from_millis(ms))
}
pub(super) fn now_ms() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

fn duration(node: &Value) -> Option<u64> {
    node["duration_ms"]
        .as_u64()
        .filter(|d| *d <= i64::MAX as u64 / 1_000_000)
}

impl Model {
    pub fn new(label: String, size: (u16, u16)) -> Self {
        let rows = [
            ("issue", "Issue"),
            ("clone", "Clone"),
            ("contract", "Contract"),
            ("agent", "Agent"),
            ("checks", "Checks"),
            ("ponytail", "Slop detector"),
            ("delivery", "Delivery"),
        ]
        .iter()
        .map(|(k, v)| Row::new(k, v))
        .collect();
        Self {
            rows,
            state: "waiting".into(),
            label,
            size,
            now: now_ms(),
            ..Self::default()
        }
    }

    pub fn current(&self, step: &str) -> Option<usize> {
        self.rows.iter().rposition(|r| r.step == step && !r.child)
    }

    pub fn row(&self, step: &str) -> Option<&Row> {
        self.current(step).map(|i| &self.rows[i])
    }

    pub fn command(&self, step: &str, check: &str) -> Option<&Row> {
        self.rows
            .iter()
            .find(|r| r.child && r.step == step && r.label == check)
            .or_else(|| self.row(step))
    }

    fn child(&mut self, i: usize, label: &str) -> &mut Row {
        let mut index = i + 1;
        while self.rows.get(index).is_some_and(|r| r.child) {
            if self.rows[index].label == label {
                return &mut self.rows[index];
            }
            index += 1;
        }
        let mut row = Row::new(&self.rows[i].step, label);
        row.child = true;
        self.rows.insert(index, row);
        &mut self.rows[index]
    }

    pub fn running(&self) -> Option<&Row> {
        self.rows.iter().find(|r| !r.child && r.state == "running")
    }

    pub fn agent_runs(&self) -> bool {
        self.rows.iter().any(|r| {
            !r.child && matches!(r.step.as_str(), "agent" | "ponytail") && r.state == "running"
        })
    }

    pub fn agent_visible(&self) -> bool {
        self.agent_runs()
            || (self.findings.is_empty()
                && self.agent.last().is_some_and(|v| v["report"].is_object()))
    }

    pub fn agent_label(&self, model: &str) -> String {
        let a = &self.settings;
        if a.is_null() {
            return String::new();
        }
        let model = if !model.is_empty() {
            model
        } else if s(a, "model").is_empty() {
            "default"
        } else {
            s(a, "model")
        };
        let mut label = format!(" · {} {model}", s(a, "harness"));
        if !s(a, "effort").is_empty() {
            label += &format!(" · {}", s(a, "effort"));
        }
        label
    }

    pub fn show_findings(&self) -> bool {
        self.done && self.outcome["outcome"] == "failed" && !s(&self.outcome, "reason").is_empty()
            || self.findings.iter().any(|f| f.1 == "Decision")
    }

    fn fail_ref(&self, i: usize) -> String {
        let label = self.rows[i].label.clone();
        if let Some(child) = self.rows[i + 1..]
            .iter()
            .take_while(|r| r.child)
            .find(|r| r.state == "failed")
        {
            return format!("{label} · {}", child.label);
        }
        label
    }

    fn approve(&mut self, who: &str) {
        if let Some(i) = self.current("checks")
            && self.rows[i].state == "failed"
        {
            let name = self.fail_ref(i);
            self.findings.retain(|f| !(f.0 == "error" && f.1 == name));
            self.rows[i].by = format!("by {who}");
        }
        for r in self
            .rows
            .iter_mut()
            .filter(|r| r.step == "checks" && r.state == "failed")
        {
            r.state = "approved".into();
        }
    }

    fn decision(&mut self, e: &Value) {
        self.findings.retain(|f| f.1 != "Decision");
        if e["state"] == "answered" && e["answer"] == "approve" && e["node"] == "checks" {
            self.approve(s(e, "by"));
        }
        if e["state"] == "waiting" {
            let mut msg = s(e, "message").split('\n');
            let mut text = msg.next().unwrap_or_default().to_owned();
            if let Some(last) = msg.next_back() {
                text.push('\n');
                text += last;
            }
            self.findings.push(("warning", "Decision".into(), text));
        }
    }

    pub fn apply(&mut self, e: Value) {
        let step = s(&e, "step");
        let state = s(&e, "state");
        let started = OffsetDateTime::parse(s(&e, "ts"), &Rfc3339)
            .ok()
            .map(|d| (d.unix_timestamp_nanos() / 1_000_000) as i64);
        if e["agent"].is_object() {
            self.settings = e["agent"].clone();
        }
        if e["ponytail_skipped"] == true {
            self.rows.retain(|r| r.step != "ponytail");
        }
        if e["delivery_skipped"] == true {
            if let Some(i) = self.current("delivery") {
                self.rows[i].state = "skipped".into();
            }
            self.rows.retain(|r| !r.step.starts_with("gate:"));
        }
        let index = self.current(step);
        if let Some(i) = index {
            if let Some(model) = e["agent_model"].as_str() {
                self.rows[i].model = model.into();
            }
            if step == "agent" && e["context"].is_object() {
                self.rows[i].context = e["context"].clone();
            }
        }
        if step == "decision" {
            self.decision(&e);
        } else if !s(&e, "id").is_empty() || !s(&e, "tool").is_empty() {
            if let Some(old) = self
                .agent
                .iter_mut()
                .find(|v| !s(&e, "id").is_empty() && v["id"] == e["id"])
            {
                for k in ["tool", "detail", "result", "summary"] {
                    if !s(&e, k).is_empty() {
                        old[k] = e[k].clone();
                    }
                }
            } else {
                self.agent.push(e);
            }
        } else if ["says", "thinking", "steer"]
            .iter()
            .any(|k| !s(&e, k).is_empty())
        {
            self.agent.push(e);
        } else if e["output"].is_string() {
            if step != "delivery" {
                if self.output.len() == 200 {
                    let oldest = self.output.remove(0);
                    self.dropped_lines += s(&oldest, "output").split('\n').count();
                    if self.output[0]["check"] == oldest["check"] {
                        self.fence = markdown::next_fence(s(&oldest, "output"), self.fence);
                    } else {
                        self.fence = None;
                    }
                }
                self.output.push(e);
            }
        } else if let Some(i) = index {
            if !s(&e, "check").is_empty() {
                let child = self.child(i, s(&e, "check"));
                child.state = if state == "started" { "running" } else { state }.into();
                child.started = started;
                child.elapsed = Some(duration(&e).unwrap_or(0));
                child.note = s(&e, "note").into();
            } else if state == "started" {
                self.output.clear();
                self.dropped_lines = 0;
                self.fence = None;
                self.panes[LOG] = Pane::default();
                let row = &mut self.rows[i];
                if step == "agent" && row.state == "pending" {
                    row.label = "Agent · unit 1".into();
                }
                if matches!(step, "agent" | "ponytail") {
                    self.focus = None;
                    self.agent.clear();
                    self.panes[HISTORY] = Pane::default();
                    self.open.clear();
                }
                row.state = "running".into();
                row.started = started;
                row.context = Value::Null;
                row.model.clear();
            } else if !state.is_empty() {
                let r = &mut self.rows[i];
                r.state = state.into();
                let ms = duration(&e).unwrap_or(0);
                r.elapsed = (state != "pending" || ms > 0).then_some(ms);
                match step {
                    "issue" => {
                        self.title = s(&e, "title").into();
                        if !self.title.is_empty() && e["number"].as_i64().unwrap_or(0) != 0 {
                            self.title = format!("#{} {}", e["number"], self.title);
                        }
                        r.note = s(&e, "type").into();
                    }
                    "clone" => {
                        self.clone_path = s(&e, "clone").into();
                        r.note = s(&e, "sha").chars().take(8).collect();
                    }
                    "agent" => {
                        if e["report"].is_object() {
                            self.agent.push(json!({"report":e["report"]}));
                        }
                        let n = self
                            .agent
                            .iter()
                            .filter(|a| !s(a, "tool").is_empty())
                            .count();
                        r.note = if s(&e, "resumed_from").is_empty() {
                            format!("{n} tools")
                        } else {
                            format!("resumed from {}", s(&e, "resumed_from"))
                        };
                    }
                    "ponytail" => {
                        r.note = if e["kept"] == true {
                            format!("{} cuts", array(&e["report"], "findings").len())
                        } else {
                            "no cut".into()
                        };
                        for v in array(&e, "verdicts") {
                            // The wire struct uses initial capitals. The Go
                            // reader also accepts lower-case event fixtures.
                            let field = |key: &str| {
                                v[key].as_str().unwrap_or_else(|| s(v, &key.to_lowercase()))
                            };
                            self.findings.push((
                                "warning",
                                format!("{} · {}", field("Verdict"), field("File")),
                                field("Finding").into(),
                            ));
                        }
                    }
                    "delivery" => r.note = s(&e, "branch").into(),
                    _ => (),
                }
                if state == "failed" {
                    self.findings.push((
                        "error",
                        self.fail_ref(i),
                        s(&e, "error").split('\n').next().unwrap_or_default().into(),
                    ));
                }
            }
        }
        if self.running().is_some() {
            self.state = "running".into();
        }
    }

    pub fn end(&mut self, outcome: Value, err: Option<String>) {
        self.findings.retain(|f| f.1 != "Decision");
        if self.rows.iter().all(|r| r.state == "pending") {
            self.restore(&outcome);
        }
        self.state = if err.is_none() && outcome["outcome"] == "passed" {
            "passed"
        } else {
            "failed"
        }
        .into();
        self.done = true;
        for r in &mut self.rows {
            if r.state == "pending" && !r.step.starts_with("gate:") {
                r.state = if outcome["outcome"] == "passed" {
                    "skipped"
                } else {
                    "not run"
                }
                .into();
            }
        }
        let reason = s(&outcome, "reason");
        if outcome["outcome"] == "failed"
            && !reason.is_empty()
            && !self
                .findings
                .iter()
                .any(|f| f.0 == "error" && f.2 == reason)
        {
            self.findings.push((
                "error",
                format!("atm run {}", s(&outcome, "issue")),
                reason.into(),
            ));
        }
        if let Some(msg) = &err {
            self.findings.push(("error", "atm".into(), msg.clone()));
        }
        self.outcome = outcome;
        self.error = err;
    }

    fn restore(&mut self, o: &Value) {
        for r in self
            .rows
            .iter_mut()
            .filter(|r| !r.step.starts_with("gate:"))
        {
            r.state = "unknown".into();
        }
        let path = s(o, "report");
        if path.is_empty() {
            return;
        }
        let data = fs::read(path)
            .map_err(|e| format!("open {path}: {}", os_error(e)))
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
        let report = match data {
            Ok(v) => v,
            Err(e) => {
                self.findings.push((
                    "warning",
                    "report.json".into(),
                    format!("Node results unavailable: {e}"),
                ));
                return;
            }
        };
        self.settings = report["agent"].clone();
        let nodes = array(&report, "nodes");
        if nodes
            .iter()
            .any(|n| n["name"] == "ponytail" && n["result"] == "skipped")
        {
            self.rows.retain(|r| r.step != "ponytail");
        }
        let mut seen = HashSet::new();
        for n in nodes {
            let step = s(n, "name");
            let Some(i) = self.current(step) else {
                continue;
            };
            let r = &mut self.rows[i];
            if !seen.insert(step) {
                r.state = "unknown".into();
                r.elapsed = None;
                r.note.clear();
                continue;
            }
            let result = s(n, "result");
            let failed = o["outcome"] == "failed";
            let failed_here = failed && o["failed_node"] == step;
            let finished = failed || o["outcome"] == "passed";
            let approval = array(&report, "decisions")
                .iter()
                .rev()
                .find(|d| d["node"] == "checks")
                .filter(|d| {
                    step == "checks"
                        && result == "failed"
                        && finished
                        && !failed_here
                        && d["answer"] == "approve"
                });
            let valid = if failed_here {
                result == "failed"
            } else {
                match result {
                    "passed" => finished,
                    "skipped" => {
                        step == "delivery"
                            && (o["outcome"] == "passed"
                                || failed
                                    && (s(o, "failed_node").is_empty()
                                        || n["reason"] == "skipped by flag: --skip delivery"))
                    }
                    "not run" => failed,
                    _ => false,
                }
            };
            if !valid && approval.is_none() {
                continue;
            }
            r.state = result.into();
            r.model = s(n, "agent_model").into();
            if step == "clone" {
                self.clone_path = s(n, "clone").into();
            }
            if step == "agent" {
                r.context = n["context"].clone();
            }
            if matches!(result, "passed" | "failed") {
                r.elapsed = duration(n);
            }
            for part in array(n, "rows") {
                let child = self.child(i, s(part, "name"));
                if matches!(s(part, "result"), "passed" | "failed") {
                    child.state = s(part, "result").into();
                    child.elapsed = duration(part);
                } else {
                    child.state = "unknown".into();
                }
            }
            let rejected = array(n, "rejected_files").len();
            if step == "ponytail" && result == "passed" && rejected > 0 {
                self.child(i, &format!("put back {rejected} files")).state = "passed".into();
            }
            if let Some(d) = approval {
                self.approve(s(d, "by"));
            }
        }
    }
}
