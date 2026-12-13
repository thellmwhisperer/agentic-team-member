use super::*;

#[test]
fn test_screen_has_a_row_for_each_node_of_the_graph() {
    order(
        &screen(80, 40, UNIT).text(),
        &[
            "╭─ ATM* ",
            "#7 Retry on timeout",
            "✓ Issue  0.1 s",
            "fix · passed",
            "✓ Clone  0.9 s",
            "01234567 · passed",
            "✓ Contract",
            "✓ Agent  4 min 28 s",
            "1 tools · passed",
            "Checks",
            "✓ red/green  1.5 s",
            "test",
            "○ Slop detector",
            "pending",
            "○ Delivery",
            "pending",
            "╰",
        ],
    );
}
#[test]
fn test_screen_lays_out_as_no_mistakes() {
    let running = |w, h| screen(w, h, &UNIT[..9]).text();
    for (width, left) in [(100, 38), (120, 40), (150, 48)] {
        let view = running(width, 40);
        let first = view.lines().next().unwrap();
        assert_eq!(
            first.split_once("╭─ Agent").unwrap().0.chars().count(),
            left + 2
        );
    }
    let s = running(99, 40);
    for title in ["ATM", "Agent"] {
        assert!(matches(&s, &format!(r"(?m)^╭─ {title}\*? ─+╮$")), "{s}");
    }
    let connector = Regex::new(r"(?m)^│ │ +│$").unwrap();
    assert_eq!(connector.find_iter(&running(80, 30)).count(), 6);
    assert!(!connector.is_match(&running(80, 29)));
    has(&screen(100, 40, UNIT).text(), &["4 min 28 s", "passed"]);
}

#[test]
fn test_screen_shows_the_agent_then_the_log_of_the_running_node() {
    let v = screen(120, 40, &UNIT[..10]).text();
    order(
        &v,
        &[
            "╭─ Agent",
            "∴ Read the test first.",
            "✗ failed Bash go test ./...",
        ],
    );
    has(&v, &["q detach"]);
    let mut m = screen(120, 40, UNIT);
    let s = m.text();
    lacks(&s, &["╭─ Agent"]);
    order(&s, &["╭─ Log", "=== RUN TestRetry"]);
    m.replay([
        json!({"step":"checks","check":"test","state":"passed"}),
        json!({"step":"checks","state":"passed"}),
    ]);
    lacks(&m.text(), &["╭─ Log"]);
}

fn cut() -> Value {
    json!({"step":"ponytail","state":"passed","kept":true,"report":{"findings":[
    {"file":"a.go","family":"speculative_feature","finding":"dropped two lines"}]},
    "verdicts":[{"file":"a.go","finding":"dropped two lines","verdict":"kept"}]})
}

#[test]
fn test_screen_gives_a_failed_node_and_the_slop_cuts_a_findings_box() {
    let mut m = screen(80, 40, UNIT);
    m.replay([
        json!({"step":"checks","check":"test","state":"failed"}),
        json!({"step":"checks","state":"failed","error":"test: exit status 1\nFAIL TestRetry"}),
    ]);
    m.end(json!({"outcome":"failed","failed_node":"checks"}), None);
    let v = m.text();
    order(
        &v,
        &[
            "✗ failed",
            "✗ Checks",
            "failed",
            "✓ red/green",
            "✗ test",
            "failed",
            "○ Slop detector",
            "not run",
            "╭─ Findings - E 1",
            "E Checks · test",
            "test: exit status 1",
        ],
    );
    lacks(&v, &["FAIL TestRetry", "q detach"]);
    let mut m = screen(80, 40, &[r#"{"step":"ponytail","state":"started"}"#]);
    m.apply(cut());
    m.end(json!({"outcome":"passed"}), None);
    order(
        &m.text(),
        &[
            "✓ passed",
            "✓ Slop detector",
            "1 cuts · passed",
            "– Delivery",
            "skipped",
            "╭─ Findings - W 1",
            "W kept · a.go",
            "dropped two lines",
        ],
    );
}

#[test]
fn test_screen_cuts_a_rows_note_before_its_name() {
    let mut m = agent(138);
    for i in 0..30 {
        m.apply(json!({"step":"agent","id":format!("t{i}"),"tool":"Bash","result":"passed"}))
    }
    let mut ev = cut();
    ev["duration_ms"] = 695000.into();
    m.replay([json!({"step":"agent","state":"passed","unit":1,"duration_ms":676000}),
        json!({"step":"ponytail","state":"started"}),ev,json!({"step":"delivery","state":"started"}),
        json!({"step":"delivery","state":"passed","duration_ms":1379000,"branch":"atm/go-port-report-json-keeps-every-units-proofs-and-the-install"})]);
    m.end(json!({"outcome":"passed"}), None);
    let s = m.text();
    let left = s
        .lines()
        .next()
        .unwrap()
        .split_once("╮  ╭─ Findings")
        .unwrap()
        .0;
    assert!(left.starts_with("╭─ ATM"));
    assert_eq!(left.width() + 1, 46);
    for want in [
        "✓ Agent  11 min 16 s .* passed │",
        "✓ Slop detector  11 min 35 s .*passed │",
        "✓ Delivery  22 min 59 s .*passed │",
    ] {
        assert!(matches(&s, want), "{want}: {s}")
    }
}

#[test]
fn test_screen_states_have_an_icon_a_word_and_ansi_colours() {
    let s = screen(80, 40, &[]).text();
    has(&s, &["⏸ waiting"]);
    order(&s, &["○ Issue", "pending"]);
    let raw = screen(80, 40, UNIT).raw();
    has(
        &raw,
        &["\x1b[32m✓", "\x1b[34m⠋", "\x1b[90m○", "\x1b[1;36mATM"],
    );
    assert!(!matches(&raw, r"\x1b\[[0-9;]*[34]8;[25];"));
}
#[test]
fn test_screen_shows_what_the_agent_says_between_its_dimmer_tool_calls() {
    let mut m = screen(120, 40, &UNIT[..7]);
    m.replay([
        json!({"step":"agent","says":"I'll run the tests.\nThen fix."}),
        serde_json::from_str(UNIT[8]).unwrap(),
        json!({"step":"agent","id":"t1","result":"passed"}),
        json!({"step":"agent","says":"Green; done."}),
    ]);
    order(
        &m.text(),
        &[
            "╭─ Agent",
            "✎ I'll run the tests.",
            "▸ · 1 tool: Bash",
            "✎ Green; done.",
        ],
    );
    has(&m.raw(), &["\x1b[90m· 1 tool: Bash\x1b[0m"]);
    lacks(&m.raw(), &["\x1b[90m✎ I'll run the tests.\x1b[0m"]);
    m.apply(json!({"step":"agent","state":"passed","duration_ms":1000}));
    has(&m.text(), &["1 tools · passed"]);
}

#[test]
fn test_a_resumed_units_agent_row_names_the_run_it_resumes() {
    let mut m = screen(120, 40, &UNIT[..7]);
    m.apply(json!({"step":"agent","state":"passed","resumed_from":"retry-1","duration_ms":4}));
    let s = m.text();
    has(&s, &["resumed from retry-1 · passed"]);
    lacks(&s, &["tools"]);
}

#[test]
fn test_agent_box_folds_tool_calls_between_what_the_agent_says_into_one_dim_line() {
    let mut m = screen(120, 40, &UNIT[..7]);
    m.replay([
        json!({"step":"agent","thinking":"Plan the fix."}),json!({"step":"agent","says":"Writing the red tests first."}),
        json!({"step":"agent","id":"t1","tool":"Edit","detail":"model_test.go","result":"passed"}),
        json!({"step":"agent","id":"t2","tool":"Bash","detail":"go test ./...","result":"passed"}),
        json!({"step":"agent","id":"t3","tool":"Bash","detail":"go vet ./...","result":"passed"}),
        json!({"step":"agent","says":"Red on behaviour. Now the fix."}),
        json!({"step":"agent","id":"t4","tool":"Bash","detail":"go build ./...","result":"failed"}),
        json!({"step":"agent","id":"t5","tool":"Read","detail":"view.go\nmodel.go","result":"running"})]);
    let s = m.text();
    order(
        &s,
        &[
            "∴ Plan the fix.",
            "✎ Writing the red tests first.",
            "▸ · 3 tools: Edit, Bash ×2",
            "✎ Red on behaviour. Now the fix.",
            "✗ failed Bash go build ./...",
            "⠋ 1 tool: Read · view.go",
        ],
    );
    lacks(&s, &["✓ passed Bash", "model.go"]);
    has(&m.raw(), &["\x1b[90m· 3 tools: Edit, Bash ×2\x1b[0m"]);
    lacks(&m.raw(), &["\x1b[90m∴ Plan the fix.\x1b[0m"]);
    let mut m = screen(120, 40, &UNIT[..7]);
    m.replay([
        json!({"step":"agent","says":"Working."}),
        json!({"step":"agent","id":"t1","tool":"skill","detail":"","result":"running"}),
    ]);
    has(&m.text(), &["⠋ 1 tool: skill"]);
    lacks(&m.text(), &["⠋ 1 tool: skill ·"]);
}

fn footer(s: &str) {
    let lines: Vec<_> = s.lines().collect();
    assert!((4..=40).contains(&lines.len()), "{s}");
    has(lines[lines.len() - 3], &["╰"]);
    has(lines.last().unwrap(), &["q detach"]);
}

#[test]
fn test_agent_box_fills_the_column_and_wraps_what_the_agent_says_to_its_latest_line() {
    footer(&screen(120, 40, &UNIT[..7]).text());
    let mut m = screen(120, 40, &UNIT[..7]);
    m.apply(json!({"step":"agent","says":"lorem ipsum ".repeat(16)+"omega"}));
    let s = m.text();
    lacks(&s, &["…"]);
    assert!(
        matches(&s, r"(?m)│ ✎ lorem.*│\n.*│   lorem.*│\n.*│   .*omega +│$"),
        "{s}"
    );
    let mut m = screen(120, 40, &UNIT[..7]);
    for i in 0..60 {
        m.apply(json!({"step":"agent","thinking":format!("thought {i}")}));
    }
    let s = m.text();
    let lines: Vec<_> = s.lines().collect();
    has(lines[35], &["∴ thought 59 "]);
    has(lines[36], &["╰"]);
}
#[test]
fn test_agent_and_log_boxes_share_the_column_height() {
    let mut m = screen(120, 40, &UNIT[..7]);
    m.apply(json!({"step":"checks","output":"one log line"}));
    let s = m.text();
    footer(&s);
    has(&s, &["one log line"]);
}
#[test]
fn test_stacked_agent_box_fits_above_the_footer() {
    footer(&screen(80, 40, &UNIT[..7]).text());
}
#[test]
fn test_agent_box_shows_every_logical_line() {
    let mut m = screen(120, 40, &UNIT[..7]);
    m.apply(json!({"step":"agent","says":"first line\nsecond line"}));
    order(&m.text(), &["✎ first line", "  second line"]);
}
#[test]
fn test_screen_ignores_unknown_steps() {
    let m = screen(
        100,
        40,
        &[
            r#"{"step":"external-stage","state":"started"}"#,
            r#"{"step":"external-stage","check":"external-check","state":"started"}"#,
            r#"{"step":"external-stage","state":"failed","error":"external failure"}"#,
        ],
    );
    assert_eq!(m.rows.len(), 7);
    assert!(m.findings.is_empty());
}

#[test]
fn test_approved_check_clears_its_finding() {
    let mut m = screen(
        100,
        24,
        &[
            r#"{"step":"checks","check":"test","state":"failed","duration_ms":100}"#,
            r#"{"step":"checks","state":"failed","error":"test: exit status 2","duration_ms":200}"#,
            r#"{"step":"decision","state":"waiting","message":"Check failed\nAnswer: atm answer issue-1"}"#,
            r#"{"step":"decision","state":"answered","node":"checks","answer":"approve","by":"operator"}"#,
        ],
    );
    m.end(json!({"outcome":"passed"}), None);
    let s = m.text();
    lacks(&s, &["Findings", "✗"]);
    assert!(
        matches(&s, "✓ Checks  0.2 s +approved by operator")
            && matches(&s, "✓ test  0.1 s +approved"),
        "{s}"
    );
}

fn model_context() -> Model {
    let mut m = screen(
        120,
        40,
        &[r#"{"step":"agent","state":"started","ts":"2026-11-17T21:50:29Z"}"#],
    );
    m.now = m.row("agent").unwrap().started.unwrap() + 286000;
    m
}
#[test]
fn test_agent_row_context() {
    fn agent_row(m: &mut Model) -> String {
        m.pipeline(80, 40)
            .iter()
            .map(|l| l.to_string())
            .find(|l| l.contains("Agent"))
            .unwrap()
            .trim_matches('│')
            .trim()
            .to_owned()
    }
    let re = Regex::new(r"Agent  (\S+ / \S+)  ").unwrap();
    for (name, want) in [
        (
            "pi-context.events.jsonl",
            ["26.9K / 262K", "26.9K / 262K", "27.5K / 262K"],
        ),
        (
            "claude-context.events.jsonl",
            ["22.4K / 1M", "22.4K / 1M", "23.3K / 1M"],
        ),
    ] {
        let mut m = model_context();
        lacks(&agent_row(&mut m), &["/"]);
        let mut got = vec![];
        for mut ev in event_golden(name) {
            let context = ev.get("context").is_some();
            ev["step"] = "agent".into();
            m.apply(ev);
            if context {
                let row = agent_row(&mut m);
                assert!(
                    row.contains("4 min 46 s") && row.ends_with("running"),
                    "{row}"
                );
                got.push(re.captures(&row).unwrap()[1].to_owned());
            }
        }
        assert_eq!(got, want);
        m.apply(json!({"step":"agent","state":"passed","duration_ms":1000}));
        let row = agent_row(&mut m);
        has(&row, &[&format!("{}  1.0 s", want[2])]);
        lacks(&row, &["compaction"]);
    }
}
#[test]
fn test_agent_row_context_figures() {
    for (used, window, want) in [
        (26872, 262144, "26.9K / 262K"),
        (999, 0, "999 / ?"),
        (1500, 200000, "1.5K / 200K"),
        (999600, 1000000, "1M / 1M"),
    ] {
        let r = Row {
            context: json!({"used":used,"window":window}),
            state: "running".into(),
            ..Row::default()
        };
        assert_eq!(view::context(&r, 80).to_string().trim(), want);
    }
}
#[test]
fn test_agent_row_context_gives_way_to_the_label() {
    let mut m = model_context();
    m.size = (100, 24);
    let mut r = m.row("agent").unwrap().clone();
    r.context = json!({"used":26872,"window":262144});
    for (width, want) in [
        (36, "⠋ Agent  4 min 46 s"),
        (42, "⠋ Agent  26.9K / 262K  4 min 46 s"),
    ] {
        let line = m.row_line(&r, "Agent".into(), width).to_string();
        assert!(
            line.starts_with(&format!("{want} ")) && line.ends_with("running"),
            "{line}"
        );
    }
}
