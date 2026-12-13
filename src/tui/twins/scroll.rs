use super::*;
use KeyCode::*;
use MouseEventKind::{ScrollDown, ScrollUp};

fn overflowing(w: u16, h: u16) -> Model {
    let mut m = screen(w, h, &UNIT[..7]);
    for i in 0..40 {
        m.apply(json!({"step":"checks","check":format!("c{i:02}"),"state":"passed"}));
    }
    for i in 0..60 {
        m.apply(json!({"step":"agent","thinking":format!("thought {i:02}")}));
    }
    m
}
impl Model {
    fn shown(&mut self, re: &str) -> Vec<String> {
        Regex::new(re)
            .unwrap()
            .find_iter(&self.text())
            .map(|v| v.as_str().to_owned())
            .collect()
    }
    fn checks(&mut self) -> Vec<String> {
        self.shown(r"c\d\d")
    }
    fn thoughts(&mut self) -> Vec<String> {
        self.shown(r"thought \d\d")
    }
    fn resize(&mut self, w: u16, h: u16) {
        self.input(Path::new("."), &mpsc::channel().0, Event::Resize(w, h));
    }
    fn fits(&mut self) -> Vec<String> {
        let lines = self.view();
        assert!(lines.len() <= self.size.1 as usize);
        for l in &lines {
            assert!(l.width() <= self.size.0 as usize, "{l}");
        }
        lines.into_iter().map(|l| l.to_string()).collect()
    }
    fn top_left(&mut self) -> String {
        self.text()
            .lines()
            .nth(3)
            .unwrap()
            .chars()
            .take(self.panes[PIPE].bounds.2)
            .collect()
    }
    fn more_output(&mut self) {
        self.apply(json!({"step":"output","output":"retained log line"}))
    }
    fn later(&mut self, n: usize) {
        for i in 0..n {
            self.apply(json!({"step":"agent","thinking":format!("later {i:02}")}));
        }
    }
}
const AGENT: &str = "\x1b[36m╭─ \x1b[0m\x1b[1;36mAgent*";
const PIPELINE: &str = "\x1b[36m╭─ \x1b[0m\x1b[1;36mATM*";

#[test]
fn test_both_boxes_scroll_independently_and_follow_only_at_the_bottom() {
    let mut m = overflowing(120, 24);
    let (atm, a) = (m.checks(), m.thoughts());
    assert!((1..40).contains(&atm.len()));
    assert_eq!(a.last().unwrap(), "thought 59");
    assert!(a.len() < 60);
    has(&m.raw(), &[AGENT]);
    m.keys(&[Up, Up, PageUp]);
    let held = m.thoughts();
    assert!(!held.contains(&"thought 59".into()));
    assert_eq!(m.checks(), atm);
    m.apply(json!({"step":"agent","thinking":"thought 60"}));
    assert_eq!(m.thoughts(), held);
    assert_eq!(m.checks(), atm);
    m.keys(&[End]);
    m.apply(json!({"step":"agent","thinking":"thought 61"}));
    assert_eq!(m.thoughts().last().unwrap(), "thought 61");
    assert_eq!(m.checks(), atm);
}
#[test]
fn test_the_pipeline_scrolls_when_focused_and_follows_at_the_bottom() {
    let mut m = overflowing(120, 24);
    m.keys(&[Tab]);
    has(&m.raw(), &[PIPELINE]);
    m.keys(&[Home]);
    let top = m.checks();
    assert_eq!(top[0], "c00");
    m.replay([
        json!({"step":"checks","check":"c40","state":"passed"}),
        json!({"step":"agent","thinking":"thought 62"}),
    ]);
    assert_eq!(m.checks(), top);
    assert_eq!(m.thoughts().last().unwrap(), "thought 62");
    m.keys(&[Down; 60]);
    m.apply(json!({"step":"checks","check":"c41","state":"passed"}));
    assert_eq!(m.checks().last().unwrap(), "c41");
}
#[test]
fn test_the_wheel_scrolls_the_box_under_the_pointer() {
    let mut m = overflowing(120, 24);
    let (atm, a) = (m.checks(), m.thoughts());
    m.pointer(ScrollUp, 5, 10);
    assert_ne!(m.checks(), atm);
    assert_eq!(m.thoughts(), a);
    m.pointer(ScrollUp, 80, 10);
    assert_ne!(m.thoughts(), a);
    m.pointer(ScrollDown, 80, 10);
    assert_eq!(m.thoughts(), a);
    let mut m = overflowing(80, 40);
    let (atm, a) = (m.checks(), m.thoughts());
    m.pointer(ScrollUp, 70, 35);
    assert_eq!(m.checks(), atm);
    assert_ne!(m.thoughts(), a);
    let before = m.thoughts();
    for y in [23, 39] {
        m.pointer(ScrollUp, 40, y);
    }
    assert_eq!(m.thoughts(), before);
    let mut m = overflowing(120, 24);
    m.apply(json!({"step":"output","output":"log line"}));
    let before = m.thoughts();
    m.pointer(ScrollUp, 80, 19);
    assert_eq!(m.thoughts(), before);
}
#[test]
fn test_log_box_scroll_holds_while_lines_arrive() {
    let line = |i| json!({"step":"checks","check":"test","output":format!("log line {i:03}")});
    for n in [60, 200] {
        let mut m = screen(120, 24, UNIT);
        m.replay((0..n).map(line));
        m.keys(&[Tab, Up]);
        let held = m.shown(r"log line \d+");
        assert!(!held.is_empty());
        m.replay((n..n + 50).map(line));
        assert_eq!(m.shown(r"log line \d+"), held);
        m.keys(&[End]);
        assert_eq!(
            m.shown(r"log line \d+").last().unwrap(),
            &format!("log line {:03}", n + 49)
        );
    }
}
#[test]
fn test_resize_keeps_both_boxes_in_borders_and_their_reading_position() {
    let mut m = overflowing(120, 24);
    m.keys(&[Tab, Home]);
    for (w, h) in [(80, 40), (60, 30), (150, 50)] {
        m.resize(w, h);
        m.fits();
        assert_eq!(m.checks()[0], "c00");
        assert!(!m.thoughts().is_empty());
    }
    m.resize(150, 120);
    m.view();
    m.resize(150, 24);
    m.apply(json!({"step":"checks","check":"c40","state":"passed"}));
    assert_eq!(m.checks().last().unwrap(), "c40");
}
#[test]
fn test_viewport_fits_actual_height_when_both_boxes_overflow() {
    let mut m = overflowing(80, 40);
    let s = m.text();
    assert!(s.lines().count() <= 40);
    has(&s, &["q detach"]);
    assert!(!m.checks().is_empty() && !m.thoughts().is_empty());
}
#[test]
fn test_stacked_agent_and_log_fit_within_terminal_height() {
    for h in [24, 16] {
        let mut m = overflowing(80, h);
        m.more_output();
        if h == 24 {
            has(
                &m.fits().join("\n"),
                &["q detach", "Agent", "Log", "retained log line"],
            )
        } else {
            assert!(m.text().lines().count() <= 16)
        }
    }
}
#[test]
fn test_stacked_panels_use_rendered_rows_for_bounds_and_scrolling() {
    for h in [15, 24] {
        let mut m = overflowing(80, h);
        m.more_output();
        let lines = m.fits();
        let (_, at, _, rows) = m.panes[HISTORY].bounds;
        let log = at + rows;
        assert_eq!(at, m.panes[PIPE].bounds.3);
        has(&lines[at], &["Agent*"]);
        has(&lines[log], &["Log"]);
        let (before, pipeline) = (m.thoughts(), m.checks());
        for y in [at, log - 1] {
            m.pointer(ScrollUp, 5, y);
        }
        assert_ne!(m.thoughts(), before);
        assert_eq!(m.checks(), pipeline);
        let held = m.thoughts();
        for y in [log, h as usize - 1] {
            m.pointer(ScrollUp, 5, y);
        }
        assert_eq!(m.thoughts(), held);
        assert_eq!(m.checks(), pipeline);
    }
}
#[test]
fn test_stacked_findings_and_log_use_distinct_rendered_rows() {
    for w in [80, 120] {
        for h in [15, 24] {
            let mut m = screen(w, h, UNIT);
            m.findings
                .push(("error", "view.go:1".into(), "retained finding".into()));
            m.apply(json!({"step":"agent","state":"passed"}));
            m.more_output();
            let lines = m.fits();
            let row = |text: &str| lines.iter().rposition(|l| l.contains(text)).unwrap();
            let f = row("Findings -");
            assert!(row("Log") > f);
            lacks(&lines[f], &["Log"]);
        }
    }
}
#[test]
fn test_two_column_agent_and_log_fit_short_terminal() {
    let mut m = overflowing(120, 9);
    m.more_output();
    has(&m.fits().join("\n"), &["q detach", "ATM", "Agent", "Log"]);
}
#[test]
fn test_tab_does_not_latch_focus_before_agent_starts() {
    let mut m = screen(120, 24, UNIT);
    assert!(!m.agent_runs());
    m.keys(&[Tab]);
    m.apply(json!({"step":"agent","state":"started"}));
    has(&m.raw(), &[AGENT]);
    lacks(&m.raw(), &["\x1b[1;36mATM*"]);
    m.keys(&[Tab]);
    has(&m.raw(), &["\x1b[1;36mATM*"]);
}
#[test]
fn test_new_agent_and_ponytail_invocations_restore_agent_focus() {
    let mut m = overflowing(120, 24);
    m.keys(&[Tab]);
    m.apply(json!({"step":"agent","thinking":"same invocation"}));
    has(&m.raw(), &["\x1b[1;36mATM*"]);
    for step in ["agent", "ponytail"] {
        if step == "ponytail" {
            m.keys(&[Tab]);
        }
        m.replay([
            json!({"step":"agent","state":"passed"}),
            json!({"step":step,"state":"started"}),
        ]);
        has(&m.raw(), &["\x1b[1;36mAgent*"]);
        lacks(&m.raw(), &["\x1b[1;36mATM*"]);
    }
}
#[test]
fn test_held_rows_stay_anchored_across_connector_and_wrap_reflow() {
    let mut m = overflowing(120, 24);
    m.keys(&[Tab, Home]);
    m.keys(&[Down; 4]);
    has(&m.top_left(), &["Checks"]);
    m.resize(120, 30);
    has(&m.top_left(), &["Checks"]);
    let mut m = screen(120, 24, &[UNIT[6]]);
    for i in 0..5 {
        m.apply(json!({"step":"agent","thinking":format!("preceding message {i:02} {}","x".repeat(45))}));
    }
    m.apply(json!({"step":"agent","thinking":"anchor identity marker"}));
    for i in 0..40 {
        m.apply(json!({"step":"agent","thinking":format!("later message {i:02}")}));
    }
    m.view();
    m.keys(&[Home]);
    m.keys(&[Down; 5]);
    has(&m.text(), &["anchor identity marker"]);
    m.resize(100, 24);
    has(&m.text(), &["anchor identity marker"]);
}
#[test]
fn test_held_top_tracks_second_tool_group_after_new_output() {
    let mut m = screen(120, 24, &[UNIT[6]]);
    m.replay([
        json!({"step":"agent","id":"t1","tool":"first-tool","result":"passed"}),
        json!({"step":"agent","thinking":"group separator"}),
        json!({"step":"agent","id":"t2","tool":"second-tool","result":"passed"}),
    ]);
    m.later(40);
    m.view();
    m.keys(&[Home, Down, Down]);
    has(&m.top_agent(), &["second-tool"]);
    m.apply(json!({"step":"agent","thinking":"new output"}));
    has(&m.top_agent(), &["second-tool"]);
    lacks(&m.top_agent(), &["first-tool"]);
}
#[test]
fn test_held_wrapped_part_clamps_to_its_message_when_widened() {
    let mut m = screen(120, 24, &[UNIT[6]]);
    m.apply(json!({"step":"agent","thinking":format!("WRAP-ANCHOR {}","word ".repeat(18))}));
    m.later(30);
    m.view();
    m.press('h');
    m.keys(&[Home, Down]);
    lacks(&m.top_agent(), &["WRAP-ANCHOR"]);
    m.resize(200, 24);
    has(&m.top_agent(), &["WRAP-ANCHOR"]);
}
#[test]
fn test_held_connector_maps_to_its_row_when_connectors_disappear() {
    let mut m = overflowing(120, 30);
    m.view();
    m.keys(&[Tab, Home]);
    m.keys(&[Down; 7]);
    assert!(m.top_left().trim_matches(['│', ' ']).is_empty());
    m.resize(120, 29);
    has(&m.top_left(), &["Checks"]);
    m.apply(json!({"step":"checks","check":"new check","state":"passed"}));
    has(&m.top_left(), &["Checks"]);
}
#[test]
fn test_a_completed_run_scrolls_its_pipeline_and_q_still_closes() {
    let mut m = overflowing(120, 24);
    m.apply(json!({"step":"agent","state":"passed"}));
    m.end(json!({"outcome":"passed"}), None);
    let before = m.checks();
    m.keys(&[PageUp]);
    assert_ne!(m.checks(), before);
    has(&m.text(), &["q close"]);
    assert!(m.press('q') && m.done);
}
