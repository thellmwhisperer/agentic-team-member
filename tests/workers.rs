//! Tests of the agent protocols, isolated workers, and their run outcomes.
mod common;
use common::*;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const ORIGIN: &str = "https://example.com/owner/repo.git";
const RESTRICT: &str = "sandbox: {write_allowed: [clone, scratch]}\n";
const ALLOW: &str = "sandbox:\n  write_allowed: any\n";
const OUTSIDE: &str = "the agent reached outside its clone";
const NO_JSON: &str = "agent left no report: no JSON object in its final message";
const VALID: &str = r#"{"test_file":"a_test.sh","changed_files":["a.txt"],"summary":"s","commands_run":[],"follow_ups":[]}"#;
const HELLO_WORK: &str = "mkdir -p .atm; printf OK > .atm/fake-report.json";
const FAKE: &str = env!("CARGO_BIN_EXE_atm-fakeagent");

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn s(v: &V) -> &str {
    v.as_str().unwrap()
}
fn a(v: &V) -> &[V] {
    v.as_array().unwrap()
}
fn list(v: &V) -> Vec<&str> {
    a(v).iter().map(s).collect()
}
fn parse(text: &str) -> V {
    serde_json::from_str(text).unwrap()
}
fn line(v: V) -> String {
    format!("{v}\n")
}
fn ordered_line(mut v: V) -> String {
    v.sort_all_objects();
    line(v)
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
}
fn contains(haystack: &str, needle: &str) {
    assert!(
        haystack.contains(needle),
        "missing {needle:?} in {haystack:?}"
    )
}
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/run")
        .join(name)
}
fn installed(r: &Repo, name: &str) -> PathBuf {
    r.bin
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("share/atm")
        .join(name)
}
fn call(r: &Repo, suffix: &str) -> V {
    parse(&read(r.tmp.join(format!("call.json{suffix}"))))
}
fn record(r: &mut Repo) {
    r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
    r.set("FAKE_AGENT_ORDER", r.tmp.join("order"))
}
fn workers(r: &Repo) -> usize {
    read(r.tmp.join("order"))
        .lines()
        .filter(|l| *l == "worker")
        .count()
}
fn reports(r: &mut Repo, first: &str, second: &str) {
    r.set("FAKE_AGENT_WORK", REPORT_WORK);
    r.set("FAKE_REPORT_1", first);
    r.set("FAKE_REPORT_2", second);
}
fn node<'a>(rep: &'a V, name: &str) -> &'a V {
    a(&rep["nodes"]).iter().find(|n| n["name"] == name).unwrap()
}
fn has(evs: &[V], want: V) -> bool {
    evs.iter()
        .any(|e| want.as_object().unwrap().iter().all(|(k, v)| e[k] == *v))
}
fn sent(h: &str, call: &V) -> String {
    if h == "pi" {
        s(&parse(s(&call["stdin"]))["message"]).into()
    } else {
        s(&call["stdin"]).into()
    }
}
fn log_lines(path: impl AsRef<Path>) -> Vec<V> {
    read(path).lines().map(parse).collect()
}
fn no_clones(r: &Repo) {
    let remaining = fs::read_dir(r.top.join(".atm/clones"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().is_dir())
        .map(|f| f.path())
        .collect::<Vec<_>>();
    assert!(remaining.is_empty(), "{remaining:?}");
}
fn run(r: &Repo, args: &[&str], ok: bool) -> Vec<V> {
    let issue = r.issue(ISSUE);
    r.direct("t", &[args, &[&issue]].concat(), ok)
}
fn worker(r: &Repo, cfg: V, name: &str, brief: &str) -> Output {
    r.direct_cmd(
        "@worker",
        &[&cfg.to_string(), path(&r.tmp.join("log")), name, brief],
    )
    .output()
    .unwrap()
}
fn agent<'a>(r: &Repo, evs: &'a [V]) -> &'a V {
    let steps = evs
        .iter()
        .filter(|e| e.get("state").is_some())
        .collect::<Vec<_>>();
    assert!(steps.len() >= 8, "{evs:?}");
    assert_eq!(steps[3]["step"], "clone");
    assert_eq!(steps[3]["state"], "passed");
    assert_eq!(steps[6]["step"], "agent");
    assert_eq!(steps[6]["state"], "started");
    assert_eq!(steps[7]["step"], "agent");
    if steps[7]["state"] == "failed" {
        assert_eq!(steps.len(), 8)
    }
    let worker_logs = fs::read_dir(r.dir("t"))
        .unwrap()
        .flatten()
        .map(|f| f.file_name().into_string().unwrap())
        .filter(|f| f.starts_with("worker") && f.ends_with(".jsonl"))
        .collect::<Vec<_>>();
    assert_eq!(worker_logs, ["worker.jsonl"]);
    steps[7]
}
fn assert_failure(r: &Repo, evs: &[V], why: &str) {
    let end = agent(r, evs);
    assert_eq!(end["state"], "failed");
    contains(s(&end["error"]), why);
    assert_eq!(end["error"], r.report("t")["reason"]);
}
fn bash(h: &str, cmd: &str, desc: &str) -> String {
    let mut input = json!({"command":cmd});
    if !desc.is_empty() && matches!(h, "pi" | "opencode") {
        input["description"] = json!(desc)
    }
    line(match h {
        "pi" => {
            json!({"type":"tool_execution_start","toolCallId":"c1","toolName":"bash","args":input})
        }
        "opencode" => {
            json!({"type":"tool_use","part":{"callID":"c1","tool":"bash","state":{"status":"completed","input":input}}})
        }
        _ => {
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Bash","input":input}]}})
        }
    })
}
fn args_have(args: &[&str], yes: &[&str], no: &[&str]) {
    for flag in yes {
        assert!(args.contains(flag), "missing {flag} in {args:?}")
    }
    for flag in no {
        assert!(!args.contains(flag), "unexpected {flag} in {args:?}")
    }
}
fn until(timeout: u64, msg: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(timeout), "{msg}");
        thread::sleep(Duration::from_millis(15))
    }
}
fn alive(pid: i32) -> bool {
    assert!(pid > 1);
    unsafe { libc::kill(pid, 0) == 0 }
}
fn fifo(p: &Path) {
    let name = std::ffi::CString::new(path(p)).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}
fn hold(r: &mut Repo) {
    let dir = r.tmp.join("ready");
    fs::create_dir_all(&dir).unwrap();
    r.set("FAKE_AGENT_BARRIER_READY", dir);
    r.set("FAKE_AGENT_BARRIER_RELEASE", r.tmp.join("release"));
}
fn held(r: &Repo, count: usize) -> Vec<i32> {
    let mut pids = vec![];
    until(20, "waiting for held fakes", || {
        pids = fs::read_dir(r.tmp.join("ready"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_str().unwrap().parse().unwrap())
            .collect();
        pids.len() >= count
    });
    pids
}
fn release(r: &Repo) {
    write(r.tmp.join("release"), "")
}
fn socket(r: &Repo) -> UnixStream {
    UnixStream::connect(r.top.join(".atm/atm.sock")).unwrap()
}
fn question(r: &Repo, args: &[&str], finding: &str) -> String {
    let evs = r.follow(&[args, &[&r.issue(ISSUE)]].concat(), 1);
    let ev = evs
        .iter()
        .find(|e| e["step"] == "decision" && e["state"] == "waiting")
        .unwrap();
    contains(s(&ev["finding"]), finding);
    assert_eq!(ev["choices"], "approve, fix, stop");
    if finding.starts_with("hung:") {
        assert!(s(&ev["finding"]).starts_with(finding))
    }
    s(&ev["run"]).into()
}
fn doctor(r: &Repo, ok: bool) -> String {
    let out = r.cmd(&["doctor", "--agent"]).output().unwrap();
    let text = stdout(&out) + &stderr(&out);
    assert_eq!(out.status.success(), ok, "{text}");
    text
}
#[test]
fn test_run_drives_the_agent() {
    for (h, want, n) in [
        (
            "claude",
            "-p --output-format stream-json --verbose --setting-sources project --strict-mcp-config --permission-mode acceptEdits --tools Read,Edit,Write,Bash,Glob,Grep,Skill --allowedTools Read,Edit,Write,Bash,Glob,Grep,Skill --thinking-display summarized --append-system-prompt <system> --model m --effort e --x y",
            3,
        ),
        (
            "codex",
            r#"exec --json -C <clone> --sandbox workspace-write -o <log>.final.md -c developer_instructions=<system> -c model="m" -c model_reasoning_effort="e" --x y -"#,
            4,
        ),
        (
            "opencode",
            "--standalone run --auto --format json -m m#e --x y",
            3,
        ),
        (
            "pi",
            "--mode rpc --no-extensions --no-skills --no-prompt-templates --no-context-files --append-system-prompt <system> --model m --thinking e --x y",
            8,
        ),
        (
            "cursor",
            "-p --output-format stream-json --trust --force --workspace <clone> --model m --x y",
            4,
        ),
    ] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        record(&mut r);
        r.set("CLAUDE_CODE_CHILD_SESSION", "1");
        let effort = if h == "cursor" { "" } else { "e" };
        let evs = run(
            &r,
            &[
                "--harness",
                h,
                "--model",
                "m",
                "--effort",
                effort,
                "--harness-arg",
                "--x",
                "--harness-arg",
                "y",
                "--env",
                "ATM_FAKE=a=b",
            ],
            true,
        );
        let end = agent(&r, &evs);
        let log = r.dir("t").join("worker.jsonl");
        assert_eq!(end["state"], "passed");
        assert_eq!(end["log"], path(&log));
        assert_eq!(end["report"]["test_file"], "a_test.sh");
        let brief = read(r.dir("t").join("brief.md"));
        let system = read(installed(&r, "SYSTEM.md"));
        let c = call(&r, "");
        let args = list(&c["args"])
            .join(" ")
            .replace(&brief, "<brief>")
            .replace(&json!(system).to_string(), "<system>")
            .replace(&system, "<system>")
            .replace(path(&log).trim_end_matches(".jsonl"), "<log>")
            .replace(s(&evs[3]["clone"]), "<clone>");
        assert_eq!(args, want);
        let stdin = if h == "pi" {
            ordered_line(json!({"type":"prompt","message":brief}))
        } else {
            brief
        };
        assert_eq!(c["stdin"], stdin);
        let env = list(&c["env"]);
        assert!(env.contains(&"ATM_FAKE=a=b"));
        assert!(
            !env.iter()
                .any(|e| e.starts_with("CLAUDE_CODE_CHILD_SESSION="))
        );
        assert_eq!(log_lines(log).len(), n, "{h}");
        clones_without_delivery(&r, true);
    }
}
#[test]
fn test_run_disables_claude_background_tasks() {
    for h in ["claude", "codex"] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        record(&mut r);
        r.set("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "0");
        run(&r, &["--harness", h], true);
        for suffix in ["", ".ponytail"] {
            let c = call(&r, suffix);
            let env = list(&c["env"])
                .into_iter()
                .filter(|e| e.starts_with("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS="))
                .collect::<Vec<_>>();
            assert_eq!(
                env,
                [if h == "claude" {
                    "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1"
                } else {
                    "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=0"
                }]
            );
        }
    }
}
#[test]
fn test_agent_scratch_holds_what_the_worker_sets_aside() {
    let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
    record(&mut r);
    r.set("FAKE_WORKER_TMPDIR", "1");
    assert_eq!(
        agent(&r, &run(&r, &["--harness", "claude"], true))["state"],
        "passed"
    );
    let c = call(&r, "");
    let scratch = list(&c["env"])
        .into_iter()
        .find_map(|v| v.strip_prefix("TMPDIR="))
        .unwrap();
    assert!(!scratch.is_empty());
    contains(s(&c["stdin"]), &format!("`{scratch}`"));
    assert!(Path::new(scratch).join("test.log").exists());
}
#[test]
fn test_run_dies_when_the_agent_fails() {
    let mut r = Repo::new(ORIGIN, ATM_YAML);
    r.set("FAKE_AGENT", "fail");
    assert_failure(&r, &run(&r, &["--harness", "claude"], false), "exit code 3");
    no_clones(&r);
    let r = Repo::new(ORIGIN, ATM_YAML);
    let out = r
        .direct_cmd(
            "t",
            &["--env", "NOVALUE", "--harness", "claude", &r.issue(ISSUE)],
        )
        .output()
        .unwrap();
    assert!(!out.status.success());
    contains(&stderr(&out), "KEY=VALUE");
}
#[test]
fn test_run_keeps_the_cause_of_the_agents_death() {
    for (mode, exit, tail) in [
        ("fail", "exit code 3", "boom"),
        ("empty-fail", "exit code 3", ""),
        ("killed", "signal killed", "fake stderr"),
    ] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        r.set("FAKE_AGENT", mode);
        r.set("FAKE_AGENT_PID", r.tmp.join("pid"));
        let evs = run(&r, &[], false);
        let want = format!("{exit}; log: {}", r.dir("t").join("worker.jsonl").display());
        let rep = r.report("t");
        assert_eq!(agent(&r, &evs)["error"], want);
        assert_eq!(rep["reason"], want);
        let n = node(&rep, "agent");
        assert_eq!(n["exit"], exit);
        assert!(n.get("tail").is_some());
        if !tail.is_empty() {
            contains(s(&n["tail"]), tail);
            contains(s(&n["tail"]), r#"{"type": "system", "subtype": "init"}"#)
        }
        let err = fs::read_to_string(r.dir("t").join("worker.stderr.txt")).unwrap_or_default();
        if mode != "empty-fail" {
            assert!(err.starts_with("fake stderr\n"))
        }
        if mode == "fail" {
            assert_eq!(err, "fake stderr\nboom\n")
        }
    }
}
#[test]
fn test_run_keeps_the_last_twenty_lines_in_combined_order() {
    let mut r = Repo::new(ORIGIN, ATM_YAML);
    r.set("FAKE_AGENT", "tail-sequence");
    r.set("FAKE_AGENT_LOG", r.dir("t").join("worker.jsonl"));
    assert_failure(&r, &run(&r, &[], false), "exit code 3");
    let rep = r.report("t");
    assert_eq!(
        node(&rep, "agent")["tail"],
        (3..=22)
            .map(|i| format!("line-{i:02}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    for name in [
        "issue", "clone", "contract", "checks", "ponytail", "delivery",
    ] {
        assert!(node(&rep, name).get("tail").is_none())
    }
}

#[path = "workers/antigravity.rs"]
mod antigravity;
#[allow(dead_code)]
#[path = "policy/archive.rs"]
mod archive;
#[path = "workers/context.rs"]
mod context;
#[path = "workers/decisions.rs"]
mod decisions;
#[path = "workers/hermes.rs"]
mod hermes;
#[path = "policy/install.rs"]
mod install;
#[path = "workers/kept.rs"]
mod kept;
#[path = "workers/policy.rs"]
mod policy;
#[path = "workers/processes.rs"]
mod processes;
#[path = "workers/reach.rs"]
mod reach;
#[path = "workers/reports.rs"]
mod reports;
#[path = "workers/resume.rs"]
mod resume;
#[path = "workers/scratch.rs"]
mod scratch;
#[path = "workers/steer.rs"]
mod steer;
#[path = "workers/texts.rs"]
mod texts;
#[path = "workers/untyped.rs"]
mod untyped;
