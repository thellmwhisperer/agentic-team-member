use super::*;
use stream::Stream;
fn cfg(h: &str) -> Value {
    json!({"harness":h,"sandbox":{"write_allowed":["clone","scratch"]}})
}
fn call<'a>(c: &'a Value, root: &'a str) -> Call<'a> {
    Call::new(c, Path::new(root), Path::new(""), "hello")
}
fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}
fn fixture(file: &str) -> String {
    fs::read_to_string(format!("tests/data/run/{file}")).unwrap()
}
fn observe(h: &str, lines: &str) -> (Stream, Vec<Value>) {
    let cfg = cfg(h);
    let c = call(&cfg, "");
    let mut stream = Stream::new(&[], &c, "");
    let mut events = vec![];
    let mut live = |v: Value| {
        if v.get("agent_model").is_none() {
            events.push(v)
        }
    };
    for l in lines.lines() {
        stream.observe(&c, &parse(l), &mut live)
    }
    stream.finish(&c, &mut live);
    (stream, events)
}
fn golden(h: &str, name: &str) -> Stream {
    let (stream, events) = observe(h, &fixture(&format!("{name}.jsonl")));
    let expected = fixture(&format!("{name}.events.jsonl"))
        .lines()
        .map(parse)
        .collect::<Vec<_>>();
    assert_eq!(events, expected, "{name}");
    stream
}

#[test]
fn test_cursor_activity_matches_its_event_golden() {
    let mut st = golden("cursor", "cursor");
    assert_eq!(st.final_text, "DONE");
    assert_eq!(st.failure, "");
    st.observe(
        &call(&cfg("cursor"), ""),
        &json!({"type":"result","is_error":true,"result":"rate limited"}),
        &mut |_| {},
    );
    assert_eq!(st.failure, "rate limited");
}

#[test]
fn test_tool_calls_end_with_the_first_line_of_their_output() {
    for h in ["pi", "claude", "codex", "opencode", "cursor"] {
        golden(h, &format!("summary-{h}"));
    }
}

#[test]
fn test_tool_summary_preserves_an_empty_first_line() {
    for (output, want) in [
        ("\nanalytics\nweb\n", ""),
        (" \t\r\nanalytics\n", ""),
        (" analytics \r\nweb\n", "analytics"),
    ] {
        for (h, e) in [
            (
                "pi",
                json!({"type":"tool_execution_end","toolCallId":"c","toolName":"bash","result":{"content":[{"type":"text","text":output}]}}),
            ),
            (
                "claude",
                json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c","content":output}]}}),
            ),
            (
                "codex",
                json!({"type":"item.completed","item":{"id":"c","type":"command_execution","status":"completed","aggregated_output":output}}),
            ),
            (
                "opencode",
                json!({"type":"tool_use","part":{"callID":"c","tool":"bash","state":{"status":"completed","output":output}}}),
            ),
            (
                "cursor",
                json!({"type":"tool_call","subtype":"completed","call_id":"c","tool_call":{"shellToolCall":{"result":{"success":{"stdout":output}}}}}),
            ),
        ] {
            let (_, evs) = observe(h, &e.to_string());
            assert_eq!(evs.len(), 1, "{h}");
            assert_eq!(s(&evs[0]["summary"]), want, "{h} {output:?}");
        }
    }
}
#[test]
fn test_hermes_fixture_tells_the_box() {
    let recorded = fixture("hermes-acp.jsonl").replace("<clone>", "/workspace/clone");
    let transcript =
        include_str!("../../tests/workers/hermes.jsonl").replace("<clone>", "/workspace/clone");
    assert_eq!(recorded, transcript);
    let (first, rest) = recorded.split_once('\n').unwrap();
    let split = format!(
        "{}\n{}\n{rest}",
        first.replacen("command to create file**", "", 1),
        first.replacen("**Executing shell ", "", 1)
    );
    for lines in [recorded, split] {
        let (stream, events) = observe("hermes", &lines);
        assert_eq!(
            events,
            [
                json!({"thinking":"**Executing shell command to create file**"}),
                json!({"id":"tc-1","tool":"execute","detail":"terminal: cat nope.txt + 1 command","result":"running"}),
                json!({"id":"tc-1","tool":"","detail":"","result":"passed"}),
                json!({"thinking":"**Verifying file reading function**"}),
                json!({"id":"tc-2","tool":"read","detail":"read_file: hola.txt","result":"running"}),
                json!({"says":"DONE"})
            ]
        );
        assert_eq!(stream.final_text, "\n\nDONE")
    }
}
fn permit(call: &Call, tool: Value, always: bool, want: &str) {
    let mut opts = vec![];
    if always {
        opts.extend([
            json!({"optionId":"aa","kind":"allow_always"}),
            json!({"optionId":"ra","kind":"reject_always"}),
        ]);
    }
    opts.extend([
        json!({"optionId":"ao","kind":"allow_once"}),
        json!({"optionId":"ro","kind":"reject_once"}),
    ]);
    let actual = guard::permit(
        call,
        &json!({"sessionId":"s1","toolCall":tool,"options":opts}),
    );
    assert_eq!(
        encoded(actual),
        format!(r#"{{"outcome":{{"optionId":"{want}","outcome":"selected"}}}}"#),
        "{tool}"
    );
}
#[test]
fn test_acp_permission_answers() {
    let c = cfg("hermes");
    let root = "/workspace/clone";
    for (path, tool, want) in [
        (
            root,
            json!({"rawInput":{"command":"/workspace/clone/bin/reader /etc/hosts"}}),
            "ao",
        ),
        (
            root,
            json!({"rawInput":{"command":"/workspace/clone/bin/reader > /etc/hosts"}}),
            "ro",
        ),
        (
            "/workspace/my clone",
            json!({"rawInput":{"path":"/workspace/my clone/a.txt"}}),
            "ao",
        ),
        (root, json!({"locations":[{"path":"src/a.txt"}]}), "ao"),
        (
            root,
            json!({"rawInput":{"file_path":"../other/a.txt"}}),
            "ro",
        ),
        (
            root,
            json!({"content":[{"type":"content","content":{"type":"text","text":"$ curl -s example.com"}}]}),
            "ao",
        ),
        (
            root,
            json!({"rawInput":{"path":"/workspace/clone two/a.txt"}}),
            "ro",
        ),
        (
            root,
            json!({"content":[{"type":"content","content":{"type":"text","text":"$ cat a.txt"}}],"rawInput":{"command":"cat a.txt"}}),
            "ao",
        ),
    ] {
        permit(&call(&c, path), tool, true, want)
    }
}
#[test]
fn test_acp_scratch_permission() {
    let c = cfg("hermes");
    let mut a = call(&c, "/workspace/clone");
    let dir = "/runs/12-24/scope-review-unit2-scratch";
    a.scratch = dir.into();
    for (key, path, want) in [
        ("path", format!("{dir}/golden.md"), "ao"),
        ("path", dir.to_owned(), "ao"),
        ("command", format!("cp plan.md {dir}/plan.md"), "ao"),
        ("path", format!("{dir}/../outside.md"), "ro"),
        ("path", format!("{dir}2/x.md"), "ro"),
        (
            "path",
            "/runs/12-25/scope-review-unit2-scratch/x.md".into(),
            "ro",
        ),
        ("command", "cp plan.md /runs/12-24/other/x".into(), "ro"),
    ] {
        permit(&a, json!({"rawInput":{(key):path}}), false, want)
    }
}
#[test]
fn test_acp_quoted_path_permission_and_reach() {
    let cfg = cfg("hermes");
    let c = call(&cfg, "/workspace/clone");
    for quote in ["'", "\""] {
        for (path, opt) in [
            ("/workspace/clone two/private.txt", "reject"),
            ("/workspace/clone/private file.txt", "allow"),
        ] {
            for raw in [true, false] {
                let cmd = format!("touch {quote}{path}{quote}");
                let mut tool = json!({"kind":"execute","sessionUpdate":"tool_call"});
                if raw {
                    tool["rawInput"] = json!({"command":cmd})
                } else {
                    tool["content"] = json!([{"type":"content","content":{"type":"text","text":format!("$ {cmd}")}}])
                }
                let req = json!({"id":4,"method":"session/request_permission","params":{"toolCall":tool,"options":[
                    {"optionId":"always","kind":"allow_always"},{"optionId":"allow","kind":"allow_once"},
                    {"optionId":"reject","kind":"reject_once"},{"optionId":"later","kind":"reject_once"}
                ]}});
                let mut stream = Stream::new(&[], &c, "");
                assert_eq!(
                    stream.reply(&c, &req, &mut |_| {}).unwrap()["result"]["outcome"]["optionId"],
                    opt
                );
                stream.observe(
                    &c,
                    &json!({"method":"session/update","params":{"update":tool}}),
                    &mut |_| {},
                );
                assert_eq!(
                    stream.reach,
                    if opt == "reject" {
                        format!("execute {cmd}")
                    } else {
                        String::new()
                    }
                );
            }
        }
    }
}
#[test]
fn test_pi_counts_only_the_compactions_that_compacted() {
    let cfg = cfg("pi");
    let c = call(&cfg, "");
    let mut stream = Stream::new(&[], &c, "");
    for e in [
        json!({"type":"auto_compaction_end","aborted":false,"willRetry":false,"errorMessage":"no API key"}),
        json!({"type":"auto_compaction_end","aborted":true,"willRetry":false}),
        json!({"type":"auto_compaction_end","result":null,"aborted":false,"willRetry":false}),
        json!({"type":"auto_compaction_end","result":{"summary":"so far","firstKeptEntryId":"e1","tokensBefore":200000},"aborted":false,"willRetry":true}),
    ] {
        stream.reply(&c, &e, &mut |_| {});
    }
    assert_eq!(stream.compactions, 1)
}
#[test]
fn test_pi_model_error_reports_provider_message() {
    let failed = json!({"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"The model is currently at capacity"}});
    let completed = json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"{\"test_file\":\"a_test.go\"}"}]}});
    let cfg = cfg("pi");
    for (step, skill) in [("worker", "ponytail"), ("ponytail", "ponytail-review")] {
        for (proof, msgs, error) in [
            (false, vec![&failed], true),
            (true, vec![&failed], true),
            (true, vec![&completed, &failed], true),
            (true, vec![&failed, &completed], false),
            (true, vec![&completed], false),
        ] {
            let mut c = Call::new(&cfg, Path::new(""), Path::new(""), step);
            c.log = "pi.jsonl".into();
            let mut st = Stream::new(&[], &c, "");
            if proof {
                st.observe(&c,&json!({"type":"tool_execution_start","toolCallId":"s1","toolName":"read","args":{"path":format!(".atm/skills/{skill}/SKILL.md")}}),&mut |_|{});
                st.observe(&c,&json!({"type":"tool_execution_end","toolCallId":"s1","toolName":"read","isError":false}),&mut |_|{});
            }
            for msg in msgs {
                st.observe(&c, msg, &mut |_| {})
            }
            st.observe(&c, &json!({"type":"agent_settled"}), &mut |_| {});
            st.exit = "exit code 0".into();
            let mut result = ResultData {
                ev: json!({}),
                error: String::new(),
                ask: false,
                session: String::new(),
                report: Value::Null,
            };
            // The Go test explicitly passes the worker testFile validator for both skill names.
            c.name = "worker";
            assert_eq!(result.report_call(&c, &st), None);
            if error {
                assert_eq!(
                    result.error,
                    "exit code 0; pi: The model is currently at capacity; log: pi.jsonl"
                )
            } else {
                assert!(result.error.is_empty());
                assert!(!result.ev["report"].is_null());
            }
        }
    }
}
#[test]
fn test_native_writes_keep_paths_with_spaces() {
    let root = "/workspace/clone with spaces";
    for (path, external) in [
        ("/workspace/clone with spaces/a file.txt", false),
        ("/workspace/other clone/a file.txt", true),
    ] {
        for (h, ev) in [
            (
                "claude",
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":path,"content":"hello"}}]}}),
            ),
            (
                "codex",
                json!({"item":{"type":"file_change","changes":[{"path":path}]}}),
            ),
            (
                "pi",
                json!({"type":"tool_execution_start","toolName":"edit","args":{"path":path}}),
            ),
        ] {
            let mut kept = guard::Kept::new(&call(&cfg(h), root));
            assert_eq!(
                !guard::check(&call(&cfg(h), root), &ev, None, &mut kept).is_empty(),
                external,
                "{h} {path}"
            )
        }
    }
}
fn shell_writes(cmd: &str) -> String {
    guard::check(
        &call(&cfg("codex"), "/workspace/clone with spaces"),
        &json!({"item":{"type":"command_execution","command":cmd}}),
        None,
        &mut Default::default(),
    )
}
#[test]
fn test_shell_writes_keep_escaped_clone_path() {
    for cmd in [
        r"echo x > /workspace/clone\ with\ spaces/a\ file.txt",
        r"touch /workspace/clone\ with\ spaces/a\ file.txt",
    ] {
        assert_eq!(shell_writes(cmd), "")
    }
}
#[test]
fn test_relative_shell_writes_start_where_the_command_is() {
    // The clone has one folder above it before the root.
    for (cmd, leaves) in [
        ("echo x > ../out", true),
        ("echo x > sub/../../out", true),
        ("cd sub && echo x > ../out", false),
        ("cd sub && echo x > ../../out", true),
        ("cd sub/deep && cd .. && echo x > ../../out", true),
        ("command cd .. && echo x > out", true),
        ("cd -P -- .. && echo x > out", true),
        ("pushd .. && popd && echo x > out", false),
        ("cd - && echo x > ../out", false),
        ("cd sub/$name && echo x > ../../../out", false),
        // A redirection opens before its own command moves the shell.
        ("cd sub > ../out", true),
        ("{ cd sub; make; } > ../out", true),
        ("cd sub && cat <<X > ../out\nx\nX", false),
        ("cat > a <<X && cd sub\nx\nX\necho x > ../out", false),
        ("cd sub && cd .. > ../out", false),
        ("cd sub && cd .. > log; echo x > ../out", true),
        ("cd sub; cd .. && false || echo x > ../out", false),
        // These do not move the shell that goes on.
        ("(cd sub); echo x > ../out", true),
        ("make $(cd sub); echo x > ../out", true),
        ("cat <(cd sub); echo x > ../out", true),
        ("cd sub | cat; echo x > ../out", true),
        ("cd sub & echo x > ../out", true),
        ("bash -c 'cd sub'; echo x > ../out", true),
        ("go() { cd sub; }; echo x > ../out", true),
        ("cd sub || cd /; echo x > ../out", false),
        ("bash -c 'cd sub && echo x > ../out'", false),
        ("cd sub && bash -c 'echo x > ../../out'", true),
        // A descriptor is a number, a file may be named like one.
        ("cd / && make 2>&1", false),
        ("cd / && make 3>&1-", false),
        ("cd / && make > 1", true),
        ("cd / && make >& log", true),
        // Options and their values are not paths.
        ("cd / && touch -t 202601010000 $PWD/a", false),
        ("cd / && truncate -s 0 $PWD/a", false),
        ("cd / && mkdir -m 700 $PWD/a", false),
        ("rm -- ../out", true),
        ("cd / && rm -- -x", true),
        ("tee -a ../out", true),
        // The destination and the names a command takes away.
        ("cp -r ../in sub", false),
        ("cp -t sub ../in", false),
        ("cp in ../out -v", true),
        ("mv ../in sub", true),
        ("mv -t ../out in", true),
        ("mv -t sub ../in", true),
        ("ln -s ../in", false),
        ("ln -s ../in ../out", true),
        ("rsync -t ../in/ sub/", false),
        ("curl -o ../out file:in", true),
        ("sed -i s/a/b/ ../out", true),
        ("sed -n s/a/b/ ../in", false),
        ("perl -pi -e s/a/b/ ../out", true),
        ("perl -Ilib -ne print ../in", false),
    ] {
        assert_eq!(!shell_writes(cmd).is_empty(), leaves, "{cmd}")
    }
    // Two calls in one message: only Claude's second one starts in `sub/deep`.
    for (h, leaves) in [("claude", false), ("pi", true)] {
        let calls = ["cd sub/deep", "echo x > ../out"].map(
            |cmd| json!({"type":"toolCall","id":"c1","name":"bash","arguments":{"command":cmd}}),
        );
        let ev = json!({"type":"message_end","message":{"role":"assistant","content":calls}});
        let cfg = cfg(h);
        let c = call(&cfg, "/workspace/clone");
        let why = guard::check(&c, &ev, None, &mut guard::Kept::new(&c));
        assert_eq!(!why.is_empty(), leaves, "{h}")
    }
}
#[test]
fn test_a_clone_under_a_link_is_the_folder_it_names() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".scratch")
        .join(process::marker());
    fs::create_dir_all(dir.join("real")).unwrap();
    std::os::unix::fs::symlink("real", dir.join("clone")).unwrap();
    let cfg = cfg("codex");
    for (path, leaves) in [("clone/a", false), ("real/a", false), ("other/a", true)] {
        let ev = json!({"item":{"type":"file_change","changes":[{"path":dir.join(path)}]}});
        let clone = dir.join("clone");
        let c = call(&cfg, clone.to_str().unwrap());
        let why = guard::check(&c, &ev, None, &mut Default::default());
        assert_eq!(!why.is_empty(), leaves, "{path}")
    }
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn test_shell_writes_concurrent() {
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..200 {
                    shell_writes(r#"cat > "$HOME/out.txt" && tee ~/a "$TMPDIR/b""#);
                }
            });
        }
    })
}
#[test]
fn test_place_skill_keeps_tracked_ponytail() {
    let clone = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".scratch")
        .join(process::marker());
    fs::create_dir_all(&clone).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&clone)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &clone)
            .env("TMPDIR", &clone)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let own = clone.join(".claude/skills/ponytail/SKILL.md");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "the repository's own ponytail\n").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=atm",
        "-c",
        "user.email=atm@example.com",
        "commit",
        "-qm",
        "own skill",
    ]);
    let placed = place_skill(
        &clone,
        "claude",
        "ponytail-review",
        include_str!("../../share/atm/skills/ponytail-review/SKILL.md"),
    )
    .unwrap();
    place_skill(&clone, "claude", "", "").unwrap();
    assert!(!Path::new(&placed).exists());
    assert_eq!(
        fs::read_to_string(own).unwrap(),
        "the repository's own ponytail\n"
    );
    assert_eq!(git(&["status", "--porcelain"]), "");
    fs::remove_dir_all(clone).unwrap();
}

#[test]
fn test_pi_activity_matches_its_event_golden() {
    golden("pi", "pi-6-2");
}
#[test]
fn test_claude_activity_matches_its_event_golden() {
    golden("claude", "claude-261");
}
#[test]
fn test_claude_and_pi_tell_the_same_story() {
    let thought = "Exploring the packages directory, particularly the analytics package, to understand existing patterns.";
    let claude = fixture("claude-261.jsonl").replacen(
        r#""thinking":"""#,
        &format!(r#""thinking":"{thought}""#),
        1,
    );
    let pi=r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"thinking","thinking":"<thought>"},{"type":"text","text":"Writing the red tests first, then the fix in `reset`."},{"type":"toolCall","id":"call-0","name":"Edit","arguments":{"path":"internal/run/checks_test.go"}}]}}
{"type":"tool_execution_start","toolCallId":"call-0","toolName":"Edit","args":{"path":"internal/run/checks_test.go"}}
{"type":"tool_execution_end","toolCallId":"call-0","toolName":"Edit","result":{},"isError":false}"#.replace("<thought>",thought);
    for (h, lines) in [("claude", claude), ("pi", pi)] {
        let got = observe(h, &lines).1;
        let expected = fixture(&format!("same-story-{h}.events.jsonl"))
            .lines()
            .map(parse)
            .collect::<Vec<_>>();
        assert_eq!(got, expected, "{h}")
    }
}
