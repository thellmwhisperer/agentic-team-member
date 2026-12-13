use super::*;
#[test]
fn test_follow_disconnects_when_its_screen_leaves() {
    let origin = Signals::new();
    let r = Repo::new(origin.0.to_str().unwrap(), &delivery("sleep 3"));
    let server = r.serve();
    let mut follow = r.direct_cmd("@follow", &[]);
    let id = stdout(&r.run(&["run", &r.issue(ISSUE)], 0));
    let label = id.trim();
    let o = follow.arg(label).output().unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    attach(&r, label);
    end_server(&r, server);
}

use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr;
const HOLD: &str = r#"n=$(basename "$(pwd)"); echo "$$ $PPID" > "$STOP_PIDS/.$n"; mv "$STOP_PIDS/.$n" "$STOP_PIDS/$n"; read _ < "$STOP_GO""#;
const WARNING: &str = "x again stops the run and kills its agent; any other key cancels";

fn runs(r: &Repo) -> Vec<Value> {
    let mut c = connect_server(r, 30);
    writeln!(c, "{}", json!({"cmd":"runs"})).unwrap();
    let reply: Value =
        serde_json::from_str(&BufReader::new(c).lines().next().unwrap().unwrap()).unwrap();
    reply["runs"].as_array().unwrap().clone()
}
fn run_of(r: &Repo, label: &str) -> Value {
    runs(r)
        .into_iter()
        .find(|o| o["run"] == label)
        .unwrap_or_else(|| panic!("missing run {label}"))
}
fn alive(pid: i32) -> bool {
    assert!(pid > 0);
    unsafe {
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}
fn until(timeout: u64, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(
            start.elapsed() < Duration::from_secs(timeout),
            "timeout after {timeout} s"
        );
        thread::sleep(Duration::from_millis(10));
    }
}
struct Pids {
    dir: PathBuf,
    go: Held,
}
impl Pids {
    fn new(r: &mut Repo) -> Self {
        let dir = r.tmp.join("pids");
        fs::create_dir(&dir).unwrap();
        let go = Held::new(r.tmp.join("go"));
        r.set("STOP_PIDS", &dir);
        r.set("STOP_GO", &go.0);
        Self { dir, go }
    }
    fn held(&self) -> BTreeMap<String, [i32; 2]> {
        let mut result = BTreeMap::new();
        for e in fs::read_dir(&self.dir).unwrap().map(Result::unwrap) {
            let name = e.file_name().into_string().unwrap();
            if name.starts_with('.') {
                continue;
            }
            let pids = read(e.path())
                .split_whitespace()
                .map(|n| n.parse::<i32>().unwrap())
                .collect::<Vec<_>>();
            result.insert(name, pids.try_into().unwrap());
        }
        result
    }
    fn killed_only(&self, clone: &str) {
        let held = self.held();
        assert!(held.contains_key(clone), "{held:?}");
        for (name, pids) in held {
            if name == clone {
                until(120, || !alive(pids[0]) && !alive(pids[1]));
            } else {
                assert!(alive(pids[0]) && alive(pids[1]));
            }
        }
    }
}
impl Drop for Pids {
    fn drop(&mut self) {
        if let Ok(mut fifo) = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.go.0)
        {
            let _ = fifo.write_all(b"go\ngo\n");
        }
    }
}
fn stopped_report(r: &Repo, label: &str, failed: &str) -> String {
    let report = r.report(label);
    assert_eq!(report["failed_node"], failed);
    assert_eq!(report["reason"], "stopped by operator");
    assert!(report["decisions"].is_null() || report["decisions"] == json!([]));
    assert_eq!(node(&report, "delivery")["result"], "not run");
    let clone = node(&report, "clone");
    Path::new(clone["clone"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}
fn ended(o: &Value) -> bool {
    !matches!(
        o["ended"].as_str(),
        None | Some("" | "0001-01-01T00:00:00Z")
    )
}
fn stopped(r: &Repo, label: &str, failed: &str) -> Value {
    let o = run_of(r, label);
    assert_eq!(o["outcome"], "failed");
    assert_eq!(o["failed_node"], failed);
    assert_eq!(o["reason"], "stopped by operator");
    o
}
fn wait_run(child: Child, code: i32) {
    let o = child.wait_with_output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(code),
        "{}\n{}",
        stdout(&o),
        stderr(&o)
    );
}
fn stop_refused(r: &Repo, id: &str, why: &str) {
    let o = r.cmd(&["stop", id]).output().unwrap();
    assert!(!o.status.success());
    has(&(stdout(&o) + &stderr(&o)), &[why]);
}
impl Pty {
    fn press(&mut self, key: &str, want: &str) {
        let from = self.raw().len();
        self.key(key);
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut cols = 100;
        let mut redraw = Instant::now() + Duration::from_millis(250);
        loop {
            let raw = self.raw();
            let text = strip(&raw[from.min(raw.len())..]);
            if text.contains(want) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "wanted {want} after {key:?}: {text}"
            );
            if Instant::now() >= redraw {
                cols = 201 - cols;
                self.resize(cols, 36);
                unsafe {
                    libc::kill(self.child.id() as i32, libc::SIGWINCH);
                }
                redraw = Instant::now() + Duration::from_millis(250);
            }
            self.read_for(redraw.saturating_duration_since(Instant::now()));
        }
    }
    pub(super) fn sized(&mut self, cols: u16, ok: impl Fn(&str) -> bool) {
        self.resize(cols, 36);
        assert_eq!(
            unsafe { libc::kill(self.child.id() as i32, libc::SIGWINCH) },
            0
        );
        self.sees(|s| {
            s.lines()
                .next()
                .is_some_and(|header| header.width() == cols as usize)
                && ok(s)
        });
    }
    fn decision(&mut self, code: i32) -> String {
        assert_eq!(
            self.wait(Duration::from_secs(30)).code(),
            Some(code),
            "{}",
            self.plain()
        );
        self.left()
    }
    fn during(&mut self, d: Duration) {
        let start = Instant::now();
        while start.elapsed() < d && self.read_for(d.saturating_sub(start.elapsed())) {}
    }
}
#[test]
fn test_stop_run_on_the_screen() {
    let mut r = Repo::atm();
    let h = Pids::new(&mut r);
    r.set("FAKE_AGENT_WORK", format!("{HOLD}; {FIX_WORK}"));
    let server = screen_server(&mut r);
    let other = background_run(&r);
    until(60, || h.held().len() == 1);
    let mut sc = real_screen(&r);
    until(60, || {
        sc.read_for(Duration::ZERO);
        h.held().len() == 2
    });
    sc.seen(&["x stop", "Agent"]);
    sc.press("x", WARNING);
    sc.press("i", "x stop");
    sc.sized(120, |s| s.contains("x stop") && !s.contains(WARNING));
    assert_eq!(run_of(&r, "issue-2")["outcome"], "running");
    sc.press("x", WARNING);
    sc.key("x");
    has(&sc.decision(1), &["stopped by operator"]);
    stopped(&r, "issue-2", "agent");
    h.killed_only(&stopped_report(&r, "issue-2", "agent"));
    assert_eq!(run_of(&r, "issue-1")["outcome"], "running");
    let mut at = follow_terminal(&r, &["attach", "issue-1"]);
    at.seen(&["x stop", "Agent"]);
    at.press("x", WARNING);
    at.key("q");
    has(&at.decision(0), &["the run goes on: atm attach issue-1"]);
    assert_eq!(run_of(&r, "issue-1")["outcome"], "running");
    h.go.writer().write_all(b"go\n").unwrap();
    wait_run(other, 0);
    assert_eq!(run_of(&r, "issue-1")["outcome"], "passed");
    end_server(&r, server);
}
#[test]
fn test_stop_run_from_a_script() {
    let mut r = Repo::new(OWNER, &cfg(ATM_YAML, "lint", HOLD));
    let h = Pids::new(&mut r);
    let server = r.serve();
    let child = background_run(&r);
    until(60, || h.held().len() == 1);
    let o = r.run(&["stop", "issue-1"], 0);
    assert_eq!(stdout(&o) + &stderr(&o), "stopped issue-1\n");
    assert!(ended(&stopped(&r, "issue-1", "checks")));
    let name = stopped_report(&r, "issue-1", "checks");
    let pid = h.held()[&name][0];
    until(120, || !alive(pid));
    wait_run(child, 1);
    stop_refused(
        &r,
        "issue-1",
        "run issue-1 is failed at checks: only a run going before its delivery stops",
    );
    stop_refused(&r, "no-such-run", "no run no-such-run");
    end_server(&r, server);
}
#[test]
fn test_stop_run_refused_while_it_waits() {
    let mut r = Repo::atm();
    r.set("FAKE_AGENT", "fail");
    let server = screen_server(&mut r);
    let (_, label) = question(&r, &["run", "--follow", &r.issue(ISSUE)], "", 1);
    let why = "run issue-1 is waiting at agent: only a run going before its delivery stops";
    let mut sc = follow_terminal(&r, &["attach", &label]);
    sc.sized(200, |s| s.contains("⏸ waiting"));
    sc.press("x", "x again stops the run");
    sc.press("x", why);
    stop_refused(&r, &label, why);
    r.run(&["answer", &label, "stop", "--by", "test"], 0);
    sc.decision(1);
    let out = attach(&r, &label).1;
    assert_eq!(out["outcome"], "failed");
    assert_ne!(out["reason"], "stopped by operator");
    end_server(&r, server);
}

fn waiting(r: &Repo) -> Value {
    let start = Instant::now();
    loop {
        let listed = runs(r);
        if listed.len() == 1 && listed[0]["outcome"] == "waiting" {
            return listed[0].clone();
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{listed:?}");
        thread::sleep(Duration::from_millis(100));
    }
}
fn recovered(r: &Repo, want: &str) {
    let listed = runs(r);
    assert_eq!(listed.len(), 1);
    let o = &listed[0];
    assert_eq!(o["outcome"], "failed");
    assert!(ended(o));
    assert_eq!(
        o["reason"],
        "the background process ended while the run waited for an answer"
    );
    assert_eq!(o["next_step"], want);
    let out = r.run(&["runs"], 0);
    let text = stdout(&out) + &stderr(&out);
    has(&text, &[want]);
    lacks(&text, &["atm answer "]);
}
fn interrupt(r: &Repo, mut server: Child) {
    // The explicitly spawned daemon belongs to this fixture. Never signal any
    // process by a name or a PID from shared state.
    server.kill().unwrap();
    server.wait().unwrap();
    r.run(&["runs"], 0);
}
const ENDED: &str = "the background process ended";
const CHOICES: &str = "approve|fix|stop";
#[test]
fn test_real_attach_ends_after_decision_server_dies() {
    for resumable in [true, false] {
        let mut r = Repo::new(
            "local",
            &cfg(ATM_YAML, "lint", "echo failed-check-finding; exit 1"),
        );
        if !resumable {
            r.set("FAKE_AGENT", "fail");
        }
        let issue = r.issue(ISSUE);
        let server = r.serve();
        let (_, label) = question(&r, &["run", "--follow", &issue], "", 1);
        assert_eq!(
            waiting(&r)["next_step"]
                .as_str()
                .unwrap()
                .contains("recovery:"),
            resumable
        );
        let mut open = follow_terminal(&r, &["attach", &label]);
        open.seen(&["⏸ waiting", CHOICES]);
        interrupt(&r, server);
        let shown = decision_terminal(&r, &label, 1);
        has(&shown, &[ENDED]);
        lacks(&shown, &[CHOICES]);
        let shown = open.decision(1);
        assert_eq!(shown.matches(ENDED).count(), 1, "{shown}");
        lacks(&shown, &[CHOICES]);
        let want = if resumable {
            format!("atm run --resume {label}")
        } else {
            format!("run it again: atm run {issue}")
        };
        recovered(&r, &want);
    }
}
#[test]
fn test_real_attach_clears_interrupted_delivery_decision() {
    let mut r = Repo::new("local", &delivery("exit 1"));
    gate_fake(&mut r);
    let server = r.serve();
    let (_, label) = question(&r, &["run", "--follow", &r.issue(ISSUE)], "", 4);
    let mut sc = follow_terminal(&r, &["attach", &label]);
    sc.seen(&["⏸ waiting", CHOICES, "╭─ Gate"]);
    interrupt(&r, server);
    sc.seen(&["✗ failed", ENDED]);
    for cols in [80, 100] {
        sc.sized(cols, |s| {
            all(s, &["✗ failed", ENDED, "╭─ Gate"]) && !s.contains(CHOICES)
        });
    }
    sc.key("q");
    let shown = sc.decision(4);
    has(&shown, &[ENDED, "╭─ Gate"]);
    lacks(&shown, &[CHOICES]);
}
#[test]
fn test_real_run_screen_keeps_delivery_running_while_its_gate_goes_on() {
    let mut r = Repo::new(
        ORIGIN,
        &delivery(r#"printf "error: wait of 8m0s elapsed while driving the run\n"; exit 1"#),
    );
    let nm = gate_fake(&mut r);
    write(nm.join("fixing"), "");
    let mut sc = real_screen(&r);
    sc.sees(|s| matches(s, r"Delivery  \d+\.\d s +running") && s.contains("review"));
    let waiting = waiting(&r);
    let label = waiting["run"].as_str().unwrap();
    let waits = |s: &str| all(s, &["⏸ waiting", "atm answer", CHOICES]);
    sc.sees(|s| waits(s) && s.contains("╭─ Gate"));
    sc.during(Duration::from_secs(2));
    let plain = sc.plain();
    let last = &plain[plain.rfind("╭─ ATM").unwrap_or(0)..];
    lacks(last, &["✗ Delivery", "wait of 8m0s"]);
    assert!(!matches(last, r"Delivery  \d+\.\d s +failed"), "{last}");
    sc.key("\t");
    sc.sees(|s| matches(s, r"Findings[^\n]*\*"));
    for cols in [80, 100] {
        sc.sized(cols, |s| waits(s) && s.find("Findings") < s.find("╭─ Gate"));
    }
    r.run(&["answer", label, "approve", "--by", "operator"], 0);
    sc.key("x");
    sc.seen(&["y abort the gate"]);
    write(nm.join("done"), "");
    sc.shown("✓ passed");
    sc.during(Duration::from_secs(2));
    assert!(sc.wait(Duration::from_secs(5)).success());
    let plain = sc.plain();
    let last = &plain[plain.rfind("╭─ ATM").unwrap_or(0)..];
    lacks(last, &["Findings", "atm answer"]);
    has(last, &["╭─ Gate"]);
    let final_text = sc.left();
    has(&final_text, &["q close"]);
    lacks(&final_text, &["x abort", "y abort the gate"]);
}
