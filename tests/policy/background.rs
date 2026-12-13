use super::*;
use std::io::{BufRead, BufReader};
use std::process::Child;

pub(super) fn retry(install: &str) -> Repo {
    let cfg = format!(
        "harness: codex\ninstall: {install:?}\ntest: \"\"\ntypecheck: \"\"\nlint: \"\"\ntest_file: \"\"\ntest_patterns: []\ndocs_patterns: []\ndelivery: \"\"\n"
    );
    let r = Repo::new(ORIGIN, &cfg);
    write(r.top.join("retry.md"), "# Retry\nType: fix\nRetry.\n");
    r.git(&["config", "user.email", "atm@example.com"]);
    r.git(&["config", "user.name", "atm"]);
    r.git(&["add", "."]);
    r.git(&["commit", "-m", "retry"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&["remote", "set-url", "origin", path(&r.top)]);
    r
}
pub(super) fn barrier() -> (Repo, PathBuf, PathBuf) {
    let mut r = retry("");
    let ready = r.tmp.join("ready");
    fs::create_dir(&ready).unwrap();
    let release = r.tmp.join("release");
    r.set("FAKE_AGENT_BARRIER_READY", &ready);
    r.set("FAKE_AGENT_BARRIER_RELEASE", &release);
    r.set("FAKE_AGENT", "fail");
    (r, ready, release)
}
const LIMIT: Duration = Duration::from_secs(10);
fn pids(r: &Repo) -> Vec<i32> {
    read(r.top.join(".atm/serve.log"))
        .lines()
        .filter_map(|s| s.strip_prefix("atm serve pid: "))
        .map(|s| s.parse().unwrap())
        .collect()
}
fn cleanup(r: &Repo, child: &mut Child, grace: Duration) {
    let _ = fs::remove_file(r.top.join(".atm/atm.sock"));
    let pid = child.id() as i32;
    assert_eq!(pids(r), [pid]);
    let start = Instant::now();
    while start.elapsed() < grace {
        if child.try_wait().unwrap().is_some() {
            return;
        }
        sleep(Duration::from_millis(20));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    within(Duration::from_secs(5), "background pid gone", || {
        !alive(pid)
    });
}
#[test]
fn test_clean_background_server_waits_for_the_process() {
    for script in ["sleep 60", "true"] {
        let r = Repo::atm();
        let mut child = r.command("sh").args(["-c", script]).spawn().unwrap();
        let pid = child.id() as i32;
        write(
            r.top.join(".atm/serve.log"),
            format!("atm serve pid: {pid}\n"),
        );
        cleanup(&r, &mut child, Duration::from_millis(100));
        assert!(!alive(pid), "{script}");
    }
}
#[test]
fn test_held_fake_codex_exits_when_parent_dies() {
    let (r, ready, _) = barrier();
    let mut parent = r
        .command("sh")
        .args([
            "-c",
            "export ATM_FAKE_OWNER_PID=$$; codex </dev/null >/dev/null & echo $!; read line",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = BufReader::new(parent.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap()
        .parse::<i32>()
        .unwrap();
    within(LIMIT, "fake codex held", || {
        ready.join(pid.to_string()).is_file()
    });
    parent.kill().unwrap();
    parent.wait().unwrap();
    within(LIMIT, "fake codex gone after its parent", || !alive(pid));
}
fn rows(r: &Repo) -> Vec<V> {
    let out = r.run(&["axi", "runs", "--json"], 0);
    serde_json::from_slice::<V>(&out.stdout).unwrap()["runs"]
        .as_array()
        .unwrap()
        .clone()
}
#[test]
fn test_two_runs_at_once_share_one_background_process() {
    let (r, ready, release) = barrier();
    let mut labels = std::thread::scope(|s| {
        let call = || stdout(&r.run(&["run", "retry.md"], 0));
        let a = s.spawn(call);
        let b = s.spawn(call);
        [a.join().unwrap(), b.join().unwrap()]
    });
    labels.sort();
    assert_eq!(labels, ["retry-1\n", "retry-2\n"]);
    within(LIMIT, "both agents held", || {
        fs::read_dir(&ready).unwrap().count() == 2
    });
    let runs = rows(&r);
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|o| o["outcome"] == "running"), "{runs:?}");
    let status = stdout(&r.run(&["status"], 0));
    for name in ["retry-1  agent  ", "retry-2  agent  "] {
        assert!(status.contains(name), "{status}")
    }
    let served = pids(&r);
    assert_eq!(served.len(), 1);
    assert!(served[0] > 0);
    let version = stdout(&r.run(&["--version"], 0));
    contains(
        &read(r.top.join(".atm/serve.log")),
        &format!(
            "atm serve pid: {}\natm serve version: {}",
            served[0],
            version.strip_prefix("atm ").unwrap()
        ),
    );

    write(release, []);
    within(LIMIT, "both runs finish", || {
        let runs = rows(&r);
        runs.len() == 2 && runs.iter().all(|o| o["outcome"] == "waiting")
    });
}
fn commands(cmd: &str) -> [Vec<&str>; 4] {
    [
        vec![cmd],
        vec![cmd, "--json"],
        vec!["axi", cmd],
        vec!["axi", cmd, "--json"],
    ]
}
#[test]
fn test_agent_metadata_cli_live_and_finished() {
    let (r, ready, release) = barrier();
    let label = stdout(&r.run(&["run", "--model", "m1", "retry.md"], 0));
    within(LIMIT, "fake agent held", || {
        fs::read_dir(&ready).unwrap().count() >= 1
    });
    let check = |name: &str| {
        for args in commands(name) {
            let out = stdout(&r.run(&args, 0));
            assert!(out.contains("codex m1"), "{args:?}: {out}");
            if args.last() == Some(&"--json") {
                let v = serde_json::from_str::<V>(&out).unwrap();
                assert_eq!(v["runs"].as_array().unwrap().len(), 1);
                assert_eq!(v["runs"][0]["agent"], "codex m1");
            }
        }
    };
    check("status");
    check("runs");
    write(release, []);
    assert!(!r.cmd(&["attach", label.trim()]).status().unwrap().success());
    check("runs");
}
#[test]
fn test_agent_metadata_cli_history() {
    let r = Repo::atm();
    write(
        r.top.join(".atm/runs.jsonl"),
        include_bytes!("metadata.jsonl"),
    );
    for args in commands("runs") {
        let out = stdout(&r.run(&args, 0));
        for (label, agent) in [
            ("selected", "claude m1"),
            ("defaulted", "pi default"),
            ("legacy", "-"),
        ] {
            if args.last() == Some(&"--json") {
                let v = serde_json::from_str::<V>(&out).unwrap();
                let runs = v["runs"].as_array().unwrap();
                assert_eq!(runs.len(), 3);
                assert!(
                    runs.iter()
                        .any(|v| v["run"] == label && v["agent"] == agent),
                    "{args:?}: {out}"
                );
            } else {
                assert!(
                    out.lines().any(|l| l.contains(label) && l.contains(agent)),
                    "{args:?}: {out}"
                );
            }
        }
    }
}
#[test]
fn test_run_goes_to_the_background_and_every_command_sees_it() {
    let r = retry("echo broken >&2; exit 3");
    assert_eq!(stdout(&r.run(&["run", "retry.md"], 0)), "retry-1\n");
    r.run(&["attach", "retry-1"], 2);
    assert_eq!(stdout(&r.run(&["status"], 0)), "nothing runs\n");
    let out = stdout(&r.run(&["runs"], 0));
    assert!(out.starts_with("retry-1  failed at clone  "), "{out}");
    assert!(
        out.contains(&format!(
            " s  codex default  {}/retry.md  ",
            r.top.display()
        )),
        "{out}"
    );
    let version = stdout(&r.run(&["--version"], 0));
    assert!(
        out.ends_with(&format!(
            ".atm/runs/retry-1/report.json  {}",
            version.strip_prefix("atm ").unwrap()
        )),
        "{out}"
    );
    let out = stdout(&r.run(&["axi", "run", "retry.md"], 2));
    assert!(
        out.starts_with(
            "outcome: failed\nrun: retry-2\nfailed_node: clone\nreason: \"install: exit status 3"
        ) && out.contains("retry-2/report.json\nnext_step: "),
        "{out}"
    );
    let runs = rows(&r);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1]["run"], "retry-2");
    assert_eq!(runs[1]["outcome"], "failed");
    assert_eq!(
        stdout(&r.run(&["axi", "status"], 0)),
        "runs[0]{run,issue,step,duration,agent}:\n"
    );
}
fn resume(install: &str, test: &str) -> (Repo, PathBuf) {
    let mut r = retry("");
    let calls = r.tmp.join("calls");
    r.set("FAKE_AGENT", "resume");
    r.set("FAKE_AGENT_CALLS", &calls);
    write(
        r.top.join(".atm.yaml"),
        format!(
            "harness: codex\ninstall: {install:?}\ntest: {test:?}\ntypecheck: \"\"\nlint: \"\"\ntest_file: \"\"\ntest_patterns: []\ndocs_patterns: []\ndelivery: \"\"\n"
        ),
    );
    r.git(&["commit", "-q", "--allow-empty", "-am", "config"]);
    write(r.top.join("chore.md"), "# Chore\nType: chore\nDo it.\n");
    (r, calls)
}
fn axi(r: &Repo, code: i32, args: &[&str]) -> V {
    let out = r.run(&[&["axi", "run", "--json"][..], args].concat(), code);
    serde_json::from_slice(&out.stdout).unwrap()
}
fn refused(r: &Repo, label: &str, why: &str) {
    let o = r.cmd(&["axi", "run", "--resume", label]).output().unwrap();
    assert!(!o.status.success() && stderr(&o).contains(why), "{o:?}");
}
#[test]
fn test_resume_picks_up_the_agents_work_from_checks() {
    let (mut r, calls) = resume(
        "",
        r#"test -f "$ATM_TEST_RESUME_READY" && test -f done.txt"#,
    );
    let ready = r.tmp.join("ready");
    r.set("ATM_TEST_RESUME_READY", &ready);
    let failed = axi(&r, 1, &["chore.md"]);
    assert_eq!(failed["run"], "chore-1");
    assert_eq!(failed["failed_node"], "checks");
    assert!(
        failed["next_step"]
            .as_str()
            .unwrap()
            .contains("atm run --resume chore-1")
    );
    let rep = serde_json::from_str::<V>(&read(failed["report"].as_str().unwrap())).unwrap();
    assert_eq!(rep["resumable"], true);
    assert_eq!(rep["resumable_unit"], 1);
    assert_eq!(read(&calls), "agent\nagent\n");
    write(&ready, []);
    let passed = axi(&r, 0, &["--resume", "chore-1"]);
    assert_eq!(passed["run"], "chore-2");
    assert_eq!(passed["outcome"], "passed");
    assert_eq!(read(calls), "agent\nagent\n");
    let rep = serde_json::from_str::<V>(&read(passed["report"].as_str().unwrap())).unwrap();
    assert_eq!(rep["units"].as_array().unwrap().len(), 1);
    assert_eq!(rep["units"][0]["resumed_from"], "chore-1");
    let file = r.dir("chore-1").join("resume/resume.json");
    write(
        &file,
        read(&file).replacen("\"base\": \"", "\"base\": \"0000000", 1),
    );
    refused(&r, "chore-1", "no longer has its base commit");
}
#[test]
fn test_resume_of_a_run_that_failed_at_contract_is_not_resumable() {
    let (r, _) = resume("mkdir ../../runs/chore-1/brief.md", "true");
    let failed = axi(&r, 2, &["chore.md"]);
    assert_eq!(failed["failed_node"], "contract");
    assert!(!failed["next_step"].as_str().unwrap().contains("--resume"));
    refused(&r, "chore-1", "not resumable");
    refused(&r, "chore-9", "no run chore-9");
}
