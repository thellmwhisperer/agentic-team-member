use super::*;

fn observe(h: &str, stream: &str, dir: &Path, table: &str) -> Vec<V> {
    let mut r = Repo::new(ORIGIN, "");
    r.set("PI_CODING_AGENT_DIR", dir);
    r.set("FAKE_CLAUDE_WINDOW", "1000000");
    r.set("FAKE_PI_MODELS", table);
    r.set("FAKE_AGENT_STREAM", stream);
    r.set("FAKE_AGENT_WORK", "true");
    let out = worker(&r, json!({"harness":h}), "worker", "brief");
    assert!(out.status.success(), "{}", stderr(&out));
    let mut got = events(&out);
    let last = got.pop().unwrap();
    assert!(last["report"].is_object());
    // The model name is published separately from Go's stream activity events.
    got.retain(|e| e.get("agent_model").is_none());
    if h == "pi" {
        assert_eq!(
            got.pop().unwrap(),
            json!({"says":"Done.\n{\"draft\": true}"})
        )
    }
    got
}
#[test]
fn test_context_used_matches_its_event_goldens() {
    for h in ["pi", "claude"] {
        let stream = read(fixture(&format!("{h}-context.jsonl")));
        let want = log_lines(fixture(&format!("{h}-context.events.jsonl")));
        assert_eq!(observe(h, &stream, &fixture("pi-agent"), ""), want, "{h}")
    }
}
const OTHER: &str = "{\"type\":\"message_end\",\"message\":{\"role\":\"assistant\",\"provider\":\"llama-cpp\",\"model\":\"other\",\"usage\":{\"input\":10,\"output\":5,\"cacheRead\":0,\"cacheWrite\":0}}}\n";
#[test]
fn test_context_used_without_a_pi_window() {
    let none = scratch();
    for dir in [fixture("pi-agent"), none.clone()] {
        assert_eq!(
            observe("pi", OTHER, &dir, ""),
            [json!({"context":{"used":15,"window":0}})]
        )
    }
    fs::remove_dir_all(none).unwrap()
}
#[test]
fn test_listed_tokens() {
    for (val, n) in [
        ("500K", 500000),
        ("272K", 272000),
        ("1M", 1000000),
        ("1.5M", 1500000),
        ("4096", 4096),
        ("", 0),
        ("-", 0),
        ("yes", 0),
    ] {
        let evs = observe(
            "pi",
            OTHER,
            &fixture("pi-agent"),
            &format!("llama-cpp other {val}\n"),
        );
        assert_eq!(evs[0]["context"]["window"], n, "{val}")
    }
}
#[test]
fn test_agent_row_keeps_context_after_the_step() {
    let msg = |input: i32, cache: i32| {
        ordered_line(
            json!({"type":"message_end","message":{"role":"assistant","content":[],"provider":"llama-cpp","model":"qwen3.6-27b","usage":{"input":input,"output":0,"cacheRead":cache,"cacheWrite":0}}}),
        )
    };
    for (mode, n, row) in [
        ("", 0, "Agent  10K / 262K · 0 compactions  [0-9.]+ s"),
        (
            "no-report",
            0,
            "Agent  10K / 262K · 0 compactions  [0-9.]+ s",
        ),
        (
            "pi-compact",
            1,
            "Agent  10K / 262K · 1 compaction  [0-9.]+ s",
        ),
    ] {
        let mut r = Repo::atm();
        r.set("TERM", "xterm-256color");
        r.set("NO_COLOR", "");
        r.set("FAKE_AGENT", mode);
        r.set("FAKE_AGENT_STREAM", msg(5000, 100) + &msg(12, 10000));
        let mut server = r.serve();
        let evs = r.follow(
            &[
                "--harness",
                "pi",
                "--env",
                &format!("PI_CODING_AGENT_DIR={}", fixture("pi-agent").display()),
                &r.issue(ISSUE),
            ],
            0,
        );
        let want = json!({"used":10012,"window":262144,"compactions":n});
        assert_eq!(
            evs.iter()
                .rev()
                .find(|v| v["step"] == "agent" && v["state"] == "passed")
                .unwrap()["context"],
            want
        );
        assert_eq!(node(&r.report("issue-1"), "agent")["context"], want);
        let check = || {
            let mut tty = pty::Pty::spawn(r.cmd(&["attach", "issue-1"]), 160, 55);
            tty.exit(0);
            let text = pty::strip(tty.raw().split("\x1b[?1049l").next().unwrap());
            assert!(regex::Regex::new(row).unwrap().is_match(&text), "{text}");
            contains(&text, "passed");
        };
        check();
        server.kill().unwrap();
        server.wait().unwrap();
        check()
    }
}
#[test]
fn test_agent_metadata_requested_and_observed() {
    for (h, stream, model) in [
        (
            "claude",
            r#"{"type":"system","subtype":"init","model":"m2"}"#,
            "m2",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","provider":"xai","model":"grok-4.7"}}"#,
            "xai/grok-4.7",
        ),
    ] {
        let mut r = Repo::new("local", ATM_YAML);
        r.set("FAKE_AGENT_STREAM", format!("{stream}\n"));
        r.direct(
            "metadata",
            &[
                "--harness",
                h,
                "--model",
                "m1",
                "--effort",
                "high",
                "--harness-arg",
                "--x",
                &r.issue(ISSUE),
            ],
            true,
        );
        let rep = r.report("metadata");
        assert_eq!(
            rep["agent"],
            json!({"harness":h,"model":"m1","effort":"high","harness_args":["--x"]})
        );
        for step in ["agent", "ponytail"] {
            assert_eq!(node(&rep, step)["agent_model"], model)
        }
    }
}
#[test]
fn test_agent_metadata_config_layers() {
    let global = "harness: pi\nmodel: global\neffort: low\n";
    let project = "harness: claude\nmodel: project\n";
    for (g, p, mut args, h, m, e, expected) in [
        ("", "", vec![], "claude", "", "", vec![]),
        (global, "", vec![], "pi", "global", "low", vec![]),
        (global, project, vec![], "claude", "project", "low", vec![]),
        (
            global,
            project,
            vec![
                "--harness",
                "codex",
                "--model",
                "flag",
                "--effort",
                "high",
                "--harness-arg",
                "--x",
                "--harness-arg",
                "value",
            ],
            "codex",
            "flag",
            "high",
            vec!["--x", "value"],
        ),
        (
            "model: global\neffort: low\n",
            "model: ''\neffort: ''\n",
            vec![],
            "claude",
            "",
            "",
            vec![],
        ),
    ] {
        let r = Repo::new("local", &format!("{ATM_YAML}{p}"));
        write(r.home.join(".config/atm/config.yaml"), g);
        let issue = r.issue(ISSUE);
        args.push(&issue);
        r.direct("layers", &args, true);
        let rep = r.report("layers");
        assert_eq!(
            rep["agent"],
            json!({"harness":h,"model":m,"effort":e,"harness_args":expected})
        );
        assert_eq!(node(&rep, "agent")["agent_model"], "")
    }
}
#[test]
fn test_agent_metadata_failed_invocation() {
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_AGENT", "fail");
    r.set(
        "FAKE_AGENT_STREAM",
        "{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"m2\"}\n",
    );
    r.direct(
        "failed",
        &["--harness", "claude", "--model", "m1", &r.issue(ISSUE)],
        false,
    );
    let rep = r.report("failed");
    for (step, model, result) in [("agent", "m2", "failed"), ("ponytail", "", "not run")] {
        let n = node(&rep, step);
        assert_eq!(n["agent_model"], model);
        assert_eq!(n["result"], result)
    }
}
#[test]
fn test_agent_metadata_stream_shapes() {
    for (h, lines, want) in [
        (
            "claude",
            r#"{"type":"system","subtype":"init","model":"m2"}
{"type":"system","subtype":"init","model":"later"}"#,
            "m2",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"user","model":"wrong"}}
{"type":"message_update","message":{"role":"assistant","model":"partial"}}
{"type":"message_end","message":{"role":"assistant","provider":"xai","model":"grok-4.7"}}
{"type":"message_end","message":{"role":"assistant","provider":"xai","model":"later"}}"#,
            "xai/grok-4.7",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","model":"m2"}}"#,
            "m2",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","provider":"xai"}}"#,
            "",
        ),
        (
            "codex",
            r#"{"type":"thread.started","model":"observed-codex"}"#,
            "observed-codex",
        ),
        ("codex", r#"{"type":"thread.started","thread_id":"id"}"#, ""),
        (
            "opencode",
            r#"{"type":"step_start","model":"observed-opencode"}"#,
            "observed-opencode",
        ),
        (
            "opencode",
            r#"{"type":"step_start","part":{"type":"step-start"}}"#,
            "",
        ),
        (
            "claude",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"model":"wrong"}}]}}"#,
            "",
        ),
    ] {
        let mut r = Repo::new("local", ATM_YAML);
        r.set("FAKE_AGENT_STREAM", format!("{lines}\n"));
        r.set("FAKE_AGENT_WORK", "true");
        let out = worker(
            &r,
            json!({"harness":h,"model":"requested"}),
            "worker",
            "Task type: fix.",
        );
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(events(&out).last().unwrap()["agent_model"], want);
    }
}
#[test]
fn test_agent_metadata_first_model_per_invocation() {
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_AGENT_WORK", "true");
    let out = worker(
        &r,
        json!({"harness":"claude","model":"requested"}),
        "units",
        "Task type: fix.",
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let rep = parse(&read(r.tmp.join("log/report.json")));
    for (i, model) in ["first-unit", "second-unit", ""].iter().enumerate() {
        assert_eq!(rep["units"][i]["agent_model"], *model)
    }
    assert_eq!(node(&rep, "ponytail")["agent_model"], "slop-model");
}

fn reload(r: &Repo) -> Vec<V> {
    r.direct("@worker", &["history"], true)
}
#[test]
fn test_agent_metadata_history_without_socket() {
    let r = Repo::new("local", ATM_YAML);
    fs::create_dir_all(r.top.join(".atm")).unwrap();
    let saved = r.direct(
        "@worker",
        &[
            "nosocket",
            "--harness",
            "pi",
            "--model",
            "m1",
            "--effort",
            "high",
            "--harness-arg",
            "--x",
            &r.issue(ISSUE),
        ],
        true,
    );
    assert!(!r.top.join(".atm/atm.sock").exists());
    assert_eq!(saved.len(), 1);
    let want = json!({"harness":"pi","model":"m1","effort":"high","harness_args":["--x"]});
    assert_eq!(saved[0]["agent"], want);
    assert_eq!(r.report(s(&saved[0]["run"]))["agent"], want);
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(r.top.join(".atm/runs.jsonl"))
        .unwrap();
    file.write_all(
        b"{\"run\":\"legacy\",\"outcome\":\"passed\",\"ended\":\"2026-10-13T12:00:00Z\"}\n",
    )
    .unwrap();
    drop(file);
    let history = reload(&r);
    assert_eq!(history.len(), 2);
    assert!(history[1].get("agent").is_none());
}
#[test]
fn test_agent_metadata_history_live_and_reloaded() {
    let mut r = Repo::new("local", ATM_YAML);
    hold(&mut r);
    let mut server = r.serve();
    let out = r.run(
        &[
            "run",
            "--harness",
            "claude",
            "--model",
            "m1",
            "--effort",
            "high",
            "--harness-arg",
            "--x",
            &r.issue(ISSUE),
        ],
        0,
    );
    let label = stdout(&out).trim().to_owned();
    held(&r, 1);
    let check = |runs: &[V]| {
        assert_eq!(runs.len(), 1);
        assert_eq!(
            runs[0]["agent"],
            json!({"harness":"claude","model":"m1","effort":"high","harness_args":["--x"]})
        );
    };
    let live = || {
        let mut c = socket(&r);
        c.write_all(b"{\"cmd\":\"runs\"}\n").unwrap();
        let mut line = String::new();
        BufReader::new(c).read_line(&mut line).unwrap();
        check(a(&parse(&line)["runs"]))
    };
    live();
    check(&r.runs());
    release(&r);
    r.run(&["attach", &label], 0);
    live();
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    server.wait().unwrap();
    check(&r.runs());
    check(&reload(&r));
}
