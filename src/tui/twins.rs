//! The terminal model tests exercise the same replay, layout, and input paths as attach.
use super::*;
use event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use regex::Regex;

mod agent;
mod model_tests;
mod report;
mod scroll;
mod tools;

const TS: &str = "2026-10-07T05:00:00Z";
const UNIT: &[&str] = &[
    r#"{"step":"issue","state":"started","ts":"2026-10-07T05:00:00Z"}"#,
    r#"{"step":"issue","state":"passed","title":"Retry on timeout","number":7,"type":"fix","duration_ms":120}"#,
    r#"{"step":"contract","state":"started"}"#,
    r#"{"step":"contract","state":"passed","duration_ms":3}"#,
    r#"{"step":"clone","state":"started"}"#,
    r#"{"step":"clone","state":"passed","sha":"0123456789abcdef","duration_ms":900}"#,
    r#"{"step":"agent","state":"started"}"#,
    r#"{"step":"agent","thinking":"Read the test first."}"#,
    r#"{"step":"agent","id":"t1","tool":"Bash","detail":"go test ./...","result":"running"}"#,
    r#"{"step":"agent","id":"t1","result":"failed"}"#,
    r#"{"step":"agent","state":"passed","unit":1,"duration_ms":268000}"#,
    r#"{"step":"checks","state":"started"}"#,
    r#"{"step":"checks","check":"red/green","state":"started"}"#,
    r#"{"step":"checks","check":"red/green","state":"passed","duration_ms":1500}"#,
    r#"{"step":"checks","check":"test","state":"started"}"#,
    r#"{"step":"checks","output":"=== RUN TestRetry"}"#,
];

fn screen(width: u16, height: u16, events: &[&str]) -> Model {
    let mut m = Model::new("issue-1".into(), (width, height));
    for e in events {
        m.apply(serde_json::from_str(e).unwrap());
    }
    m
}
fn agent(w: u16) -> Model {
    screen(w, 40, &[UNIT[6]])
}
fn event_golden(name: &str) -> Vec<Value> {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/run")
            .join(name),
    )
    .unwrap()
    .trim()
    .lines()
    .map(|e| serde_json::from_str(e).unwrap())
    .collect()
}
fn matches(s: &str, pattern: &str) -> bool {
    Regex::new(pattern).unwrap().is_match(s)
}
#[track_caller]
fn has(s: &str, words: &[&str]) {
    for w in words {
        assert!(s.contains(w), "{w:?} absent:\n{s}")
    }
}
#[track_caller]
fn lacks(s: &str, words: &[&str]) {
    for w in words {
        assert!(!s.contains(w), "{w:?} present:\n{s}")
    }
}
#[track_caller]
fn order(s: &str, words: &[&str]) {
    let mut rest = s;
    for w in words {
        rest = rest
            .split_once(w)
            .unwrap_or_else(|| panic!("expected {words:?}, failed at {w:?}\n{s}"))
            .1;
    }
}

impl Model {
    fn replay(&mut self, evs: impl IntoIterator<Item = Value>) {
        for ev in evs {
            self.apply(ev)
        }
    }
    fn text(&mut self) -> String {
        self.view()
            .into_iter()
            .map(|l| l.to_string().trim_end_matches(' ').to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn raw(&mut self) -> String {
        self.view().iter().map(ansi).collect::<Vec<_>>().join("\n")
    }
    fn agent_rows(&mut self, w: usize, h: usize) -> Vec<String> {
        let lines = self.panel(HISTORY, w, h);
        lines[1..lines.len() - 1]
            .iter()
            .map(|l| l.to_string().trim_matches('│').trim().to_owned())
            .collect()
    }
    fn lines(&mut self, w: usize) -> Vec<String> {
        self.agent_rows(w, 40)
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect()
    }
    fn key(&mut self, k: KeyCode) -> bool {
        let modifiers = if k == KeyCode::Char('c') {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        self.input(
            Path::new("."),
            &mpsc::channel().0,
            Event::Key(KeyEvent::new(k, modifiers)),
        )
    }
    fn press(&mut self, c: char) -> bool {
        self.key(KeyCode::Char(c))
    }
    fn pointer(&mut self, kind: MouseEventKind, x: usize, y: usize) {
        self.mouse(MouseEvent {
            kind,
            column: x as u16,
            row: y as u16,
            modifiers: KeyModifiers::NONE,
        })
    }
    #[track_caller]
    fn click(&mut self, text: &str) {
        let shown = self.text();
        let (row, _) = shown
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(text))
            .unwrap_or_else(|| panic!("no {text} in {shown}"));
        self.click_row(row);
    }
    fn click_row(&mut self, row: usize) {
        self.pointer(
            MouseEventKind::Down(MouseButton::Left),
            self.panes[HISTORY].bounds.0 + 3,
            row,
        );
        self.view();
    }
    fn keys(&mut self, keys: &[KeyCode]) {
        for k in keys {
            self.key(*k);
            self.view();
        }
    }
    fn top_agent(&mut self) -> String {
        self.text().lines().nth(1).unwrap().to_owned()
    }
    fn raw_row(&mut self, text: &str) -> String {
        self.view()
            .iter()
            .find(|l| l.to_string().contains(text))
            .map(ansi)
            .unwrap()
    }
}
