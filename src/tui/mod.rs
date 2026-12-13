//! ATM's local terminal client. Archived reports never need the daemon or
//! the clone. A live screen can detach without interrupting a run.
mod activity;
mod gate;
mod markdown;
mod model;
mod pane;
mod style;
#[cfg(test)]
mod twins;
mod view;

use crate::{config, invalid, ioerr as os_error, server};
use crossterm::{
    event::{self, Event, KeyCode, KeyModifiers},
    terminal,
};
use model::{Row, human, now_ms};
use pane::{Entry, Pane};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, IsTerminal, Write},
    path::Path,
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use style::*;
use unicode_width::UnicodeWidthStr;

const PIPE: usize = 0;
const HISTORY: usize = 1;
const FINDINGS: usize = 2;
const LOG: usize = 3;
const SECOND: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_millis(100);

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn array<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn ended(v: &Value) -> bool {
    !matches!(s(v, "ended"), "" | "0001-01-01T00:00:00Z")
}

#[derive(Default)]
struct Model {
    label: String,
    title: String,
    state: String,
    settings: Value,
    rows: Vec<Row>,
    agent: Vec<Value>,
    output: Vec<Value>,
    dropped_lines: usize,
    fence: markdown::Fence,
    findings: Vec<(&'static str, String, String)>,
    size: (u16, u16),
    spin: usize,
    now: i64,
    done: bool,
    outcome: Value,
    error: Option<String>,
    panes: [Pane; 4],
    focus: Option<usize>,
    title_arrow: bool,
    unfold_title: bool,
    unfold_think: bool,
    unfold_tools: bool,
    open: HashMap<String, bool>,
    clone_path: String,
    gate: Option<gate::Gate>,
    asking: bool,
    gate_answered: bool,
    typing: Option<String>,
    aborting: bool,
    fix_selected: bool,
    answered: Vec<String>,
    stopping: bool,
    stop_note: String,
}

enum Message {
    Frame(Value),
    End(Value, Option<String>),
    Waiting,
    Gate(gate::Gate, bool),
    Answered(String),
    StopError(String),
    Input(Event),
    IoError(String),
}

fn outcome(o: &Value) -> crate::Exit {
    if o["outcome"] == "passed" {
        return Ok(());
    }
    Err((
        match s(o, "failed_node") {
            "agent" | "checks" => 1,
            "delivery" => 4,
            _ => 2,
        },
        s(o, "reason").to_owned(),
    ))
}

fn resolve(root: &Path, label: &str) -> Result<String, String> {
    if !label.is_empty() {
        return Ok(label.into());
    }
    let runs = server::runs(root)?;
    runs.iter()
        .rev()
        .find(|r| !ended(r))
        .or(runs.last())
        .map(|r| s(r, "run").to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "no run yet".into())
}

fn open_model(root: &Path, label: String, size: (u16, u16)) -> Model {
    let mut m = Model::new(label, size);
    let history = fs::read_to_string(root.join(".atm/runs.jsonl")).unwrap_or_default();
    if let Some(r) = history
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["run"] == m.label)
    {
        if ended(&r) {
            m.end(r, None);
            if m.row("delivery")
                .is_some_and(|d| matches!(d.state.as_str(), "passed" | "failed"))
            {
                m.show_gate(gate::saved(s(&m.outcome, "report")));
            }
        } else if let Some(sha) = r["base_sha"].as_str().filter(|v| !v.is_empty()) {
            let project = format!("{sha}:.atm.yaml");
            let yaml = crate::run_cmd(root, "git", &["show", &project]).ok();
            if let Ok(c) = config::parse(
                root,
                &project,
                yaml.as_deref().map(str::as_bytes),
                &json!({}),
            ) {
                if c["ponytail_enabled"] == false {
                    m.rows.retain(|r| r.step != "ponytail");
                }
                if !s(&c["delivery"], "command").is_empty() {
                    m.rows
                        .extend(gate::NAMES.map(|name| Row::new(&format!("gate:{name}"), name)));
                }
            }
        }
    }
    m
}

fn plain(root: &Path, m: &Model) -> crate::Exit {
    if m.done {
        for row in &m.rows {
            let took = row.elapsed.map(human).unwrap_or_else(|| "-".into());
            println!(
                "{}  {}  {took}  {}",
                row.label.to_lowercase(),
                state(&row.state, 0).0,
                row.state
            );
        }
        println!(
            "RESULT  {}\nreport  {}",
            s(&m.outcome, "outcome"),
            s(&m.outcome, "report")
        );
        return outcome(&m.outcome);
    }
    let mut result = Value::Null;
    server::call(root, json!({"cmd":"attach","run":m.label}), |msg| {
        if let Some(line) = msg["line"].as_str() {
            println!("{line}");
        }
        if let Some(v) = msg.get("run") {
            result = v.clone();
        }
    })
    .map_err(invalid)?;
    if !ended(&result) && result["outcome"] != "waiting" {
        return Err(invalid(
            "the background process ended before the run did".into(),
        ));
    }
    outcome(&result)
}

fn follow(root: &Path, label: &str, tx: &Sender<Message>, subscription: Arc<server::Subscription>) {
    let (root, label, tx) = (root.to_owned(), label.to_owned(), tx.clone());
    thread::spawn(move || {
        let mut seen = 0;
        loop {
            let mut req = json!({"cmd":"attach","run":label});
            if seen > 0 {
                req["from"] = json!(seen);
            }
            let mut result = Value::Null;
            let mut err = subscription
                .follow(&root, req, |msg| {
                    if msg["line"].is_string() || msg["event"].is_object() {
                        seen += 1;
                    }
                    if let Some(e) = msg.get("event") {
                        let _ = tx.send(Message::Frame(e.clone()));
                    }
                    if let Some(o) = msg.get("run") {
                        result = o.clone();
                    }
                })
                .err();
            if err.is_none() && !ended(&result) && result["outcome"] != "waiting" {
                err = Some("the background process ended before the run did".into());
            }
            if err.is_some() || !s(&result, "next_step").starts_with("atm answer ") {
                let _ = tx.send(Message::End(result, err));
                return;
            }
            if tx.send(Message::Waiting).is_err() {
                return;
            }
            thread::sleep(SECOND);
        }
    });
}

impl Model {
    fn close_on_open(&self, keep: bool) -> bool {
        // An archived delivery stays interactive even with screen: close.
        self.done && self.gate.is_none() && !keep
    }

    fn advance(&mut self) -> bool {
        if self.done && !self.gate_live() {
            return false;
        }
        self.spin += 1;
        self.now = now_ms();
        true
    }

    fn finish(&mut self, o: Value, e: Option<String>, keep: bool) -> bool {
        self.end(o, e);
        !self.asking && !keep
    }

    fn gate_reply(&mut self, g: gate::Gate, after_end: bool, keep: bool) -> Option<bool> {
        self.gate_answered = true;
        let finished = after_end && (if g.ok { g.over } else { self.gate.is_none() });
        if g.ok || self.gate.is_some() {
            self.show_gate(g);
        }
        if finished {
            self.asking = false;
            Some(!keep)
        } else {
            None
        }
    }

    fn stoppable(&self) -> bool {
        !self.done
            && self
                .row("delivery")
                .is_some_and(|r| matches!(r.state.as_str(), "pending" | "skipped"))
    }

    fn ask(&mut self, tx: &Sender<Message>) {
        self.asking = true;
        let (tx, clone, report, done, has_gate) = (
            tx.clone(),
            self.clone_path.clone(),
            s(&self.outcome, "report").to_owned(),
            self.done,
            self.gate.is_some(),
        );
        thread::spawn(move || {
            let mut g = gate::ask(&clone, &[]);
            if !g.ok && has_gate {
                g = gate::saved(&report);
            }
            let _ = tx.send(Message::Gate(g, done));
        });
    }

    fn input(&mut self, root: &Path, tx: &Sender<Message>, ev: Event) -> bool {
        match ev {
            Event::Key(k) => {
                if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    return true;
                }
                if self.gate_key(k.code, tx) {
                    return false;
                }
                let warned = std::mem::take(&mut self.stopping);
                match k.code {
                    KeyCode::Char('q') => return true,
                    KeyCode::Char('x') if self.stoppable() => {
                        if !warned {
                            self.stopping = true;
                            self.stop_note.clear();
                        } else {
                            let (root, tx, label) =
                                (root.to_owned(), tx.clone(), self.label.clone());
                            thread::spawn(move || {
                                if let Err(e) =
                                    server::call(&root, json!({"cmd":"stop","run":label}), |_| {})
                                {
                                    let _ = tx.send(Message::StopError(e));
                                }
                            });
                        }
                    }
                    code => self.navigate(code),
                }
            }
            Event::Mouse(m) => self.mouse(m),
            Event::Resize(w, h) => self.size = (w, h),
            Event::Paste(text) => {
                if let Some(t) = self.typing.as_mut() {
                    t.push_str(&text)
                }
            }
            _ => (),
        }
        false
    }
}

// Use ratatui lines and crossterm's input and terminal controls. A row-wise
// writer preserves the existing protocol for screen readers and PTY captures.
struct Terminal {
    previous: Vec<L>,
    size: (u16, u16),
}

impl Terminal {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let term = Self {
            previous: vec![],
            size: (0, 0),
        };
        let mut out = io::stdout().lock();
        out.write_all(
            b"\x1b[?7l\x1b[?25l\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l\x1b[?2004h\x1b[?1002h\x1b[?1006h",
        )?;
        out.flush()?;
        Ok(term)
    }

    fn draw(&mut self, lines: Vec<L>, size: (u16, u16)) -> io::Result<()> {
        let (w, h) = (size.0 as usize, size.1 as usize);
        let count = lines.len();
        let lines = if h > 0 && count > h {
            lines.into_iter().skip(count - h).collect()
        } else {
            lines
        };
        if self.previous == lines && self.size == size {
            return Ok(());
        }
        let full = self.size != size;
        let mut output = String::from("\x1b[H");
        for (i, line) in lines.iter().enumerate() {
            let last = i + 1 == lines.len();
            if !full && Some(line) == self.previous.get(i) {
                if !last {
                    output.push('\n');
                }
                continue;
            }
            if i == 0 && full {
                output.push('\r');
            }
            let line = if w > 0 && line.width() > w {
                take(line.clone(), w, "")
            } else {
                line.clone()
            };
            output += &ansi(&line);
            if line.width() < w {
                output += "\x1b[K";
            }
            if !last {
                output += "\r\n";
            }
        }
        if self.previous.len() > lines.len() {
            output += "\x1b[J";
        }
        output += &format!("\x1b[{};H", lines.len());
        let mut out = io::stdout().lock();
        out.write_all(output.as_bytes())?;
        out.flush()?;
        self.previous = lines;
        self.size = size;
        Ok(())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        let _=out.write_all(b"\x1b[2K\r\x1b[?2004l\x1b[?25h\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1049l\x1b[?25h\x1b[?7h");
        let _ = out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

fn show(root: &Path, m: &mut Model, keep: bool) -> Result<bool, String> {
    let mut terminal = Terminal::enter().map_err(crate::err)?;
    let (tx, rx) = mpsc::channel();
    let subscription = Arc::new(server::Subscription::default());
    if !m.done {
        follow(root, &m.label, &tx, subscription.clone());
    } else if m.gate_live() && !m.clone_path.is_empty() {
        m.ask(&tx);
    }
    let input = tx.clone();
    thread::spawn(move || {
        loop {
            match event::read() {
                Ok(e) => {
                    if input.send(Message::Input(e)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = input.send(Message::IoError(e.to_string()));
                    break;
                }
            }
        }
    });
    let mut tick = Instant::now() + TICK;
    let mut poll = None;
    let mut dirty = true;
    let mut quit = m.close_on_open(keep);
    let mut draw = Instant::now() + Duration::from_millis(16);
    loop {
        let now = Instant::now();
        if now >= tick {
            dirty |= m.advance();
            tick = now + TICK;
        }
        if poll.is_some_and(|t| now >= t) {
            m.ask(&tx);
            poll = None;
        }
        if quit || dirty && now >= draw {
            // A key can arrive before SIGWINCH, notably when a paste
            // immediately follows a resize. Fit this frame to the real tty.
            if let Ok(size) = terminal::size() {
                m.size = size;
            }
            terminal.draw(m.view(), m.size).map_err(crate::err)?;
            dirty = false;
            if quit {
                break;
            }
        }
        if now >= draw {
            draw = now + Duration::from_millis(16);
        }
        let deadline = if dirty { draw.min(tick) } else { tick };
        let Ok(msg) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) else {
            continue;
        };
        dirty = true;
        match msg {
            Message::Frame(e) => {
                m.apply(e);
                if !m.asking
                    && !m.clone_path.is_empty()
                    && m.row("delivery").is_some_and(|d| d.state == "running")
                {
                    m.ask(&tx);
                }
            }
            Message::End(o, e) => quit = m.finish(o, e, keep),
            Message::Waiting => m.state = "waiting".into(),
            Message::Gate(g, after_end) => {
                if let Some(close) = m.gate_reply(g, after_end, keep) {
                    quit = close;
                } else {
                    poll = Some(Instant::now() + SECOND);
                }
            }
            Message::Answered(q) => m.answered.push(q),
            Message::StopError(e) => m.stop_note = e,
            Message::Input(ev) => quit = m.input(root, &tx, ev),
            Message::IoError(e) => return Err(e),
        }
    }
    subscription.leave();
    drop(terminal);
    println!(
        "{}",
        m.view().iter().map(ansi).collect::<Vec<_>>().join("\n")
    );
    Ok(!m.done)
}

pub fn attach(root: &Path, label: &str) -> crate::Exit {
    let label = resolve(root, label).map_err(invalid)?;
    let screen = io::stdout().is_terminal()
        && env::var("NO_COLOR").unwrap_or_default().is_empty()
        && env::var("TERM").unwrap_or_default() != "dumb";
    let size = if screen {
        terminal::size().map_err(|e| invalid(e.to_string()))?
    } else {
        (0, 0)
    };
    let mut model = open_model(root, label, size);
    if !screen {
        return plain(root, &model);
    }
    let keep = config::keep_screen().map_err(invalid)?;
    if show(root, &mut model, keep).map_err(invalid)? {
        println!("the run goes on: atm attach {}", model.label);
        return Ok(());
    }
    if let Some(msg) = model.error {
        return Err(invalid(msg));
    }
    outcome(&model.outcome)
}
