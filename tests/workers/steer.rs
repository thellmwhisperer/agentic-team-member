use super::*;
use std::os::unix::fs::OpenOptionsExt;
fn setup() -> Repo {
    let mut r = Repo::atm();
    let pipe = r.tmp.join("go");
    fifo(&pipe);
    r.set("STEER_GO", pipe);
    r.set("STEER_READY", r.tmp.join("ready"));
    r.set(
        "FAKE_AGENT_WORK",
        format!(": > \"$STEER_READY\"; read _ < \"$STEER_GO\"; {FIX_WORK}"),
    );
    r
}
fn start(r: &Repo, h: &str) -> Child {
    let child = r
        .cmd(&["run", "--follow", "--harness", h, &r.issue(ISSUE)])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    until(60, "worker not ready", || r.tmp.join("ready").exists());
    child
}
fn go(dir: &Path) {
    until(10, "no FIFO reader", || {
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(dir.join("go"))
            .is_ok_and(|mut f| f.write_all(b"go\n").is_ok())
    })
}
fn refuse(r: &Repo, run: &str, message: &str, want: &str) {
    let out = r.cmd(&["steer", run, message]).output().unwrap();
    assert!(!out.status.success());
    contains(&(stdout(&out) + &stderr(&out)), want)
}
fn log(r: &Repo) -> PathBuf {
    r.dir("issue-1").join("worker.jsonl")
}
#[test]
fn test_steer_delivers_to_a_pi_worker() {
    let mut r = setup();
    r.set("FAKE_PI_STEERS", "1");
    r.set("FAKE_PI_REFUSE", "refuse this");
    let message = "stop repeating the grep for install.sh; read install.sh once and move on";
    let mut child = start(&r, "pi");
    refuse(
        &r,
        "issue-1",
        "refuse this",
        "run issue-1: pi refused the message: steering is off",
    );
    let sent = r
        .cmd(&["steer", "issue-1", message])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    go(&r.tmp);
    let out = sent.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(stdout(&out), "the agent of issue-1 took the message\n");
    assert!(child.wait().unwrap().success());
    let lines = log_lines(log(&r));
    let at = |ty: &str, role: &str, text: &str| {
        lines
            .iter()
            .position(|v| {
                v["type"] == ty
                    && v["message"]["role"].as_str().unwrap_or("") == role
                    && v.to_string().contains(text)
            })
            .unwrap()
    };
    let sent = at("steer", "", message);
    let user = at("message_end", "user", message);
    let last = at("message_end", "assistant", "test_file");
    assert!(sent < user && user < last);
    refuse(
        &r,
        "issue-1",
        "too late",
        "run issue-1 has no agent working now; the message was not sent",
    );
    refuse(&r, "no-such-run", "hello", "no run no-such-run");
}
#[test]
fn test_steer_refused_on_other_harnesses() {
    for h in ["claude", "codex", "opencode", "cursor", "hermes"] {
        let r = setup();
        let mut child = start(&r, h);
        refuse(
            &r,
            "issue-1",
            &format!("a message for {h}"),
            &format!("{h} cannot take a message mid-run"),
        );
        go(&r.tmp);
        assert!(child.wait().unwrap().success());
        assert!(!read(log(&r)).contains("a message for"))
    }
}
#[test]
fn test_steer_pi_settles() {
    for (fake, n, what) in [
        ("pi-retry", 3, "auto_retry_end"),
        ("pi-compact", 2, r#""isCompacting":true"#),
        ("pi-overflow", 2, r#""willRetry":true"#),
    ] {
        let mut r = Repo::atm();
        r.set("FAKE_AGENT", fake);
        r.follow(&["--harness", "pi", &r.issue(ISSUE)], 0);
        let text = read(log(&r));
        contains(&text, what);
        assert_eq!(text.matches(r#""type":"get_state""#).count(), n)
    }
    let mut r = Repo::atm();
    record(&mut r);
    r.set("FAKE_AGENT", "no-report");
    r.follow(&["--harness", "pi", &r.issue(ISSUE)], 0);
    let c = call(&r, "");
    assert!(
        list(&c["args"])
            .windows(2)
            .any(|p| p == ["--session", "pi-rpc-session"])
    );
    contains(s(&c["stdin"]), "Your final message was rejected");
    let mut r = Repo::atm();
    r.set("FAKE_AGENT", "pi-prompt-fail");
    let evs = r.follow(&["--harness", "pi", &r.issue(ISSUE)], 1);
    let end = evs
        .iter()
        .rev()
        .find(|e| e["step"] == "agent" && e["state"] == "failed")
        .unwrap();
    contains(s(&end["error"]), "pi: prompt: No API key for fake")
}
#[test]
fn test_steer_never_drops_a_message() {
    let mut r = setup();
    let dir = r.tmp.join("linger");
    fs::create_dir(&dir).unwrap();
    fifo(&dir.join("go"));
    r.set("FAKE_PI_LINGER", &dir);
    let mut child = start(&r, "pi");
    let queued = r
        .cmd(&["steer", "issue-1", "never delivered"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    until(60, "steer missing", || {
        read(log(&r)).contains(r#""type":"steer""#)
    });
    go(&r.tmp);
    until(60, "pi did not settle", || dir.join("ready").exists());
    refuse(
        &r,
        "issue-1",
        "after settling",
        "run issue-1: no agent working now; the message was not sent",
    );
    go(&dir);
    let out = queued.wait_with_output().unwrap();
    contains(
        &(stdout(&out) + &stderr(&out)),
        "run issue-1: pi ended before the message reached it",
    );
    assert!(child.wait().unwrap().success());
}
