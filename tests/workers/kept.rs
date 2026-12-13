use super::resume::{set, shutdown, stop_waiting};
use super::*;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

struct Kept {
    r: Repo,
    server: Option<Child>,
    issue: String,
    pr: PathBuf,
}
impl Kept {
    fn new(delivery: &str, repair: bool) -> Self {
        let cmd=format!(r#"git config atm.test-origin "$(git remote get-url origin)"; git config atm.test-fetch "$ATM_TEST_SOURCE"; {delivery}; true"#).replace("; ;",";");
        let mut r = Repo::new(
            "https://github.com/owner/repo.git",
            &set(ATM_YAML, "delivery", &cmd),
        );
        if repair {
            r.set("FAKE_AGENT_WORK",format!("if test -f first-turn; then touch repaired; else {FIX_WORK}; touch first-turn; fi"))
        }
        r.set("ATM_TEST_SOURCE", r.top.clone());
        let pr = r.tmp.join("pr-state");
        write(&pr, "OPEN\n");
        r.set("ATM_TEST_PR_STATE", &pr);
        r.script(
            "gh",
            r#"case "$1 $2" in
  "run list") echo '[{"workflowName":"test","conclusion":"success"}]' ;;
  "pr view") cat "$ATM_TEST_PR_STATE" ;;
  *) exit 9 ;;
esac"#,
        );
        let server = Some(r.serve());
        let issue = r.issue(ISSUE);
        Self {
            r,
            server,
            issue,
            pr,
        }
    }
    fn launch(&self, code: i32) -> String {
        clone_of(&self.r.follow(&[&self.issue], code))
    }
    fn close(&self) {
        write(&self.pr, "CLOSED\n")
    }
    fn cleanup(&self, clone: &str, result: &str) {
        let rep = self.r.report(s(&self.r.last()["run"]));
        let decisions = a(&rep["clone_cleanup"]);
        assert!(
            decisions
                .iter()
                .any(|d| (result == "error" && !d["error"].is_null())
                    || (d["path"] == clone && d["result"] == result)),
            "missing {result} for {clone}: {decisions:?}"
        )
    }
    fn question(&self) -> (String, String) {
        let evs = self.r.follow(&[&self.issue], 4);
        let e = evs
            .iter()
            .find(|e| e["step"] == "decision" && e["state"] == "waiting")
            .unwrap();
        contains(s(&e["finding"]), "delivery-finding");
        assert_eq!(e["choices"], "approve, fix, stop");
        (clone_of(&evs), s(&e["run"]).into())
    }
    fn restore(&self) {
        for part in ["runs", "clones"] {
            fs::set_permissions(
                self.r.top.join(".atm").join(part),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap()
        }
    }
}
impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(mut server) = self.server.take() {
            if thread::panicking() {
                for part in ["runs", "clones"] {
                    let _ = fs::set_permissions(
                        self.r.top.join(".atm").join(part),
                        fs::Permissions::from_mode(0o755),
                    );
                }
                let _ = server.kill();
                let _ = server.wait();
            } else {
                shutdown(&self.r, server)
            }
        }
    }
}
fn clone_of(evs: &[V]) -> String {
    let clone = evs
        .iter()
        .find(|e| e["step"] == "clone" && e["state"] == "passed")
        .unwrap();
    s(&clone["clone"]).into()
}
fn present(clone: &str, lock: bool) {
    for ext in ["", ".delivered", ".lock"] {
        if ext != ".lock" || lock {
            assert!(
                Path::new(&format!("{clone}{ext}")).exists(),
                "{clone}{ext} missing"
            )
        }
    }
}
fn absent(clone: &str) {
    for ext in ["", ".delivered", ".lock"] {
        assert_eq!(
            fs::symlink_metadata(format!("{clone}{ext}"))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        )
    }
}
#[test]
fn test_kept_clone_is_removed_once_its_pr_closes() {
    for state in ["MERGED", "CLOSED"] {
        let k = Kept::new("", false);
        let first = k.launch(0);
        present(&first, true);
        let second = k.launch(0);
        present(&first, true);
        assert!(Path::new(&second).exists());
        write(&k.pr, format!("{state}\n"));
        k.launch(0);
        for clone in [first, second] {
            absent(&clone);
            k.cleanup(&clone, "removed")
        }
        no_clones(&k.r)
    }
}
#[test]
fn test_kept_clone_is_rechecked_at_run_end() {
    let k = Kept::new(
        r#"if test -f "$ATM_TEST_SOURCE/close-pr"; then echo CLOSED > "$ATM_TEST_PR_STATE"; fi"#,
        false,
    );
    let first = k.launch(0);
    assert!(Path::new(&first).exists());
    write(k.r.top.join("close-pr"), "");
    k.launch(0);
    assert_eq!(
        fs::metadata(&first).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    k.cleanup(&first, "removed")
}
#[test]
fn test_kept_clone_sweep_preserves_pending_and_resumable_delivery() {
    let mut k = Kept::new(
        r#"if test -f "$ATM_TEST_SOURCE/fail-delivery"; then git commit --allow-empty -qm delivery-commit || exit; echo delivery-finding; exit 1; fi"#,
        false,
    );
    let r = &k.r;
    let fail = r.top.join("fail-delivery");
    write(&fail, "");
    let (pending, label) = k.question();
    k.issue = r.issue(ISSUE);
    k.close();
    fs::remove_file(fail).unwrap();
    write(r.dir("plain-file"), "");
    fs::create_dir(r.dir("no-report")).unwrap();
    let undelivered = r.top.join(".atm/clones/atm-run-20261001-120000");
    fs::create_dir_all(&undelivered).unwrap();
    k.launch(0);
    present(&pending, false);
    assert!(undelivered.exists());
    stop_waiting(r, &label);
    let mut rep = r.report(&label);
    assert_eq!(rep["resumable"], true);
    assert_ne!(
        rep["head_sha"],
        r.git(&["-C", &pending, "rev-parse", "HEAD"])
    );
    assert_eq!(
        rep["head_sha"],
        r.git(&["-C", &pending, "rev-parse", "HEAD^"])
    );
    k.launch(0);
    present(&pending, false);
    assert!(undelivered.exists());
    k.cleanup(&pending, "kept");
    let clone = rep["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["name"] == "clone")
        .unwrap();
    assert_eq!(clone["clone"], pending);
    clone.as_object_mut().unwrap().remove("clone");
    write(r.dir(&label).join("report.json"), rep.to_string());
    k.launch(0);
    present(&pending, false);
    assert!(undelivered.exists());
    k.cleanup(&pending, "kept")
}
#[test]
fn test_kept_clone_sweep_removes_resumed_clone_without_removing_original() {
    let k = Kept::new(
        r#"if test -f "$ATM_TEST_SOURCE/fail-delivery" && ! test -f repaired; then git commit --allow-empty -qm delivery-commit || exit; echo delivery-finding; exit 1; fi"#,
        true,
    );
    let r = &k.r;
    let p = r.top.join(".atm.yaml");
    write(
        &p,
        set(
            &read(&p),
            "lint",
            r#"test ! -f repaired || test -f "$ATM_TEST_SOURCE/resume-ready""#,
        ),
    );
    r.git(&["add", ".atm.yaml"]);
    r.git(&["commit", "-qm", "configure resume check"]);
    let fail = r.top.join("fail-delivery");
    write(&fail, "");
    let (original, label) = k.question();
    answer(r, &label, "fix", 1);
    stop_waiting(r, &label);
    let prior = r.report(&label);
    assert_eq!(prior["resumable"], true);
    assert_eq!(prior["failed_node"], "checks");
    assert_eq!(a(&prior["decisions"]).len(), 2);
    assert_eq!(prior["decisions"][0]["answer"], "fix");
    assert_eq!(prior["decisions"][1]["answer"], "stop");
    assert_eq!(node(&prior, "clone")["clone"], original);
    assert!(Path::new(&original).is_absolute());
    write(r.top.join("resume-ready"), "");
    let evs = r.follow(&["--resume", &label], 0);
    assert!(!evs.iter().any(|e| e["step"] == "agent turn after e2e"));
    let resumed = clone_of(&evs);
    assert!(!resumed.is_empty() && resumed != original);
    assert_eq!(r.last()["outcome"], "passed");
    assert_eq!(
        node(&r.report(s(&r.last()["run"])), "clone")["clone"],
        resumed
    );
    r.git(&[
        "-C",
        &resumed,
        "merge-base",
        "--is-ancestor",
        s(&prior["head_sha"]),
        "HEAD",
    ]);
    present(&original, false);
    present(&resumed, false);
    k.close();
    fs::remove_file(fail).unwrap();
    k.launch(0);
    present(&original, true);
    absent(&resumed);
    k.cleanup(&original, "kept");
    k.cleanup(&resumed, "removed");
    let report = r.report(&label);
    assert_eq!(report["resumable"], true);
    assert_eq!(node(&report, "clone")["clone"], original);
}
#[test]
fn test_kept_clone_sweep_preserves_unidentified_legacy_run() {
    for (resumable, answer, keep) in [
        (true, "stop", true),
        (false, "", true),
        (false, "stop", false),
    ] {
        let k = Kept::new("", false);
        let first = k.launch(0);
        let legacy = json!({"failed_node":"checks","resumable":resumable,"nodes":[{"name":"clone","result":"passed"}],"decisions":[{"node":"checks","answer":answer}]});
        write(k.r.dir("legacy").join("report.json"), legacy.to_string());
        k.close();
        k.launch(0);
        if keep {
            present(&first, true);
            k.cleanup(&first, "kept")
        } else {
            assert_eq!(
                fs::symlink_metadata(&first).unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
            k.cleanup(&first, "removed")
        }
    }
}

fn pipe_writer(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}
#[test]
fn test_kept_clone_sweep_preserves_delivery_that_stops_during_sweep() {
    for phase in ["start", "end"] {
        let k = Kept::new(
            r#"if test -f "$ATM_TEST_SOURCE/hold-delivery"; then rm "$ATM_TEST_SOURCE/hold-delivery"; echo "$ATM_REPORT" > "$ATM_TEST_SOURCE/delivery-report"; read answer < "$ATM_TEST_SOURCE/delivery-gate"; echo delivery-finding; exit 1; fi; if test -f "$ATM_TEST_SOURCE/block-sweep"; then mkfifo "$ATM_TEST_SOURCE/.atm/runs/zz-block/report.json"; fi"#,
            false,
        );
        let r = &k.r;
        let gate = r.top.join("delivery-gate");
        fifo(&gate);
        write(r.top.join("hold-delivery"), "");
        let spawn = || {
            r.cmd(&["run", "--follow", &k.issue])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut held = spawn();
        let p = r.top.join("delivery-report");
        until(60, "held delivery", || {
            p.metadata().is_ok_and(|m| m.len() > 0)
        });
        let report = read(p);
        let label = Path::new(report.trim())
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        let prior = r.report(label);
        let pending = s(&node(&prior, "clone")["clone"]);
        assert!(!pending.is_empty());
        assert_eq!(prior["failed_node"], "");
        assert_eq!(node(&prior, "delivery")["result"], "running");
        k.close();
        let block = r.dir("zz-block").join("report.json");
        fs::create_dir_all(block.parent().unwrap()).unwrap();
        if phase == "start" {
            fifo(&block)
        } else {
            write(r.top.join("block-sweep"), "")
        };
        let mut next = spawn();
        let mut pipe = None;
        until(60, "sweep reading reports", || {
            pipe = pipe_writer(&block).ok();
            pipe.is_some()
        });
        let mut pipe = pipe.unwrap();
        fs::remove_file(&block).unwrap();
        write(block, "{}");
        pipe_writer(&gate).unwrap().write_all(b"stop\n").unwrap();
        assert_eq!(held.wait().unwrap().code(), Some(4));
        stop_waiting(r, label);
        assert_eq!(r.report(label)["resumable"], true);
        pipe.write_all(b"{}").unwrap();
        drop(pipe);
        assert_eq!(next.wait().unwrap().code(), Some(0));
        present(pending, true);
        assert_eq!(read(Path::new(pending).join("a.txt")).trim(), "fixed");
    }
}
#[test]
fn test_kept_clone_sweep_records_errors_and_keeps_work() {
    for mode in [
        "bad-report",
        "bad-lock",
        "unreadable-runs",
        "unreadable-clones",
    ] {
        let cmd=mode.strip_prefix("unreadable-").map(|part|format!(r#"if test -f "$ATM_TEST_SOURCE/restrict"; then chmod 300 "$ATM_TEST_SOURCE/.atm/{part}"; fi"#)).unwrap_or_default();
        let k = Kept::new(&cmd, false);
        let first = k.launch(0);
        k.close();
        match mode {
            "bad-report" => write(k.r.dir("issue-1").join("report.json"), "not JSON"),
            "bad-lock" => {
                let lock = format!("{first}.lock");
                fs::remove_file(&lock).unwrap();
                fs::create_dir(&lock).unwrap()
            }
            _ => write(k.r.top.join("restrict"), ""),
        }
        k.launch(if mode == "unreadable-clones" { 2 } else { 0 });
        k.restore();
        if mode.starts_with("bad-") {
            present(&first, false)
        }
        k.cleanup("", "error")
    }
}
#[test]
fn test_skipped_delivery_keeps_clone() {
    let k = Kept::new("", false);
    let clone = clone_of(&k.r.follow(&[&k.issue, "--skip", "delivery"], 0));
    assert!(Path::new(&clone).is_dir());
    assert!(Path::new(&format!("{clone}.lock")).is_file());
    assert_eq!(read(Path::new(&clone).join("a.txt")).trim_end(), "fixed");
    k.cleanup(&clone, "kept");
    contains(
        &stdout(&k.r.run(&["runs"], 0)),
        "the work stays in the run's clone. See its path in report.json. Set delivery in .atm.yaml to hand it on.",
    );
}

#[test]
fn test_skipped_delivery_keeps_clone_after_failed_checks() {
    let k = Kept::new("", false);
    let r = &k.r;
    let cfg = r.top.join(".atm.yaml");
    write(
        &cfg,
        set(&read(&cfg), "lint", "echo failed-check-finding; exit 1"),
    );
    r.git(&["add", ".atm.yaml"]);
    r.git(&["commit", "-qm", "fail lint"]);
    let label = question(r, &["--skip", "delivery"], "failed-check-finding");
    let rep = r.report(&label);
    let clone = s(&rep["nodes"][1]["clone"]);
    stop_waiting(r, &label);
    assert!(Path::new(clone).join("a.txt").is_file());
    k.cleanup(clone, "kept");
}
