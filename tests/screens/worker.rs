use super::*;
fn failed_run(yaml: &str) -> (Repo, Child, String) {
    let mut r = Repo::new("local", yaml);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let server = screen_server(&mut r);
    let (_, label) = question(
        &r,
        &["run", "--follow", &r.issue(ISSUE)],
        "failed-check-finding",
        1,
    );
    (r, server, label)
}
#[test]
fn test_real_approved_check_shows_who_approved() {
    let (r, server, label) =
        failed_run(&cfg(ATM_YAML, "test", "echo failed-check-finding; exit 2"));
    let failed = r.report(&label);
    for flags in [vec![], vec!["--by", "   "]] {
        let o = r
            .cmd(&["answer", &label, "approve"])
            .args(flags)
            .output()
            .unwrap();
        assert!(!o.status.success());
        has(&(stdout(&o) + &stderr(&o)), &["--by"]);
        let rep = r.report(&label);
        assert_eq!(rep["resumable"], true);
        assert_eq!(rep["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(rep["decisions"][0]["answer"], "");
        next_step(&r, &label, true);
    }
    let before = OffsetDateTime::now_utc();
    r.run(&["answer", &label, "approve", "--by", "operator"], 0);
    let after = OffsetDateTime::now_utc();
    let shown = decision_terminal(&r, &label, 0);
    let approved = re(r"✓ Checks[^\n]*approved by operator");
    lacks(&shown, &["✗"]);
    assert!(
        approved.is_match(&shown) && matches(&shown, r"✓ test[^\n]*approved"),
        "{shown}"
    );
    let rep = r.report(&label);
    assert_eq!(rep["decisions"].as_array().unwrap().len(), 1);
    let d = &rep["decisions"][0];
    let at = OffsetDateTime::parse(d["at"].as_str().unwrap(), &Rfc3339).unwrap();
    assert!((before..=after).contains(&at));
    assert_eq!(d["node"], "checks");
    assert_eq!(d["answer"], "approve");
    assert_eq!(d["by"], "operator");
    has(d["finding"].as_str().unwrap(), &["test: exit status 2"]);
    let checks = node(&rep, "checks");
    assert_eq!(checks["result"], "failed");
    assert_eq!(checks, node(&failed, "checks"));
    assert_eq!(rep["commands"], failed["commands"]);
    end_server(&r, server);
    let server = r.serve();
    let reopened = decision_terminal(&r, &label, 0);
    lacks(&reopened, &["✗"]);
    assert_eq!(
        approved.find(&reopened).unwrap().as_str(),
        approved.find(&shown).unwrap().as_str()
    );
    assert_eq!(r.report(&label), rep);
    end_server(&r, server);
}
#[test]
fn test_real_approved_check_restores_its_own_approver() {
    let (r, server, label) = failed_run(
        &(delivery("echo delivery-finding; exit 1") + "e2e: 'echo failed-check-finding; exit 2'\n"),
    );
    for (answer, who, code) in [
        ("fix", "operator", 1),
        ("approve", "operator", 4),
        ("approve", "publisher", 0),
    ] {
        r.run(&["answer", &label, answer, "--by", who], 0);
        r.run(&["attach", &label], code);
    }
    end_server(&r, server);
    let server = r.serve();
    let shown = decision_terminal(&r, &label, 0);
    assert!(
        matches(&shown, r"✓ Checks[^\n]*approved by operator")
            && matches(&shown, r"✓ e2e[^\n]*approved"),
        "{shown}"
    );
    lacks(&shown, &["✗"]);
    end_server(&r, server);
}
fn watch(h: &str, stream: &str, yml: &str) -> (Repo, Vec<Value>, Vec<Value>) {
    let mut r = Repo::new(OWNER, yml);
    r.set("FAKE_AGENT_STREAM", stream);
    let log = r.tmp.join("frames");
    r.set("ATM_TEST_FRAMES", &log);
    r.direct("t", &["--harness", h, &r.issue(ISSUE)], true);
    let frames: Vec<Value> = serde_json::from_str(&read(log)).unwrap();
    let (logged, live): (Vec<_>, Vec<_>) =
        frames.into_iter().partition(|f| f.get("line").is_some());
    let events = |frames: Vec<Value>| {
        frames
            .into_iter()
            .map(|mut f| f["event"].take())
            .collect::<Vec<_>>()
    };
    (r, events(live), events(logged))
}
fn index(evs: &[Value], want: Value) -> usize {
    evs.iter()
        .position(|e| want.as_object().unwrap().iter().all(|(k, v)| &e[k] == v))
        .unwrap_or_else(|| panic!("no live {want} in {evs:?}"))
}
#[test]
fn test_run_tells_a_watching_screen_what_its_agent_and_checks_do() {
    for (h, stream) in [
        (
            "claude",
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"I'll run the tests."},{"type":"thinking","thinking":"Read the test first."},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"go test ./..."}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true}]}}
"#,
        ),
        (
            "codex",
            r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"I'll run the tests."}}
{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"Read the test first."}}
{"type":"item.started","item":{"id":"t1","type":"command_execution","command":"go test ./...","status":"in_progress"}}
{"type":"item.completed","item":{"id":"t1","type":"command_execution","command":"go test ./...","exit_code":1}}
"#,
        ),
        (
            "opencode",
            r#"{"type":"text","part":{"text":"I'll run the tests."}}
{"type":"reasoning","part":{"text":"Read the test first."}}
{"type":"tool_use","part":{"callID":"t1","tool":"bash","state":{"status":"error","input":{"command":"go test ./..."}}}}
"#,
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"I'll run the tests."},{"type":"thinking","thinking":"Read the test first."}]}}
{"type":"tool_execution_start","toolCallId":"t1","toolName":"bash","args":{"command":"go test ./..."}}
{"type":"tool_execution_end","toolCallId":"t1","toolName":"bash","result":{"isError":true}}
"#,
        ),
    ] {
        let yml = cfg(
            &cfg(ATM_YAML, "install", "true"),
            "test",
            "echo suite-ok; sh a_test.sh",
        );
        let (_r, live, logged) = watch(h, stream, &yml);
        for want in [
            json!({"step":"agent","thinking":"Read the test first."}),
            json!({"step":"agent","says":"I'll run the tests."}),
            json!({"step":"agent","id":"t1","detail":"go test ./..."}),
            json!({"step":"agent","id":"t1","result":"failed"}),
            json!({"step":"checks","output":"suite-ok"}),
        ] {
            index(&live, want);
        }
        assert!(
            index(&live, json!({"says":"I'll run the tests."})) <= index(&live, json!({"id":"t1"}))
        );
        let checks = live
            .iter()
            .filter(|e| e["step"] == "checks" && !e["check"].is_null() && !e["state"].is_null())
            .map(|e| [e["check"].as_str().unwrap(), e["state"].as_str().unwrap()])
            .collect::<Vec<_>>();
        assert_eq!(
            checks,
            [
                ["install", "started"],
                ["install", "passed"],
                ["test", "started"],
                ["test", "passed"]
            ]
        );
        for e in logged {
            for key in ["thinking", "output", "check", "tool"] {
                assert!(e[key].is_null(), "live event in log: {e}");
            }
        }
    }
}
#[test]
fn test_run_tells_a_watching_screen_paths_relative_to_the_clone() {
    for (h, stream) in [
        (
            "claude",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"<clone>/a/b.go"}},{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"cd <clone>/ && go test ./..."}},{"type":"tool_use","id":"t3","name":"Glob","input":{"path":"<clone>/"}}]}}
"#,
        ),
        (
            "pi",
            r#"{"type":"tool_execution_start","toolCallId":"t1","toolName":"read","args":{"path":"<clone>/a/b.go"}}
{"type":"tool_execution_start","toolCallId":"t2","toolName":"bash","args":{"command":"cd <clone>/ && go test ./..."}}
"#,
        ),
        (
            "codex",
            r#"{"type":"item.started","item":{"id":"t2","type":"command_execution","command":"cd <clone>/ && go test ./..."}}
"#,
        ),
    ] {
        let (r, live, evs) = watch(h, stream, ATM_YAML);
        assert!(evs.len() >= 8);
        if evs[7]["state"] == "failed" {
            assert_eq!(evs.len(), 8);
        }
        assert_eq!(evs[3]["step"], "clone");
        assert_eq!(evs[3]["state"], "passed");
        assert_eq!(evs[6]["step"], "agent");
        assert_eq!(evs[6]["state"], "started");
        assert_eq!(evs[7]["step"], "agent");
        let clone = evs[3]["clone"].as_str().unwrap();
        let logs = fs::read_dir(r.dir("t"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|s| s.starts_with("worker") && s.ends_with(".jsonl"))
            .collect::<Vec<_>>();
        assert_eq!(logs, ["worker.jsonl"]);
        if h != "codex" {
            index(&live, json!({"id":"t1","detail":"a/b.go"}));
            has(
                &read(r.dir("t").join(&logs[0])),
                &[&format!("{clone}/a/b.go")],
            );
        }
        index(&live, json!({"id":"t2","detail":"cd ./ && go test ./..."}));
        if h == "claude" {
            index(&live, json!({"id":"t3","detail":"."}));
        }
    }
}

fn show_context(h: &str, stream: &str, want: &str, narrow: bool, extra: &[&str], window: &str) {
    let mut r = Repo::new("local", ATM_YAML);
    let partial = r.tmp.join("partial");
    write(&partial, "stderr");
    r.set("FAKE_AGENT_PARTIAL", partial);
    if h == "hermes" {
        r.set("FAKE_ACP_STREAM", stream);
        r.set("FAKE_AGENT_STREAM", "\n");
    } else {
        r.set("FAKE_AGENT_STREAM", format!("{stream}\n"));
    }
    let pi = r.tmp.join("pi-dir");
    fs::create_dir(&pi).unwrap();
    r.set("PI_CODING_AGENT_DIR", pi);
    r.set("FAKE_PI_MODELS","openai-codex  gpt-5.6-luna   272K  128K  yes  yes\nopenai-codex  gpt-6.1-sol    500K  128K  yes  yes\ndeepseek      deepseek-flash  1M    384K  yes  yes\n");
    r.set("FAKE_CLAUDE_WINDOW", window);
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/run");
    let models = format!("PI_CODING_AGENT_DIR={}", data.join("pi-agent").display());
    let api = format!("FAKE_OPENCODE_API={}", data.join("opencode2-api").display());
    let mut args = vec!["run", "--harness", h, "--env", &models, "--env", &api];
    args.extend_from_slice(extra);
    let path = r.issue(ISSUE);
    args.push(&path);
    let mut p = follow_terminal(&r, &args);
    if narrow {
        p.shown("Agent  1.");
        lacks(&p.plain(), &["Ag…", want]);
    }
    p.resize(160, 24);
    assert_eq!(
        unsafe { libc::kill(p.child.id() as i32, libc::SIGWINCH) },
        0
    );
    p.shown(want);
    p.shown("q close");
    p.exit(0);
}
fn codex_context() {
    let recorded = include_str!("../data/run/codex-context.jsonl");
    let (line, rest) = recorded.split_once('\n').unwrap();
    let first = format!("{line}\n");
    for custom in [false, true] {
        let mut r = Repo::new("local", ATM_YAML);
        r.set("CODEX_HOME", "");
        r.set("FAKE_AGENT_STREAM",r#"{"type":"thread.started","thread_id":"713-session"}
{"type":"item.completed","item":{"type":"agent_message","text":"Reading codex session."}}
{"type":"item.completed","item":{"type":"agent_message","text":"{\"summary\":\"codex-report-held\"}"}}
"#);
        r.set("FAKE_AGENT_FINAL_STREAM",r#"{"type":"turn.completed","usage":{"input_tokens":2067781,"cached_input_tokens":2014592,"output_tokens":49888}}
"#);
        let (_, release) = hold_work(&mut r);
        let path = r.issue(ISSUE);
        let mut args = vec!["run", "--harness", "codex", &path];
        let mut home = r.home.join(".codex");
        let custom_home;
        if custom {
            let wrong = r.tmp.join("wrong");
            fs::create_dir(&wrong).unwrap();
            r.set("CODEX_HOME", wrong);
            home = r.tmp.join("codex-home");
            custom_home = format!("CODEX_HOME={}", home.display());
            args.extend_from_slice(&["--env", &custom_home]);
        }
        let session = home.join("sessions/2026/11/17");
        let log = session.join("rollout-2026-11-17T12-00-00-713-session.jsonl");
        write(
            session.join("rollout-000-other-session.jsonl"),
            recorded.replace("475000", "999000"),
        );
        let mut p = follow_terminal(&r, &args);
        p.sized(160, |s| s.contains("Reading codex session."));
        let (head, tail) = first.split_at(first.len() / 2);
        write(
            &log,
            r#"not json
{"type":"event_msg","payload":{"type":"token_count","info":null}}
{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":0}}}}
{"type":"response_item","payload":{"type":"message"}}
"#
            .to_owned()
                + head,
        );
        let append = |s: &str| {
            OpenOptions::new()
                .append(true)
                .open(&log)
                .unwrap()
                .write_all(s.as_bytes())
                .unwrap()
        };
        p.shown("Agent  1.");
        append(tail);
        p.shown("Agent  34.7K / 475K  ");
        append(rest);
        p.shown("Agent  83K / 475K  ");
        lacks(&p.plain(), &["codex-report-held"]);
        release.writer().write_all(b"go\n").unwrap();
        p.shown("q close");
        lacks(&p.plain(), &["/ 999K", "1.56M /"]);
        p.exit(0);
        lacks(
            &read(r.dir(&single_run(&r, "passed")).join("worker.jsonl")),
            &["token_count"],
        );
    }
}
#[test]
fn test_real_screen_agent_row_context() {
    show_context(
        "pi",
        r#"{"type":"message_start","message":{"role":"assistant","content":[],"provider":"llama-cpp","model":"qwen3.6-27b","usage":{"input":21,"output":0,"cacheRead":26851,"cacheWrite":0,"totalTokens":26872}}}"#,
        "Agent  26.9K / 262K  ",
        true,
        &[],
        "",
    );
    show_context(
        "pi",
        r#"{"type":"message_end","message":{"role":"assistant","content":[],"provider":"llama-cpp","model":"qwen3.6-27b-1m","usage":{"input":600,"output":40,"cacheRead":0,"cacheWrite":0}}}"#,
        "Agent  640 / 1.05M  ",
        false,
        &[],
        "",
    );
    let dir = Signals::new();
    let extension = dir.0.join("models.ts");
    let other = dir.0.join("other.ts");
    write(&extension, "");
    write(&other, "");
    let ext = extension.to_str().unwrap();
    let env_arg = format!("FAKE_PI_EXTENSION={ext}");
    for args in [
        vec!["--harness-arg", "-e", "--harness-arg", ext],
        vec![
            "--harness-arg",
            "-e",
            "--harness-arg",
            other.to_str().unwrap(),
            "--harness-arg",
            "--extension",
            "--harness-arg",
            ext,
        ],
    ] {
        let mut env = vec![
            "--env",
            &env_arg,
            "--env",
            "FAKE_PI_EXTENSION_MODELS=kapitsa  qwen3.8-9b  128K  128K  yes  yes\n",
        ];
        env.extend(args);
        show_context(
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","content":[],"provider":"kapitsa","model":"qwen3.8-9b","usage":{"input":600,"output":40,"cacheRead":0,"cacheWrite":0}}}"#,
            "Agent  640 / 128K  ",
            false,
            &env,
            "",
        );
    }
    let haiku = r#"{"type":"assistant","message":{"role":"assistant","model":"claude-haiku-5-5","content":[],"usage":{"input_tokens":3,"output_tokens":8}}}"#;
    for (h, stream, want, window) in [
        (
            "pi",
            r#"{"type":"message_start","message":{"role":"assistant","content":[],"provider":"openai-codex","model":"gpt-6.1-sol","usage":{"input":21,"output":0,"cacheRead":5499,"cacheWrite":0}}}"#,
            "Agent  5.52K / 500K  ",
            "",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","content":[],"provider":"openai-codex","model":"unlisted-model","usage":{"input":10,"output":5,"cacheRead":0,"cacheWrite":0}}}"#,
            "Agent  15 / ?  ",
            "",
        ),
        (
            "pi",
            r#"{"type":"message_end","message":{"role":"assistant","content":[],"provider":"deepseek","model":"deepseek-flash","usage":{"input":600,"output":40,"cacheRead":0,"cacheWrite":0}}}"#,
            "Agent  640 / 1M  ",
            "",
        ),
        (
            "claude",
            r#"{"type":"assistant","message":{"role":"assistant","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":3,"cache_creation_input_tokens":4120,"cache_read_input_tokens":18234,"output_tokens":8}}}"#,
            "Agent  22.4K / 1M  ",
            "",
        ),
        (
            "claude",
            r#"{"type":"system","subtype":"init","model":"claude-sonnet-5-5"}
{"type":"assistant","message":{"role":"assistant","content":[],"usage":{"input_tokens":3,"cache_creation_input_tokens":4120,"cache_read_input_tokens":18234,"output_tokens":8}}}"#,
            "Agent  22.4K / 200K  ",
            "200000",
        ),
        ("claude", haiku, "Agent  11 / ?  ", "0"),
        ("claude", haiku, "Agent  11 / ?  ", "fail"),
        (
            "claude",
            r#"{"type":"assistant","message":{"role":"assistant","content":[],"usage":{"input_tokens":3,"output_tokens":8}}}"#,
            "Agent  11 / ?  ",
            "",
        ),
    ] {
        show_context(h, stream, want, false, &[], window);
    }
    for (want, args) in [
        ("131K", vec![]),
        (
            "200K",
            vec![
                "--model",
                "opencode/deepseek-v4.1-flash-free",
                "--effort",
                "high",
            ],
        ),
        (
            "200K",
            vec![
                "--harness-arg=-m",
                "--harness-arg=opencode/deepseek-v4.1-flash-free",
            ],
        ),
        (
            "200K",
            vec!["--harness-arg=-m=opencode/deepseek-v4.1-flash-free"],
        ),
        (
            "200K",
            vec!["--harness-arg=--model=opencode/deepseek-v4.1-flash-free"],
        ),
        ("?", vec!["--model", "local/unlisted-model"]),
    ] {
        show_context(
            "opencode",
            include_str!("../data/run/opencode2-context.jsonl").trim(),
            &format!("Agent  7.42K / {want}  "),
            false,
            &args,
            "",
        );
    }
    codex_context();
    let hermes = include_str!("../data/run/hermes-context.jsonl");
    show_context("hermes", hermes, "Agent  14.6K / 262K  ", false, &[], "");
    show_context(
        "hermes",
        &hermes.replace("\"size\":262144,", ""),
        "Agent  14.6K / ?  ",
        false,
        &[],
        "",
    );
}

#[test]
fn test_steer_shown_on_the_run_screen() {
    let dir = Signals::new();
    let checks = dir.hold("checks");
    let mut r = Repo::new(OWNER, &cfg(ATM_YAML, "typecheck", &checks.cat()));
    let (ready, release) = hold_work(&mut r);
    let steers = [
        "write the notes file before the patch\nSTEER-1-TAIL read install.sh once and move on",
        "and name it after the issue\nSTEER-2-TAIL then run the tests",
    ];
    let thought =
        "Got it, I will write the notes file first.\nANSWER-1-TAIL then I go on with the patch";
    let said = "Named after the issue.\nANSWER-2-TAIL the tests come last";
    r.set("FAKE_PI_STEERS", "2");
    r.set("FAKE_PI_ANSWERS",json!([[{"type":"thinking","thinking":thought},{"type":"text","text":"Working."}],[{"type":"text","text":said}]]).to_string());
    let server = r.serve();
    let mut run = r
        .cmd(&["run", "--follow", "--harness", "pi", &r.issue(ISSUE)])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pipe = run.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(pipe).lines() {
            if tx.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    wait_for(|| ready.exists());
    let log = r.dir("issue-1").join("worker.jsonl");
    let mut pending = vec![];
    for (i, message) in steers.into_iter().enumerate() {
        pending.push(
            r.cmd(&["steer", "issue-1", message])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        wait_for(|| {
            fs::read_to_string(&log)
                .unwrap_or_default()
                .matches("\"type\":\"steer\"")
                .count()
                == i + 1
        });
    }
    release.writer().write_all(b"go\n").unwrap();
    for child in pending {
        let o = child.wait_with_output().unwrap();
        assert!(o.status.success());
        assert_eq!(
            stdout(&o) + &stderr(&o),
            "the agent of issue-1 took the message\n"
        );
    }
    let mut answers = 0;
    let mut events = vec![];
    while answers < 2 {
        let ev: Value =
            serde_json::from_str(&rx.recv_timeout(Duration::from_secs(60)).unwrap()).unwrap();
        if ev["answers"] == true {
            answers += 1;
        }
        events.push(ev);
    }
    let mut n = 0;
    for (i, e) in events.iter().enumerate() {
        if e["steer"].is_string() {
            n += 1;
            assert_eq!(events[i + 1]["answers"], true);
        } else if e["answers"] == true {
            assert!(!events[i - 1]["steer"].is_null());
        }
    }
    assert_eq!(n, 2);
    assert_eq!(events.last().unwrap()["says"], said);
    assert_eq!(events[events.len() - 4]["thinking"], thought);
    let mut a = terminal(&r, 120, 50, &["attach", "issue-1"]);
    let s = a.frame(&["↩ answer ✎", "Hallazgos", "╭─ Log"]);
    for (folded, tail) in [
        (
            "▸ ✉ steer: write the notes file before the patch",
            "STEER-1-TAIL read install.sh once and move on",
        ),
        (
            "▸ ↩ answer ∴ Got it, I will write the notes file first.",
            "ANSWER-1-TAIL then I go on with the patch",
        ),
        (
            "▸ ✉ steer: and name it after the issue",
            "STEER-2-TAIL then run the tests",
        ),
        (
            "▸ ↩ answer ✎ Named after the issue.",
            "ANSWER-2-TAIL the tests come last",
        ),
    ] {
        let unfolded = folded.replacen('▸', "▾", 1);
        has(&s, &[folded]);
        lacks(&s, &["TAIL"]);
        a.click(row(&s, folded));
        let open = a.frame(&[tail]);
        assert_eq!(open.matches("TAIL").count(), 1);
        has(&open, &[&unfolded]);
        a.click(row(&open, &unfolded));
        a.drawn(|s| !s.contains("TAIL") && s.contains(folded));
    }
    a.key("q");
    a.exit(0);
    checks.free();
    assert!(run.wait().unwrap().success());
    reader.join().unwrap();
    end_server(&r, server);
}
