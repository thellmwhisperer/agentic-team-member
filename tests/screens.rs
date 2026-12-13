#![cfg(unix)]
mod common;
use common::{
    pty::{Pty, strip},
    *,
};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    ops::{Deref, DerefMut},
    os::unix::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
#[path = "screens/ended.rs"]
mod ended;
#[path = "screens/gates.rs"]
mod gates;
#[path = "screens/live.rs"]
mod live;
#[path = "screens/logs.rs"]
mod logs;
#[path = "screens/reports.rs"]
mod reports;
#[path = "screens/slop.rs"]
mod slop;
#[path = "screens/stop.rs"]
mod stop;
#[path = "screens/worker.rs"]
mod worker;

const NM: &str = r###"#!/bin/sh
echo "$PWD $*" >>"$FAKE_NM/log"
agent_step=${FAKE_NM_STEP:-review}
[ ! -p "$FAKE_NM/wait-$2" ] || read -r _ <"$FAKE_NM/wait-$2"
case "$*" in
"axi status"|"axi status --run 01M5D0SWRMZ44NM79H2NNC3YZ8")
	if [ -f "$FAKE_NM/none" ]; then printf 'current_branch: atm/the-unit\nruns_on_current_branch: 0\n'; exit 0; fi
	n=$(($(cat "$FAKE_NM/n" 2>/dev/null) + 1))
	echo "$n" >"$FAKE_NM/n"
	run=running step=awaiting_approval
	[ "$n" -gt 1 ] || step=running
	[ ! -f "$FAKE_NM/fixing" ] || step=fixing
	[ ! -f "$FAKE_NM/done" ] || run=completed step=completed
	printf 'run:\n  id: "01M5D0SWRMZ44NM79H2NNC3YZ8"\n  branch: atm/the-unit\n  status: %s\n' "$run"
	printf '  steps[3]{step,status,findings,duration_ms}:\n'
	printf '    %s,%s,1,1200\n    test,pending,0,0\n    lint,skipped,0,0\n' "$agent_step" "$step"
	[ ! -f "$FAKE_NM/status.toon" ] || cat "$FAKE_NM/status.toon" ;;
"axi logs --step "*" --full"|"axi logs --step "*" --full --run 01M5D0SWRMZ44NM79H2NNC3YZ8")
	cat "$FAKE_NM/review.toon" ;;
"axi respond "*|"axi answer "*|"axi abort")
	if [ "$2" = respond ]; then
		[ ! -f "$FAKE_NM/fixing" ] || exit 1
		touch "$FAKE_NM/fixing"
	fi
	if [ "$2" = answer ]; then
		if [ "$6" = rejected ]; then printf "  Answer refused\n" >>"$FAKE_NM/review.toon"; exit 1; fi
		[ ! -f "$FAKE_NM/$4" ] || exit 1
		touch "$FAKE_NM/$4"
		[ "$4" != question-q2 ] || touch "$FAKE_NM/fixing"
	fi
	printf '  "%s"\n' "$(for a; do printf '{%s}' "$a"; done)" >>"$FAKE_NM/review.toon"
	[ "$2" != abort ] || touch "$FAKE_NM/done" ;;
*) exit 2 ;;
esac
"###;
const OWNER: &str = "https://example.com/owner/repo.git";
const ORIGIN: &str = "https://example.com/o/r.git";
const ALT_END: &str = "\x1b[?1049l";

#[track_caller]
fn has(s: &str, expected: &[&str]) {
    for e in expected {
        assert!(s.contains(e), "missing {e:?} in:\n{s}")
    }
}
#[track_caller]
fn lacks(s: &str, expected: &[&str]) {
    for e in expected {
        assert!(!s.contains(e), "unexpected {e:?} in:\n{s}")
    }
}
fn all(s: &str, words: &[&str]) -> bool {
    words.iter().all(|w| s.contains(w))
}
fn re(p: &str) -> Regex {
    Regex::new(p).unwrap()
}
fn matches(s: &str, p: &str) -> bool {
    re(p).is_match(s)
}
fn row(s: &str, key: &str) -> usize {
    s.lines()
        .position(|l| l.contains(key))
        .unwrap_or_else(|| panic!("no {key} in {s}"))
}
fn line<'a>(s: &'a str, key: &str) -> &'a str {
    s.lines()
        .find(|l| l.contains(key))
        .unwrap_or_else(|| panic!("no {key} in {s}"))
}
fn click(x: usize, y: usize) -> String {
    format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m")
}
fn now() -> String {
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap()
}
fn cfg(yml: &str, key: &str, val: &str) -> String {
    let prefix = format!("{key}:");
    let old = yml.lines().find(|line| line.starts_with(&prefix)).unwrap();
    yml.replacen(old, &format!("{prefix} {}", json!(val)), 1)
}
fn delivery(command: &str) -> String {
    cfg(ATM_YAML, "delivery", command)
}
fn terminal(r: &Repo, cols: u16, rows: u16, args: &[&str]) -> Pty {
    let mut cmd = r.cmd(args);
    cmd.env("TERM", "xterm-256color").env("NO_COLOR", "");
    Pty::spawn(cmd, cols, rows)
}
fn follow_terminal(r: &Repo, args: &[&str]) -> Pty {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ID: AtomicUsize = AtomicUsize::new(0);
    let log = File::create(
        r.tmp
            .join(format!("stderr-{}", ID.fetch_add(1, Ordering::Relaxed))),
    )
    .unwrap();
    let mut cmd = r.cmd(args);
    cmd.env("TERM", "xterm-256color").env("NO_COLOR", "");
    Pty::stdout(cmd, 100, 24, log)
}
fn real_screen(r: &Repo) -> Pty {
    follow_terminal(r, &["run", &r.issue(ISSUE)])
}
fn gate_fake(r: &mut Repo) -> PathBuf {
    let d = r.tmp.join("nm");
    r.script("no-mistakes", NM);
    write(
        d.join("review.toon"),
        include_str!("data/run/gate-review.toon"),
    );
    r.set("FAKE_NM", &d);
    d
}
fn gate_repo() -> (Repo, PathBuf) {
    let mut r = Repo::atm();
    let d = gate_fake(&mut r);
    (r, d)
}
fn gate_run(command: &str) -> (Repo, PathBuf, Pty) {
    let mut r = Repo::new(ORIGIN, &delivery(command));
    let d = gate_fake(&mut r);
    let p = real_screen(&r);
    (r, d, p)
}
fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !predicate() {
        assert!(Instant::now() < deadline, "condition timed out");
        thread::sleep(Duration::from_millis(10));
    }
}
struct Barrier {
    ready: PathBuf,
    release: PathBuf,
}
impl Barrier {
    fn new(r: &mut Repo) -> Self {
        let ready = r.tmp.join("ready");
        let release = r.tmp.join("release");
        fs::create_dir(&ready).unwrap();
        r.set("FAKE_AGENT_BARRIER_READY", &ready);
        r.set("FAKE_AGENT_BARRIER_RELEASE", &release);
        Self { ready, release }
    }
    fn wait(&self) {
        wait_for(|| fs::read_dir(&self.ready).unwrap().next().is_some())
    }
    fn free(&self) {
        write(&self.release, "");
    }
}
impl Drop for Barrier {
    fn drop(&mut self) {
        let _ = fs::write(&self.release, "");
    }
}

struct Held(PathBuf);
impl Held {
    fn new(path: PathBuf) -> Self {
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        Self(path)
    }
    fn command(&self) -> String {
        format!("read -r release < {:?}", self.0)
    }
    fn writer(&self) -> File {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            match OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&self.0)
            {
                Ok(w) => return w,
                Err(e) if e.raw_os_error() == Some(libc::ENXIO) && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(e) => panic!("open {:?}: {e}", self.0),
            }
        }
    }
    fn free(&self) {
        self.writer().write_all(b"\n").unwrap()
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        let _ = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.0);
    }
}

fn listen(r: &Repo) -> UnixListener {
    let sock = r.top.join(".atm/atm.sock");
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    UnixListener::bind(
        sock.strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&sock),
    )
    .unwrap()
}
fn accept(listener: UnixListener) -> UnixStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let c = loop {
        match listener.accept() {
            Ok((c, _)) => break c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(e) => panic!("attach: {e}"),
        }
    };
    c.set_nonblocking(false).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut q = String::new();
    BufReader::new(&c).read_line(&mut q).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&q).unwrap()["cmd"], "attach");
    c
}

struct Live {
    p: Pty,
    sock: Option<UnixStream>,
    r: Repo,
}
impl Deref for Live {
    type Target = Pty;
    fn deref(&self) -> &Pty {
        &self.p
    }
}
impl DerefMut for Live {
    fn deref_mut(&mut self) -> &mut Pty {
        &mut self.p
    }
}
impl Live {
    fn new(cols: u16, rows: u16) -> Self {
        Self::with(Repo::atm(), cols, rows)
    }
    fn with(r: Repo, cols: u16, rows: u16) -> Self {
        let l = listen(&r);
        let p = terminal(&r, cols, rows, &["attach", "live-run"]);
        let sock = Some(accept(l));
        Self { p, sock, r }
    }
    fn send(&mut self, mut e: Value) {
        e["ts"] = now().into();
        writeln!(self.sock.as_mut().unwrap(), "{}", json!({"event":e})).unwrap();
    }
    fn send_all(&mut self, events: impl IntoIterator<Item = Value>) {
        for e in events {
            self.send(e)
        }
    }
    fn finish(&mut self) {
        let mut c = self.sock.take().unwrap();
        writeln!(
            c,
            "{}",
            json!({"run":{"run":"live-run","outcome":"passed","ended":now()}})
        )
        .unwrap();
    }
    fn end(&mut self) {
        self.finish();
        self.exit(0);
    }
    fn clone_dir(&self) -> PathBuf {
        let path = self.r.tmp.join("detached");
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn delivered(&mut self) {
        self.send_all([
            json!({"step":"clone","state":"passed","clone":self.clone_dir(),"sha":"433ecbac"}),
            json!({"step":"delivery","state":"started"}),
            json!({"step":"delivery","state":"passed","branch":"atm/the-unit"}),
        ]);
        self.finish();
    }
}
impl Pty {
    fn left(&self) -> String {
        strip(
            self.raw()
                .split_once(ALT_END)
                .expect("terminal never closed")
                .1,
        )
    }
    fn closes(&mut self) -> String {
        self.exit(0);
        let last = self.left();
        assert!(matches(&last, r"│ ✓ \S+  1\.2 s +passed │"), "{last}");
        has(&last, &["q close"]);
        last
    }
    fn gate_done(&mut self, nm: &Path) -> String {
        write(nm.join("done"), "");
        self.closes()
    }
    fn seen(&mut self, words: &[&str]) -> String {
        self.sees(|s| all(s, words))
    }
    fn frame(&mut self, words: &[&str]) -> String {
        self.drawn(|s| all(s, words))
    }
    fn shown(&mut self, want: &str) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.plain().contains(want) {
            assert!(
                Instant::now() < deadline
                    && self.read_for(deadline.saturating_duration_since(Instant::now())),
                "missing {want} in {}",
                self.plain()
            );
        }
    }
}

struct Signals(PathBuf);
impl Signals {
    fn new() -> Self {
        Self(scratch())
    }
    fn hold(&self, name: &str) -> Held {
        Held::new(self.0.join(name))
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Held {
    fn cat(&self) -> String {
        format!("cat {:?} >/dev/null", self.0)
    }
}
impl Pty {
    fn check_started(&mut self, want: &[&str]) -> String {
        let r = re(r"typecheck[^│]*running");
        self.drawn(|s| r.is_match(s) && all(s, want))
    }
    fn run_done(&mut self) {
        assert!(
            self.wait(Duration::from_secs(120)).success(),
            "{}",
            self.plain()
        );
    }
}
fn tool_call(harness: &str) -> &'static str {
    match harness {
        "claude" => {
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Read","input":{"file_path":"a.txt"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c1","is_error":false}]}}
"#
        }
        "codex" => {
            r#"{"type":"item.completed","item":{"id":"c1","type":"command_execution","command":"cat a.txt","exit_code":0}}
"#
        }
        "cursor" => {
            r#"{"call_id":"c1","subtype":"completed","tool_call":{"completedAtMs":42,"hookAdditionalContexts":[],"readToolCall":{"args":{"path":"a.txt"},"result":{"success":{}}}},"type":"tool_call"}
"#
        }
        "pi" => {
            r#"{"type":"tool_execution_start","toolCallId":"c1","toolName":"bash","args":{"command":"cat a.txt"}}
"#
        }
        "opencode" => {
            r#"{"type":"tool_use","part":{"callID":"c1","tool":"bash","state":{"status":"completed","input":{"command":"cat a.txt"}}}}
"#
        }
        _ => panic!("unknown harness {harness}"),
    }
}

fn follow_frames(r: &Repo, label: &str) -> Vec<Value> {
    attach(r, label).0
}
fn attach(r: &Repo, label: &str) -> (Vec<Value>, Value) {
    let mut c = connect_server(r, 60);
    writeln!(c, "{}", json!({"cmd":"attach","run":label})).unwrap();
    let mut events = vec![];
    for frame in BufReader::new(c).lines() {
        let mut v: Value = serde_json::from_str(&frame.unwrap()).unwrap();
        assert!(v.get("error").is_none(), "{v}");
        if v.get("run").is_some() {
            return (events, v["run"].take());
        }
        if let Some(e) = v.get_mut("event") {
            events.push(e.take());
        }
    }
    panic!("attach ended early");
}
fn single_run(r: &Repo, expected: &str) -> String {
    let runs = r.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    if !expected.is_empty() {
        assert_eq!(runs[0]["outcome"], expected);
    }
    runs[0]["run"].as_str().unwrap().to_owned()
}
fn node(report: &Value, name: &str) -> Value {
    report["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {report}"))
        .clone()
}

fn end_server(r: &Repo, mut server: Child) {
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    assert!(server.wait().unwrap().success());
}
fn question(r: &Repo, args: &[&str], want: &str, code: i32) -> (String, String) {
    let events = events(&r.run(args, code));
    let mut clone = String::new();
    for ev in &events {
        if ev["step"] == "clone" && ev["state"] == "passed" {
            clone = ev["clone"].as_str().unwrap().to_string();
        }
        if ev["step"] == "decision" && ev["state"] == "waiting" {
            has(ev["finding"].as_str().unwrap(), &[want]);
            assert_eq!(ev["choices"], "approve, fix, stop");
            return (clone, ev["run"].as_str().unwrap().to_string());
        }
    }
    panic!("run did not ask: {events:?}")
}
fn decision_terminal(r: &Repo, label: &str, code: i32) -> String {
    let mut a = follow_terminal(r, &["attach", label]);
    assert_eq!(
        a.wait(Duration::from_secs(30)).code(),
        Some(code),
        "{}",
        a.plain()
    );
    a.left()
}
fn next_step(r: &Repo, label: &str, resume: bool) {
    let end = attach(r, label).1;
    let mut want = format!("atm answer {label} approve|fix|stop --by <who>");
    if resume {
        want += &format!("; recovery: atm run --resume {label}");
    }
    assert_eq!(end["run"], label);
    assert_eq!(end["next_step"], want);
    assert_eq!(r.report(label)["resumable"], resume);
}
fn hold_work(r: &mut Repo) -> (PathBuf, Held) {
    let ready = r.tmp.join("ready");
    let hold = Held::new(r.tmp.join("go"));
    r.set("STEER_READY", &ready);
    r.set("STEER_GO", &hold.0);
    r.set(
        "FAKE_AGENT_WORK",
        format!(r#": > "$STEER_READY"; read _ < "$STEER_GO"; {FIX_WORK}"#),
    );
    (ready, hold)
}

fn connect_server(r: &Repo, seconds: u64) -> UnixStream {
    let socket = r.top.join(".atm/atm.sock");
    let c = UnixStream::connect(
        socket
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&socket),
    )
    .unwrap();
    c.set_read_timeout(Some(Duration::from_secs(seconds)))
        .unwrap();
    c
}

fn screen_server(r: &mut Repo) -> Child {
    r.set("TERM", "xterm-256color");
    r.set("NO_COLOR", "");
    r.serve()
}
