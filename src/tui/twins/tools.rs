use super::*;
use KeyCode::*;

fn from_events(name: &str) -> Model {
    let mut m = agent(240);
    m.replay(event_golden(name));
    m
}
const FAILURE: &str = "✗ failed shell cat nope.txt · cat: nope.txt: No such file or directory";

#[test]
fn test_t_unfolds_and_folds_every_tool_call() {
    let mut m = from_events("pi-6-2.events.jsonl");
    let before = m.lines(240);
    assert!(before.contains(&"▸ · 1 tool: read".to_owned()));
    m.press('t');
    has(
        &m.lines(240).join("\n"),
        &["ok read AGENTS.md", "running bash ls packages"],
    );
    m.press('t');
    assert_eq!(m.lines(240), before);
}
#[test]
fn test_unfolded_failed_call_shows_its_error() {
    let mut m = from_events("cursor.events.jsonl");
    m.press('t');
    assert!(m.lines(240).contains(&FAILURE.to_owned()));
}
#[test]
fn test_unfolded_call_shows_its_summary_or_none() {
    let mut m = agent(240);
    m.replay([
        json!({"id":"c1","tool":"bash","detail":"ls","result":"passed","summary":"a.go"}),
        json!({"id":"c2","tool":"read","detail":"b.go","result":"passed"}),
    ]);
    m.press('t');
    assert_eq!(
        m.lines(240),
        [
            "▾ · 2 tools: bash, read",
            "✓ ok bash ls · a.go",
            "✓ ok read b.go"
        ]
    );
}
#[test]
fn test_unfolded_call_is_cut_to_the_panel() {
    let mut m = agent(40);
    m.apply(
        json!({"id":"c1","tool":"bash","detail":"ls","result":"passed","summary":"x".repeat(100)}),
    );
    m.press('t');
    for l in m.panel(HISTORY, 40, 10) {
        assert_eq!(l.width(), 40)
    }
}
#[test]
fn test_click_unfolds_one_group_and_t_folds_or_unfolds_all() {
    let mut m = agent(160);
    m.replay([
 json!({"step":"agent","id":"c1","tool":"bash","detail":"echo a\necho b\necho c","result":"passed","summary":"a\nb"}),
 json!({"step":"agent","says":"next"}),
 json!({"step":"agent","id":"c2","tool":"read","detail":"x.go","result":"passed","summary":"package x"})]);
    m.click("1 tool: bash");
    let s = m.text();
    has(&s, &["ok bash echo a · a"]);
    lacks(&s, &["echo b", "x.go"]);
    let at = s
        .lines()
        .position(|l| l.contains("ok bash echo a"))
        .unwrap();
    has(s.lines().nth(at + 1).unwrap(), &["✎ next"]);
    m.click_row(at + 2);
    has(&m.text(), &["ok read x.go · package x"]);
    m.click_row(at);
    has(&m.text(), &["ok bash echo a", "ok read x.go"]);
    m.click("1 tool: read");
    lacks(&m.text(), &["ok read x.go"]);
    has(&m.text(), &["ok bash echo a"]);
    m.press('t');
    has(&m.text(), &["ok bash echo a", "ok read x.go"]);
    m.press('t');
    lacks(&m.text(), &["ok bash", "ok read"]);
}
#[test]
fn test_call_clicked_open_while_running_shows_its_error_once_it_fails() {
    let mut m = agent(160);
    m.apply(json!({"step":"agent","id":"c1","tool":"bash","detail":"go test","result":"running"}));
    m.click("1 tool: bash");
    has(&m.text(), &["running bash go test"]);
    m.apply(json!({"step":"agent","id":"c1","result":"failed","summary":"FAIL TestX\nmore"}));
    has(&m.text(), &["✗ failed bash go test · FAIL TestX"]);
    lacks(&m.text(), &["more"]);
}
#[test]
fn test_footer_announces_t_while_the_agent_box_shows() {
    let mut m = agent(160);
    has(&m.text(), &["q detach", "t show tool use"]);
    m.apply(json!({"step":"agent","state":"passed"}));
    lacks(&m.text(), &["tool use"]);
}
#[test]
fn test_unfolding_keeps_the_reading_position() {
    let mut m = agent(160);
    for i in 0..40 {
        m.replay([
            json!({"thinking":format!("thought {i:02}")}),
            json!({"id":format!("c{i}"),"tool":"bash","detail":"ls","result":"passed"}),
        ])
    }
    m.lines(160);
    for _ in 0..20 {
        m.key(Up);
    }
    let top = m.lines(160)[0].clone();
    for _ in 0..2 {
        m.press('t');
        assert_eq!(m.lines(160)[0], top);
    }
}
#[test]
fn test_tool_summary_does_not_pass_terminal_controls_through() {
    let mut m = agent(60);
    m.apply(json!({"id":"c1","tool":"bash","detail":"ls\x1b[2J","result":"passed","summary":"safe\x1b]0;title\x07 \x1b[2Jtext\r\x08"}));
    m.press('t');
    let raw = m
        .panel(HISTORY, 60, 10)
        .iter()
        .map(ansi)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(m.lines(60).contains(&"✓ ok bash ls · safe text".to_owned()));
    lacks(&raw, &["\x1b]", "\x1b[2J", "\x07", "\r", "\x08"]);
}

#[test]
fn test_folded_failure_shows_error_on_one_row() {
    let mut m = agent(240);
    m.replay([json!({"id":"f","tool":"shell","detail":"cat missing\necho extra","result":"failed","summary":"missing\nmore"}),
 json!({"id":"b","tool":"read","detail":"b.go","result":"passed"})]);
    let s = m.text();
    let at = s
        .lines()
        .position(|l| l.contains("failed shell cat missing · missing"))
        .unwrap();
    has(s.lines().nth(at + 1).unwrap(), &["1 tool: read"]);
    lacks(&s, &["echo extra", "more"]);
    m.click_row(at + 1);
    has(&m.text(), &["ok read b.go"]);
}
#[test]
fn test_failure_separates_independent_anchored_tool_groups() {
    let model = || {
        let mut m = agent(240);
        m.replay([
 json!({"id":"a","tool":"read","detail":"a.go","result":"passed"}),
 json!({"id":"f","tool":"shell","detail":"false","result":"failed","summary":"failed command"}),
 json!({"id":"b","tool":"bash","detail":"echo b","result":"passed"})]);
        m
    };
    let mut m = model();
    for (header, shown, hidden) in [
        ("1 tool: bash", "ok bash echo b", "ok read a.go"),
        ("1 tool: read", "ok read a.go", "ok bash echo b"),
    ] {
        m.click(header);
        has(&m.text(), &[shown]);
        lacks(&m.text(), &[hidden]);
        m.click(header);
        lacks(&m.text(), &[shown, hidden]);
    }
    let mut m = model();
    for i in 0..60 {
        m.apply(json!({"says":format!("tail {i:02}")}));
    }
    m.view();
    m.keys(&[Home, Down, Down]);
    has(&m.top_agent(), &["1 tool: bash"]);
    for _ in 0..2 {
        m.click("1 tool: bash");
        has(&m.top_agent(), &["1 tool: bash"]);
    }
    for _ in 0..2 {
        m.press('t');
        has(&m.top_agent(), &["1 tool: bash"]);
    }
}
#[test]
fn test_standalone_failure_click_is_inert() {
    let mut m = from_events("cursor.events.jsonl");
    for _ in 0..2 {
        let before = m.text();
        m.click("failed shell cat nope.txt");
        assert_eq!(m.text(), before);
        m.press('t');
    }
}

#[test]
fn test_clickable_rows_start_with_an_underlined_arrow() {
    let mut m = agent(160);
    m.replay([
        json!({"step":"agent","says":"I will run the tests."}),
        json!({"step":"agent","id":"c1","tool":"bash","detail":"ls","result":"passed"}),
    ]);
    let row = m.raw_row("1 tool: bash");
    has(&m.text(), &["│ ▸"]);
    has(&row, &["\x1b[4m▸"]);
    lacks(row.split_once('▸').unwrap().1, &["\x1b[4m"]);
    lacks(&m.raw_row("I will run the tests."), &["▸", "▾", "\x1b[4m"]);
    m.click("1 tool: bash");
    has(&m.text(), &["│ ▾"]);
    has(&m.raw_row("1 tool: bash"), &["\x1b[4m▾"]);
}
#[test]
fn test_thinking_folds_like_tool_calls() {
    let mut m = agent(160);
    m.apply(json!({"step":"agent","thinking":"First thought.\nSecond thought."}));
    assert_eq!(m.lines(160), ["▸ ∴ First thought."]);
    m.click("∴ First thought.");
    assert_eq!(m.lines(160), ["▾ ∴ First thought.", "Second thought."]);
    m.click("∴ First thought.");
    assert_eq!(m.lines(160), ["▸ ∴ First thought."]);
    let mut m = agent(40);
    m.apply(json!({"step":"agent","thinking":"x".repeat(60)}));
    let lines = m.lines(40);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].ends_with('…'));
}
#[test]
fn test_unfolded_thinking_has_no_trailing_blank_rows() {
    let mut m = agent(160);
    m.apply(json!({"step":"agent","thinking":"First thought.\n\nLast thought.\n\n"}));
    m.click("∴ First thought.");
    assert_eq!(
        m.agent_rows(160, 3),
        ["▾ ∴ First thought.", "", "Last thought."]
    );
}
#[test]
fn test_footer_hints_follow_show_and_hide() {
    let mut m = agent(160);
    m.apply(json!({"step":"agent","thinking":"A thought."}));
    has(&m.text(), &["t show tool use", "h show thinking"]);
    m.press('h');
    has(&m.text(), &["h hide thinking"]);
    assert_eq!(m.lines(160), ["▾ ∴ A thought."]);
    m.press('t');
    has(&m.text(), &["t hide tool use"]);
    m.press('t');
    has(&m.text(), &["t show tool use"]);
    m.press('h');
    has(&m.text(), &["h show thinking"]);
}
