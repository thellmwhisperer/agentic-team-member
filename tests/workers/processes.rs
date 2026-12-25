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

// A command that is a script, and a program for it to leave behind: it
// writes its PID and lives until it is killed, 30 s at most.
struct Leftover {
    r: Repo,
    pid: PathBuf,
}
impl Leftover {
    fn new(body: &str) -> Self {
        Self::at("test: sh a_test.sh", "test: check", body)
    }
    fn at(old: &str, new: &str, body: &str) -> Self {
        let yaml = ATM_YAML.replace(old, new);
        assert_ne!(yaml, ATM_YAML);
        let mut r = Repo::new("local", &yaml);
        let pid = r.tmp.join("leftover");
        r.set("LEFTOVER_PID", &pid);
        let program = r.script(
            "leftover",
            r#"#!/usr/bin/perl
use POSIX;
alarm 30;
my ($file, $detach) = @ARGV;
POSIX::setsid() if $detach;
open(my $f, '>', "$file.new") or die;
print $f $$;
close $f;
rename "$file.new", $file;
pause() while 1;
"#,
        );
        r.set("LEFTOVER", program);
        r.script("check", body);
        Self { r, pid }
    }
    fn pid(&self) -> i32 {
        until(30, "the command left no child", || self.pid.exists());
        read(&self.pid).parse().unwrap()
    }
}
impl Drop for Leftover {
    fn drop(&mut self) {
        if let Ok(pid) = fs::read_to_string(&self.pid) {
            unsafe {
                libc::kill(pid.parse().unwrap(), libc::SIGKILL);
            }
        }
    }
}
const STARTED: &str = r#"while ! test -s "$LEFTOVER_PID"; do :; done"#;
const LEFT: &str = "atm: a process still held the output 1 s after the command ended; killed the processes found and went on";
fn stopped_by_operator(r: &Repo) {
    let rep = r.report("issue-1");
    assert_eq!(r.last()["outcome"], "failed");
    assert_eq!(rep["failed_node"], "checks");
    assert_eq!(rep["reason"], "stopped by operator");
}
#[test]
fn test_real_run_check_does_not_wait_for_a_child_that_holds_its_output() {
    let l = Leftover::new(&format!(
        "echo started\n\"$LEFTOVER\" \"$LEFTOVER_PID\" &\n{STARTED}\necho ended"
    ));
    let start = Instant::now();
    pass(&l.r);
    assert!(start.elapsed() < Duration::from_secs(15));
    wait_dead(&[l.pid()], 0);
    let rep = l.r.report("issue-1");
    assert_eq!(rep["commands"][0]["result"], "passed");
    assert_eq!(
        rep["commands"][0]["tail"],
        format!("started\nended\n{LEFT}")
    );

    // `atm stop` while the command goes on: it waits for a line nobody writes.
    let mut l = Leftover::new("\"$LEFTOVER\" \"$LEFTOVER_PID\" &\nread _ < \"$NEVER\"");
    let never = l.r.tmp.join("never");
    fifo(&never);
    l.r.set("NEVER", &never);
    l.r.run(&["run", &l.r.issue(ISSUE)], 0);
    let pid = l.pid();
    let start = Instant::now();
    l.r.run(&["stop", "issue-1"], 0);
    assert!(start.elapsed() < Duration::from_secs(15));
    stopped_by_operator(&l.r);
    wait_dead(&[pid], 5);
}
#[test]
fn test_real_stop_reaches_a_check_whose_command_ended() {
    let mut l = Leftover::new(&format!(
        "\"$LEFTOVER\" \"$LEFTOVER_PID\" &\n{STARTED}\necho $$ > \"$COMMAND_PID\"\nread _ < \"$GO\""
    ));
    let go = l.r.tmp.join("go");
    let command = l.r.tmp.join("command");
    fifo(&go);
    l.r.set("GO", &go);
    l.r.set("COMMAND_PID", &command);
    l.r.run(&["run", &l.r.issue(ISSUE)], 0);
    let mut pid = 0;
    until(30, "the command did not start", || {
        pid = fs::read_to_string(&command)
            .ok()
            .and_then(|p| p.trim().parse().ok())
            .unwrap_or(0);
        pid > 0
    });
    // Connected before the command ends: the stop has to arrive within 1 s.
    let mut server = socket(&l.r);
    write(&go, "go\n");
    until(30, "the command did not end", || !alive(pid));
    server
        .write_all(b"{\"cmd\":\"stop\",\"run\":\"issue-1\"}\n")
        .unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let mut reply = String::new();
    BufReader::new(server).read_line(&mut reply).unwrap();
    assert_eq!(parse(&reply), json!({}));
    stopped_by_operator(&l.r);
    wait_dead(&[l.pid()], 5);
}
#[test]
fn test_real_check_keeps_the_output_and_result_of_a_command_that_leaves_a_child() {
    // The second child starts a session, drops the mark ATM finds it by and
    // lives on: the run goes on without it.
    for (child, code) in [
        ("\"$LEFTOVER\" \"$LEFTOVER_PID\"", 0),
        ("env -i \"$LEFTOVER\" \"$LEFTOVER_PID\" detach", 0),
        ("\"$LEFTOVER\" \"$LEFTOVER_PID\"", 3),
    ] {
        // More than a pipe holds, and a last line with no line break.
        let l = Leftover::new(&format!(
            "{child} &\n{STARTED}\nawk 'BEGIN {{ for (i = 1; i <= 10000; i++) print \"line\", i; printf \"the end\" }}'\nexit {code}"
        ));
        let start = Instant::now();
        let evs = l.r.follow(&[&l.r.issue(ISSUE)], i32::from(code != 0));
        assert!(start.elapsed() < Duration::from_secs(25));
        let got = evs
            .iter()
            .filter(|e| e["check"] == "test")
            .filter_map(|e| e["output"].as_str())
            .collect::<Vec<_>>();
        let mut want = (1..=10000).map(|i| format!("line {i}")).collect::<Vec<_>>();
        want.extend(["the end".into(), LEFT.into()]);
        // A failed test is run twice more: the rerun, and after the automatic fix.
        let turns = got.chunks(want.len()).collect::<Vec<_>>();
        assert_eq!(turns.len(), if code == 0 { 1 } else { 3 });
        assert!(turns.iter().all(|t| *t == want), "{code} {child}");
        let last = l.r.last();
        if code == 0 {
            assert_eq!(last["outcome"], "passed")
        } else {
            assert_eq!(last["outcome"], "waiting");
            contains(s(&last["reason"]), "test: exit status 3")
        }
        assert_eq!(alive(l.pid()), child.starts_with("env"));
    }
}
#[test]
fn test_real_check_leaves_alone_a_child_that_closed_its_output() {
    let l = Leftover::new(&format!(
        "\"$LEFTOVER\" \"$LEFTOVER_PID\" >/dev/null 2>&1 &\n{STARTED}\necho ended"
    ));
    pass(&l.r);
    assert!(alive(l.pid()));
    assert_eq!(l.r.report("issue-1")["commands"][0]["tail"], "ended");
}
#[test]
fn test_real_install_of_the_clone_does_not_wait_for_a_child_that_holds_its_output() {
    let l = Leftover::at(
        "install: \"\"",
        "install: check",
        &format!("\"$LEFTOVER\" \"$LEFTOVER_PID\" &\n{STARTED}\necho ended"),
    );
    let start = Instant::now();
    let evs = l.r.follow(&[&l.r.issue(ISSUE)], 0);
    assert!(start.elapsed() < Duration::from_secs(25));
    // The clone step keeps its output in the report and off the screen.
    let shown = |step: &str| {
        evs.iter()
            .filter(|e| e["step"] == step && e["check"] == "install")
            .filter_map(|e| e["output"].as_str())
            .collect::<Vec<_>>()
    };
    assert!(shown("clone").is_empty());
    assert_eq!(shown("checks"), ["ended", LEFT]);
    let rep = l.r.report("issue-1");
    assert_eq!(rep["commands"][0]["name"], "install");
    assert_eq!(rep["commands"][0]["tail"], format!("ended\n{LEFT}"));
}
#[test]
fn test_real_delivery_waits_for_the_child_its_command_leaves() {
    // The child writes 3 s after it starts, long after the command ended.
    let l = Leftover::at(
        "delivery: \"\"",
        "delivery: check",
        r#"perl -MPOSIX -e '$SIG{ALRM} = sub { print "late\n"; exit }; alarm 3; pause() while 1' &
echo ended"#,
    );
    pass(&l.r);
    assert_eq!(
        read(l.r.dir("issue-1").join("delivery-output.txt")),
        "ended\nlate\n"
    );
}
#[test]
fn test_real_check_with_no_output_that_leaves_a_child_reports_only_the_note() {
    let l = Leftover::new(&format!("\"$LEFTOVER\" \"$LEFTOVER_PID\" &\n{STARTED}"));
    pass(&l.r);
    wait_dead(&[l.pid()], 0);
    assert_eq!(l.r.report("issue-1")["commands"][0]["tail"], LEFT);
}
