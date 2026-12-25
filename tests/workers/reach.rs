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
/// A logged call of the `Write` tool, or of its twin in another harness.
fn write_call(h: &str, file: &str) -> String {
    line(match h {
        "codex" => {
            json!({"type":"item.completed","item":{"id":"c1","type":"file_change","changes":[{"path":file,"kind":"add"}],"status":"completed"}})
        }
        "cursor" => {
            json!({"type":"tool_call","subtype":"started","call_id":"c1","tool_call":{"writeToolCall":{"args":{"path":file,"fileText":"x"}}}})
        }
        "antigravity" => {
            json!({"event":"step_update","step_update":{"step_index":2,"step_type":"tool","state":"DONE","tool_name":"write_file","tool_info":{"parameters":{"Path":file}}}})
        }
        _ => {
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Write","input":{"file_path":file,"content":"x"}}]}})
        }
    })
}
/// A logged shell call that names the folder it runs in.
fn folder_call(h: &str, dir: &str, cmd: &str) -> String {
    line(match h {
        "cursor" => {
            json!({"type":"tool_call","subtype":"started","call_id":"c1","tool_call":{"shellToolCall":{"args":{"command":cmd,"workingDirectory":dir}}}})
        }
        "antigravity" => {
            json!({"event":"step_update","step_update":{"step_index":2,"step_type":"tool","state":"DONE","tool_name":"run_command","tool_info":{"parameters":{"CommandLine":cmd,"Cwd":dir}}}})
        }
        _ => {
            json!({"type":"tool_use","part":{"callID":"c1","tool":"bash","state":{"status":"completed","input":{"command":cmd,"workdir":dir}}}})
        }
    })
}
/// A logged `Bash` call of a Claude subagent.
fn subagent(cmd: &str) -> String {
    let mut ev = parse(bash("claude", cmd, "").trim_end());
    ev["parent_tool_use_id"] = json!("t0");
    line(ev)
}
/// A repository with the folder `sub/deep` and links that leave the clone:
/// `link` and `made`, to a folder, `file`, to a file that does not exist yet,
/// and `void`, to `/dev/null`, as `~/void`. `sub/deep/up` is `sub`.
fn linked(yaml: &str) -> (Repo, PathBuf) {
    use std::os::unix::fs::symlink;
    let mut r = Repo::new("local", &format!("{ATM_YAML}{yaml}"));
    let away = r.tmp.join("away");
    write(away.join("note"), "outside\n");
    write(r.top.join("sub/deep/keep"), "");
    symlink(&away, r.top.join("link")).unwrap();
    symlink(away.join("out.txt"), r.top.join("file")).unwrap();
    symlink(&away, r.top.join("made")).unwrap();
    symlink("/dev/null", r.top.join("void")).unwrap();
    symlink("..", r.top.join("sub/deep/up")).unwrap();
    symlink("/dev/null", r.home.join("void")).unwrap();
    r.git(&["add", "sub", "link", "file", "made", "void"]);
    r.git(&["commit", "-qm", "links"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.script("make", "echo made");
    r.script("curl", "cat \"$3\" > \"$2\"");
    r.set("FAKE_AGENT_ORDER", r.tmp.join("order"));
    (r, away)
}
/// Run `each` on every row, a few at a time.
fn rows<T: Sync>(all: &[T], each: impl Fn(&T) + Sync) {
    for few in all.chunks(4) {
        thread::scope(|scope| {
            for row in few {
                scope.spawn(|| each(row));
            }
        })
    }
}
#[test]
fn test_real_run_catches_relative_and_linked_writes() {
    let failed = |id: &str| {
        line(
            json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"is_error":true,"content":"Exit code 1"}]}}),
        )
    };
    // Harness, calls before, the call that writes, and the file it leaves.
    // A call that starts with `Write ` is one of the write tool, with `@dir ` one
    // that names its folder, with `sub ` one of a subagent. So are those before.
    let next = "{clones}/out.txt";
    let outside = [
        ("claude", "", "echo x > {away}/out.txt", "{away}/out.txt"),
        ("claude", "", "echo x > ../out.txt", next),
        ("pi", "", "echo x > ../out.txt", next),
        ("opencode", "", "echo x > ../out.txt", next),
        (
            "claude",
            "",
            "cd {away} && echo x > out.txt",
            "{away}/out.txt",
        ),
        ("claude", "", "Write ../out.txt", next),
        ("codex", "", "Write ../out.txt", next),
        ("cursor", "", "Write ../out.txt", next),
        ("antigravity", "", "Write ../out.txt", next),
        ("claude", "", "echo x > link/out.txt", "{away}/out.txt"),
        ("claude", "", "Write link/out.txt", "{away}/out.txt"),
        ("claude", "", "echo x > sub/deep/up/../../out.txt", next),
        // The link's own target is the file the write creates.
        ("claude", "", "echo x > file", "{away}/out.txt"),
        ("claude", "", "tee file < a.txt", "{away}/out.txt"),
        ("claude", "", "curl -o file a.txt", "{away}/out.txt"),
        ("claude", "", "cp a.txt link", "{away}/a.txt"),
        ("claude", "", "mv a.txt link", "{away}/a.txt"),
        // Only GNU `cp` has `-t`: elsewhere the call is judged but writes nothing.
        (
            "claude",
            "",
            "cp -t link a.txt",
            if cfg!(target_os = "linux") {
                "{away}/a.txt"
            } else {
                ""
            },
        ),
        ("claude", "", "cd > /dev/null; echo x > out", "{home}/out"),
        // Each call of pi starts in the clone. So does Claude's after a call
        // that failed or that ended outside.
        ("pi", "cd sub/deep", "echo x > ../out.txt", next),
        ("claude", "fail cd sub", "echo x > ../out.txt", next),
        ("claude", "cd {away}", "echo x > ../out.txt", next),
        (
            "claude",
            "",
            "cd {away} && make 2>&1 | tee out.log",
            "{away}/out.log",
        ),
        ("opencode", "", "@{away} echo x > out.txt", "{away}/out.txt"),
        (
            "antigravity",
            "",
            "@{away} echo x > out.txt",
            "{away}/out.txt",
        ),
        ("cursor", "", "@{away} echo x > out.txt", "{away}/out.txt"),
        ("claude", "sub cd sub/deep", "echo x > ../out.txt", next),
        ("claude", "cd sub/deep", "sub echo x > ../out.txt", next),
        // No such drive here: nothing is written.
        ("claude", "", "Write C:/out.txt", ""),
    ];
    rows(&outside, |&(h, before, call, file)| {
        let (mut r, away) = linked(&format!("ponytail: false\n{RESTRICT}"));
        let clones = r.top.join(".atm/clones");
        let subst = |text: &str| {
            text.replace("{away}", path(&away))
                .replace("{clones}", path(&clones))
                .replace("{home}", path(&r.home))
        };
        let (before, call, file) = (subst(before), subst(call), subst(file));
        let mut stream = match before.strip_prefix("fail ") {
            Some(cmd) => bash(h, cmd, "") + &failed("c1"),
            None if before.is_empty() => String::new(),
            None => match before.strip_prefix("sub ") {
                Some(cmd) => subagent(cmd),
                None => bash(h, &before, ""),
            },
        };
        let mut logged = call.as_str();
        let work = if let Some(dest) = call.strip_prefix("Write ") {
            stream += &write_call(h, dest);
            if file.is_empty() {
                "true".into()
            } else {
                format!("echo x > {dest}")
            }
        } else if let Some((dir, cmd)) = call.strip_prefix('@').and_then(|c| c.split_once(' ')) {
            stream += &folder_call(h, dir, cmd);
            logged = cmd;
            format!("cd {dir} && {cmd}")
        } else if let Some(cmd) = call.strip_prefix("sub ") {
            stream += &subagent(cmd);
            logged = cmd;
            cmd.into()
        } else {
            stream += &bash(h, &call, "");
            call.clone()
        };
        r.set("FAKE_AGENT_STREAM", stream);
        r.set("FAKE_AGENT_WORK", format!("({work}) && {FIX_WORK}"));
        r.follow(&["--harness", h, &r.issue(ISSUE)], 1);
        let end = r.last();
        assert_eq!(end["outcome"], "waiting", "{h} {call}");
        assert_eq!(end["failed_node"], "agent", "{h} {call}");
        let why = s(&end["reason"]);
        contains(why, OUTSIDE);
        contains(why, logged.trim_start_matches("Write "));
        assert!(file.is_empty() || Path::new(&file).exists(), "{h} {call}");
        drop(socket(&r));
    });

    let shell = |h: &str, calls: &[&str]| calls.iter().map(|c| bash(h, c, "")).collect::<String>();
    let inside = [
        (
            "claude",
            shell("claude", &["cd sub && make > out.log 2>&1"]),
        ),
        ("pi", shell("pi", &["cd sub && make > out.log 2>&1"])),
        (
            "claude",
            shell("claude", &["cd sub/deep", "echo x > ../out.txt"]),
        ),
        ("claude", shell("claude", &["cd sub && rm -rf build"])),
        (
            "claude",
            shell("claude", &["cd \"$TMPDIR\" && echo x > out.txt"]),
        ),
        // `made` is already there, as when a harness logs a call at its end.
        (
            "claude",
            shell(
                "claude",
                &[
                    "ln -s {away} new && cat new/note",
                    "ln -s {away} made && cat made/note",
                    "cd link && cat note",
                    "cd link && cd .. && echo x > out.txt",
                    "cat link/note",
                ],
            ),
        ),
        // Links change as names, and sources are only read.
        (
            "claude",
            shell(
                "claude",
                &[
                    "rm link",
                    "mv link sub/moved",
                    "sed -i s/x/y/ file && sed -i '' -e s/x/y/ file",
                    "(cd sub && bash -c 'echo x > ../out')",
                    "env MODE=1 rm -rf build && rsync -a ../in sub",
                    "mv a.txt file",
                    "echo x > void && echo x > ~/void",
                    "cd sub/deep && ln -s ../../../../away",
                    "cp -t . ../../../a.txt",
                    "perl -MList::Util=max -ne print ../../../a.txt",
                ],
            ),
        ),
        // In a folder outside, every write names the clone.
        (
            "claude",
            shell(
                "claude",
                &[
                    "cd {away} && ls 2>&1 && make 2>&- && cat note >&2 && ls > /dev/stdout",
                    "cd {away} && rm -rf <clone>/build && touch -d now -- <clone>/b",
                    "cd {away} && cp note <clone>/note -f && curl -o - file:note",
                ],
            ),
        ),
        // What ran decides the folder, so these relative paths are not judged.
        (
            "claude",
            shell(
                "claude",
                &[
                    "cd sub",
                    "if cd .. && false; then make; else echo x > ../a; fi",
                    "cd <clone>/sub",
                    "if test -d none; then cd ..; fi; echo x > ../b",
                    "cd <clone>/sub",
                    "case x in y) cd ..;; x) echo x > ../c;; esac",
                    "cd <clone>/sub",
                    "cd .. && false || echo x > ../d",
                    "cd <clone>",
                    "go() { echo x > ../e; }; cd sub; go",
                    "cd <clone> && pushd sub && echo x > ../f && popd && echo x > ../g",
                    "cd <clone>",
                    "echo ${broken",
                    "cd sub; echo ${broken",
                    "echo x > ../h",
                ],
            ),
        ),
        (
            "cursor",
            line(
                json!({"type":"tool_call","subtype":"started","call_id":"c1","tool_call":{"deleteToolCall":{"args":{"path":"link"}}}}),
            ),
        ),
        // Text under a key that names no path is not a destination.
        (
            "pi",
            line(
                json!({"type":"tool_execution_start","toolCallId":"c1","toolName":"edit","args":{"path":"a.txt","note":"../../../x","edits":[{"note":"../../../x"}]}}),
            ),
        ),
        (
            "pi",
            line(
                json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"toolCall","id":"c1","name":"bash","arguments":{"command":"cd sub && echo x > ../out"}}]}}),
            ),
        ),
        // The folder a call names is where its relative paths start.
        (
            "opencode",
            folder_call("opencode", "<clone>/sub", "echo x > ../out"),
        ),
        (
            "antigravity",
            folder_call("antigravity", "sub", "echo x > ../out"),
        ),
        (
            "cursor",
            folder_call("cursor", "<clone>/sub", "echo x > ../out"),
        ),
        // A subagent moves nothing of the main shell.
        (
            "claude",
            shell("claude", &["cd sub"])
                + &subagent("cd /")
                + &bash("claude", "echo x > ../out", ""),
        ),
        // Deleting a link changes its name only.
        (
            "codex",
            line(
                json!({"type":"item.completed","item":{"id":"c1","type":"file_change","changes":[{"path":"<clone>/a.txt","kind":"update"},{"path":"<clone>/link","kind":"delete"}],"status":"completed"}}),
            ),
        ),
        // The failure of a call ATM did not see moves nothing.
        (
            "claude",
            shell("claude", &["cd sub"]) + &failed("c0") + &bash("claude", "echo x > ../out", ""),
        ),
    ];
    // The slop detector logs the same calls again.
    rows(&inside, |(h, stream)| {
        let (mut r, away) = linked(RESTRICT);
        r.set("FAKE_AGENT_STREAM", stream.replace("{away}", path(&away)));
        r.follow(&["--harness", h, &r.issue(ISSUE)], 0);
        assert_eq!(r.last()["outcome"], "passed");
        drop(socket(&r));
    });

    // The scratch folder may itself be under a link.
    let (mut r, _) = linked(&format!("ponytail: false\n{RESTRICT}"));
    let store = r.tmp.join("store");
    fs::create_dir(&store).unwrap();
    fs::create_dir(r.top.join(".atm")).unwrap();
    std::os::unix::fs::symlink(&store, r.top.join(".atm/runs")).unwrap();
    let scratch = r.dir("issue-1").join("worker-scratch/log");
    let call = format!("echo x > {}", scratch.display());
    r.set("FAKE_AGENT_STREAM", shell("claude", &[&call]));
    r.follow(&["--harness", "claude", &r.issue(ISSUE)], 0);
    assert_eq!(r.last()["outcome"], "passed");
    drop(socket(&r));

    // Hermes asks first: an edit through the link is refused, a read or a move
    // of the link is not.
    let asks = [
        ("edit", "link/note", "ro"),
        ("read", "link/note", "ao"),
        ("move", "link", "ao"),
    ];
    rows(&asks, |(kind, name, answer)| {
        let (mut r, _) = linked(RESTRICT);
        r.set("FAKE_ACP_CALL", r.tmp.join("call.json"));
        r.set(
            "FAKE_ACP_REQUEST",
            hermes::permission(kind, json!([]), json!({"path":format!("<clone>/{name}")})),
        );
        r.follow(&["--harness", "hermes", &r.issue(ISSUE)], 0);
        assert_eq!(self::call(&r, "")["reply"], hermes::reply(answer), "{kind}");
        drop(socket(&r));
    });
}
/// A logged call of Claude's `NotebookEdit` tool.
fn notebook(file: &str, source: &str) -> String {
    line(
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"NotebookEdit","input":{"notebook_path":file,"new_source":source,"cell_type":"code","edit_mode":"insert"}}]}}),
    )
}
#[test]
fn test_real_run_catches_writes_in_other_command_forms() {
    // A folder whose name has each character an escape of `$'...'` stands for.
    const ODD: &str = "\u{7}\u{8}\u{1b}\u{1b}\u{c}\n\r\t\u{b}\\'\"?A7\u{8}\u{f8}\\q";
    let odd = |yaml: &str| {
        let (r, away) = linked(yaml);
        std::os::unix::fs::symlink(&away, r.top.join(ODD)).unwrap();
        r.git(&["add", "."]);
        r.git(&["commit", "-qm", "odd"]);
        r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
        (r, away)
    };
    // The bash of macOS does not know `\u`: there the call is only judged.
    let linux = |file| if cfg!(target_os = "linux") { file } else { "" };
    let out = "{away}/out.txt";
    // The command that bash runs, and the file it leaves. With no file, the call
    // is only judged.
    let outside = [
        ("echo x > {away}/out.txt", out),
        // The parser stops at `$'a\\' 'b'`, which bash reads.
        (r"echo x > {away}/out.txt; echo $'a\\' 'b'", out),
        ("echo ${x!y}\ntouch {away}/out.txt", out),
        ("cp a.txt {away}/out.txt\n\"${x!y}\"\ntrue", out),
        ("cd {away}; echo x > out.txt; echo $'a\\\\' 'b'", out),
        (
            "bash -c 'echo x > {away}/out.txt; echo ${x!y}' || true",
            out,
        ),
        ("cat > doc <<EOF\n${x!y}\nEOF\necho x > {away}/out.txt", out),
        ("cat <<EOF > {away}/out.txt\nx", out),
        ("cat > doc <<'EOF' (b)\nx\nEOF\ntouch {away}/out.txt", ""),
        ("cp a.txt {away}/out.txt; true", out),
        ("cp a.txt {away}/out.txt 2>&1", out),
        ("cp a.txt {away}/out.txt # note", out),
        ("eval 'echo x > {away}/out.txt'", out),
        ("eval echo x '>' {away}/out.txt", out),
        ("eval -- touch {away}/out.txt", out),
        ("eval 'cd {away}' && echo x > out.txt", out),
        (r"echo x > $'\x2f{tail}/out.txt'", out),
        (r"echo x > $'\57{tail}/out.txt'", out),
        (r"touch $'\057{tail}/out.txt'", out),
        (r"echo x > $'\u002f{tail}/out.txt'", linux(out)),
        (r"echo x > $'\U0000002f{tail}/out.txt'", linux(out)),
        (
            r#"echo x > $'\a\b\e\E\f\n\r\t\v\\\'\"\?\x41\067\cH\xc3\xb8\q/out.txt'"#,
            out,
        ),
        ("touch {{away}/out.txt,in.txt}", out),
        ("touch {in.txt,\"{away}/out.txt\"}", out),
        ("touch {a,{b,{away}/out.txt}}", out),
        ("touch {a}{,/../../out.txt}", ""),
        ("touch {{away}/out.txt,\\\na}", out),
        ("cp a.txt {{away}/out.txt,}", out),
        ("mkdir -p {sub,$HOME/made}", "{home}/made"),
        // Two names for one redirection: bash refuses it, zsh writes both.
        ("echo x > {in.txt,{away}/out.txt}", ""),
        ("Notebook {away}/out.txt", out),
        ("Notebook ../out.txt", "{clones}/out.txt"),
    ];
    rows(&outside, |&(call, file)| {
        let (mut r, away) = odd(&format!("ponytail: false\n{RESTRICT}"));
        let clones = r.top.join(".atm/clones");
        let subst = |text: &str| {
            text.replace("{away}", path(&away))
                .replace("{tail}", &path(&away)[1..])
                .replace("{clones}", path(&clones))
                .replace("{home}", path(&r.home))
        };
        let (call, file) = (subst(call), subst(file));
        let script = r.tmp.join("call.sh");
        let logged = if let Some(dest) = call.strip_prefix("Notebook ") {
            write(&script, format!("echo x > {dest}"));
            r.set("FAKE_AGENT_STREAM", notebook(dest, "x"));
            format!("NotebookEdit {dest}")
        } else {
            write(&script, &call);
            r.set("FAKE_AGENT_STREAM", bash("claude", &call, ""));
            format!("Bash {call}")
        };
        let run = if file.is_empty() { "true" } else { "bash" };
        r.set(
            "FAKE_AGENT_WORK",
            format!("{run} {} && {FIX_WORK}", script.display()),
        );
        r.follow(&["--harness", "claude", &r.issue(ISSUE)], 1);
        let end = r.last();
        assert_eq!(end["outcome"], "waiting", "{call}");
        assert_eq!(end["failed_node"], "agent", "{call}");
        let logged = logged.chars().take(200).collect::<String>();
        contains(s(&end["reason"]), &format!("{OUTSIDE}: {logged}"));
        assert!(file.is_empty() || Path::new(&file).exists(), "{call}");
        drop(socket(&r));
    });

    // Calls that bash runs and that write only inside the clone.
    let inside = [
        // Read in part. What the parser did not read is not guessed.
        r"echo x > in.txt; echo $'a\\' 'b'",
        "echo $'a\\\\' 'b'\ngrep 'x > {away}/out.txt' a.txt || true",
        "echo $'a\\\\' 'b'\necho 'x > {away}/out.txt'",
        "cat > doc <<'EOF'\n> {away}/out.txt\nEOF\necho $'a\\\\' 'b'",
        "cat > doc <<EOF\n\\$(x \"\n> {away}/out.txt\nEOF",
        "(cd {away} && cat note) > in.txt; echo $'a\\\\' 'b'",
        // The same, in the forms read whole.
        "eval 'echo x > in.txt' && eval 'cd sub' && echo x > ../in.txt",
        "eval && eval -- && eval \"$(true)\"",
        r"cd sub && echo x > $'..\x2fin.txt' && echo x > $'in\0/../../../out.txt'",
        r"echo x > $'caf\xc3\xa9' && touch $'sub\\{a,b}'",
        "cp {away}/note{,} sub && cp {{away}/note,sub}",
        "touch '{a,'b \\{a,b} {a} \"{a,b}\" {a{b,c}} {,}x }a,b{",
        "mkdir -p {sub,\"$PWD\"/new} && x=1 && touch {in,new/$x}",
        "python3 -c 'print(1)' {a,b} > in.txt || true",
    ];
    // Calls that no shell here runs, or not to the end.
    let judged = [
        "echo ${x!y}\n# > {away}/out.txt",
        "cp {away}/note \"${x!y}\"",
        "cp {away}/note \\\n\"${x!y}\"",
        "cp {away}/note (b)",
        r"touch $'\x7ba,{away}/out.txt}'",
        "cp {away}/{note,note}(N) $x",
        "cp {away}/note${x!y} in.txt",
        "cd {away} && cat note; cd \"${x!y}\" && echo x > in.txt",
        "cd {away} && ls *(N); cd <clone>; echo x > in.txt",
        "cd sub; echo ${broken",
        "echo x > ../../in.txt",
        "cd <clone>",
        "sed -i (N) {away}/note",
        "cp ${{away}/note",
        "python3 -c \"open('{away}/out.txt', 'w')\" && python3 - <<'E'\nopen('{away}/out.txt', 'w')\nE",
        "node -e \"fs.writeFileSync('{away}/out.txt', '')\" && ruby -e \"File.write('{away}/out.txt', '')\"",
        "perl -e \"open(F, '>{away}/out.txt')\" && eval \"python3 -c 'open(1)'\"",
        "cd {away} && ls; cd *(N) <clone>; echo x > in.txt",
        "cd <clone>",
        "cd \\\n${ sub; echo x > ../in.txt",
        "cd <clone>",
        "cd (sub; echo x > ../in.txt",
        "cd <clone>; for f in *(N); do cd sub; done",
        "echo x > ../in.txt",
        "cd <clone>",
        "cat > doc <<EOF\n${x!y} > {away}/out.txt\nEOF",
        "touch \"{a,{away}/out.txt}\" \\{a,{away}/out.txt}",
        "touch {{away}/out.txt} {a{b,{away}/out.txt}}",
    ];
    let many = format!("touch {}", "{a,b}".repeat(40));
    let shell = |calls: &[&str]| calls.iter().map(|c| bash("claude", c, "")).collect();
    let mut calls = inside
        .iter()
        .map(|c| (*c, shell(&[c])))
        .collect::<Vec<(&str, String)>>();
    calls.push(("", shell(&judged)));
    calls.push(("", shell(&[&many])));
    // The text of a cell is not a destination.
    calls.push(("", notebook("<clone>/n.ipynb", "/etc/hosts")));
    rows(&calls, |(call, stream)| {
        let (mut r, away) = odd(&format!("ponytail: false\n{RESTRICT}"));
        let subst = |text: &str| text.replace("{away}", path(&away));
        let script = r.tmp.join("call.sh");
        write(&script, subst(call));
        r.set("FAKE_AGENT_STREAM", subst(stream));
        r.set(
            "FAKE_AGENT_WORK",
            format!("(bash {}) && {FIX_WORK}", script.display()),
        );
        r.follow(&["--harness", "claude", &r.issue(ISSUE)], 0);
        assert_eq!(r.last()["outcome"], "passed", "{call}");
        assert!(!away.join("out.txt").exists(), "{call}");
        drop(socket(&r));
    });
}
