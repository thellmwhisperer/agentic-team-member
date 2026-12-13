mod common;
use common::*;
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
#[test]
fn test_fake_agent_built_once() {
    use std::os::unix::fs::MetadataExt;
    let r = Repo::atm();
    let identity = |p: PathBuf| {
        let m = fs::metadata(p).unwrap();
        (m.dev(), m.ino())
    };
    let first = identity(r.tools.join("claude"));
    assert_ne!(first, identity(std::env::current_exe().unwrap()));
    for n in ["codex", "opencode", "pi", "cursor-agent", "agy"] {
        assert_eq!(first, identity(r.tools.join(n)))
    }
}
#[test]
fn test_run_reads_issue_file() {
    for issue in [
        "# Retry on timeout\n\nType: hotfix\n\nRetry once.\n",
        "# Retry on timeout\r\n\r\nType: hotfix  \r\n\r\nRetry once.\r\n",
    ] {
        let r = Repo::atm();
        let ev = r.direct("t", &[&r.issue(issue)], true);
        let end = issue_step(&ev);
        assert_eq!(end["state"], "passed");
        assert_eq!(end["title"], "Retry on timeout");
        assert!(end["type"].is_null() && end.get("number").is_none());
    }
}
fn issue_step(ev: &[V]) -> &V {
    assert!(
        ev.len() >= 2
            && ev[0]["step"] == "issue"
            && ev[0]["state"] == "started"
            && ev[1]["step"] == "issue"
            && (ev[1]["state"] != "failed" || ev.len() == 2),
        "{ev:?}"
    );
    &ev[1]
}

const ORIGIN: &str = "https://example.com/owner/repo.git";
const GH: &str = "git@github.com:owner/repo.git";
// Go project inputs for the adversarial audit and test inventory scenarios.
const OWN: &str = "tests/data/run/own/";
fn text(x: &V) -> &str {
    x.as_str().unwrap_or("")
}
fn list(x: &V) -> &[V] {
    x.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn data(name: &str) -> V {
    serde_json::from_str(&read(format!("tests/data/run/{name}.json"))).unwrap()
}
fn file(p: impl AsRef<Path>) -> V {
    serde_json::from_str(&read(p)).unwrap()
}
fn chmod(p: impl AsRef<Path>, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap()
}
fn set(cfg: &str, k: &str, v: &str) -> String {
    let mut cfg = cfg.to_owned();
    let key = format!("{k}:");
    let old = cfg
        .lines()
        .find(|l| l.starts_with(&key))
        .unwrap()
        .to_string();
    cfg = cfg.replacen(&old, &format!("{k}: '{v}'"), 1);
    cfg
}
fn config(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .fold(ATM_YAML.into(), |s, (k, v)| set(&s, k, v))
}
fn commit(r: &Repo, path: &str, b: &str) {
    if !b.is_empty() {
        write(r.top.join(path), b);
        r.git(&["add", path]);
        r.git(&["commit", "-qm", path]);
    }
}
fn base(r: &Repo, files: &V) {
    if let Some(files) = files.as_object().filter(|v| !v.is_empty()) {
        for (name, data) in files {
            let p = r.top.join(name);
            if data == "atm" {
                write(&p, read(Path::new(OWN).join(name)))
            } else {
                write(&p, text(data))
            }
            chmod(p, 0o755);
        }
        r.git(&["add", "-A"]);
        r.git(&["commit", "-qm", "base"]);
    }
}
fn report_json(name: &str) -> String {
    format!(
        r#"mkdir -p .atm; printf '{{"test_file":"{name}","follow_ups":[]}}' > .atm/fake-report.json"#
    )
}
fn label(r: &Repo) -> String {
    text(&r.last()["run"]).into()
}
fn last_report(r: &Repo) -> V {
    r.report(&label(r))
}
fn node<'a>(rep: &'a V, k: &str) -> &'a V {
    list(&rep["nodes"]).iter().find(|n| n["name"] == k).unwrap()
}
fn contains(got: &str, expected: &[&str]) {
    for want in expected {
        assert!(got.contains(want), "missing {want:?} in {got}")
    }
}
fn excludes(got: &str, expected: &[&str]) {
    for want in expected {
        assert!(!got.contains(want), "unexpected {want:?} in {got}")
    }
}
fn until(desc: &str, mut pred: impl FnMut() -> bool) {
    let start = Instant::now();
    while !pred() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "timeout waiting for {desc}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
fn clone_step(ev: &[V]) -> &V {
    assert!(
        ev.len() >= 4
            && ev[1]["state"] == "passed"
            && ev[2]["step"] == "clone"
            && ev[2]["state"] == "started"
            && ev[3]["step"] == "clone"
            && (ev[3]["state"] != "failed" || ev.len() == 4),
        "{ev:?}"
    );
    &ev[3]
}
fn steps(ev: &[V]) -> Vec<V> {
    ev.iter()
        .filter(|v| {
            v.get("state").is_some()
                && v.get("check").is_none()
                && v.get("activity").is_none()
                && v.get("message").is_none()
        })
        .cloned()
        .collect()
}
fn terminal<'a>(ev: &'a [V], name: &str) -> &'a V {
    ev.iter()
        .rev()
        .find(|e| {
            e["step"] == name
                && e.get("check").is_none()
                && (e["state"] == "passed" || e["state"] == "failed" || e["state"] == "skipped")
        })
        .unwrap_or_else(|| panic!("no end of {name}: {ev:?}"))
}
fn no_clones(r: &Repo) {
    if let Ok(mut d) = fs::read_dir(r.top.join(".atm/clones")) {
        assert!(d.next().is_none())
    }
}
fn direct_out(r: &Repo, args: &[&str], ok: bool) -> (Vec<V>, String) {
    let o = r.direct_cmd("t", args).output().unwrap();
    assert!(
        o.status.code().is_some() && o.status.success() == ok,
        "{args:?}: {} {}",
        stderr(&o),
        stdout(&o)
    );
    (steps(&events(&o)), stderr(&o).trim_end_matches('\n').into())
}
fn feature(r: &Repo) -> String {
    r.git(&["checkout", "-q", "-b", "feature"]);
    r.git(&["commit", "-q", "--allow-empty", "-m", "feature"]);
    r.git(&["rev-parse", "feature"])
}
fn gh_issue(r: &mut Repo, body: &str, fail: bool) {
    r.set("FAKE_GH_OUT", body);
    r.set("FAKE_GH_ARGS", r.tmp.join("args"));
    if fail {
        r.set("FAKE_GH_FAIL", "1")
    }
}
#[test]
fn test_run_reads_git_hub_issue_from_origin() {
    let mut r = Repo::new(GH, ATM_YAML);
    gh_issue(
        &mut r,
        r#"{"title":"Retry","body":"Type: feature\nRetry once."}"#,
        false,
    );
    let ev = r.direct("t", &["--model", "m", "7"], true);
    let end = issue_step(&ev);
    assert_eq!(end["state"], "passed");
    assert_eq!(end["number"], 7);
    assert!(end["type"].is_null());
    assert_eq!(
        read(r.tmp.join("args")),
        "issue view 7 --repo owner/repo --json title,body"
    );
}
#[test]
fn test_run_reads_flags_after_the_issue() {
    let mut r = Repo::new(GH, ATM_YAML);
    gh_issue(
        &mut r,
        r#"{"title":"Retry","body":"Type: fix\nRetry once."}"#,
        false,
    );
    let sha = feature(&r);
    let ev = r.direct("t", &["7", "--base-ref", "feature"], true);
    let end = clone_step(&ev);
    assert_eq!(end["state"], "passed");
    assert_eq!(end["sha"], sha)
}
#[test]
fn test_run_dies_when_issue_is_unusable() {
    for (content, gh, fail, why) in [
        ("", None, false, "issue"),
        ("", Some("not found"), true, "gh issue view"),
        ("", Some(""), false, "JSON"),
        ("# \nType: fix\nbody", None, false, "title"),
        ("# Title\n", None, false, "body"),
        ("# Title\nbody", None, false, ""),
        (
            "",
            Some(r#"{"title":"T","body":"Type: bugfix\nbody"}"#),
            false,
            "",
        ),
    ] {
        let mut r = Repo::new("https://github.com/owner/repo", ATM_YAML);
        let arg = if let Some(g) = gh {
            gh_issue(&mut r, g, fail);
            "3".into()
        } else if content.is_empty() {
            r.tmp.join("missing.md").display().to_string()
        } else {
            r.issue(content)
        };
        let (ev, error) = direct_out(&r, &[&arg], why.is_empty());
        let end = issue_step(&ev);
        if why.is_empty() {
            assert_eq!(end["state"], "passed");
            assert!(end["type"].is_null())
        } else {
            contains(&error, &[why]);
            assert_eq!(end["state"], "failed");
            assert_eq!(end["error"], error)
        }
    }
}
#[test]
fn test_run_number_needs_git_hub_origin() {
    let r = Repo::new("https://gitlab.com/owner/repo.git", ATM_YAML);
    contains(&direct_out(&r, &["7"], false).1, &["GitHub"])
}
#[test]
fn test_run_dies_on_incomplete_config_before_reading_issue() {
    let r = Repo::new("https://github.com/owner/repo", "test: go test ./...\n");
    let (ev, e) = direct_out(&r, &[&r.issue("# T\nType: fix\nbody")], false);
    contains(&e, &["config incomplete"]);
    assert!(ev.is_empty());
}
#[test]
fn test_repo_template() {
    let heads = [
        ("2001-01-01T00:00:00Z", "https://example.com/a.git"),
        ("2002-02-02T00:00:00Z", "https://example.com/b.git"),
    ]
    .map(|(d, o)| {
        let r = Repo::dated(o, "", Some(d));
        assert_eq!(r.git(&["remote", "get-url", "origin"]), o);
        assert_eq!(r.git(&["status", "--porcelain"]), "");
        r.git(&["rev-parse", "HEAD"])
    });
    assert_eq!(heads[0], heads[1])
}
#[test]
fn test_repo_template_commit_does_not_start_maintenance() {
    let mut r = Repo::atm();
    let p = r.tmp.join("new");
    let trace = r.tmp.join("trace2.json");
    r.set("GIT_CONFIG_COUNT", "1");
    r.set("GIT_CONFIG_KEY_0", "maintenance.auto");
    r.set("GIT_CONFIG_VALUE_0", "true");
    r.set("GIT_TRACE2_EVENT", &trace);
    r.init_repo(&p);
    let mut n = 0;
    for line in read(trace).lines() {
        let v: V = serde_json::from_str(line).unwrap();
        let args = list(&v["argv"])
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join(" ");
        if v["event"] == "start" && args.contains(" commit ") {
            n += 1
        }
        if v["event"] == "child_start" {
            excludes(&args, &["maintenance"])
        }
    }
    assert_eq!(n, 1);
    let loc = p.to_str().unwrap();
    assert_eq!(r.git(&["-C", loc, "branch", "--show-current"]), "main");
    assert_eq!(r.git(&["-C", loc, "rev-list", "--count", "HEAD"]), "1");
    assert_eq!(read(p.join("a.txt")), "broken\n");
    assert_eq!(read(p.join("a_test.sh")), "test -f a.txt\n");
}
#[path = "engine/brief.rs"]
mod brief;

#[path = "engine/clones.rs"]
mod clones;
#[path = "engine/restore.rs"]
mod restore;
fn real_pony(r: &Repo) {
    write(
        r.top.join(".slop/config.yml"),
        read(format!("{OWN}.slop/config.yml")),
    );
    r.git(&["add", ".slop/config.yml"]);
    r.git(&["commit", "--amend", "--no-edit", "-q"]);
}
#[path = "engine/delivery.rs"]
mod delivery;
#[path = "engine/proof.rs"]
mod proof;
fn shutdown(r: &Repo, mut child: std::process::Child) {
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    until("server exit", || child.try_wait().unwrap().is_some());
    assert!(child.wait().unwrap().success());
}
fn tty(r: &Repo, args: &[&str], cols: u16, rows: u16) -> pty::Pty {
    let mut cmd = r.cmd(args);
    cmd.env("TERM", "xterm-256color").env("NO_COLOR", "");
    pty::Pty::stdout(
        cmd,
        cols,
        rows,
        fs::File::create(r.tmp.join("stderr")).unwrap(),
    )
}
#[path = "engine/reports.rs"]
mod reports;

fn hold(r: &mut Repo) {
    let ready = r.tmp.join("ready");
    fs::create_dir_all(&ready).unwrap();
    r.set("FAKE_AGENT_BARRIER_READY", ready);
    r.set("FAKE_AGENT_BARRIER_RELEASE", r.tmp.join("release"));
}
fn held(r: &Repo, n: usize) {
    until("worker barrier", || {
        fs::read_dir(r.tmp.join("ready")).unwrap().count() >= n
    })
}
fn release(r: &Repo) {
    write(r.tmp.join("release"), "")
}
fn start(r: &Repo, args: &[&str]) -> String {
    stdout(&r.run(&[&["run"][..], args].concat(), 0))
        .trim()
        .into()
}
fn socket(r: &Repo, req: &V) -> Vec<V> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
    };
    let mut stream = UnixStream::connect(r.top.join(".atm/atm.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(90)))
        .unwrap();
    writeln!(stream, "{req}").unwrap();
    let mut out = vec![];
    for line in BufReader::new(stream).lines() {
        let reply: V = serde_json::from_str(&line.unwrap()).unwrap();
        let done =
            req["cmd"] != "attach" || reply.get("run").is_some() || reply.get("error").is_some();
        out.push(reply);
        if done {
            break;
        }
    }
    out
}
fn attach(r: &Repo, id: &str) -> V {
    let replies = socket(r, &json!({"cmd":"attach","run":id}));
    let last = replies.last().unwrap();
    assert!(last["run"].is_object(), "{last}");
    last["run"].clone()
}

#[path = "engine/background.rs"]
mod background;
#[path = "engine/follow.rs"]
mod follow;
#[path = "engine/preflight.rs"]
mod preflight;
fn final_screen(p: &mut pty::Pty, code: i32) -> String {
    p.exit(code);
    pty::strip(
        p.raw()
            .split_once("\x1b[?1049l")
            .expect("terminal screen was not restored")
            .1,
    )
}
fn left_at_decision(p: &mut pty::Pty) -> String {
    p.drawn(|s| s.contains("approve|fix|stop"));
    thread::sleep(Duration::from_secs(1));
    p.key("q");
    let s = final_screen(p, 0);
    contains(&s, &["the run goes on"]);
    s
}
fn question(r: &Repo, args: &[&str], want: &str, code: i32) -> (PathBuf, String) {
    let ev = events(&r.run(args, code));
    let clone = ev
        .iter()
        .find(|v| v["step"] == "clone" && v["state"] == "passed")
        .map(|v| text(&v["clone"]))
        .unwrap_or("");
    let ask = ev
        .iter()
        .find(|v| v["step"] == "decision" && v["state"] == "waiting")
        .unwrap_or_else(|| panic!("{ev:?}"));
    assert_eq!(ask["choices"], "approve, fix, stop");
    contains(text(&ask["finding"]), &[want]);
    assert!(!text(&ask["run"]).is_empty());
    (clone.into(), text(&ask["run"]).into())
}
fn answer(r: &Repo, id: &str, choice: &str, code: i32) {
    r.run(&["answer", id, choice, "--by", "operator"], 0);
    r.run(&["attach", id], code);
}
#[path = "engine/decision.rs"]
mod decision;
#[path = "engine/inventory.rs"]
mod inventory;
fn followed(r: &Repo, args: &[&str], code: i32) -> Vec<V> {
    let ev = r.follow(args, code);
    for ask in ev
        .iter()
        .filter(|v| v["step"] == "decision" && v["state"] == "waiting")
    {
        let id = text(&ask["run"]);
        answer(r, id, "stop", 1);
        let end = attach(r, id);
        assert_eq!(end["outcome"], "failed");
        assert!(!text(&end["ended"]).is_empty());
    }
    ev
}
