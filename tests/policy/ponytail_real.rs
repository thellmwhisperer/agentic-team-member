use super::*;
use common::pty::Pty;
use std::io::{BufRead, BufReader, Write};
#[test]
fn test_real_run_restores_ignored_files() {
    let install = r#"if test -d cache; then test "$(cat cache/modified)" = before && test "$(cat cache/deleted)" = before && test ! -L cache/type && test "$(cat cache/type)" = before; else mkdir cache; for f in modified deleted type; do echo before > "cache/$f"; done; fi"#;
    let mut r = Repo::new("local", &config(ATM_YAML, "install", install));
    write(r.top.join(".gitignore"), "cache/\n");
    r.git(&["add", ".gitignore"]);
    r.git(&["commit", "-qm", "ignore install state"]);
    r.set("FAKE_AGENT_WORK",format!("{FIX_WORK}; echo changed > cache/modified; rm cache/deleted cache/type; ln -s ../a.txt cache/type"));
    r.follow(&[&r.issue(ISSUE)], 0);
}
#[test]
fn test_ponytail_cut_kept_when_its_commands_leave_ignored_files() {
    for (work, rejected) in [
        (
            "echo fixed > a.txt; mkdir -p .tmp/go-build/00; echo cache > .tmp/go-build/00/x",
            json!([]),
        ),
        (
            "echo fixed > a.txt; git init -q .tmp/llama.cpp; echo x > .tmp/llama.cpp/f; git -C .tmp/llama.cpp add f; git -C .tmp/llama.cpp -c user.name=a -c user.email=a@a commit -qm x",
            json!([]),
        ),
        (
            "echo fixed > a.txt; mkdir -p .tmp/mod/m; echo x > .tmp/mod/m/f; chmod -R a-w .tmp/mod",
            json!([]),
        ),
        (
            "echo fixed > a.txt; echo new > c.txt",
            json!([{"path":"c.txt","reason":"the cut adds c.txt"}]),
        ),
    ] {
        let cfg = config(
            ATM_YAML,
            "delivery",
            r#"{ ls -A .tmp 2>/dev/null | grep . || echo none; ls c.txt 2>/dev/null; git show HEAD:a.txt; } > "$ATM_TEST_OUT""#,
        );
        let mut r = Repo::new(PROJECT, &cfg);
        let out = r.tmp.join("delivered");
        r.set("ATM_TEST_OUT", &out);
        r.set("FAKE_AGENT_WORK", format!("{WORK}{FIX_TEST}"));
        r.set("FAKE_PONYTAIL_WORK", work);
        r.set("FAKE_PONYTAIL_REPORT", CUT);
        amend(&r, &[(".gitignore", "/.tmp/\n")]);
        let rep = passed_report(&r);
        let n = node(&rep, "ponytail");
        assert_eq!(n["kept"], true, "{work}: {n}");
        assert_eq!(n["rejected_files"], rejected);
        assert_eq!(read(out), "none\nfixed\n");
    }
}
fn attach(r: &Repo, disabled: bool, live: bool) {
    let mut cmd = r.cmd(&["attach", "issue-1"]);
    cmd.env("TERM", "xterm-256color").env("NO_COLOR", "");
    let mut p = Pty::spawn(cmd, 120, 50);
    let text = if live {
        p.sees(|s| s.contains("╭─ Agent") && s.contains("q detach"))
    } else {
        p.drawn(|s| s.contains("q close"))
    };
    p.key("q");
    p.exit(0);
    if !live {
        contains(&text, "Checks");
        contains(&text, "Delivery");
    }
    assert_ne!(text.contains("Slop detector"), disabled, "{text}");
}
fn server_end(r: &Repo, server: &mut std::process::Child) {
    let _ = fs::remove_file(r.top.join(".atm/atm.sock"));
    within(Duration::from_secs(10), "serve exit", || {
        server.try_wait().unwrap().is_some()
    });
    assert!(server.wait().unwrap().success());
}
#[test]
fn test_ponytail_off_by_config() {
    for (harness, skills) in [
        ("claude", ".claude/skills"),
        ("codex", ".agents/skills"),
        ("opencode", ".opencode/skills"),
        ("pi", ".atm/skills"),
        ("cursor", ".cursor/skills"),
        ("hermes", ""),
    ] {
        for setting in ["false", "absent", "true"] {
            let mut cfg = config(ATM_YAML, "delivery", "printf delivered > delivered");
            if setting != "absent" {
                cfg += &format!("ponytail: {setting}\n");
            }
            let disabled = setting == "false";
            let mut r = Repo::new("local", &cfg);
            let call = r.tmp.join("call");
            r.set("FAKE_AGENT_CALL", &call);
            r.set("FAKE_ACP_CALL", &call);
            r.set("FAKE_AGENT_WORK",format!(r#"for dir in .claude/skills .agents/skills .opencode/skills .atm/skills .cursor/skills; do
test ! -e "$dir/ponytail" && test ! -e "$dir/ponytail-review" || exit 1
done; {FIX_WORK}"#));
            if harness != "hermes" {
                r.set("FAKE_PONYTAIL_WORK",format!("test -f {skills}/ponytail-review/SKILL.md && git check-ignore -q {skills}/ponytail-review/SKILL.md"));
            }
            let ready = r.tmp.join("ready");
            let release = r.tmp.join("release");
            if harness == "claude" {
                fs::create_dir_all(&ready).unwrap();
                r.set("FAKE_AGENT_BARRIER_READY", &ready);
                r.set("FAKE_AGENT_BARRIER_RELEASE", &release);
            }
            let mut server = r.serve();
            let mut follow = r
                .cmd(&["run", "--follow", "--harness", harness, &r.issue(ISSUE)])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            if harness == "claude" {
                let stdout = follow.stdout.take().unwrap();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        if let Ok(v) = serde_json::from_str::<V>(&line)
                            && v["step"] == "agent"
                            && v["state"] == "started"
                        {
                            let _ = tx.send(());
                        }
                    }
                });
                rx.recv_timeout(Duration::from_secs(60)).unwrap();
                wait_for("hold claude", || fs::read_dir(&ready).unwrap().count() == 1);
                attach(&r, disabled, true);
                write(release, "");
            }
            let out = follow.wait_with_output().unwrap();
            assert!(out.status.success(), "{harness} {setting}: {out:?}");
            let data = serde_json::from_str::<V>(&read(call)).unwrap();
            let args = arr(&data["args"]).iter().map(s).collect::<Vec<_>>();
            let prompt = match harness {
                "hermes" => s(&data["session/prompt"]["prompt"][0]["text"]).to_owned(),
                "pi" => {
                    s(&serde_json::from_str::<V>(s(&data["stdin"])).unwrap()["message"]).to_owned()
                }
                _ => s(&data["stdin"]).to_owned(),
            };
            assert!(!prompt.is_empty(), "{harness}: {data}");
            assert!(
                !prompt.contains("ponytail")
                    && !args.join(" ").contains("ponytail")
                    && !args.contains(&"--skill"),
                "{harness}: {data}"
            );
            let rep = r.report("issue-1");
            let n = node(&rep, "ponytail");
            assert_eq!(rep["failed_node"], "");
            for step in ["checks", "delivery"] {
                assert_eq!(node(&rep, step)["result"], "passed");
            }
            let log = r.tmp.join("call.ponytail");
            if disabled {
                assert_eq!(n["result"], "skipped");
                assert_eq!(n["reason"], "skipped by configuration: ponytail: false");
                assert!(n["kept"].is_null());
                assert!(s(&n["started_at"]).is_empty());
                for p in [
                    log,
                    r.dir("issue-1").join("ponytail.jsonl"),
                    r.dir("issue-1").join("brief-ponytail.md"),
                ] {
                    assert!(!p.exists(), "{p:?}")
                }
            } else {
                assert_eq!(n["result"], "passed");
                assert!(n["kept"].is_boolean());
                assert!(!s(&n["started_at"]).is_empty());
                contains(&read(log), "ponytail-review");
            }
            let sock = r.top.join(".atm/atm.sock");
            let mut conn = std::os::unix::net::UnixStream::connect(
                sock.strip_prefix(env!("CARGO_MANIFEST_DIR"))
                    .unwrap_or(&sock),
            )
            .unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(60)))
                .unwrap();
            writeln!(conn, "{}", json!({"cmd":"attach","run":"issue-1"})).unwrap();
            let mut done = false;
            for line in BufReader::new(conn).lines() {
                let frame: V = serde_json::from_str(&line.unwrap()).unwrap();
                assert!(frame.get("error").is_none(), "{frame}");
                if disabled {
                    assert_ne!(frame["event"]["step"], "ponytail");
                }
                if frame.get("run").is_some() {
                    done = true;
                    break;
                }
            }
            assert!(done);
            if harness == "claude" {
                let out = output(
                    r.cmd(&["attach", "issue-1"])
                        .env("NO_COLOR", "1")
                        .env("TERM", "xterm-256color"),
                    0,
                );
                assert_ne!(
                    (stdout(&out) + &stderr(&out)).contains("slop detector"),
                    disabled,
                    "{out:?}"
                );
                attach(&r, disabled, false);
                server_end(&r, &mut server);
                server = r.serve();
                attach(&r, disabled, false);
            }
            server_end(&r, &mut server);
        }
    }
}
fn real_cut(work: &str, report: &str, lint: &str, delivered: &str, rejected: &[&str]) {
    let delivery = r#"{ git show HEAD:a.txt; git log -1 --format=%s; git diff --name-only HEAD~1 HEAD -- x.go y.go z.txt run.go dryrun.go run.go.bak d/run.go; } > "$ATM_TEST_OUT"; mkdir -p "$ATM_TEST_OUT.tombs"; if [ -d .slop/tombstones ]; then cp .slop/tombstones/*.yml "$ATM_TEST_OUT.tombs/" && bash "$ATM_TEST_SLOPSLINT" tombstone check --repo-root "$PWD"; fi"#;
    let cfg = config(
        &config(&config(ATM_YAML, "typecheck", BUILD), "lint", lint),
        "delivery",
        delivery,
    );
    let mut r = Repo::new(PROJECT, &cfg);
    pair_tools(&mut r);
    let out = record_delivery(&mut r, work, report);
    r.set("FAKE_AGENT_WORK",format!("{WORK}{FIX_TEST}; {SEED}; mkdir -p d; for f in run.go dryrun.go run.go.bak d/run.go; do printf 'v1\\nextra\\n' > $f; done"));
    amend(
        &r,
        &[(
            ".slop/config.yml",
            include_str!("../data/run/own/.slop/config.yml"),
        )],
    );
    let rep = passed_report(&r);
    let n = node(&rep, "ponytail");
    assert_eq!(n["kept"], !delivered.is_empty(), "{n}");
    assert_eq!(
        arr(&n["rejected_files"])
            .iter()
            .map(|f| s(&f["path"]))
            .collect::<Vec<_>>(),
        rejected
    );
    let got = read(out);
    if delivered.is_empty() {
        assert!(!got.contains("ponytail:"));
    } else {
        assert_eq!(got, delivered);
    }
    let mut examples = Vec::new();
    for file in fs::read_dir(r.tmp.join("delivered.tombs"))
        .unwrap()
        .flatten()
    {
        let v: V = serde_yaml::from_str(&read(file.path())).unwrap();
        for proof in arr(&v["incident"]["evidence"]) {
            examples.push(s(&proof["example"]).to_string());
        }
    }
    for f in arr(&serde_json::from_str::<V>(report).unwrap()["findings"]) {
        if delivered.is_empty() || rejected.contains(&s(&f["file"])) {
            continue;
        }
        let mut want = s(&f["finding"]).to_owned();
        let sentence = s(&f["issue_sentence"]);
        if !sentence.is_empty() {
            want += &format!("\nissue_sentence: {sentence}");
        }
        assert!(examples.contains(&want), "{examples:?} missing {want:?}");
    }
}
#[test]
fn test_real_ponytail_keeps_a_cut_that_quotes_the_issue() {
    let xy = format!("{X}; {Y}");
    let xyz = format!("{xy}; echo broken > z.txt");
    let all = dependent(&["x.go", "y.go", "z.txt"]);
    let one = "fixed\nponytail: 1 cuts\n";
    let two = "fixed\nextra\nmore\nponytail: 2 cuts\nx.go\ny.go\n";
    real_cut(FIX, &quoted(), "", one, &[]);
    real_cut(
        FIX,
        &CUT.replace(
            r#""issue_sentence": """#,
            r#""issue_sentence": "Retry \"once\".\npath: C:\\tmp\t# quote""#,
        ),
        "",
        one,
        &[],
    );
    real_cut(&xy, &dependent(&["x.go", "y.go"]), "", two, &[]);
    real_cut(&xyz, &all, NAMED, two, &["z.txt"]);
    real_cut(&xyz, &all, ANON, two, &["z.txt"]);
    real_cut(&xyz, &all, NONE, "", &["x.go", "y.go", "z.txt"]);
    real_cut("echo broken > a.txt", CUT, "", "", &["a.txt"]);
    real_cut(
        "echo broken > z.txt",
        &dependent(&["z.txt"]),
        NAMED,
        "",
        &["z.txt"],
    );
    real_cut(FIX, &missing(), "", "", &["a.txt"]);
    for diagnostic in [
        "dryrun.go:1: broken",
        "run.go.bak:1: broken",
        "d/run.go:1: broken",
        r"d\run.go:1: broken",
        "./d/run.go:1: broken",
    ] {
        let path = diagnostic.split(':').next().unwrap().replace('\\', "/");
        let bad = path.trim_start_matches("./");
        real_cut(
            &format!("echo v2 > run.go; echo broken > {bad}"),
            &dependent(&["run.go", bad]),
            &format!(
                r#"! grep -q broken {bad} || {{ printf "%s\n" "{}"; exit 1; }}"#,
                diagnostic.replace('\\', "\\\\")
            ),
            "fixed\nextra\nmore\nponytail: 1 cuts\nrun.go\n",
            &[bad],
        );
    }
}

#[test]
fn test_ponytail_rules_come_from_config() {
    let mut base = Repo::atm();
    let defaults = install::sandbox(&mut base);
    let yaml = read(&defaults);
    assert_eq!(yaml, include_str!("../../share/atm/defaults.yaml"));
    let policy: V = serde_yaml::from_str(&yaml).unwrap();
    let families = [
        "agent_artifact_in_repo",
        "documented_as_convention",
        "environment_layout_coupling",
        "format_churn",
        "inline_foreign_language",
        "mock_heavy_test",
        "runtime_dependency",
        "self_validating_test",
        "speculative_feature",
        "speculative_hardening",
        "subprocess_foreign_interpreter",
        "test_weakening",
    ];
    assert_eq!(
        policy["ponytail"],
        json!({"require_shorter_diff":true,"require_finding":true,"may_add_files":false,"may_delete_files":false,"families":families,"max_rechecks":4,"tombstones_dir":".slop/tombstones","commit_message":"ponytail: {n} cuts"})
    );
    let more = format!(
        "ponytail:\n    families: [{}, invented_abstraction]\n",
        families.join(", ")
    );
    let both = dependent(&["a.txt", "b.txt"]);
    let lint = r#"printf x >> "$ATM_TEST_OUT.checks"; ! grep -q broken b.txt || { echo "b.txt:1: broken"; exit 1; }"#;
    for (name, config_yaml, work, report, want) in [
        (
            "require_shorter_diff",
            "ponytail:\n  require_shorter_diff: false\n",
            "printf 'fixed\\nextra\\nmore\\nlonger\\n' > a.txt",
            CUT,
            vec!["ponytail: 1 cuts\n", "M\ta.txt\n"],
        ),
        (
            "require_finding",
            "ponytail:\n  require_finding: false\n",
            FIX,
            r#"{"findings": [], "summary": "s"}"#,
            vec!["ponytail: 0 cuts\n", "M\ta.txt\n"],
        ),
        (
            "may_add_files",
            "ponytail:\n  may_add_files: true\n",
            "echo fixed > a.txt; echo helper > helper.txt",
            CUT,
            vec!["ponytail: 1 cuts\n", "M\ta.txt\n", "A\thelper.txt\n"],
        ),
        (
            "may_delete_files",
            "ponytail:\n  may_delete_files: true\n",
            "echo fixed > a.txt; rm b.txt",
            &both,
            vec!["ponytail: 2 cuts\n", "M\ta.txt\n", "D\tb.txt\n"],
        ),
        (
            "families",
            &more,
            FIX,
            &CUT.replace("speculative_feature", "invented_abstraction"),
            vec![
                "ponytail: 1 cuts\n",
                "- a.txt: dropped two lines (invented_abstraction)\n",
            ],
        ),
        (
            "max_rechecks",
            "",
            "echo fixed > a.txt; echo broken > b.txt",
            &both,
            vec![],
        ),
        (
            "tombstones_dir",
            "ponytail:\n  tombstones_dir: docs/cuts\n  commit_message: 'slop(cut): {n} things.'\n",
            FIX,
            CUT,
            vec![
                "slop(cut): 1 things.\n",
                "M\ta.txt\n",
                "A\tdocs/cuts/T-PONYTAIL-",
                "- a.txt: dropped two lines (speculative_feature)\n",
                "## Files ATM adds\n\n`docs/cuts/T-PONYTAIL-",
            ],
        ),
    ] {
        let max = name == "max_rechecks";
        let cfg = config(
            &config(ATM_YAML, "lint", if max { lint } else { "" }),
            "delivery",
            r#"{ git log -1 --format=%s; git show --name-status --format= HEAD; printf "%s\n" "$ATM_PONYTAIL" "$ATM_INTENT"; } > "$ATM_TEST_OUT""#,
        ) + config_yaml;
        let mut r = Repo::new(PROJECT, &cfg);
        r.bin = base.bin.clone();
        let out = record_delivery(&mut r, work, report);
        r.set(
            "FAKE_AGENT_WORK",
            format!("{WORK}; printf 'v1\\nextra\\n' > b.txt{FIX_TEST}"),
        );
        let issue = r.issue(ISSUE);
        if max {
            followed(&r, &["--set", "ponytail.max_rechecks=0", &issue], 0);
        } else {
            followed(&r, &[&issue], 0);
        }
        let label = last(&r, "passed");
        let rep = r.report(&label);
        assert_eq!(node(&rep, "agent")["result"], "passed");
        let n = node(&rep, "ponytail");
        let delivered = read(out);
        assert_eq!(n["kept"], !max, "{name}: {n}");
        for text in want {
            contains(&delivered, text);
        }
        let brief = read(r.dir(&label).join("brief-ponytail.md"));
        match name {
            "require_shorter_diff" => assert!(!brief.contains("does not get shorter")),
            "may_add_files" => assert!(!brief.contains("no new files")),
            "families" => contains(&brief, "invented_abstraction"),
            "max_rechecks" => {
                assert_eq!(read(r.tmp.join("delivered.checks")), "xx");
                assert_eq!(n["reason"], "lint: exit status 1\nb.txt:1: broken");
            }
            "tombstones_dir" => assert!(!delivered.contains(".slop/")),
            _ => (),
        }
    }
    for (yaml, set, want) in [
        (
            "ponytail:\n  require_findings: false\n",
            "",
            "ponytail has no key require_findings",
        ),
        (
            "",
            "ponytail=false",
            &format!(
                "--set ponytail: ponytail is an area of {}: set one of its keys",
                defaults.display()
            ),
        ),
    ] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}{yaml}"));
        r.bin = base.bin.clone();
        let issue = r.issue(ISSUE);
        let mut args = vec!["run", "--follow"];
        if !set.is_empty() {
            args.extend(["--set", set]);
        }
        args.push(&issue);
        contains(&stderr(&r.run(&args, 2)), want);
    }
}

fn rounds(evs: &[V]) -> usize {
    evs.iter()
        .filter(|e| s(&e["check"]).starts_with("checks run ") && e["state"] == "started")
        .count()
}

#[test]
fn test_ponytail_bounds_its_check_rounds() {
    let many = (1..=12).map(|i| format!("f{i:02}.txt")).collect::<Vec<_>>();
    let many = many.iter().map(String::as_str).collect::<Vec<_>>();
    // The slop detector's agent and every round of the checks write the 20 ignored files.
    let ignored = "mkdir -p cache; for i in $(seq 20); do echo $$ > cache/$i; done";
    let seed = |files: &[&str]| {
        format!(
            "{WORK}{FIX_TEST}; {ignored}; for f in {}; do printf 'v1\\nextra\\n' > $f; done",
            files.join(" ")
        )
    };
    let cut = |files: &[&str], to: &str| {
        format!(
            "{ignored}; for f in {}; do echo {to} > $f; done",
            files.join(" ")
        )
    };
    let repo = |lint: &str, files: &[&str], work: &str| {
        let cfg = config(ATM_YAML, "lint", &format!("{ignored}; {lint}"));
        let mut r = Repo::new(PROJECT, &cfg);
        amend(&r, &[(".gitignore", "cache/\n")]);
        record_delivery(&mut r, work, &dependent(files));
        r.set("FAKE_AGENT_WORK", seed(files));
        r
    };
    let broken = "! grep -q broken *.txt || { echo a line is broken; exit 1; }";
    let two = ["b.txt", "z.txt"];
    for (name, lint, files, work, most, kept, reason) in [
        (
            "not from the cuts",
            r#"! test -e "$ATM_TEST_OUT.red" || { echo no base; exit 1; }"#,
            &many[..],
            format!(r#"{}; echo > "$ATM_TEST_OUT.red""#, cut(&many, "v2")),
            2,
            false,
            "the checks also fail without the cuts: lint: exit status 1\nno base",
        ),
        (
            "12 guilty files",
            broken,
            &many[..],
            cut(&many, "broken"),
            5,
            false,
            "lint: exit status 1\na line is broken",
        ),
        (
            "one guilty file among ignored ones",
            broken,
            &two[..],
            format!("{}; echo v2 > b.txt", cut(&two, "broken")),
            4,
            true,
            "",
        ),
        (
            "one cut file",
            broken,
            &two[1..],
            cut(&two[1..], "broken"),
            1,
            false,
            "lint: exit status 1\na line is broken",
        ),
    ] {
        let r = repo(lint, files, &work);
        let evs = r.follow(&[&r.issue(ISSUE)], 0);
        assert_eq!(rounds(&evs), most, "{name}");
        let rep = r.report(&last(&r, "passed"));
        let n = node(&rep, "ponytail");
        assert_eq!(n["kept"], kept, "{name}: {n}");
        assert_eq!(n["reason"], reason, "{name}");
        if kept {
            assert_eq!(
                n["rejected_files"],
                json!([{"path":"z.txt","reason":"lint: exit status 1\na line is broken"}])
            );
        }
    }
    // The checks before the slop detector are the first line of the count. The
    // round to stop says it is ready and waits for a line that never comes.
    // What it says before may name a cut file.
    for (set, round, says) in [
        ("ponytail.max_rechecks=4", 1, "ready"),
        ("ponytail.max_rechecks=4", 1, "f01.txt:1: broken"),
        ("ponytail.max_rechecks=4", 2, "ready"),
        ("ponytail.max_rechecks=4", 3, "ready"),
        ("ponytail.max_rechecks=0", 1, "ready"),
    ] {
        let hold = format!(
            r#"echo >> "$ATM_TEST_OUT.n"; if test $(wc -l < "$ATM_TEST_OUT.n") = {}; then mkfifo "$ATM_TEST_OUT.go"; echo {says}; echo > "$ATM_TEST_OUT.ready"; read _ < "$ATM_TEST_OUT.go"; fi; {broken}"#,
            round + 1
        );
        let r = repo(&hold, &many, &cut(&many, "broken"));
        let run = r
            .cmd(&["run", "--follow", "--set", set, &r.issue(ISSUE)])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let ready = r.tmp.join("delivered.ready");
        within(Duration::from_secs(60), "the round to stop", || {
            ready.exists()
        });
        r.run(&["stop", "issue-1"], 0);
        let out = run.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{set} {round}: {out:?}");
        assert_eq!(rounds(&events(&out)), round, "{set}");
        let rep = r.report("issue-1");
        assert_eq!(rep["failed_node"], "ponytail", "{set} {round}");
        assert_eq!(rep["reason"], "stopped by operator");
    }
}

fn status(r: &Repo) -> V {
    let v: V = serde_json::from_str(&stdout(&r.run(&["axi", "status", "--json"], 0))).unwrap();
    assert_eq!(arr(&v["runs"]).len(), 1, "{v}");
    v["runs"][0].clone()
}
fn time_of(v: &V) -> time::OffsetDateTime {
    time::OffsetDateTime::parse(s(v), &time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|e| panic!("{v}: {e}"))
}
/// Shell that says it is at `point` and waits there for `go_on`.
fn hold(point: &str) -> String {
    format!(
        r#"mkfifo "$ATM_TEST_OUT.go{point}"; echo > "$ATM_TEST_OUT.at{point}"; read _ < "$ATM_TEST_OUT.go{point}""#
    )
}
fn held(r: &Repo, point: &str) {
    let ready = r.tmp.join(format!("delivered.at{point}"));
    within(Duration::from_secs(60), point, || ready.exists());
}
fn go_on(r: &Repo, point: &str) {
    write(r.tmp.join(format!("delivered.go{point}")), "\n");
}
fn started(evs: &[V], step: &str) -> V {
    let ev = evs
        .iter()
        .find(|e| e["step"] == step && e["state"] == "started" && e["check"].is_null());
    ev.unwrap_or_else(|| panic!("{step} never started: {evs:?}"))["ts"].clone()
}

#[test]
fn test_status_tells_the_rounds_and_the_time_of_a_step() {
    // The checks start once in Checks and 4 times in the slop detector. Each
    // time they say it, and the first and the last one wait.
    let lint = format!(
        r#"echo >> "$ATM_TEST_OUT.n"; n=$(($(wc -l < "$ATM_TEST_OUT.n"))); echo round $n; case $n in 1|5) {};; esac; ! grep -q broken *.txt"#,
        hold("$n")
    );
    let files = ["f1.txt", "f2.txt", "f3.txt", "f4.txt"];
    let mut r = Repo::new(PROJECT, &config(ATM_YAML, "lint", &lint));
    record_delivery(
        &mut r,
        "for f in f1 f2 f3 f4; do echo broken > $f.txt; done",
        &dependent(&files),
    );
    r.set(
        "FAKE_AGENT_WORK",
        format!("{WORK}{FIX_TEST}; for f in f1 f2 f3 f4; do printf 'v1\\nextra\\n' > $f.txt; done"),
    );
    let issue = r.issue(ISSUE);
    let mut run = r
        .cmd(&["run", "--follow", &issue])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(run.stdout.take().unwrap())
        .lines()
        .map(|l| serde_json::from_str::<V>(&l.unwrap()).unwrap());
    let mut evs = vec![];
    for (rounds, step) in [(1, "checks"), (5, "ponytail")] {
        let says = format!("round {rounds}");
        loop {
            evs.push(lines.next().expect("the run ended"));
            if evs.last().unwrap()["output"] == says {
                break;
            }
        }
        held(&r, &rounds.to_string());
        let got = status(&r);
        let keys = got.as_object().unwrap().keys().collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                "run",
                "issue",
                "step",
                "duration",
                "agent",
                "check_rounds",
                "step_started",
                "last_activity"
            ]
        );
        assert_eq!(got["run"], "issue-1");
        assert_eq!(got["issue"], issue);
        assert_eq!(got["step"], step);
        assert!(s(&got["duration"]).ends_with(" s"), "{got}");
        assert_eq!(got["agent"], "claude default");
        assert_eq!(got["check_rounds"], rounds);
        assert_eq!(got["step_started"], started(&evs, step), "{step}");
        // The run is silent now, so its last activity is the line it said.
        assert!(time_of(&got["last_activity"]) >= time_of(&evs.last().unwrap()["ts"]));
        assert_eq!(status(&r)["last_activity"], got["last_activity"]);
        let text = stdout(&r.run(&["axi", "status"], 0));
        let want = format!(
            r"^runs\[1\]\{{run,issue,step,duration,agent\}}:\n  issue-1,{},{step},[^,]+ s,claude default\n$",
            regex::escape(&issue)
        );
        assert!(regex::Regex::new(&want).unwrap().is_match(&text), "{text}");
        let same: V = serde_json::from_str(&stdout(&r.run(&["status", "--json"], 0))).unwrap();
        assert_eq!(same["runs"][0]["check_rounds"], rounds);
        go_on(&r, &rounds.to_string());
        evs.push(lines.next().expect("the run ended"));
        assert!(time_of(&got["last_activity"]) <= time_of(&evs.last().unwrap()["ts"]));
    }
    lines.for_each(drop);
    assert!(run.wait().unwrap().success());
    let none = stdout(&r.run(&["axi", "status", "--json"], 0));
    assert_eq!(none, "{\"runs\":[]}\n");
}

#[test]
fn test_status_counts_output_that_is_no_event_as_activity() {
    // Neither the install of the clone nor a line of the agent that is not
    // JSON makes an event.
    let quiet = |name: &str| {
        format!(
            "{}; echo plain; {}",
            hold(&format!("{name}1")),
            hold(&format!("{name}2"))
        )
    };
    let mut r = Repo::new(PROJECT, &config(ATM_YAML, "install", &quiet("clone")));
    r.set("ATM_TEST_OUT", r.tmp.join("delivered"));
    let script = r.tmp.join("agent.sh");
    write(&script, quiet("agent"));
    r.set("REJECTION_SCRIPT", &script);
    let run = background_run(&r);
    for step in ["clone", "agent"] {
        held(&r, &format!("{step}1"));
        let before = status(&r);
        assert_eq!(before["step"], step);
        assert_eq!(before["check_rounds"], 0);
        go_on(&r, &format!("{step}1"));
        held(&r, &format!("{step}2"));
        within(Duration::from_secs(60), "the line to count", || {
            time_of(&status(&r)["last_activity"]) > time_of(&before["last_activity"])
        });
        assert_eq!(status(&r)["step_started"], before["step_started"]);
        if step == "clone" {
            go_on(&r, "clone2");
        }
    }
    r.run(&["stop", "issue-1"], 0);
    let evs = events(&run.wait_with_output().unwrap());
    assert!(!evs.iter().any(|e| e["output"] == "plain"), "{evs:?}");
}

#[test]
fn test_status_of_a_resumed_turn_tells_when_its_step_started() {
    let cfg = format!("{ATM_YAML}e2e: test -f reached\n");
    let mut r = Repo::new(PROJECT, &cfg);
    r.set("ATM_TEST_OUT", r.tmp.join("delivered"));
    r.set(
        "FAKE_AGENT_STREAM",
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"sess-1\"}\n",
    );
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let evs = r.follow(&[&r.issue(ISSUE)], 1);
    // The question is an event too, and the run writes nothing after it.
    let asks = evs.last().unwrap();
    assert_eq!(asks["state"], "waiting");
    let got = status(&r);
    assert!(time_of(&got["last_activity"]) >= time_of(&asks["ts"]));
    assert_eq!(got["step_started"], started(&evs, "checks"));
    assert_eq!(got["check_rounds"], 1);
    answer(&r, "issue-1", "stop", 1);
    let label = last(&r, "failed");
    r.set("FAKE_AGENT_WORK", hold("turn"));
    let run = r
        .cmd(&["run", "--follow", "--resume", &label])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    held(&r, "turn");
    let got = status(&r);
    r.run(&["stop", s(&got["run"])], 0);
    let evs = events(&run.wait_with_output().unwrap());
    assert_eq!(got["step"], "agent turn after e2e");
    assert_eq!(got["step_started"], started(&evs, "agent turn after e2e"));
    // The checks of the run it resumes are not its own.
    assert_eq!(got["check_rounds"], 0);
}

fn passed_report(r: &Repo) -> V {
    r.follow(&[&r.issue(ISSUE)], 0);
    assert_eq!(r.runs().len(), 1);
    r.report(&last(r, "passed"))
}

fn record_delivery(r: &mut Repo, work: &str, report: &str) -> PathBuf {
    let out = r.tmp.join("delivered");
    r.set("ATM_TEST_OUT", &out);
    r.set("FAKE_PONYTAIL_WORK", work);
    r.set("FAKE_PONYTAIL_REPORT", report);
    out
}
