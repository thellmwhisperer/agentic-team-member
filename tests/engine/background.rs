use super::*;
use std::io::Write;
const A: &str = "A (A) test-date";
const B: &str = "B (B) test-date";
fn log(r: &Repo) -> String {
    read(r.top.join(".atm/serve.log"))
}
fn history(r: &Repo) -> PathBuf {
    r.top.join(".atm/runs.jsonl")
}
fn runs(r: &Repo) -> Vec<V> {
    let answer = socket(r, &json!({"cmd":"runs"}));
    answer[0]["runs"].as_array().unwrap().clone()
}
fn pass(r: &Repo, id: &str) {
    let end = attach(r, id);
    assert_eq!(end["outcome"], "passed", "{end}")
}
#[test]
fn test_serve_names_its_version_on_the_run_and_in_runs() {
    let want = "vA (aaa1111) 2026-10-15";
    let mut r = Repo::atm();
    r.bin = r.install(want);
    write(
        history(&r),
        "{\"outcome\":\"passed\",\"run\":\"old-1\",\"issue\":\"old.md\",\"report\":\"old-report.json\",\"started\":\"2026-10-01T00:00:00Z\",\"ended\":\"2026-10-01T00:01:00Z\"}\n",
    );
    hold(&mut r);
    let server = r.serve();
    let id = start(&r, &[&r.issue(ISSUE)]);
    held(&r, 1);
    release(&r);
    pass(&r, &id);
    assert_eq!(r.report(&id)["serve"], want);
    for axi in [false, true] {
        let mut args = if axi {
            vec!["axi", "runs"]
        } else {
            vec!["runs"]
        };
        let output = stdout(&r.run(&args, 0));
        if axi {
            contains(&output, &[",serve}:\n"])
        }
        for (n, end) in [(&id[..], want), ("old-1", if axi { "\"-\"" } else { "-" })] {
            assert!(
                output
                    .lines()
                    .any(|l| l.contains(n) && l.trim_end().ends_with(end)),
                "{output}"
            )
        }
        args.push("--json");
        contains(
            &stdout(&r.run(&args, 0)),
            &[&format!("\"serve\":\"{want}\"}}"), "\"serve\":\"-\"}"],
        );
    }
    shutdown(&r, server)
}
#[test]
fn test_a_run_goes_to_a_background_process_of_the_new_file() {
    let mut r = Repo::atm();
    r.bin = r.install("old-build (unknown) unknown");
    let new = r.install("new-build (unknown) unknown");
    hold(&mut r);
    let mut old = r.serve();
    contains(&log(&r), &["atm serve version: old-build"]);
    fs::rename(new, &r.bin).unwrap();
    let id = start(&r, &[&r.issue(ISSUE)]);
    held(&r, 1);
    contains(&log(&r), &["atm serve version: new-build"]);
    release(&r);
    let running = runs(&r);
    assert_eq!(running.len(), 1);
    assert_eq!(running[0]["outcome"], "running");
    pass(&r, &id);
    assert!(old.wait().unwrap().success());
}
#[test]
fn test_launcher_rejects_an_unpatched_serve_of_another_version() {
    let installations = Repo::atm();
    let a = installations.install(A);
    let b = installations.install(B);
    for missing in [false, true] {
        let mut r = Repo::atm();
        hold(&mut r);
        r.bin = a.clone();
        let old = r.serve();
        let path = r.issue(ISSUE);
        assert_eq!(start(&r, &[&path]), "issue-1");
        held(&r, 1);
        let link = r.tmp.join("atm-link");
        std::os::unix::fs::symlink(&b, &link).unwrap();
        if missing {
            write(
                r.top.join(".atm/serve.log"),
                "atm serve pid: 0\natm serve version: B (B) test-date\n",
            )
        }
        let o = r.command(&link).args(["run", &path]).output().unwrap();
        assert!(!o.status.success());
        contains(
            &stderr(&o),
            &[&format!(
                "serve {} is older than atm {B}",
                if missing { "unknown" } else { A }
            )],
        );
        let list = runs(&r);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["outcome"], "running");
        release(&r);
        pass(&r, "issue-1");
        shutdown(&r, old);
        r.bin = b.clone();
        let new = r.serve();
        let o = r.command(link).args(["run", &path]).output().unwrap();
        assert!(o.status.success());
        assert_eq!(o.stdout, b"issue-2\n");
        pass(&r, "issue-2");
        contains(&log(&r), &["atm serve version: B (B) test-date"]);
        shutdown(&r, new);
    }
}
#[test]
fn test_build_atm_instruments_only_under_go_cover_dir() {
    let mut r = Repo::atm();
    let version = "cover-check (unknown) unknown";
    let counters = |r: &mut Repo, dir: &str| {
        let p = r.tmp.join(dir);
        fs::create_dir(&p).unwrap();
        r.set("GOCOVERDIR", &p);
        r.set("LLVM_PROFILE_FILE", p.join("covcounters.%p.profraw"));
        p
    };
    let count = |dir: PathBuf| {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name().to_string_lossy().starts_with("covcounters.")
                    && e.metadata().unwrap().len() > 0
            })
            .count()
    };
    let p = counters(&mut r, "with-gocoverdir");
    r.bin = r.install(version);
    r.run(&["--version"], 0);
    assert!(count(p) > 0);
    r.set("GOCOVERDIR", "");
    let (bin, reference) = r.build_version(version, true);
    r.bin = bin;
    let reference = reference.unwrap();
    assert!(
        fs::read(&r.bin).unwrap() == fs::read(reference).unwrap(),
        "plain build differs from independent rustc command"
    );
    let p = counters(&mut r, "without-gocoverdir");
    r.run(&["--version"], 0);
    assert_eq!(count(p), 0)
}
#[test]
fn test_background_runs_and_tells_how_each_ended() {
    for (mode, outcome, failed, code) in [("", "passed", "", 0), ("killed", "failed", "agent", 1)] {
        let mut r = Repo::atm();
        if mode.is_empty() {
            hold(&mut r)
        }
        r.set("FAKE_AGENT", mode);
        let server = r.serve();
        let path = r.issue(ISSUE);
        let id = start(&r, &[&path]);
        assert_eq!(id, "issue-1");
        let report = r.dir(&id).join("report.json").display().to_string();
        let initial = r.last();
        assert_eq!(initial["issue"], path);
        assert_eq!(initial["report"], report);
        if mode.is_empty() {
            held(&r, 1);
            let list = runs(&r);
            assert_eq!(list.len(), 1);
            assert_eq!(list[0]["outcome"], "running");
            assert_eq!(list[0]["report"], report);
            release(&r);
        }
        let replies = socket(&r, &json!({"cmd":"attach","run":id}));
        let end = &replies.last().unwrap()["run"];
        assert_eq!(end["outcome"], outcome, "{end}");
        assert_eq!(end["run"], id);
        assert_eq!(end["failed_node"], failed);
        assert_eq!(end["report"], report);
        assert_ne!(end["next_step"], "");
        r.run(&["attach", &id], code);
        let shown = replies
            .iter()
            .map(|f| text(&f["line"]))
            .collect::<Vec<_>>()
            .join("\n");
        contains(&shown, &["clone     passed", "RESULT  "]);
        let list = runs(&r);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["outcome"], outcome);
        assert!(!text(&list[0]["ended"]).is_empty());
        shutdown(&r, server)
    }
}
#[test]
fn test_background_runs_at_once_each_in_its_own_directory() {
    let mut r = Repo::atm();
    hold(&mut r);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let server = r.serve();
    let ids = ["fix", "docs"].map(|typ| {
        start(
            &r,
            &[&r.issue(&format!("# Retry\nType: {typ}\nRetry once.\n"))],
        )
    });
    held(&r, 2);
    let list = runs(&r);
    assert_eq!(list.len(), 2);
    for (run, id) in list.iter().zip(&ids) {
        assert_eq!(run["outcome"], "running");
        assert_eq!(run["run"], *id);
        assert_eq!(
            Path::new(text(&run["report"])),
            r.dir(id).join("report.json")
        );
    }
    release(&r);
    for id in ids {
        pass(&r, &id);
        let rep = r.report(&id);
        assert!(rep["type"].is_null());
        assert_eq!(rep["failed_node"], "");
        assert!(r.dir(&id).join("brief.md").exists());
    }
    for d in fs::read_dir(r.top.join(".atm")).unwrap().flatten() {
        assert!(
            matches!(
                d.file_name().to_str().unwrap(),
                "atm.sock" | "runs.jsonl" | "runs" | "clones" | "watch" | "atm.lock" | "serve.log"
            ),
            "{d:?}"
        );
    }
    shutdown(&r, server);
}
#[test]
fn test_background_run_that_never_started_has_no_report() {
    let r = Repo::new(ORIGIN, "test: go test ./...\n");
    let server = r.serve();
    let reply = socket(
        &r,
        &json!({"cmd":"run","args":[r.issue(ISSUE)],"base_sha":r.git(&["rev-parse","main"])}),
    );
    let end = attach(&r, "");
    assert_eq!(end["run"], reply[0]["run"]["run"]);
    assert_eq!(end["outcome"], "failed");
    assert_eq!(end["failed_node"], "");
    assert_eq!(end["report"], "");
    contains(text(&end["reason"]), &["config incomplete"]);
    r.run(&["attach", text(&end["run"])], 2);
    shutdown(&r, server)
}
#[test]
fn test_serve_leaves_the_repository_to_the_start_that_holds_the_lock() {
    let r = Repo::atm();
    let cfg = r.tmp.join("prefix/share/atm/defaults.yaml");
    let data = read(&cfg);
    assert!(data.contains("server_idle: 10m"));
    write(&cfg, data.replace("server_idle: 10m", "server_idle: 100ms"));
    let lock = fs::File::create(r.top.join(".atm/atm.lock")).unwrap();
    lock.try_lock().unwrap();
    let o = r.cmd(&["serve"]).output().unwrap();
    assert!(!o.status.success());
    contains(&stderr(&o), &["holds .atm/atm.lock"]);
    drop(lock);
    r.run(&["serve"], 0);
}
#[test]
fn test_start_rejects_a_bad_command_line_before_the_background() {
    let r = Repo::atm();
    let server = r.serve();
    for args in [&["run", "--nope", "7"][..], &["run"], &["run", "7", "8"]] {
        r.run(args, 2);
        assert!(runs(&r).is_empty());
    }
    shutdown(&r, server)
}
#[test]
fn test_background_remembers_runs_across_restarts() {
    let r = Repo::atm();
    let server = r.serve();
    let id = start(&r, &[&r.issue(ISSUE)]);
    pass(&r, &id);
    shutdown(&r, server);
    writeln!(fs::OpenOptions::new().append(true).open(history(&r)).unwrap(),"{}",json!({"outcome":"running","run":"7-2","issue":"7","step":"agent","started":"2026-10-07T05:00:00Z","ended":"0001-01-01T00:00:00Z"})).unwrap();
    let server = r.serve();
    let list = runs(&r);
    assert_eq!(list.len(), 2);
    for (o, (id, status, failed, reason)) in list.iter().zip([
        ("issue-1", "passed", "", false),
        ("7-2", "failed", "agent", true),
    ]) {
        assert_eq!(o["run"], id);
        assert_eq!(o["outcome"], status);
        assert_eq!(o["failed_node"], failed);
        assert_eq!(o["reason"] != "", reason);
        assert_ne!(o["ended"], "0001-01-01T00:00:00Z");
    }
    assert_eq!(start(&r, &["--harness", "pi", &r.issue(ISSUE)]), "issue-3");
    pass(&r, "");
    shutdown(&r, server)
}
#[test]
fn test_background_keeps_the_last_runs_and_every_running() {
    let mut r = Repo::atm();
    hold(&mut r);
    let mut f = fs::File::create(history(&r)).unwrap();
    for i in 1..=199 {
        writeln!(f,"{}",json!({"run":format!("old-{i}"),"outcome":"failed","started":"2026-10-01T00:00:00Z","ended":"2026-10-01T01:00:00Z"})).unwrap()
    }
    let server = r.serve();
    let id = start(&r, &[&r.issue(ISSUE)]);
    held(&r, 1);
    for _ in 0..2 {
        let missing = start(&r, &[r.tmp.join("missing.md").to_str().unwrap()]);
        assert_eq!(attach(&r, &missing)["outcome"], "failed")
    }
    let list = runs(&r);
    assert_eq!(list.len(), 200);
    assert_eq!(list[0]["run"], "old-3");
    assert_eq!(list[197]["run"], id);
    assert_eq!(list[197]["outcome"], "running");
    assert_eq!(list[199]["run"], "missing-202");
    release(&r);
    pass(&r, &id);
    assert_eq!(r.runs().len(), 200);
    shutdown(&r, server)
}
#[test]
fn test_background_prunes_the_history_when_runs_end() {
    let mut r = Repo::new(
        ORIGIN,
        &(ATM_YAML.to_string() + "limits:\n  history_runs: 3\n"),
    );
    hold(&mut r);
    let server = r.serve();
    let issue = r.issue(ISSUE);
    let ids = (0..4).map(|_| start(&r, &[&issue])).collect::<Vec<_>>();
    held(&r, 4);
    release(&r);
    for id in ids {
        let reply = socket(&r, &json!({"cmd":"attach","run":id}));
        let end = reply.last().unwrap();
        assert!(
            end["run"]["outcome"] == "passed" || text(&end["error"]).starts_with("no run "),
            "{end}"
        );
    }
    assert_eq!(runs(&r).len(), 3);
    assert_eq!(r.runs().len(), 3);
    shutdown(&r, server)
}
#[test]
fn test_history_reads_large_records_and_returns_scanner_errors() {
    let r = Repo::atm();
    let p = history(&r);
    write(
        &p,
        format!(
            "{}\n{}\n",
            json!({"outcome":"failed","run":"large","reason":"x".repeat(70*1024),"ended":"2026-10-01T00:01:00Z"}),
            json!({"outcome":"passed","run":"later"})
        ),
    );
    let server = r.serve();
    let list = runs(&r);
    assert_eq!(list.len(), 2);
    assert_eq!(text(&list[0]["reason"]).len(), 70 * 1024);
    assert_eq!(list[1]["run"], "later");
    shutdown(&r, server);
    fs::remove_file(&p).unwrap();
    fs::create_dir(p).unwrap();
    let o = r.cmd(&["serve"]).output().unwrap();
    assert!(!o.status.success());
    contains(&stderr(&o), &["runs.jsonl", "directory"]);
}

#[test]
fn test_background_keeps_label_monotonic_when_newest_is_pruned() {
    let mut r = Repo::atm();
    fs::create_dir_all(r.dir("issue-201")).unwrap();
    r.set("FAKE_AGENT", "fail");
    let out = r.direct("@worker", &["monotonic", &r.issue(ISSUE)], true);
    let started = &out[0];
    assert_eq!(started["run"], "issue-202");
    assert_eq!(
        Path::new(text(&started["report"])),
        r.dir("issue-202").join("report.json")
    );
    for n in [201, 202] {
        assert!(r.dir(&format!("issue-{n}")).is_dir())
    }
}

#[test]
fn test_idle_main_server_hands_off_to_release_at_another_path() {
    let builds = Repo::atm();
    let new = builds.install("v1.37.3 (fb02040) 2026-12-12");
    let previous = match std::env::var_os("ATM_PREVIOUS_BINARY") {
        Some(file) => {
            let old = builds.tmp.join("legacy/bin/atm");
            install_at(Path::new(&file), &old);
            old
        }
        None => builds.install("main-fb02040 (fb02040) 2026-12-12"),
    };
    for with_history in [false, true] {
        let mut r = Repo::atm();
        r.bin = previous.clone();
        if with_history {
            writeln!(fs::File::create(history(&r)).unwrap(), "{}", json!({"run":"prior-1","outcome":"passed","started":"2026-10-01T00:00:00Z","ended":"2026-10-01T01:00:00Z"})).unwrap();
        }
        let mut old = r.serve();
        contains(&log(&r), &["atm serve version: main-fb02040"]);
        r.bin = new.clone();
        let id = start(&r, &[&r.issue(ISSUE)]);
        pass(&r, &id);
        assert_eq!(r.report(&id)["serve"], "v1.37.3 (fb02040) 2026-12-12");
        until("old server retired", || old.try_wait().unwrap().is_some());
        assert!(old.wait().unwrap().success());
        let list = runs(&r);
        assert_eq!(list.len(), 1 + usize::from(with_history));
        if with_history {
            assert_eq!(list[0]["run"], "prior-1");
        }
    }
}

#[test]
fn test_real_serve_survives_silent_connections() {
    use std::{
        io::{BufRead, BufReader, ErrorKind, Read},
        os::unix::net::UnixStream,
    };
    let connect = |r: &Repo| {
        let c = UnixStream::connect(r.top.join(".atm/atm.sock")).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        c
    };
    let mut r = Repo::atm();
    hold(&mut r);
    let mut server = r.serve();
    let id = start(&r, &[&r.issue(ISSUE)]);
    held(&r, 1);
    let mut attached = connect(&r);
    writeln!(attached, "{}", json!({"cmd":"attach","run":id})).unwrap();
    let mut attached = BufReader::new(attached);
    let mut silent = connect(&r);
    // The attached client stays until 8 s pass with nothing new to read.
    let quiet = loop {
        let mut frame = String::new();
        match attached.read_line(&mut frame) {
            Ok(n) => assert!(n > 0, "the attached client lost its connection"),
            Err(e) => break e,
        }
    };
    assert_eq!(quiet.kind(), ErrorKind::WouldBlock, "{quiet}");
    // In that time the limit ran out for the connection that sent nothing.
    assert_eq!(silent.read(&mut [0]).unwrap(), 0);
    release(&r);
    attached
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(90)))
        .unwrap();
    let end = attached
        .lines()
        .map(|l| serde_json::from_str::<V>(&l.unwrap()).unwrap())
        .find(|f| f.get("run").is_some())
        .expect("the attached client lost its connection");
    assert_eq!(end["run"]["outcome"], "passed", "{end}");

    let _silent = connect(&r);
    // The server has taken the silent connection once it answers a later one.
    assert_eq!(runs(&r).len(), 1);
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    let removed = Instant::now();
    until("server exit with a silent connection", || {
        server.try_wait().unwrap().is_some()
    });
    assert!(removed.elapsed() < Duration::from_secs(20));
    assert!(server.wait().unwrap().success());

    let mut r = Repo::atm();
    let atm = r.bin.clone();
    r.bin = r.script(
        "limited-atm",
        &format!("ulimit -n 40\nexec '{}' \"$@\"", atm.display()),
    );
    let mut server = r.serve();
    r.bin = atm;
    let mut silent = (0..60).map(|_| connect(&r)).collect::<Vec<_>>();
    until("no more open files", || {
        log(&r).contains("Too many open files")
    });
    // Until the first connection reaches its limit no file is free. The server
    // waits between its attempts, so it writes few lines in those seconds.
    assert_eq!(silent[0].read(&mut [0]).unwrap(), 0);
    let attempts = log(&r).matches("Too many open files").count();
    assert!(attempts < 20, "{attempts} attempts");
    drop(silent);
    contains(&stdout(&r.run(&["runs"], 0)), &["no run yet"]);
    assert!(server.try_wait().unwrap().is_none(), "{}", log(&r));
    shutdown(&r, server)
}

/// The real `atm axi status` starts the background process, with `vars` on top
/// of the environment of the case.
fn first_command(r: &Repo, vars: &[(&str, &str)]) {
    let o = r
        .cmd(&["axi", "status"])
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    contains(&log(r), &["atm serve pid: "]);
}
fn launched(r: &Repo, vars: &[(&str, &str)], args: &[&str], code: i32) -> Vec<V> {
    let o = r
        .cmd(&[&["run", "--follow"][..], args].concat())
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(code), "{}{}", stdout(&o), stderr(&o));
    events(&o)
}
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            files_under(&entry.path(), out)
        } else if kind.is_file() {
            out.push(entry.path())
        }
    }
}
#[test]
fn test_a_run_gets_the_environment_of_its_launch() {
    use std::os::unix::ffi::OsStrExt;
    const SECRET: &str = "launch-secret-5150";
    // Neither UTF-8 nor one line, as an environment can be.
    const RAW: &[u8] = b"\xff\xc3\xa9\n<&\"=\\";
    let probe = Repo::atm();
    let out = probe.tmp.join("seen");
    fs::create_dir(&out).unwrap();
    let show = |who: &str| {
        let file = out.join(who).display().to_string();
        format!(
            r#"printf "%s," "$WHO" "$ONLY_STATUS" "$POLICY" "$TOKEN" > {file}; printf %s "$RAW" > {file}.raw"#
        )
    };
    let yaml = ATM_YAML
        .replace("lint: \"\"", &format!("lint: {}", json!(show("check"))))
        .replace(
            "delivery: \"\"",
            &format!("delivery: {}", json!(show("delivery"))),
        );
    let mut r = Repo::new(ORIGIN, &yaml);
    r.set("FAKE_AGENT_WORK", format!("{FIX_WORK}; {}", show("agent")));
    first_command(
        &r,
        &[
            ("WHO", "status"),
            ("ONLY_STATUS", "leaked"),
            ("POLICY", "status"),
        ],
    );
    let launch = |args: &[&str]| {
        let o = r
            .cmd(&[&["run", "--follow"][..], args].concat())
            .env("WHO", "run")
            .env("POLICY", "run")
            .env("TOKEN", SECRET)
            // A name can start with `=`.
            .env("=ODD", "run")
            .env("RAW", std::ffi::OsStr::from_bytes(RAW))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}{}", stdout(&o), stderr(&o));
        for who in ["agent", "check", "delivery"] {
            assert_eq!(fs::read(out.join(format!("{who}.raw"))).unwrap(), RAW);
        }
        ["agent", "check", "delivery"].map(|who| read(out.join(who)))
    };
    let own = "run,,run,launch-secret-5150,";
    assert_eq!(launch(&[&r.issue(ISSUE)]), [own; 3]);
    // The variables of the policy file and `--env` still win, for the agent only.
    write(
        r.home.join(".config/atm/config.yaml"),
        "harnesses:\n  claude:\n    env: [WHO=policy, POLICY=policy]\n",
    );
    assert_eq!(
        launch(&["--env", "WHO=flag", &r.issue(ISSUE)]),
        ["flag,,policy,launch-secret-5150,", own, own]
    );
    assert_eq!(log(&r).matches("atm serve pid: ").count(), 1);
    let mut files = vec![];
    files_under(&r.top.join(".atm"), &mut files);
    for p in [
        history(&r),
        r.dir("issue-1").join("report.json"),
        r.dir("issue-2").join("report.json"),
    ] {
        assert!(files.contains(&p), "{}", p.display())
    }
    for p in files {
        let data = fs::read(&p).unwrap();
        assert!(
            !data.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()),
            "the environment is in {}",
            p.display()
        )
    }
}
#[test]
fn test_a_resumed_run_gets_the_environment_of_its_own_launch() {
    let probe = Repo::atm();
    let seen = probe.tmp.join("who").display().to_string();
    let r = Repo::new(
        ORIGIN,
        &ATM_YAML.replace(
            "lint: \"\"",
            &format!("lint: 'echo $WHO > {seen}; test $WHO = resume'"),
        ),
    );
    first_command(&r, &[("WHO", "status")]);
    let secret = ("TOKEN", "launch-secret-5150");
    let evs = launched(&r, &[("WHO", "run"), secret], &[&r.issue(ISSUE)], 1);
    let id = label(&r);
    if evs.iter().any(|e| e["state"] == "waiting") {
        answer(&r, &id, "stop", 1)
    }
    assert_eq!(read(&seen), "run\n");
    excludes(
        &read(r.dir(&id).join("resume/resume.json")),
        &["launch-secret-5150"],
    );
    launched(&r, &[("WHO", "resume")], &["--resume", &id], 0);
    assert_eq!(read(seen), "resume\n");
}
#[test]
fn test_the_git_and_gh_of_a_run_get_the_environment_of_its_launch() {
    let yaml = ATM_YAML.replace("delivery: \"\"", "delivery: 'git log -1 --format=%an,%cn'");
    // Only the launch has the rule that turns this origin into one on GitHub.
    let r = Repo::new("hub:owner/repo.git", &yaml);
    let calls = r.tmp.join("calls");
    fs::rename(r.tools.join("git"), r.tools.join("git-mapped")).unwrap();
    r.script(
        "git",
        &format!(
            "echo \"$WHO: git $*\" >> {}\nexec git-mapped \"$@\"",
            calls.display()
        ),
    );
    r.script(
        "gh",
        &format!(
            r#"echo "$WHO: gh $*" >> {}
case $1 in
run) echo '[{{"workflowName":"CI","conclusion":"success"}}]' ;;
issue) test "$GH_TOKEN" = good && echo '{{"title":"Retry","body":"Retry once."}}' ;;
*) exit 1 ;;
esac"#,
            calls.display()
        ),
    );
    first_command(
        &r,
        &[
            ("WHO", "status"),
            ("GH_TOKEN", "bad"),
            ("GIT_AUTHOR_NAME", "status"),
        ],
    );
    contains(&read(&calls), &["status: git "]);
    fs::remove_file(&calls).unwrap();
    let evs = launched(
        &r,
        &[
            ("WHO", "run"),
            ("GH_TOKEN", "good"),
            ("GIT_AUTHOR_NAME", "launcher"),
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "url.git@github.com:.insteadOf"),
            ("GIT_CONFIG_VALUE_0", "hub:"),
        ],
        &["7"],
        0,
    );
    assert!(
        evs.iter()
            .any(|e| e["check"] == "delivery" && e["output"] == "launcher,atm"),
        "{evs:?}"
    );
    let calls = read(calls);
    contains(
        &calls,
        &[
            "run: gh issue view 7 --repo owner/repo",
            "run: git clone ",
            "run: git ls-files -- ",
            "run: git --git-dir=.git/atm-files hash-object",
            "run: git check-ignore",
        ],
    );
    for line in calls.lines() {
        assert!(line.starts_with("run: "), "{line}")
    }
}
#[test]
fn test_the_context_window_comes_from_the_environment_of_the_launch() {
    let pi = "{\"type\":\"message_end\",\"message\":{\"role\":\"assistant\",\"content\":[],\"provider\":\"llama-cpp\",\"model\":\"M\",\"usage\":{\"input\":10,\"output\":5,\"cacheRead\":0,\"cacheWrite\":0}}}\n";
    let claude = "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"model\":\"m\",\"content\":[],\"usage\":{\"input_tokens\":10,\"output_tokens\":5}}}\n";
    let opencode = "{\"type\":\"step_finish\",\"part\":{\"tokens\":{\"input\":10,\"output\":5}}}\n";
    let probe = Repo::atm();
    write(
        probe.tmp.join("model.default.json"),
        r#"{"data":{"limit":{"context":4000}}}"#,
    );
    let dir = probe.tmp.to_str().unwrap();
    write(
        probe.tmp.join("models.json"),
        r#"{"providers":{"llama-cpp":{"models":[{"id":"own","contextWindow":5000}]}}}"#,
    );
    let own = pi.replace("\"M\"", "\"own\"");
    let listed = pi.replace("\"M\"", "\"listed\"");
    for (harness, stream, launches) in [
        // The slop detector of each run asks with nothing else that differs.
        (
            "claude",
            claude,
            &[
                ("FAKE_CLAUDE_WINDOW", "2000", 2000),
                ("FAKE_CLAUDE_WINDOW", "3000", 3000),
            ][..],
        ),
        ("opencode", opencode, &[("FAKE_OPENCODE_API", dir, 4000)]),
        ("pi", &own, &[("PI_CODING_AGENT_DIR", dir, 5000)]),
        (
            "pi",
            &listed,
            &[("FAKE_PI_MODELS", "llama-cpp listed 6K\n", 6000)],
        ),
    ] {
        let mut r = Repo::atm();
        r.set("FAKE_AGENT_STREAM", stream);
        first_command(&r, &[]);
        for (key, value, window) in launches {
            let evs = launched(
                &r,
                &[(key, value)],
                &["--harness", harness, &r.issue(ISSUE)],
                0,
            );
            for step in ["agent", "ponytail"] {
                let shown = evs
                    .iter()
                    .filter(|e| e["step"] == step && e["context"].is_object())
                    .map(|e| &e["context"]["window"])
                    .collect::<Vec<_>>();
                assert!(!shown.is_empty(), "{harness} {step}: {evs:?}");
                assert!(
                    shown.iter().all(|w| *w == window),
                    "{harness} {step}: {shown:?}"
                )
            }
        }
    }
}
#[test]
fn test_the_write_check_reads_the_home_of_the_launch() {
    for path in ["~/<clone>/new.txt", "$HOME/<clone>/new.txt"] {
        let mut r = Repo::new(
            ORIGIN,
            &(ATM_YAML.to_string() + "sandbox:\n  write_allowed: [clone, scratch]\n"),
        );
        let call = json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":format!("echo x > {path}")}}]}});
        r.set("FAKE_AGENT_STREAM", format!("{call}\n"));
        first_command(&r, &[]);
        // From `/` the path is in the clone; from the first home it is outside.
        launched(&r, &[("HOME", "/")], &[&r.issue(ISSUE)], 0);
    }
}
#[test]
fn test_a_run_request_with_a_bad_environment_is_rejected() {
    let r = Repo::atm();
    let server = r.serve();
    let entry = "launch_env has an entry that is not KEY=VALUE";
    for (env, why) in [
        (json!(null), "launch_env is not a list"),
        (json!({"WHO":"hidden"}), "launch_env is not a list"),
        (json!([7]), entry),
        (json!([""]), entry),
        (json!(["WHO"]), entry),
        (json!(["=hidden"]), entry),
        (json!(["WHO=hidden\u{0}"]), entry),
        (json!(["W\u{0}O=hidden"]), entry),
        (json!(["WHO=hidden\u{20ac}"]), entry),
        (json!(["WHO=run", "WHO=hidden"]), "launch_env repeats WHO"),
    ] {
        let reply = socket(
            &r,
            &json!({"cmd":"run","args":[r.issue(ISSUE)],"launch_env":env}),
        );
        assert_eq!(reply, [json!({"error":why})], "{env}");
    }
    assert!(runs(&r).is_empty());
    shutdown(&r, server)
}
#[test]
fn test_a_run_request_without_an_environment_uses_that_of_the_background_process() {
    let mut r = Repo::atm();
    write(
        r.tmp.join("pi/models.json"),
        r#"{"providers":{"llama-cpp":{"models":[{"id":"own","contextWindow":5000}]}}}"#,
    );
    r.set("PI_CODING_AGENT_DIR", r.tmp.join("pi"));
    r.set(
        "FAKE_AGENT_STREAM",
        "{\"type\":\"message_end\",\"message\":{\"role\":\"assistant\",\"content\":[],\"provider\":\"llama-cpp\",\"model\":\"own\",\"usage\":{\"input\":10,\"output\":5,\"cacheRead\":0,\"cacheWrite\":0}}}\n",
    );
    let server = r.serve();
    let sha = r.git(&["rev-parse", "main"]);
    let args = ["--harness", "pi", &r.issue(ISSUE)];
    socket(&r, &json!({"cmd":"run","args":args,"base_sha":sha}));
    pass(&r, "issue-1");
    assert_eq!(
        node(&r.report("issue-1"), "agent")["context"],
        json!({"used":15,"window":5000,"compactions":0})
    );
    shutdown(&r, server)
}
