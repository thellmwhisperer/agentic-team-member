//! Black-box twins of the command, policy and ponytail suites.
mod common;
use common::*;
use serde_json::{Value as V, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

#[path = "policy/setup.rs"]
mod setup;

fn texts(binary: &Path) -> PathBuf {
    binary.parent().unwrap().parent().unwrap().join("share/atm")
}
fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn output(cmd: &mut Command, code: i32) -> Output {
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{cmd:?}: {out:?}");
    out
}
fn wait_for(description: &str, test: impl FnMut() -> bool) {
    let start = Instant::now();
    let mut test = test;
    while !test() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "timed out: {description}"
        );
        sleep(Duration::from_millis(10));
    }
}
fn node<'a>(report: &'a V, key: &str) -> &'a V {
    report["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == key || n["step"] == key)
        .unwrap_or_else(|| panic!("missing {key}: {report}"))
}
fn machine(r: &Repo, config: &str) {
    write(r.home.join(".config/atm/config.yaml"), config)
}
const ORIGIN: &str = "https://example.com/o/r.git";
const GITHUB: &str = "https://github.com/o/r.git";
fn config(cfg: &str, key: &str, value: &str) -> String {
    let re = regex::Regex::new(&format!(r"(?m)^{}:.*$", regex::escape(key))).unwrap();
    assert!(re.is_match(cfg), "missing key {key} in {cfg}");
    re.replace(cfg, regex::NoExpand(&format!("{key}: '{value}'")))
        .into_owned()
}
#[path = "policy/hello.rs"]
mod hello;
fn alive(pid: i32) -> bool {
    assert!(pid > 0);
    unsafe {
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
}
fn within(d: Duration, what: &str, mut test: impl FnMut() -> bool) {
    let start = Instant::now();
    while !test() {
        assert!(start.elapsed() < d, "timed out waiting for {what}");
        sleep(Duration::from_millis(10));
    }
}
#[path = "policy/background.rs"]
mod background;
#[path = "policy/display.rs"]
mod display;

#[path = "policy/archive.rs"]
mod archive;
#[path = "policy/install.rs"]
mod install;
#[path = "policy/update.rs"]
mod update;
fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn contains(text: &str, part: &str) {
    assert!(text.contains(part), "missing {part:?} in {text:?}")
}
fn stopped(r: &Repo, check: &str, why: &str) {
    let o = r.run(&["run", &r.issue(ISSUE)], 2);
    contains(&stderr(&o), &format!("atm: preflight: {check}: "));
    contains(&stderr(&o), why);
    assert!(!r.top.join(".atm").exists());
}
fn ask(r: &Repo, args: &[&str], finding: &str, code: i32) -> String {
    let evs = r.follow(args, code);
    let e = evs
        .iter()
        .find(|e| e["step"] == "decision" && e["state"] == "waiting")
        .unwrap_or_else(|| panic!("missing question {evs:?}"));
    contains(s(&e["finding"]), finding);
    assert_eq!(e["choices"], "approve, fix, stop");
    s(&e["run"]).to_string()
}

#[path = "policy/rules.rs"]
mod rules;
fn followed(r: &Repo, args: &[&str], code: i32) -> Vec<V> {
    let events = r.follow(args, code);
    for ev in &events {
        if ev["step"] == "decision" && ev["state"] == "waiting" {
            answer(r, s(&ev["run"]), "stop", code);
        }
    }
    events
}
fn last(r: &Repo, outcome: &str) -> String {
    let v = r.last();
    assert_eq!(v["outcome"], outcome, "{v}");
    s(&v["run"]).into()
}
fn amend(r: &Repo, files: &[(&str, &str)]) {
    for (name, contents) in files {
        write(r.top.join(name), contents);
        r.git(&["add", name]);
    }
    r.git(&["commit", "--amend", "--no-edit", "-q"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
}
fn passed(r: &Repo) -> V {
    followed(r, &[&r.issue(ISSUE)], 0);
    let report = r.report(&last(r, "passed"));
    assert_eq!(node(&report, "agent")["result"], "passed");
    report
}
#[path = "policy/limits.rs"]
mod limits;
#[path = "policy/ponytail.rs"]
mod ponytail;

#[path = "policy/publication.rs"]
mod publication;
#[path = "policy/scripts.rs"]
mod scripts;
fn script_data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}
fn fake_cli(r: &Repo, name: &str) -> PathBuf {
    let exe = r.tools.join(name);
    if exe.exists() {
        fs::remove_file(&exe).unwrap();
    }
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_atm-direct"), &exe).unwrap();
    exe
}
fn workflow(name: &str) -> V {
    serde_yaml::from_str(&read(script_data(&format!(".github/workflows/{name}.yml")))).unwrap()
}
#[path = "policy/decisions.rs"]
mod decisions;
