use super::*;
use common::pty::Pty;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
fn terminal(r: &Repo, args: &[&str]) -> Pty {
    let mut cmd = r.cmd(args);
    cmd.env("TERM", "xterm-256color").env("NO_COLOR", "");
    Pty::spawn(cmd, 120, 40)
}
fn key(p: &mut Pty, k: &str) {
    assert!(!p.raw().contains("\x1b[?1049l"), "screen closed before key");
    p.from = p.plain().len();
    p.key(k)
}
#[test]
fn test_run_on_a_terminal_shows_the_screen_unless_plain_lines_are_asked() {
    let r = background::retry("echo broken >&2; exit 3");
    let mut p = terminal(&r, &["run", "retry.md"]);
    p.until("q close");
    assert_eq!(p.wait(Duration::from_secs(5)).code(), Some(2));
    let shown = p.plain();
    for want in [
        "╭─ ATM",
        "✗ failed",
        "╭─ Findings - E 1",
        "install: exit status 3",
    ] {
        assert!(shown.contains(want), "{shown}")
    }
    for (key, value) in [("NO_COLOR", "1"), ("TERM", "dumb")] {
        let mut cmd = r.cmd(&["attach", "retry-1"]);
        cmd.env("TERM", "xterm-256color")
            .env("NO_COLOR", "")
            .env(key, value);
        let mut p = Pty::spawn(cmd, 120, 40);
        p.exit(2);
        assert!(!p.raw().contains(['\x1b', '╭']), "{key}: {}", p.raw());
    }
}
#[test]
fn test_real_screen_config() {
    for mode in ["", "close", "keep"] {
        let r = background::retry("echo broken >&2; exit 3");
        if !mode.is_empty() {
            machine(&r, &format!("screen: {mode}\n"))
        }
        write(
            r.top.join("retry.md"),
            "# Screen remains readable after the run has ended and the terminal user can unfold this entire title\n\nRetry.\n",
        );
        let mut p = terminal(&r, &["run", "retry.md"]);
        p.until("q close");
        if mode == "keep" {
            key(&mut p, "i");
            p.until("entire title");
            key(&mut p, "q")
        }
        p.exit(2);
        let mut p = terminal(&r, &["attach", "retry-1"]);
        p.until("q close");
        if mode == "keep" {
            key(&mut p, "\t");
            p.until("ATM ");
            key(&mut p, "\x03")
        }
        p.exit(2);
        for present in [true, false] {
            gate(mode, present)
        }
    }
    let r = Repo::new(ORIGIN, "");
    r.run(&["init"], 0);
    machine(&r, "screen: other\n");
    let msg = r#"screen "other": want close or keep"#;
    assert!(stdout(&r.run(&["doctor"], 2)).contains(msg));
    let mut p = terminal(&r, &["attach", "live-run"]);
    p.exit(2);
    assert!(p.raw().contains(msg), "{}", p.raw());
}
fn gate(mode: &str, present: bool) {
    let r = Repo::new(ORIGIN, "");
    if !mode.is_empty() {
        machine(&r, &format!("screen: {mode}\n"))
    }
    fs::create_dir_all(r.top.join(".atm")).unwrap();
    let listener = UnixListener::bind(r.top.join(".atm/atm.sock")).unwrap();
    let script = if present {
        r#"case "$2" in
status) printf 'run:\n  status: completed\n  steps[1]{step,status,findings,duration_ms}:\n    review,completed,0,1\n' ;;
logs) printf 'log[2]{line}:\n  gate summary\n  gate detail\n' ;;
esac
"#
    } else {
        "printf 'run: null\\n'\n"
    };
    r.script("no-mistakes", script);
    let clone = r.tmp.join("clone");
    fs::create_dir(&clone).unwrap();
    let replay = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut req = String::new();
        BufReader::new(&conn).read_line(&mut req).unwrap();
        serde_json::from_str::<V>(&req).unwrap();
        for event in [
            json!({"event":{"step":"clone","state":"passed","clone":clone}}),
            json!({"event":{"step":"delivery","state":"started"}}),
            json!({"event":{"step":"delivery","state":"passed"}}),
            json!({"run":{"run":"live-run","outcome":"passed","ended":"2026-11-13T21:00:00Z"}}),
        ] {
            writeln!(conn, "{event}").unwrap()
        }
    });
    let mut p = terminal(&r, &["attach", "live-run"]);
    p.until("q close");
    if present {
        p.from = 0;
        p.until("▸ ✓ review");
    }
    if mode == "keep" {
        if present {
            key(&mut p, "\th");
            let from = p.from;
            p.until("gate detail");
            p.from = from;
            p.until(r"ATM\*");
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            p.read_for(Duration::from_millis(50));
            assert!(p.child.try_wait().unwrap().is_none(), "closed before q");
        }
        if present {
            key(&mut p, "h");
            p.until("▸ ✓ review");
        }
        key(&mut p, "q");
    }
    p.exit(0);
    replay.join().unwrap();
}
#[test]
fn test_real_screen_shows_a_failed_tool_call() {
    let mut r = Repo::atm();
    let fifo = r.tmp.join("agent");
    output(r.command("mkfifo").arg(&fifo), 0);
    r.set("FAKE_AGENT_STREAM",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"failed-call","name":"Bash","input":{"command":"false"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"failed-call","is_error":true,"content":"exit status 1"}]}}
"#);
    r.set(
        "FAKE_AGENT_WORK",
        format!("cat {fifo:?} >/dev/null; {FIX_WORK}"),
    );
    let mut p = terminal(&r, &["run", &r.issue(ISSUE)]);
    p.until("Agent");
    p.until("failed Bash false · exit status 1");
    within(Duration::from_secs(10), "worker reading its FIFO", || {
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
            .is_ok()
    });
    p.exit(0);
}
