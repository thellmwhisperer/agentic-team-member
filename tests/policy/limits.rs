use super::*;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::mpsc;
const HOLD: &str = r#"n=$(basename "$(pwd)"); echo "$$ $PPID" > "$STOP_PIDS/.$n"; mv "$STOP_PIDS/.$n" "$STOP_PIDS/$n"; read _ < "$STOP_GO""#;
struct Held {
    fifo: PathBuf,
    dir: PathBuf,
}
impl Held {
    fn new(r: &mut Repo) -> Self {
        let dir = r.tmp.join("pids");
        fs::create_dir(&dir).unwrap();
        let fifo = r.tmp.join("go");
        let name = std::ffi::CString::new(path(&fifo)).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        r.set("STOP_GO", &fifo);
        r.set("STOP_PIDS", &dir);
        Self { fifo, dir }
    }
    fn pids(&self) -> Vec<i32> {
        fs::read_dir(&self.dir)
            .unwrap()
            .flatten()
            .filter(|f| !f.file_name().to_string_lossy().starts_with('.'))
            .filter_map(|f| {
                read(f.path())
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse()
                    .ok()
            })
            .collect()
    }
    fn release(&self, data: &str) -> bool {
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.fifo)
            .and_then(|mut f| f.write_all(data.as_bytes()))
            .is_ok()
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        self.release("go\ngo\n");
    }
}
fn cfg(keys: &str) -> String {
    format!("{ATM_YAML}ponytail: false\n{keys}")
}
fn repo(keys: &str) -> Repo {
    let r = Repo::new("local", &cfg(&format!("limits:\n  {keys}\n")));
    fs::create_dir_all(r.top.join(".atm")).unwrap();
    r
}
const SEC: i64 = 1_000_000_000;
fn limit(r: &Repo, label: &str, key: &str, want: V) -> V {
    let rep = r.report(label);
    assert_eq!(rep["limits"][key], want, "{rep}");
    rep
}
fn hang() {
    for yaml in ["limits:\n  hang: 2s\n", ""] {
        let mut r = Repo::new("local", &cfg(yaml));
        let h = Held::new(&mut r);
        r.set("FAKE_AGENT_WORK", format!("{HOLD}; {FIX_WORK}"));
        let path = r.issue(ISSUE);
        if !yaml.is_empty() {
            let label = ask(
                &r,
                &[&path],
                "hung: no output and no child process working for 2s (limits.hang)",
                1,
            );
            limit(&r, &label, "hang", json!(2 * SEC));
            answer(&r, &label, "stop", 1);
            last(&r, "failed");
            continue;
        }
        let mut child = r
            .cmd(&["run", "--follow", &path])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (reader, recv) = mpsc::channel();
        let stream = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if line.contains("\"step\":\"decision\"") {
                    let _ = reader.send(line);
                    return;
                }
            }
        });
        wait_for("worker to block on FIFO", || !h.pids().is_empty());
        assert_eq!(
            recv.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        assert!(h.release("go\n"));
        assert!(child.wait().unwrap().success());
        limit(&r, &last(&r, "passed"), "hang", json!(600 * SEC));
    }
}
fn command_limit(key: &str, command: &str, step: &str, code: i32) {
    let mut yaml = cfg(&format!("limits:\n  hang: 0s\n  {key}: 1s\n"));
    if !command.is_empty() {
        yaml = config(&yaml, command, &format!("true; {HOLD}"))
    }
    if key == "checks_timeout" {
        yaml += "  helper_timeout: 8s\n";
    }
    let mut r = Repo::new("local", &yaml);
    let h = Held::new(&mut r);
    if command.is_empty() {
        r.set("FAKE_AGENT_WORK", format!("{HOLD}; {FIX_WORK}"));
    }
    let path = r.issue(ISSUE);
    let reason = format!("(limits.{key})");
    let label = if matches!(step, "checks" | "delivery") {
        let label = ask(&r, &[&path], &reason, code);
        answer(&r, &label, "stop", code);
        label
    } else {
        followed(&r, &[&path], code);
        last(&r, "failed")
    };
    let rep = limit(&r, &label, key, json!(SEC));
    assert_eq!(rep["failed_node"], step);
    contains(s(&rep["reason"]), &reason);
    let pids = h.pids();
    assert_eq!(pids.len(), 1);
    wait_for("command to die", || !alive(pids[0]));
}
fn scratch_per_call() {
    let mut r = Repo::new(
        "local",
        &cfg("e2e: test -f reached\nlimits:\n  scratch_per_call: false\n"),
    );
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            r#"if test -f first-call; then
test -f "$TMPDIR/receipt" || exit 3
touch reached
else
touch first-call "$TMPDIR/receipt"
fi
{FIX_WORK}"#
        ),
    );
    let label = ask(&r, &[&r.issue(ISSUE)], "e2e", 1);
    answer(&r, &label, "fix", 0);
    last(&r, "passed");
    limit(&r, &label, "scratch_per_call", json!(false));
}
fn history(r: &Repo, outcome: &str, age: i64) {
    let ended = (time::OffsetDateTime::now_utc() - time::Duration::seconds(age))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    write(
        r.top.join(".atm/runs.jsonl"),
        format!(
            "{}\n",
            json!({"run":"previous-1","outcome":outcome,"ended":ended})
        ),
    );
}
fn scratch_retention() {
    let r = repo("scratch_retention: 1m");
    let dir = r.dir("previous-1").join("worker-scratch");
    write(dir.join("receipt"), "old");
    history(&r, "failed", 3600);
    followed(&r, &[&r.issue(ISSUE)], 0);
    assert!(fs::symlink_metadata(&dir).is_err());
    assert!(r.dir("previous-1").join("scratch-cleanup.log").exists());
    limit(
        &r,
        &last(&r, "passed"),
        "scratch_retention",
        json!(60 * SEC),
    );
}
fn history_limit() {
    let r = repo("history_runs: 1");
    history(&r, "passed", 0);
    followed(&r, &[&r.issue(ISSUE)], 0);
    let label = last(&r, "passed");
    let out = stdout(&r.run(&["axi", "runs", "--json"], 0));
    assert!(!out.contains("previous-1"));
    contains(&out, &label);
    limit(&r, &label, "history_runs", json!(1));
}
fn server_idle() {
    let r = repo("server_idle: 250ms");
    let mut server = r.serve();
    followed(&r, &[&r.issue(ISSUE)], 0);
    limit(&r, &last(&r, "passed"), "server_idle", json!(250_000_000));
    within(Duration::from_secs(4), "server to stop", || {
        server.try_wait().unwrap().is_some()
    });
    assert!(server.wait().unwrap().success());
}
fn plan_path(r: &Repo, tickets: &str) -> String {
    let p = r.tmp.join("plan.json");
    write(
        &p,
        format!(r#"{{"version":1,"max_active":2,"tickets":[{tickets}]}}"#),
    );
    path(&p).to_owned()
}
fn server_startup() {
    let mut r = repo("server_idle: 1s");
    let defaults = install::sandbox(&mut r);
    write(&defaults, "limits:\n  server_idle: 100ms\n");
    let lock = fs::File::create(r.top.join(".atm/atm.lock")).unwrap();
    lock.try_lock().unwrap();
    contains(
        &stderr(&r.run(&["serve"], 2)),
        "holds .atm/atm.lock does not answer",
    );
    write(defaults, "limits:\n  server_idle: malformed\n");
    contains(&stderr(&r.run(&["serve"], 2)), "malformed");
    contains(
        &stderr(&r.run(&["axi", "plan", "--json", &plan_path(&r, "")], 2)),
        "malformed",
    );
}
fn removed() {
    let mut r = Repo::new("local", &cfg(""));
    r.set("ATM_TEST_BIN", r.bin.clone());
    r.set("ATM_TEST_GIT", r.tools.join("original-git"));
    fs::rename(r.tools.join("git"), r.tools.join("original-git")).unwrap();
    r.script(
        "git",
        r#"rm -f "$ATM_TEST_BIN"
exec "$ATM_TEST_GIT" "$@""#,
    );
    let out = stderr(&r.run(&["axi", "plan", "--json", &plan_path(&r, "")], 2));
    contains(&out, path(&r.bin));
    contains(&out, "no such file");
}
fn hello() {
    let mut r = Repo::new(
        "local",
        &(config(&cfg(""), "delivery", "true") + "limits:\n  hello_limit: 400ms\n"),
    );
    followed(&r, &[&r.issue(ISSUE)], 0);
    limit(&r, &last(&r, "passed"), "hello_limit", json!(400_000_000));
    let _h = Held::new(&mut r);
    r.set("FAKE_AGENT_WORK", format!("{HOLD}; {FIX_WORK}"));
    let out = stdout(&r.run(&["doctor", "--agent"], 2));
    contains(&out, "timed out after");
    contains(&out, "(limits.hello_limit)");
}
fn preflight() {
    let mut r = Repo::new(
        "local",
        &cfg(&format!(
            "limits:\n  helper_timeout: 1s\ncompile: '{HOLD}'\n"
        )),
    );
    let h = Held::new(&mut r);
    let out = stderr(&r.run(&["run", "--follow", &r.issue(ISSUE)], 2));
    contains(&out, "preflight: compile");
    contains(&out, "limits.helper_timeout");
    for pid in h.pids() {
        wait_for("preflight helper to die", || !alive(pid));
    }
}
fn plan_limit(key: &str) {
    let settings = match key {
        "plan_poll" => "  plan_poll: 250ms\n",
        "plan_remind" => "  plan_poll: 100ms\n  plan_remind: 700ms\n",
        "plan_depends_heading" => "  plan_depends_heading: Requires (ATM)\n",
        _ => "",
    };
    let mut r = Repo::new(
        GITHUB,
        &if settings.is_empty() {
            cfg("")
        } else {
            cfg(&format!("limits:\n{settings}"))
        },
    );
    let closed = r.tmp.join("closed");
    r.set("ATM_TEST_PLAN_CLOSED", &closed);
    r.script(
        "gh",
        r###"#!/bin/sh
case "$1:$2:$3" in
run:list:*) echo '[{"workflowName":"ci","conclusion":"success"}]' ;;
issue:view:1) printf '%s\n' '{"state":"OPEN","body":"## Requires (ATM)\n#2\n"}' ;;
issue:view:*) if test -f "$ATM_TEST_PLAN_CLOSED"; then
  echo '{"state":"CLOSED"}'
else
  echo '{"state":"OPEN"}'
fi ;;
*) exit 3 ;;
esac
"###,
    );
    let path = plan_path(
        &r,
        match key {
            "plan_depends_heading" => r#"{"issue":1}"#,
            "hold_owner" => {
                r#"{"issue":1,"hold":"waiting","hold_owner":"someone-else"},{"issue":2,"hold":true,"hold_owner":"javi"}"#
            }
            _ => r#"{"issue":2}"#,
        },
    );
    followed(&r, &[&r.issue(ISSUE)], 0);
    if matches!(key, "plan_depends_heading" | "hold_owner") {
        let out = stdout(&r.run(&["axi", "plan", "--json", &path], 0));
        let want = if key == "hold_owner" {
            contains(&stdout(&r.run(&["axi", "plan", &path], 0)), "holds[2]: 1,2");
            r#""open":[1,2],"ready":[],"holds":[1,2]"#
        } else {
            r#""open":[1],"ready":[],"holds":[]"#
        };
        contains(&out, want);
        return;
    }
    let mut f = r
        .cmd(&["axi", "plan", "--follow", &path])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let stream = f.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let line = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let first = line();
    contains(&first, "\"ready\":[2]");
    let start = Instant::now();
    if key == "plan_remind" {
        assert_eq!(line(), first);
        assert!(start.elapsed() >= Duration::from_millis(650));
    }
    write(closed, "closed");
    assert_eq!(line(), r#"{"event":"plan_closed"}"#);
    if key == "plan_poll" {
        assert!(start.elapsed() >= Duration::from_millis(180));
    }
    assert!(f.wait().unwrap().success());
}
fn installed() {
    let mut r = Repo::new("local", &config(&cfg(""), "install", HOLD));
    let defaults = install::sandbox(&mut r);
    write(
        defaults,
        "limits:\n  helper_timeout: 1s\n  checks_timeout: 17s\n",
    );
    let _h = Held::new(&mut r);
    let path = r.issue(ISSUE);
    followed(&r, &[&path], 2);
    let label = last(&r, "failed");
    limit(&r, &label, "helper_timeout", json!(SEC));
    limit(&r, &label, "checks_timeout", json!(17 * SEC));
    write(
        r.top.join(".atm.yaml"),
        cfg("limits:\n  helper_timeout: 9s\n"),
    );
    r.git(&["add", ".atm.yaml"]);
    r.git(&["commit", "-qm", "update .atm.yaml"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    followed(&r, &[&path], 0);
    let label = last(&r, "passed");
    limit(&r, &label, "helper_timeout", json!(9 * SEC));
    limit(&r, &label, "checks_timeout", json!(17 * SEC));
}
#[test]
fn test_limits_come_from_config() {
    hang();
    for (key, cmd, step, code) in [
        ("helper_timeout", "install", "clone", 2),
        ("checks_timeout", "typecheck", "checks", 1),
        ("delivery_timeout", "delivery", "delivery", 4),
        ("agent_timeout", "", "agent", 1),
    ] {
        command_limit(key, cmd, step, code);
    }
    scratch_per_call();
    scratch_retention();
    history_limit();
    server_idle();
    server_startup();
    removed();
    preflight();
    hello();
    for key in [
        "plan_poll",
        "plan_remind",
        "plan_depends_heading",
        "hold_owner",
    ] {
        plan_limit(key);
    }
    installed();
    for (yaml, key) in [
        ("agent_timeout: -1s", "agent_timeout"),
        ("history_runs: 0", "history_runs"),
        ("plan_poll: 0s", "plan_poll"),
        ("plan_depends_heading: ''", "plan_depends_heading"),
    ] {
        let r = Repo::new("local", &cfg(&format!("limits:\n  {yaml}\n")));
        contains(
            &stderr(&r.run(&["run", "--follow", &r.issue(ISSUE)], 2)),
            &format!("limits.{key}"),
        );
    }
}
