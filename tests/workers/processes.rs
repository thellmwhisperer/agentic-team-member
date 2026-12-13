use super::*;
use std::os::unix::fs::OpenOptionsExt;

// A child of the test is reaped even if an assertion fails mid-protocol.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn end(c: &mut Child) {
    until(10, "process failed to quit", || {
        c.try_wait().unwrap().is_some()
    });
    assert!(c.wait().unwrap().success())
}
fn wait_dead(pids: &[i32], seconds: u64) {
    let start = Instant::now();
    while pids.iter().copied().any(alive) {
        if start.elapsed() > Duration::from_secs(seconds) {
            let leaked = pids
                .iter()
                .copied()
                .filter(|p| alive(*p))
                .collect::<Vec<_>>();
            for &pid in &leaked {
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
            panic!("fake children survived: {leaked:?}")
        }
        thread::sleep(Duration::from_millis(20))
    }
}
#[test]
fn test_held_fake_claude_exits_when_directory_removed() {
    let mut r = Repo::atm();
    hold(&mut r);
    let dir = r.tmp.join("work");
    fs::create_dir(&dir).unwrap();
    let mut child = Running(
        r.command("claude")
            .arg("-p")
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    child
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(b"Task type: fix.")
        .unwrap();
    held(&r, 1);
    fs::remove_dir_all(dir).unwrap();
    end(&mut child.0)
}
#[test]
fn test_held_fake_claude_exits_when_owner_dies() {
    let mut r = Repo::new("git@github.com:owner/repo.git", ATM_YAML);
    r.set(
        "FAKE_GH_OUT",
        r#"[{"workflowName":"Go","conclusion":"success"}]"#,
    );
    hold(&mut r);
    // Keep an owner between this test and the real background server. Its
    // stdin stays open until SIGKILL, leaving the repository in place.
    let mut owner = Running(
        r.command("sh")
            .args([
                "-c",
                r#"export ATM_FAKE_OWNER_PID=$$
"$1" run "$2" || exit 1
read line"#,
                "owner",
                path(&r.bin),
                &r.issue(ISSUE),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let pids = held(&r, 1);
    assert_eq!(pids.len(), 1);
    assert!(alive(pids[0]));
    let mut original = socket(&r);
    owner.0.kill().unwrap();
    owner.0.wait().unwrap();
    wait_dead(&pids, 10);
    assert!(r.tmp.is_dir());
    original
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    original.write_all(b"{\"cmd\":\"runs\"}\n").unwrap();
    let mut reply = String::new();
    BufReader::new(original).read_line(&mut reply).unwrap();
    assert!(parse(&reply)["runs"].is_array());
}
#[test]
fn test_held_fake_agents_exit_when_parent_dies() {
    let mut r = Repo::atm();
    hold(&mut r);
    let mut parent=Running(r.command("sh").args(["-c",r#"export ATM_FAKE_OWNER_PID=$$
for cli in codex pi cursor-agent opencode; do "$cli" 'Task type: fix.' </dev/null >/dev/null 2>&1 & done
read line"#]).stdin(Stdio::piped()).spawn().unwrap());
    let pids = held(&r, 4);
    parent.0.kill().unwrap();
    parent.0.wait().unwrap();
    wait_dead(&pids, 10)
}
#[test]
fn test_run_kills_the_agent_group() {
    for (mode, sig) in [
        ("hang", 0),
        ("hang", libc::SIGINT),
        ("hang", libc::SIGTERM),
        ("hang-session", 0),
        ("hang-session", libc::SIGTERM),
        ("hang-orphan", 0),
        ("hang-orphan", libc::SIGTERM),
    ] {
        let cfg = if sig == 0 {
            "limits:\n  hang: 3s\n"
        } else {
            ""
        };
        let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{cfg}"));
        let p = r.tmp.join("pid");
        fifo(&p);
        r.set("FAKE_AGENT", mode);
        r.set("FAKE_AGENT_PID", &p);
        let mut f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&p)
            .unwrap();
        let mut child = Running(
            r.direct_cmd("t", &[&r.issue(ISSUE)])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut text = String::new();
        until(30, "agent did not start", || {
            let _ = f.read_to_string(&mut text);
            !text.is_empty()
        });
        let pid = text.parse::<i32>().unwrap();
        assert!(pid > 1);
        if sig != 0 {
            assert_eq!(unsafe { libc::kill(child.0.id() as i32, sig) }, 0)
        }
        until(30, "direct run did not stop", || {
            child.0.try_wait().unwrap().is_some()
        });
        let mut out = String::new();
        let mut err = String::new();
        child
            .0
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        child
            .0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        assert!(!child.0.wait().unwrap().success());
        contains(&err, if sig == 0 { "hung" } else { "interrupted" });
        let evs = out.lines().map(parse).collect::<Vec<_>>();
        assert_failure(&r, &evs, err.trim_end());
        wait_dead(&[pid], 5);
        no_clones(&r)
    }
}
#[test]
fn test_run_kills_a_child_holding_the_agents_stdout() {
    for (env, mode, why) in [
        ("", "", ""),
        ("FAKE_AGENT_SETSID=1 ", "", ""),
        ("", "fail", "exit code 3"),
    ] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        let dir = r.tmp.join("pids");
        fs::create_dir(&dir).unwrap();
        let fakes = r.tmp.join("fakes");
        fs::create_dir(&fakes).unwrap();
        let claude = fakes.join("claude");
        std::os::unix::fs::symlink(FAKE, &claude).unwrap();
        r.script("claude",&format!("{env}FAKE_AGENT=grandchild FAKE_AGENT_PID={dir:?}/$$ {claude:?} &\nexec {claude:?} \"$@\""));
        r.set("FAKE_AGENT", mode);
        let evs = run(&r, &[], why.is_empty());
        let ev = agent(&r, &evs);
        if why.is_empty() {
            assert_eq!(ev["state"], "passed")
        } else {
            assert_eq!(ev["state"], "failed");
            contains(s(&ev["error"]), why)
        }
        let mut pids = vec![];
        until(15, "grandchild did not write pid", || {
            pids = fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .filter_map(|f| read(f.path()).parse().ok())
                .collect();
            !pids.is_empty()
        });
        wait_dead(&pids, 10)
    }
}

const HANG: &str = "limits:\n  hang: 2s\n";
const BUSY: &str = r#"end=$(($(date +%s) + 4)); while [ "$(date +%s)" -lt "$end" ]; do :; done; "#;
fn cfg() -> Repo {
    Repo::new("local", &format!("{ATM_YAML}{HANG}"))
}
fn pass(r: &Repo) {
    let evs = r.follow(&[&r.issue(ISSUE)], 0);
    assert!(!evs.iter().any(|e| e["step"] == "decision"));
    assert_eq!(r.last()["outcome"], "passed");
}
#[test]
fn test_hung_agent_asks() {
    for (choice, code) in [("approve", 0), ("fix", 0), ("stop", 1)] {
        let mut r = cfg();
        record(&mut r);
        let pipe = r.tmp.join("never");
        fifo(&pipe);
        r.set(
            "FAKE_AGENT_WORK",
            format!(
                "if test -f first-turn; then {FIX_WORK}; else touch first-turn; read x < {}; fi",
                pipe.display()
            ),
        );
        let label = question(
            &r,
            &[],
            "hung: no output and no child process working for 2s",
        );
        answer(&r, &label, choice, code);
        let rep = r.report(&label);
        assert_eq!(a(&rep["decisions"]).len(), 1);
        assert_eq!(rep["decisions"][0]["answer"], choice);
        if choice == "fix" {
            contains(s(&call(&r, "")["stdin"]), "hung: no output")
        }
        if choice != "stop" {
            assert_eq!(node(&rep, "checks")["result"], "passed")
        }
    }
}
#[test]
fn test_working_agent_is_not_cut() {
    let mut r = Repo::new("local", &format!("{ATM_YAML}{HANG}agent_timeout: 1s\n"));
    r.set("FAKE_AGENT_WORK", format!("{BUSY}{FIX_WORK}"));
    pass(&r)
}
#[test]
fn test_partial_output_is_not_silence() {
    let tmp = scratch();
    let delivered = tmp.join("delivered");
    let yaml = ATM_YAML.replace(
        "delivery: \"\"",
        &format!("delivery: 'cat a.txt > {}'", delivered.display()),
    );
    let mut r = Repo::new("local", &format!("{yaml}{HANG}"));
    let partial = r.tmp.join("partial");
    r.set("FAKE_AGENT_PARTIAL", &partial);
    for stream in ["stdout", "stderr"] {
        write(&partial, stream);
        write(&delivered, "");
        pass(&r);
        assert_eq!(read(&delivered), "fixed\n")
    }
    assert_eq!(
        read(r.top.join(".atm/serve.log"))
            .matches("atm serve pid:")
            .count(),
        1
    );
    fs::remove_dir_all(tmp).unwrap()
}
#[test]
fn test_low_cpu_child_is_not_cut() {
    let mut modes = vec!["cpu", "io"];
    if cfg!(target_os = "linux") && unsafe { libc::geteuid() } != 0 {
        modes.push("private")
    }
    for mode in modes {
        let mut r = cfg();
        let receipt = r.tmp.join("receipt");
        let mut work = format!("{FAKE:?} --quiet-work {mode} {receipt:?}");
        if mode == "private" {
            work += &format!(
                r#" & child=$!; while test ! -s "{0}.pid"; do kill -0 "$child" || exit 1; sleep 0.01; done; cat /proc/$child/stat >/dev/null && ! LC_ALL=C cat /proc/$child/io >/dev/null 2>"{0}.error" || exit 1; grep -q 'Permission denied' "{0}.error" || exit 1; wait "$child""#,
                receipt.display()
            )
        }
        r.set("FAKE_AGENT_WORK", format!("{work} || exit 1; {FIX_WORK}"));
        pass(&r);
        let proof = parse(&read(receipt));
        let samples = a(&proof["samples"]);
        assert!(proof["elapsed_ns"].as_u64().unwrap() >= 5_000_000_000);
        assert_eq!(samples.len(), 25);
        let cpu = |i: usize| samples[i]["cpu_ns"].as_u64().unwrap();
        assert!(cpu(24) > cpu(0) && cpu(24) < 1_000_000_000);
        for (i, v) in samples.iter().enumerate() {
            assert_eq!(v["pid"], samples[0]["pid"]);
            assert!(v["pid"].as_u64().unwrap() > 0);
            if mode == "io" {
                assert_eq!(v["bytes"], (i + 1) * 2 * 1024 * 1024)
            } else if i > 0 {
                assert!(cpu(i) > cpu(i - 1))
            }
        }
    }
}
#[test]
fn test_activity_observation_failures_do_not_stop_work() {
    let native = r#"if test -s "$FAKE_AGENT_PID" && test ! -f "$ATM_ACTIVITY_USED"; then
: > "$ATM_ACTIVITY_USED"
printf '1 '
cat "$FAKE_AGENT_PID"
printf '\n'
"/bin/ps" "$@"
else
exec "/bin/ps" "$@"
fi"#;
    let active = format!("echo \"$PPID\" > \"$FAKE_AGENT_PID\"; {BUSY}");
    for (script, stream, work) in [
        ("exit 42", "stdout", ""),
        ("exit 42", "stderr", ""),
        ("exit 42", "", "sleep 4; "),
        (native, "", active.as_str()),
    ] {
        if script == native && unsafe { libc::geteuid() } == 0 {
            continue;
        }
        let mut r = cfg();
        r.script("ps", script);
        r.set("FAKE_AGENT_WORK", format!("{work}{FIX_WORK}"));
        if !stream.is_empty() {
            let p = r.tmp.join("partial");
            write(&p, stream);
            r.set("FAKE_AGENT_PARTIAL", p)
        }
        r.set("FAKE_AGENT_PID", r.tmp.join("pid"));
        r.set("ATM_ACTIVITY_USED", r.tmp.join("used"));
        pass(&r);
        assert_eq!(node(&r.report("issue-1"), "checks")["result"], "passed");
        if script == native {
            assert!(r.tmp.join("used").exists())
        }
    }
}
