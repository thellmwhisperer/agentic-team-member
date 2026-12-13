use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

const COMPLETED: &str = include_str!("../../../tests/data/completed.json");

fn scratch() -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".scratch");
    fs::create_dir_all(&dir).unwrap();
    dir.join(format!(
        "tui-report-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

fn restored(label: &str, size: (u16, u16), mut outcome: Value, body: &str) -> Model {
    let dir = scratch();
    fs::create_dir(&dir).unwrap();
    let path = dir.join("report.json");
    fs::write(&path, body).unwrap();
    let mut m = Model::new(label.into(), size);
    outcome["report"] = json!(path);
    assert!(m.finish(outcome, None, false));
    assert_eq!(fs::read_to_string(path).unwrap(), body);
    fs::remove_dir_all(dir).unwrap();
    m
}
fn passed(label: &str, body: &str) -> Model {
    restored(label, (80, 40), json!({"outcome":"passed"}), body)
}
fn ended_run(outcome: &str) -> Value {
    json!({"outcome":outcome,"ended":time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap()})
}

#[test]
fn test_completed_screen_restores_saved_nodes_without_frames() {
    let mut m = restored("297-65", (69, 39), ended_run("passed"), COMPLETED);
    assert_eq!(m.rows.len(), 7);
    for (r, ms) in m
        .rows
        .iter()
        .zip([395, 4274, 0, 1318621, 385916, 285402, 8135])
    {
        assert_eq!(r.state, "passed");
        assert_eq!(r.elapsed, Some(ms))
    }
    let v = m.text();
    order(
        &v,
        &[
            "✓ Issue",
            "✓ Clone",
            "✓ Contract",
            "✓ Agent  21 min 58 s",
            "✓ Checks  6 min 25 s",
            "✓ Slop detector  4 min 45 s",
            "✓ Delivery  8.1 s",
            "q close",
        ],
    );
    lacks(&v, &["unit 1"]);
}
#[test]
fn test_completed_screen_keeps_replay_detail() {
    let mut m = screen(80, 40, UNIT);
    m.end(
        json!({"outcome":"passed","report":"absent-report.json"}),
        None,
    );
    has(&m.text(), &["Agent  4 min 28 s"]);
    lacks(&m.text(), &["unavailable"]);
}
#[test]
fn test_completed_screen_does_not_invent_missing_results() {
    for body in [
        "{",
        r#"{}"#,
        r#"{"nodes":[{"name":"agent","result":"running"}]}"#,
    ] {
        for r in passed("cold-1", body).rows {
            assert_eq!(r.state, "unknown")
        }
    }
}
#[test]
fn test_completed_screen_without_report_keeps_rows_unknown() {
    let mut m = Model::new("cold-no-report".into(), (80, 40));
    m.end(ended_run("passed"), None);
    for r in m.rows {
        assert_eq!(r.state, "unknown")
    }
}
#[test]
fn test_completed_screen_keeps_missing_duration_unknown() {
    let mut m = passed(
        "cold-2",
        r#"{"nodes":[{"name":"agent","result":"passed"}]}"#,
    );
    let r = m.row("agent").unwrap();
    assert_eq!(r.state, "passed");
    assert!(r.elapsed.is_none());
    lacks(&m.text(), &["Agent  0.0 s"]);
}
#[test]
fn test_completed_screen_keeps_overflowing_duration_unknown() {
    let mut m = passed(
        "cold-overflow",
        r#"{"nodes":[
		{"name":"agent","result":"passed","duration_ms":9223372036855}
	]}"#,
    );
    let r = m.row("agent").unwrap();
    assert_eq!(r.state, "passed");
    assert!(r.elapsed.is_none());
    lacks(&m.text(), &["292471", "0.0 s"]);
}
#[test]
fn test_completed_screen_keeps_contradictory_saved_result_unknown() {
    let mut m = passed(
        "cold-3",
        r#"{"nodes":[
		{"name":"issue","result":"passed","duration_ms":12},
		{"name":"checks","result":"failed","duration_ms":500}
	]}"#,
    );
    assert_eq!(m.row("issue").unwrap().state, "passed");
    assert_eq!(m.row("checks").unwrap().state, "unknown");
    lacks(&m.text(), &["✗ Checks"]);
    has(&m.text(), &["? Checks"]);
}
#[test]
fn test_completed_screen_restores_failure_and_unrun_nodes() {
    let mut m = restored(
        "failed-1",
        (80, 40),
        json!({"outcome":"failed","failed_node":"checks","reason":"tests failed"}),
        r#"{"reason":"stale report reason","nodes":[
	 {"name":"checks","result":"failed","duration_ms":500},
	 {"name":"ponytail","result":"not run","duration_ms":0},
	 {"name":"delivery","result":"not run","duration_ms":0}]}"#,
    );
    order(
        &m.text(),
        &[
            "✗ Checks  0.5 s",
            "○ Slop detector",
            "not run",
            "○ Delivery",
            "not run",
            "tests failed",
        ],
    );
    for step in ["ponytail", "delivery"] {
        assert!(m.row(step).unwrap().elapsed.is_none())
    }
    lacks(&m.text(), &["stale report reason"]);
}
#[test]
fn test_completed_screen_rejects_contradictory_failed_node_results() {
    for result in ["passed", "not run"] {
        let m = restored(
            &format!("stale-failure-{result}"),
            (80, 40),
            json!({"outcome":"failed","failed_node":"checks"}),
            &[
                r#"{"nodes":[{"name":"checks","result":""#,
                result,
                r#"","duration_ms":500}]}"#,
            ]
            .concat(),
        );
        let r = m.row("checks").unwrap();
        assert_eq!(r.state, "unknown");
        assert!(r.elapsed.is_none());
    }
}
#[test]
fn test_completed_screen_restores_prior_unit_checks_after_later_agent_failure() {
    let m = restored(
        "multi-unit-1",
        (80, 40),
        json!({"outcome":"failed","failed_node":"agent"}),
        include_str!("../../../tests/data/multi-unit-1.json"),
    );
    assert_eq!(m.row("agent").unwrap().state, "failed");
    assert_eq!(m.row("checks").unwrap().state, "passed");
    assert_eq!(m.row("checks").unwrap().elapsed, Some(100));
}
#[test]
fn test_completed_screen_restores_nodes_when_failure_is_outside_node() {
    let m = restored(
        "external-failure-1",
        (80, 40),
        json!({"outcome":"failed","reason":"could not save follow-ups"}),
        include_str!("../../../tests/data/external-failure-1.json"),
    );
    assert_eq!(m.row("checks").unwrap().state, "passed");
    assert_eq!(m.row("checks").unwrap().elapsed, Some(9));
    assert_eq!(m.row("ponytail").unwrap().state, "not run");
}
#[test]
fn test_completed_screen_rejects_impossible_and_duplicate_nodes() {
    let m = passed(
        "cold-4",
        r#"{"nodes":[
		{"name":"issue","result":"passed","duration_ms":10},
		{"name":"checks","result":"skipped","duration_ms":0},
		{"name":"clone","result":"passed","duration_ms":10},
		{"name":"clone","result":"passed"},
		{"name":"delivery","result":"skipped","duration_ms":0}
	]}"#,
    );
    for (k, v) in [
        ("issue", "passed"),
        ("checks", "unknown"),
        ("clone", "unknown"),
        ("delivery", "skipped"),
    ] {
        assert_eq!(m.row(k).unwrap().state, v)
    }
    for k in ["clone", "delivery"] {
        assert!(m.row(k).unwrap().elapsed.is_none())
    }
    let m = restored(
        "failed-skipped",
        (80, 40),
        json!({"outcome":"failed","failed_node":"checks"}),
        r#"{"nodes":[
		{"name":"checks","result":"skipped","duration_ms":0},
		{"name":"delivery","result":"skipped","duration_ms":0}
	]}"#,
    );
    for k in ["checks", "delivery"] {
        assert_eq!(m.row(k).unwrap().state, "unknown")
    }
}

#[test]
fn test_completed_screen_closes_when_the_run_ends_and_on_q_or_control_c() {
    for key in ['q', 'c'] {
        let mut m = Model::new("done-1".into(), (80, 40));
        assert!(m.finish(ended_run("passed"), None, false));
        assert!(!m.advance());
        assert!(m.press(key));
        assert!(m.done);
    }
    let mut live = Model::new("live-1".into(), (80, 40));
    assert!(live.press('q'));
    assert!(!live.done);
}
#[test]
fn test_completed_screen_warns_when_saved_report_is_missing() {
    let mut m = Model::new("cold-1".into(), (80, 40));
    m.end(
        json!({"outcome":"passed","report":scratch().join("missing.json")}),
        None,
    );
    has(&m.text(), &["Node results unavailable"]);
    lacks(&m.text(), &["skipped"]);
}
#[test]
fn test_attach_error_without_completed_run_still_quits() {
    let mut m = Model::new("missing-1".into(), (80, 40));
    assert!(m.finish(
        Value::Null,
        Some(io::Error::from(io::ErrorKind::NotFound).to_string()),
        false
    ));
}
#[test]
fn test_completed_screen_quits_when_the_run_ends() {
    for outcome in ["passed", "failed"] {
        let mut m = Model::new("done-1".into(), (80, 40));
        assert!(m.finish(ended_run(outcome), None, false));
        assert!(m.done);
        assert_eq!(m.outcome["outcome"], outcome);
    }
}
#[test]
fn test_screen_choice_at_run_and_gate_end() {
    for keep in ["", "close", "keep"].map(|v| v == "keep") {
        for outcome in ["passed", "failed"] {
            for kind in ["none", "over", "absent"] {
                let mut m = Model::new("done-1".into(), (100, 40));
                m.asking = kind != "none";
                let mut quit = m.finish(ended_run(outcome), None, keep);
                if m.asking {
                    assert!(!quit);
                    let mut g = gate::Gate::default();
                    g.ok = kind == "over";
                    g.over = true;
                    quit = m.gate_reply(g, true, keep).unwrap();
                    assert!(!m.asking);
                }
                assert_eq!(quit, !keep);
                for key in ['q', 'c'] {
                    assert!(m.press(key));
                    assert!(m.done);
                    assert_eq!(m.outcome["outcome"], outcome);
                }
            }
        }
    }
}
#[test]
fn test_screen_choice_when_opening_completed_run() {
    for keep in [false, true] {
        let mut m = Model::new("done-1".into(), (80, 40));
        m.end(json!({"outcome":"passed"}), None);
        assert_eq!(m.close_on_open(keep), !keep);
    }
}
#[test]
fn test_screen_shows_delivery_rows() {
    let mut m = screen(
        60,
        50,
        &[r#"{"step":"delivery","state":"started","ts":"2026-10-07T05:00:00Z"}"#],
    );
    m.now = m.row("delivery").unwrap().started.unwrap() + 2000;
    let mut rows = vec![];
    for name in ["commit", "command"] {
        m.apply(json!({"step":"delivery","check":name,"state":"started","ts":TS}));
        assert_eq!(m.command("delivery", name).unwrap().state, "running");
        has(&m.text(), &[&format!("{name}  2.0 s")]);
        m.apply(json!({"step":"delivery","check":name,"state":"passed","duration_ms":1100}));
        rows.push(json!({"name":name,"result":"passed","duration_ms":1100}));
    }
    m.apply(json!({"step":"delivery","state":"passed","duration_ms":5500}));
    let report =
        json!({"nodes":[{"name":"delivery","result":"passed","duration_ms":5500,"rows":rows}]});
    let saved = restored(
        "finished",
        (60, 50),
        json!({"outcome":"passed"}),
        &report.to_string(),
    );
    for mut model in [m, saved] {
        order(
            &model.text(),
            &["✓ Delivery  5.5 s", "✓ commit  1.1 s", "✓ command  1.1 s"],
        );
    }
}
#[test]
fn test_screen_skipped_delivery_has_no_rows() {
    let mut m = restored(
        "skipped",
        (60, 40),
        json!({"outcome":"passed"}),
        r#"{"nodes":[{"name":"delivery","result":"skipped","duration_ms":0}]}"#,
    );
    assert!(!m.rows.iter().any(|r| r.step == "delivery" && r.child));
    order(&m.text(), &["Delivery", "skipped"]);
}
