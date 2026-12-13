use super::*;

// Literal streams from writeOutsideCases, staysInsideCases and
// TestCursorReachNormalization. None of these shell inputs is executed.
const CASES: &str = include_str!("reach.jsonl");
fn cases(rows: &str, n: usize) {
    assert_eq!(rows.lines().count(), n);
    for v in rows.lines().map(parse) {
        let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
        let subst = |v: &V| {
            s(v).replace("{root}", path(&r.top))
                .replace("{home}", path(&r.home))
        };
        let stream = subst(&v["stream"]);
        let why = subst(&v["why"]);
        r.set("FAKE_AGENT_STREAM", stream);
        let out = r
            .direct_cmd("t", &["--harness", s(&v["harness"]), &r.issue(ISSUE)])
            .output()
            .unwrap();
        assert_eq!(
            out.status.success(),
            why.is_empty(),
            "{}: {}",
            v["name"],
            stderr(&out)
        );
        if !why.is_empty() {
            let evs = events(&out);
            assert_failure(&r, &evs, &why);
            assert_eq!(agent(&r, &evs)["error"], stderr(&out).trim_end());
        }
    }
}
#[test]
fn test_run_dies_when_the_agent_reaches_outside_its_clone() {
    cases(CASES, 55)
}
#[test]
fn test_cursor_reach_normalization() {
    cases(include_str!("cursor.jsonl"), 11)
}
#[test]
fn test_run_reports_reach_before_agent_failure() {
    let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
    let redirect = parse(CASES.lines().next().unwrap());
    r.set("FAKE_AGENT", "fail");
    r.set(
        "FAKE_AGENT_STREAM",
        s(&redirect["stream"]).replace('>', "\\u003e"),
    );
    assert_failure(
        &r,
        &run(&r, &["--harness", "claude"], false),
        &format!("exit code 3; {}", s(&redirect["why"])),
    );
}
#[test]
fn test_reach_accepts_relative_paths_after_a_cd_inside_the_clone() {
    let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
    let cmd = "cd packages/journey && cat ../../README.md";
    r.set("FAKE_AGENT_STREAM", bash("claude", cmd, ""));
    r.set("FAKE_AGENT_WORK",format!("mkdir -p packages/journey && echo clone-local > README.md && ({cmd}) > relative-read.txt && grep -qx clone-local relative-read.txt && {FIX_WORK}"));
    assert_eq!(
        agent(&r, &run(&r, &["--harness", "claude"], true))["state"],
        "passed"
    );
}
const RATE: &str = "{\"type\":\"result\",\"is_error\":true,\"result\":\"rate limited\"}\n";
#[test]
fn test_cursor_error_result_keeps_reach_precedence() {
    let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
    r.set("FAKE_AGENT", "fail");
    let mut ev = parse(s(&parse(
        include_str!("cursor.jsonl").lines().nth(1).unwrap(),
    )["stream"]));
    let cmd = &mut ev["tool_call"]["shellToolCall"]["args"]["command"];
    let text = s(cmd).lines().last().unwrap().to_owned();
    *cmd = json!(text);
    r.set("FAKE_AGENT_STREAM", ordered_line(ev) + RATE);
    let evs = run(&r, &["--harness", "cursor"], false);
    assert!(
        s(&agent(&r, &evs)["error"]).starts_with(&format!("exit code 3; {OUTSIDE}: shell {text}"))
    );
}
#[test]
fn test_run_fails_with_cursors_error_result() {
    for (mode, exit) in [("", "exit code 0"), ("fail", "exit code 3")] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        r.set("FAKE_AGENT", mode);
        r.set("FAKE_AGENT_STREAM", RATE);
        let evs = run(&r, &["--harness", "cursor"], false);
        assert_failure(&r, &evs, "rate limited");
        let end = agent(&r, &evs);
        contains(s(&end["error"]), exit);
        assert_eq!(end["exit"], exit);
    }
}
#[test]
fn test_cursor_effort_rejected_before_clone() {
    let r = Repo::new(ORIGIN, ATM_YAML);
    let out = r
        .direct_cmd(
            "t",
            &["--harness", "cursor", "--effort", "high", &r.issue(ISSUE)],
        )
        .output()
        .unwrap();
    assert!(!out.status.success());
    contains(
        &stderr(&out),
        "cursor has no effort flag: put it in the model, as '<model>[effort=high]'",
    );
    assert!(!stdout(&out).contains(r#""step":"clone""#));
    assert!(!r.top.join(".atm/clones").exists());
}
#[test]
fn test_hello_fails_on_cursor_error_result_after_ok() {
    for (res, ok) in [
        (RATE.trim_end(), false),
        (r#"{"type":"result","is_error":false,"result":"OK"}"#, true),
    ] {
        let mut r = Repo::new(
            "local",
            &format!("{ATM_YAML}harness: cursor\nlimits: {{hello_limit: 5s}}\n"),
        );
        r.set("FAKE_AGENT_WORK", HELLO_WORK);
        r.set("FAKE_AGENT_STREAM",format!("{}\n{res}\n",r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"OK"}]}}"#));
        let text = doctor(&r, ok);
        if !ok {
            contains(&text, "rate limited")
        }
    }
}
#[test]
fn test_real_run_process_substitution_does_not_crash_background() {
    let mut r = Repo::new("local", &format!("{ATM_YAML}{RESTRICT}"));
    r.set(
        "FAKE_AGENT_STREAM",
        bash("claude", "cat <(printf x)", "") + &bash("claude", "printf x > >(cat)", ""),
    );
    r.follow(&[&r.issue(ISSUE)], 0);
    assert_eq!(r.runs().len(), 1);
    assert_eq!(r.last()["outcome"], "passed");
    drop(socket(&r));
    let log = read(r.top.join(".atm/serve.log"));
    let pid: i32 = log
        .split_once("atm serve pid:")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    until(15, "server failed to exit after unlink", || !alive(pid));
}
#[test]
fn test_real_runs_check_shell_commands_at_once() {
    let mut r = Repo::new("local", &format!("{ATM_YAML}{RESTRICT}"));
    hold(&mut r);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    r.set(
        "FAKE_AGENT_STREAM",
        bash("claude", r#"cat > "$PWD/out.txt" && tee a "$TMPDIR/b""#, "").repeat(200),
    );
    let launch = |kind: &str| {
        r.follow(
            &[&r.issue(&format!("# Retry\nType: {kind}\nRetry once.\n"))],
            0,
        )
    };
    thread::scope(|scope| {
        scope.spawn(|| launch("fix"));
        scope.spawn(|| launch("docs"));
        held(&r, 2);
        release(&r);
    });
    assert_eq!(r.runs().len(), 2);
    assert!(r.runs().iter().all(|v| v["outcome"] == "passed"));
    drop(socket(&r));
}
#[test]
fn test_real_run_process_substitution_keeps_clone_boundary() {
    for prefix in ["printf x > ", "printf x > >(cat > "] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}{RESTRICT}"));
        let cmd = format!(
            "{prefix}{}/outside.txt{}",
            r.top.display(),
            if prefix.contains('(') { ")" } else { "" }
        );
        r.set("FAKE_AGENT_STREAM", bash("claude", &cmd, ""));
        r.follow(&[&r.issue(ISSUE)], 1);
        let end = r.last();
        assert_eq!(r.runs().len(), 1);
        assert_eq!(end["outcome"], "waiting");
        assert_eq!(end["failed_node"], "agent");
        contains(s(&end["reason"]), OUTSIDE);
        drop(socket(&r));
    }
}
