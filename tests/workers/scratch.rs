use super::*;
use std::os::unix::fs::PermissionsExt;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn stop_server(r: &Repo, mut server: Child) {
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    assert!(server.wait().unwrap().success())
}
fn retained(r: &Repo, issue: &str) -> String {
    let out = r.run(&["run", issue], 0);
    let label = stdout(&out).trim().to_owned();
    until(60, "waiting for failed check", || {
        r.runs()
            .iter()
            .any(|v| v["run"] == label && v["outcome"] == "waiting")
    });
    answer(r, &label, "stop", 1);
    assert_eq!(r.last()["failed_node"], "checks");
    label
}
fn legacy(r: &Repo, passed: &str, stopped: &str, failed: &str, recent: &str) {
    let now = OffsetDateTime::now_utc();
    let old = now - time::Duration::hours(169);
    let mut history = String::new();
    for mut run in r.runs() {
        if run["run"] == failed {
            run["ended"] = json!(old.format(&Rfc3339).unwrap())
        }
        if run["run"] == recent {
            run["ended"] = json!((now - time::Duration::hours(167)).format(&Rfc3339).unwrap())
        }
        history += &line(run)
    }
    write(r.top.join(".atm/runs.jsonl"), history);
    for (label, from) in [
        (passed, ""),
        (stopped, ""),
        ("archived-failed", failed),
        ("archived-passed", passed),
        ("archived-stopped", ""),
        ("archived-unfinished", ""),
        ("archived-waiting", ""),
        ("archived-no-report", ""),
    ] {
        let dir = r.dir(label);
        write(dir.join("worker-scratch/cache"), "legacy scratch");
        if !from.is_empty() {
            let p = dir.join("report.json");
            write(&p, read(r.dir(from).join("report.json")));
            fs::File::open(p).unwrap().set_modified(old.into()).unwrap()
        }
    }
    write(r.dir("sidecar"), "keep this file");
    write(
        r.dir("archived-stopped").join("report.json"),
        r#"{"reason":"stopped by operator"}"#,
    );
    write(
        r.dir("archived-unfinished").join("report.json"),
        r#"{"nodes":[{"name":"checks","result":"running"}]}"#,
    );
    write(
        r.dir("archived-waiting").join("report.json"),
        r#"{"failed_node":"checks","reason":"stopped by operator","decisions":[{"answer":""}]}"#,
    );
}
fn writable(dir: &Path) {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    for child in fs::read_dir(dir).unwrap().flatten() {
        writable(&child.path())
    }
}
#[test]
fn test_run_removes_worker_scratch() {
    let mut r = Repo::new("local", &format!("{ATM_YAML}e2e: test -f reached\n"));
    let hold = r.tmp.join("hold");
    let green = r.tmp.join("green");
    let pids = r.tmp.join("pids");
    let pipe = r.tmp.join("go");
    fs::create_dir(&pids).unwrap();
    fifo(&pipe);
    r.set("SCRATCH_HOLD", &hold);
    r.set("SCRATCH_GREEN", &green);
    r.set("STOP_PIDS", &pids);
    r.set("STOP_GO", pipe);
    r.set("FAKE_AGENT_STREAM", "{\"session_id\":\"sess-1\"}\n");
    r.set("FAKE_AGENT_WORK",format!(r#"mkdir -p "$TMPDIR/nested/.atm/clones" &&
touch "$TMPDIR/nested/.atm/clones/cache" &&
chmod 000 "$TMPDIR/nested/.atm/clones" && chmod 555 "$TMPDIR/nested/.atm" || exit 1
if test -f "$SCRATCH_HOLD"; then n=$(basename "$(pwd)"); echo "$$ $PPID" > "$STOP_PIDS/.$n"; mv "$STOP_PIDS/.$n" "$STOP_PIDS/$n"; read _ < "$STOP_GO"; fi
{FIX_WORK}
if test -f "$SCRATCH_GREEN"; then touch reached; fi"#));
    let issue = r.issue(ISSUE);
    let scratch = |label: &str| r.dir(label).join("worker-scratch");
    let removed = |label: &str| {
        assert_eq!(
            scratch(label).symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        )
    };
    let server = r.serve();
    write(&hold, "hold");
    let mut stopping = r
        .cmd(&["run", "--follow", "--harness", "claude", &issue])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    until(60, "waiting for restricted scratch", || {
        fs::read_dir(&pids)
            .unwrap()
            .flatten()
            .any(|e| !e.file_name().to_string_lossy().starts_with('.'))
    });
    fs::remove_file(&hold).unwrap();
    write(&green, "pass");
    r.follow(&["--harness", "claude", &issue], 0);
    let passed = s(&r.last()["run"]).to_owned();
    removed(&passed);
    let stopped = "issue-1";
    assert!(scratch(stopped).exists());
    r.run(&["stop", stopped], 0);
    assert_eq!(stopping.wait().unwrap().code(), Some(1));
    let rep = r.report(stopped);
    assert_eq!(rep["failed_node"], "agent");
    assert_eq!(rep["reason"], "stopped by operator");
    assert!(rep["decisions"].as_array().is_none_or(|d| d.is_empty()));
    assert!(!s(&node(&rep, "clone")["clone"]).is_empty());
    assert_eq!(node(&rep, "delivery")["result"], "not run");
    removed(stopped);
    fs::remove_file(&green).unwrap();
    let failed = retained(&r, &issue);
    let recent = retained(&r, &issue);
    assert!(scratch(&failed).exists() && scratch(&recent).exists());
    std::os::unix::fs::symlink("../resume", scratch(&failed).join("kept-work")).unwrap();
    let snapshot = || {
        ["report.json", "resume/resume.json", "resume/work.bundle"]
            .map(|file| fs::read(r.dir(&failed).join(file)).unwrap())
    };
    let saved = snapshot();
    stop_server(&r, server);
    legacy(&r, &passed, stopped, &failed, &recent);
    let server = r.serve();
    write(green, "pass");
    r.follow(&["--harness", "claude", &issue], 0);
    for label in [
        &failed,
        &passed,
        stopped,
        "archived-failed",
        "archived-passed",
        "archived-stopped",
    ] {
        removed(label);
        assert!(r.dir(label).join("scratch-cleanup.log").exists())
    }
    for label in [
        &recent,
        "archived-unfinished",
        "archived-waiting",
        "archived-no-report",
    ] {
        assert!(scratch(label).exists())
    }
    assert!(r.dir("sidecar").is_file());
    for label in [&failed, &passed, stopped] {
        for name in ["report.json", "worker.jsonl", "brief.md"] {
            assert!(r.dir(label).join(name).exists())
        }
    }
    assert_eq!(snapshot(), saved);
    r.follow(&["--resume", &failed], 0);
    assert_eq!(r.last()["outcome"], "passed");
    removed(s(&r.last()["run"]));
    stop_server(&r, server);
    writable(&scratch(&recent));
}
