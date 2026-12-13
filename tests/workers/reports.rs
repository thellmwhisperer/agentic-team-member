use super::*;

fn resume(h: &str, args: &[&str]) {
    match h {
        "codex" => args_have(
            args,
            &[
                "resume",
                "--json",
                r#"sandbox_mode="workspace-write""#,
                r#"model="m""#,
                r#"model_reasoning_effort="e""#,
            ],
            &["-C", "--sandbox"],
        ),
        "pi" => args_have(args, &["--session"], &["--no-session"]),
        "claude" | "cursor" => args_have(args, &["--resume"], &[]),
        _ => (),
    }
}
fn missing(r: &Repo, end: &V) {
    let rep = r.report("t");
    assert_eq!(end["state"], "passed");
    assert_eq!(end["report"], "missing");
    assert_eq!(node(&rep, "agent")["report"], "missing");
    assert_eq!(node(&rep, "agent")["result"], "passed");
    assert_eq!(rep["units"][0]["test_file"], "");
    assert_eq!(rep["failed_node"], "");
    assert_eq!(workers(r), 2);
    assert_eq!(node(&rep, "checks")["result"], "passed");
}
#[test]
fn test_rejected_report_is_returned_once() {
    for h in ["claude", "codex", "pi", "cursor", "opencode"] {
        for case in ["valid", "returned", "twice"] {
            let mut r = Repo::new(ORIGIN, ATM_YAML);
            record(&mut r);
            r.set("FAKE_AGENT_STREAM",line(json!({"type":"session","id":"sess-1","session_id":"sess-1","thread_id":"sess-1"})));
            if case != "valid" {
                reports(
                    &mut r,
                    "not json",
                    if case == "twice" {
                        r#"{"summary":"s"}"#
                    } else {
                        VALID
                    },
                )
            }
            let mut flags = vec!["--harness", h, "--model", "m"];
            if h != "cursor" {
                flags.extend(["--effort", "e"])
            }
            let evs = run(&r, &flags, true);
            let end = agent(&r, &evs);
            let c = call(&r, "");
            let text = sent(h, &c);
            let args = list(&c["args"]);
            assert_eq!(end["state"], "passed");
            match case {
                "valid" => {
                    assert!(end["rejected"].is_null());
                    assert_eq!(workers(&r), 1);
                    assert!(!text.contains("Your final message was rejected"));
                    assert!(h != "pi" || !args.contains(&"--no-session"));
                }
                "twice" => missing(&r, end),
                _ => {
                    assert_eq!(end["rejected"], NO_JSON);
                    assert_eq!(end["report"]["test_file"], "a_test.sh");
                    assert_eq!(workers(&r), 2);
                    assert!(text.ends_with(&format!("Your final message was rejected: {NO_JSON}. Reply with only the JSON object the brief asks for, nothing else.")));
                    assert!(h == "opencode" || args.contains(&"sess-1"));
                    resume(h, &args)
                }
            }
        }
    }
}
#[test]
fn test_missing_report_without_session_reaches_checks() {
    let mut r = Repo::new(ORIGIN, ATM_YAML);
    record(&mut r);
    r.set("FAKE_AGENT", "no-report");
    missing(&r, agent(&r, &run(&r, &["--harness", "opencode"], true)));
}
#[test]
fn test_resume_keeps_missing_report() {
    let mut r = Repo::new(
        ORIGIN,
        &ATM_YAML.replace("test: sh a_test.sh", "test: 'false'"),
    );
    r.set("FAKE_AGENT", "no-report");
    r.direct("first", &["--harness", "opencode", &r.issue(ISSUE)], false);
    let first = r.report("first");
    assert_eq!(first["resumable"], true);
    assert_eq!(node(&first, "agent")["report"], "missing");
    r.direct("resumed", &["--resume", "first"], false);
    let rep = r.report("resumed");
    assert_eq!(node(&rep, "agent")["report"], "missing");
    assert_eq!(node(&rep, "checks")["result"], "failed");
}
fn native(h: &str, stream: &str, session: bool) {
    let mut r = Repo::new(ORIGIN, "");
    record(&mut r);
    reports(&mut r, "not json", VALID);
    r.set("FAKE_AGENT_STREAM", format!("{stream}\n"));
    let cfg = if session {
        json!({"harness":h,"model":"m","effort":"e","harnesses":{"codex":{"args":["--sandbox","workspace-write"]}}})
    } else {
        json!({"harness":h})
    };
    let out = worker(&r, cfg, "worker", "brief");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(events(&out).last().unwrap()["rejected"], NO_JSON);
    assert_eq!(workers(&r), 2);
    if session {
        let c = call(&r, "");
        let args = list(&c["args"]);
        assert!(args.contains(&"sess-1"));
        resume(h, &args)
    }
}
#[test]
fn test_report_return_without_native_session() {
    for h in ["claude", "codex", "pi", "cursor"] {
        for line in [
            "",
            r#"{"sessionId":"wrong"}"#,
            r#"{"msg":{"session_id":"wrong"}}"#,
            r#"{"payload":{"thread_id":"wrong"}}"#,
            r#"{"type":"message","id":"wrong"}"#,
        ] {
            native(h, line, false)
        }
    }
}
#[test]
fn test_report_return_uses_native_session() {
    for (h, line) in [
        ("claude", r#"{"session_id":"sess-1"}"#),
        ("codex", r#"{"type":"thread.started","thread_id":"sess-1"}"#),
        ("pi", r#"{"type":"session","id":"sess-1"}"#),
        ("cursor", r#"{"session_id":"sess-1"}"#),
    ] {
        native(h, line, true)
    }
}
#[test]
fn test_report_rejection_persists_across_consumers() {
    for (name, valid) in [
        ("worker", VALID),
        ("ponytail", r#"{"findings":[],"summary":"s"}"#),
    ] {
        for outcome in ["valid", "returned", "invalid twice", "process failure"] {
            let mut r = Repo::new(ORIGIN, "");
            let first = if outcome == "valid" {
                valid
            } else {
                "not json"
            };
            let second = if outcome == "invalid twice" {
                "still not json"
            } else {
                valid
            };
            let mut initial = ordered_line(json!({"type":"system","session_id":"session-1"}));
            for skill in ["ponytail", "ponytail-review"] {
                initial += &ordered_line(
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":skill,"name":"Skill","input":{"skill":skill}}]}}),
                );
                initial += &ordered_line(
                    json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":skill,"is_error":false}]}}),
                );
            }
            r.set(
                "REJECTION_FIRST",
                initial + &ordered_line(json!({"type":"result","result":first})),
            );
            r.set(
                "REJECTION_SECOND",
                ordered_line(json!({"type":"result","result":second})),
            );
            r.set(
                "REJECTION_FAIL",
                if outcome == "process failure" {
                    "yes"
                } else {
                    ""
                },
            );
            let script = r.script(
                "claude",
                r#"#!/bin/sh
brief=$(cat)
case "$brief" in
  'Your final message was rejected:'*)
    echo second >&2
    [ "$REJECTION_FAIL" = yes ] && exit 3
    printf '%s' "$REJECTION_SECOND"
    ;;
  *)
    echo first >&2
    printf '%s' "$REJECTION_FIRST"
    ;;
esac
"#,
            );
            r.set("REJECTION_SCRIPT", script);
            let out = worker(&r, json!({"harness":"claude"}), name, "brief");
            let evs = events(&out);
            let ev = evs.last().unwrap();
            if name == "worker" && outcome != "valid" {
                assert_eq!(ev["rejected"], NO_JSON)
            }
            // In Rust, worker exhaustion is represented by 'missing' at the boundary to Checks.
            assert_eq!(
                !out.status.success() || ev["report"] == "missing",
                matches!(outcome, "invalid twice" | "process failure")
            );
            if outcome == "process failure" {
                contains(&stderr(&out), "exit code 3")
            }
            let (mut rejected, mut results) = (0, 0);
            for e in log_lines(r.tmp.join(format!("log/{name}.jsonl"))) {
                if e["type"] == "report_rejected" {
                    rejected += 1;
                    assert_eq!(results, 1);
                    assert_eq!(e["error"], NO_JSON)
                }
                if e["type"] == "result" {
                    results += 1
                }
            }
            let err = read(r.tmp.join(format!("log/{name}.stderr.txt")));
            let want = match outcome {
                "valid" => (0, 1, "first\n"),
                "process failure" => (1, 1, "first\nsecond\n"),
                _ => (1, 2, "first\nsecond\n"),
            };
            assert_eq!((rejected, results, err.as_str()), want)
        }
    }
}
#[test]
fn test_agent_brief_over_128_ki_b() {
    let body = "  café '$HOME' \"diff\"\n".repeat(8192) + "fin\n\n";
    for h in ["codex", "opencode", "cursor"] {
        for flag in ["--brief-template", "--rejection-message"] {
            let mut r = Repo::new("local", ATM_YAML);
            record(&mut r);
            let file = r.tmp.join("prompt.md");
            write(&file, &body);
            if flag == "--rejection-message" {
                reports(&mut r, "not json", VALID);
                r.set("FAKE_AGENT_STREAM","{\"session_id\":\"long-brief-session\",\"thread_id\":\"long-brief-session\"}\n");
            }
            r.follow(&["--harness", h, flag, path(&file), &r.issue(ISSUE)], 0);
            assert_eq!(r.last()["outcome"], "passed");
            let c = call(&r, "");
            let args = list(&c["args"]);
            if h == "codex" {
                assert_eq!(args.last(), Some(&"-"))
            }
            let mut want = body.clone();
            if flag == "--rejection-message" {
                if h == "opencode" {
                    want = "not json\n".to_owned() + &want
                } else {
                    assert!(args.contains(&"long-brief-session"))
                }
            }
            assert_eq!(sent(h, &c), want);
        }
    }
}
