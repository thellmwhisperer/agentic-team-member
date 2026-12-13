// no-mistakes owns its events. Only the screen reads its TOON status and logs.
use super::*;
use regex::Regex;
use std::{process::Command, sync::LazyLock, time::UNIX_EPOCH};

pub(super) const NAMES: [&str; 9] = [
    "intent", "rebase", "review", "test", "document", "lint", "push", "pr", "ci",
];

#[derive(Default)]
pub(super) struct Gate {
    pub ok: bool,
    pub over: bool,
    id: String,
    steps: Vec<Step>,
}
#[derive(Default)]
struct Step {
    name: String,
    state: String,
    agent: String,
    duration: u64,
    log: Vec<Value>,
    findings: Vec<Value>,
}

fn unquote(s: &str) -> String {
    serde_json::from_str::<String>(s).unwrap_or_else(|_| s.into())
}

fn fields(line: &str) -> Vec<String> {
    let mut quoted = false;
    let mut escaped = false;
    let mut begin = 0;
    let mut fields = vec![];
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(unquote(&line[begin..i]));
                begin = i + 1;
            }
            _ => (),
        }
    }
    fields.push(unquote(&line[begin..]));
    fields
}

fn toon(doc: &str) -> Value {
    let mut data = json!({});
    let mut path = vec![];
    let mut columns = vec![];
    let mut table = String::new();
    for raw in doc.lines() {
        let line = raw.trim_start_matches(' ');
        if line.is_empty() {
            continue;
        }
        let depth = (raw.len() - line.len()) / 2;
        if !columns.is_empty() && depth > path.len() {
            let mut row = json!({});
            for (name, value) in columns.iter().zip(fields(line)) {
                row[*name] = Value::String(value);
            }
            if let Some(rows) = data[&table].as_array_mut() {
                rows.push(row);
            }
            continue;
        }
        columns.clear();
        path.truncate(depth);
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        if let Some((name, shape)) = key.split_once('[')
            && shape.ends_with('}')
        {
            let header = shape
                .trim_end_matches('}')
                .split_once('{')
                .map(|v| v.1)
                .unwrap_or_default();
            columns = header.split(',').collect();
            table = path
                .iter()
                .copied()
                .chain([name])
                .collect::<Vec<_>>()
                .join(".");
            data[&table] = json!([]);
        } else if value.trim().is_empty() {
            path.push(key);
        } else {
            let name = path
                .iter()
                .copied()
                .chain([key])
                .collect::<Vec<_>>()
                .join(".");
            data[name] = Value::String(unquote(value.trim()));
        }
    }
    data
}

fn axi(dir: &str, args: &[&str]) -> Option<Value> {
    let mut cmd = Command::new("no-mistakes");
    if !dir.is_empty() {
        cmd.current_dir(dir);
    }
    let out = cmd.arg("axi").args(args).output().ok()?;
    out.status
        .success()
        .then(|| toon(&String::from_utf8_lossy(&out.stdout)))
}

pub(super) fn saved(report: &str) -> Gate {
    let dir = Path::new(report).parent().unwrap_or_else(|| Path::new("."));
    let txt = fs::read_to_string(dir.join("delivery-output.txt")).unwrap_or_default();
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?m)^\s*id: "([^"]+)"\s*$"#).unwrap());
    if let Some(m) = ID.captures(&txt) {
        let g = ask(&dir.to_string_lossy(), &["--run", &m[1]]);
        if g.ok {
            return g;
        }
    }
    Gate {
        steps: NAMES
            .iter()
            .map(|name| Step {
                name: name.to_string(),
                state: "unknown".into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

pub(super) fn ask(dir: &str, run_args: &[&str]) -> Gate {
    let mut args = vec!["status"];
    args.extend_from_slice(run_args);
    let Some(status) = axi(dir, &args) else {
        return Gate::default();
    };
    let path = if s(&status, "run.status").is_empty() {
        "other_branch_run"
    } else {
        "run"
    };
    let state = s(&status, &format!("{path}.status"));
    if state.is_empty() {
        return Gate::default();
    }
    let mut gate = Gate {
        ok: true,
        over: matches!(state, "completed" | "failed" | "cancelled"),
        id: s(&status, &format!("{path}.id")).into(),
        steps: vec![],
    };
    for item in array(&status, &format!("{path}.steps")) {
        let name = s(item, "step");
        let state = match s(item, "status") {
            "pending" => "pending",
            "running" | "fixing" => "running",
            "awaiting_approval" => "waiting",
            "completed" => "passed",
            "failed" => "failed",
            "skipped" => "skipped",
            _ => "unknown",
        };
        let active = array(&status, &format!("{path}.active_steps"))
            .iter()
            .find(|v| v["step"] == name && state == "running");
        let nanos = active
            .and_then(|v| config::duration(s(v, "active_for")))
            .or_else(|| config::duration(&format!("{}ms", s(item, "duration_ms"))));
        let mut step = Step {
            name: name.into(),
            state: state.into(),
            duration: nanos.unwrap_or(0).max(0) as u64 / 1_000_000,
            ..Default::default()
        };
        if !matches!(state, "pending" | "skipped") {
            let mut args = vec!["logs", "--step", name, "--full"];
            args.extend_from_slice(run_args);
            let logs = axi(dir, &args).unwrap_or_default();
            step.log = activities(array(&logs, "log"));
            step.findings = array(&logs, "findings").to_vec();
        }
        if name == s(&status, "gate.step") {
            for f in array(&status, "gate.findings") {
                if !step.findings.iter().any(|other| other["id"] == f["id"]) {
                    step.findings.push(f.clone());
                }
            }
        }
        gate.steps.push(step);
    }
    gate
}

fn readable(r: &Value) -> Value {
    let mut parts = vec![s(r, "summary").to_owned()];
    for f in array(r, "findings") {
        let mut file = s(f, "file").to_owned();
        if let Some(n) = f["line"].as_i64().filter(|n| *n > 0) {
            file += &format!(":{n}");
        }
        let mut escaped = String::new();
        for c in file.chars() {
            if c.is_ascii_punctuation() {
                escaped.push('\\');
            }
            escaped.push(c);
        }
        parts.push(format!(
            "{} {escaped} {}",
            s(f, "severity"),
            s(f, "description")
        ));
    }
    if !s(r, "risk_level").is_empty() {
        parts.push(format!("Riesgo: {}", s(r, "risk_level")));
    }
    parts.push(s(r, "risk_rationale").into());
    parts.push(s(r, "testing_summary").into());
    parts.retain(|p| !p.is_empty());
    json!({"report":{"summary":parts.join("\n\n"),"changed_files":r["reviewed_paths"]}})
}

fn activities(log: &[Value]) -> Vec<Value> {
    static PROCESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\S+ (started|exited) pid=\d+( status=\S+)?$").unwrap());
    let lines: Vec<_> = log
        .iter()
        .map(|v| s(v, "line"))
        .filter(|l| !l.trim().is_empty() && !PROCESS.is_match(l.trim()))
        .collect();
    let mut out = vec![];
    let mut i = 0;
    let mut begin = 0;
    while i < lines.len() {
        if lines[i].trim_start().starts_with('{') {
            let text = lines[i..].join("\n");
            let mut parse = serde_json::Deserializer::from_str(&text).into_iter::<Value>();
            if let Some(Ok(v)) = parse.next()
                && (["summary", "risk_level", "testing_summary"]
                    .iter()
                    .any(|k| !s(&v, k).is_empty())
                    || ["findings", "reviewed_paths"]
                        .iter()
                        .any(|k| v[k].is_array()))
            {
                if i > begin {
                    out.push(json!({"says":lines[begin..i].join("\n")}));
                }
                out.push(readable(&v));
                i += text[..parse.byte_offset()].split('\n').count();
                begin = i;
                continue;
            }
        }
        i += 1;
    }
    if i > begin {
        out.push(json!({"says":lines[begin..i].join("\n")}));
    }
    out
}

fn agents(id: &str) -> Option<(String, String)> {
    const DIGITS: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    if id.len() != 26 || id.as_bytes()[0] > b'7' || !id.chars().all(|c| DIGITS.contains(c)) {
        return None;
    }
    let mut start = 0_u64;
    for c in id.chars().take(10) {
        start = start * 32 + DIGITS.find(c)? as u64;
    }
    let path = config::home().ok()?.join(".no-mistakes/config.yaml");
    let bytes = fs::read(&path).ok()?;
    if fs::metadata(&path).ok()?.modified().ok()? > UNIX_EPOCH + Duration::from_millis(start) {
        return Some(("config changed".into(), "config changed".into()));
    }
    let cfg: Value = serde_yaml::from_slice(&bytes).ok()?;
    let label = |name: &str, v: &Value| {
        if name.is_empty() {
            return String::new();
        }
        markdown::one(&format!("{} {} {}", name, s(v, "model"), s(v, "effort")))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut review = vec![];
    for role in ["reviewer", "fixer"] {
        let a = &cfg["review_agents"][role];
        let text = label(s(a, "agent"), a);
        if !text.is_empty() {
            review.push(format!("{role}: {text}"));
        }
    }
    let base = s(&cfg, "agent");
    Some((review.join(" · "), label(base, &cfg["agent_config"][base])))
}

impl Model {
    pub fn gate_live(&self) -> bool {
        self.gate.as_ref().is_some_and(|g| g.ok && !g.over)
    }

    pub fn show_gate(&mut self, mut gate: Gate) {
        if !gate.ok || gate.over {
            self.aborting = false;
        }
        if self.gate.is_none() {
            self.rows.retain(|r| !r.step.starts_with("gate:"));
        }
        let (review, base) = if self.size.0 > 0 {
            agents(&gate.id).unwrap_or_default()
        } else {
            Default::default()
        };
        for step in &mut gate.steps {
            step.agent = match step.name.as_str() {
                "review" => review.clone(),
                "test" | "rebase" | "document" | "lint" => base.clone(),
                _ => String::new(),
            };
            let k = format!("gate:{}", step.name);
            let idx = self.current(&k).unwrap_or_else(|| {
                self.rows.push(Row::new(&k, &step.name));
                self.rows.len() - 1
            });
            let r = &mut self.rows[idx];
            if step.state != "running" {
                r.started = None;
            } else if r.state != "running" {
                r.started = Some(now_ms() - step.duration as i64);
            }
            r.state = step.state.clone();
            r.elapsed = (step.duration > 0 || matches!(step.state.as_str(), "passed" | "failed"))
                .then_some(step.duration);
        }
        self.gate = (!gate.steps.is_empty()).then_some(gate);
    }

    fn waiting(&self) -> Option<&Step> {
        self.gate
            .as_ref()?
            .steps
            .iter()
            .find(|v| v.state == "waiting")
    }

    pub fn question(&self) -> Option<&str> {
        self.gate
            .as_ref()?
            .steps
            .iter()
            .flat_map(|step| step.findings.iter())
            .map(|f| s(f, "id"))
            .find(|id| id.starts_with("question-") && !self.answered.iter().any(|k| k == id))
    }

    pub fn gate_keys(&self) -> Vec<(&'static str, &'static str)> {
        if !self.gate_live() {
            return vec![];
        }
        if self.aborting {
            return vec![("y", "abort the gate")];
        }
        if self.fix_selected {
            return vec![("enter", "fix with a line")];
        }
        if self.question().is_some() {
            return vec![("enter", "answer"), ("x", "abort")];
        }
        if self.waiting().is_some() {
            return vec![
                ("a", "approve"),
                ("f", "fix"),
                ("s", "skip"),
                ("x", "abort"),
                ("enter", "fix with a line"),
            ];
        }
        vec![("x", "abort")]
    }

    fn response(&self, line: &str) -> Vec<String> {
        if let Some(q) = self.question() {
            return ["answer", "--question", q, "--answer", line]
                .map(str::to_owned)
                .to_vec();
        }
        let shown: Vec<_> = self
            .waiting()
            .into_iter()
            .flat_map(|s| s.findings.iter())
            .map(|v| s(v, "id"))
            .collect();
        let mut ignore = vec![];
        let mut fix = shown.clone();
        let mut body = line;
        if let Some((head, text)) = line.split_once(':') {
            let named: Vec<_> = head.split(',').map(str::trim).collect();
            if named.iter().all(|id| shown.contains(id)) {
                fix = named;
                ignore = shown.into_iter().filter(|id| !fix.contains(id)).collect();
                body = text.trim();
            }
        }
        let mut args = vec![
            "respond".into(),
            "--action".into(),
            "fix".into(),
            "--findings".into(),
            fix.join(","),
        ];
        if !ignore.is_empty() {
            args.extend(["--ignore".into(), ignore.join(",")]);
        }
        if !body.is_empty() {
            args.extend(["--instructions".into(), body.into()]);
        }
        args
    }

    fn send(&self, args: Vec<String>, tx: &Sender<Message>) {
        let dir = self.clone_path.clone();
        let tx = tx.clone();
        thread::spawn(move || {
            let refs: Vec<_> = args.iter().map(String::as_str).collect();
            if axi(&dir, &refs).is_some() && refs[0] == "answer" {
                let _ = tx.send(Message::Answered(args[2].clone()));
            }
        });
    }

    pub fn gate_key(&mut self, k: KeyCode, tx: &Sender<Message>) -> bool {
        if let Some(t) = self.typing.as_mut() {
            match k {
                KeyCode::Enter => {
                    let args = self.response(self.typing.as_deref().unwrap_or_default());
                    self.typing = None;
                    self.send(args, tx);
                }
                KeyCode::Esc => self.typing = None,
                KeyCode::Backspace => {
                    t.pop();
                }
                KeyCode::Char(c) => t.push(c),
                _ => return false,
            }
            return true;
        }
        if self.aborting {
            self.aborting = false;
            if k == KeyCode::Char('y') && self.gate_live() {
                self.send(vec!["abort".into()], tx);
                return true;
            }
            return false;
        }
        self.fix_selected = false;
        let waiting = self.waiting().is_some();
        match k {
            KeyCode::Char('x') if self.gate_live() => self.aborting = true,
            KeyCode::Enter if waiting || self.question().is_some() => {
                self.typing = Some(String::new())
            }
            KeyCode::Char(c @ ('a' | 's')) if waiting => {
                self.send(
                    vec![
                        "respond".into(),
                        "--action".into(),
                        if c == 'a' { "approve" } else { "skip" }.into(),
                    ],
                    tx,
                );
            }
            KeyCode::Char('f') if waiting => self.fix_selected = true,
            _ => return false,
        }
        true
    }

    pub fn gate_lines(&self, width: usize) -> Vec<Entry> {
        let mut out = vec![];
        let Some(g) = self.gate.as_ref() else {
            return out;
        };
        for step in &g.steps {
            if matches!(step.state.as_str(), "pending" | "skipped") {
                continue;
            }
            let k = format!("gate:{}", step.name);
            let open = self.unfolded(&k);
            let mut label = step.name.clone();
            if !step.agent.is_empty() {
                label += &format!(" · {}", step.agent);
            }
            out.push(
                Entry::new(
                    &k,
                    l![fold(open), " ", icon(&step.state, self.spin), " ", label],
                )
                .toggle(),
            );
            for (i, a) in step.log.iter().enumerate() {
                if !open && i > 0 {
                    break;
                }
                if a["report"].is_object() {
                    let mut lines =
                        self.report_lines(&a["report"], width, &format!("{}-{i}", step.name), true);
                    if !open {
                        lines.truncate(1);
                    }
                    out.extend(lines);
                } else {
                    let mut prose = s(a, "says");
                    if !open {
                        prose = prose.split('\n').next().unwrap_or_default();
                    }
                    let prefix = if matches!(step.name.as_str(), "review" | "fix") {
                        "✎ "
                    } else {
                        "  "
                    };
                    for (_, line) in markdown::text(prefix.into(), prose, width, None) {
                        out.push(Entry::new(format!("{k}:{i}"), line).under(&k));
                    }
                }
            }
            for f in &step.findings {
                let row = l![
                    "  ",
                    s(f, "id").to_owned(),
                    " ",
                    paint(YELLOW, s(f, "severity")),
                    " ",
                    s(f, "file").to_owned(),
                    " ",
                    paint(DIM, markdown::one(s(f, "description")))
                ];
                out.push(Entry::new(format!("{k}:finding:{}", s(f, "id")), row).under(&k));
            }
        }
        out
    }
}
