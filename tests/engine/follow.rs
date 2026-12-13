use super::*;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
};
#[test]
fn test_run_follow_streams_events_until_run_ends() {
    for (delivery, types, code, terminal) in [
        ("", "", 0, false),
        ("echo delivered", "", 0, true),
        ("", "exit 1", 1, false),
        ("echo rejected; exit 1", "", 4, false),
    ] {
        let mut r = Repo::new(
            "https://example.com/o/r.git",
            &config(&[("delivery", delivery), ("typecheck", types)]),
        );
        hold(&mut r);
        let issue = r.issue(ISSUE);
        let args = ["run", &issue, "--follow"];
        let bytes = if terminal {
            let mut p = tty(&r, &args, 100, 24);
            p.until(r#""step":"agent""#);
            held(&r, 1);
            release(&r);
            p.exit(code);
            p.plain()
        } else {
            let mut child = r
                .cmd(&args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut raw = String::new();
            for line in BufReader::new(child.stdout.take().unwrap()).lines() {
                let line = line.unwrap();
                let v: V = serde_json::from_str(&line).unwrap();
                if v["step"] == "agent" && v["state"] == "started" {
                    held(&r, 1);
                    release(&r);
                }
                raw.push_str(&line);
                raw.push('\n')
            }
            let o = child.wait_with_output().unwrap();
            assert_eq!(o.status.code(), Some(code), "{}", stderr(&o));
            raw
        };
        let mut started = BTreeMap::new();
        let mut ended = BTreeMap::new();
        for line in bytes
            .lines()
            .filter(|s| !s.is_empty() && !s.starts_with("preflight:"))
        {
            let v: V = serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert!(!v["step"].is_null() && !v["ts"].is_null());
            if !v["check"].is_null() {
                continue;
            }
            let counts = match text(&v["state"]) {
                "started" => &mut started,
                "passed" | "failed" => &mut ended,
                _ => continue,
            };
            *counts.entry(text(&v["step"]).to_string()).or_insert(0) += 1;
        }
        assert_eq!(started, ended);
        assert_eq!(started["agent"], 1);
        assert_eq!(started["checks"], 1);
        contains(
            &stdout(&r.run(&["runs"], 0)),
            &[r.top.join(".atm/runs").to_str().unwrap()],
        );
    }
}
#[test]
fn test_run_follow_interrupted_leaves_run_going() {
    let mut r = Repo::atm();
    hold(&mut r);
    let mut child = background_run(&r);
    held(&r, 1);
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGINT) }, 0);
    assert_eq!(child.wait().unwrap().code(), Some(1));
    assert_eq!(r.runs().len(), 1);
    assert_eq!(r.last()["outcome"], "running");
    release(&r);
    assert_eq!(attach(&r, &label(&r))["outcome"], "passed")
}
#[test]
fn test_run_follow_reports_launch_failure() {
    let r = Repo::atm();
    let o = r.run(&["run", "--follow", "--resume", "missing"], 2);
    contains(&stderr(&o), &["missing"]);
    assert!(r.runs().is_empty());
}
#[test]
fn test_run_follow_reports_lost_server() {
    let mut r = Repo::atm();
    hold(&mut r);
    let mut server = r.serve();
    let child = background_run(&r);
    held(&r, 1);
    server.kill().unwrap();
    server.wait().unwrap();
    release(&r);
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    contains(&stderr(&o), &["background process"]);
    for item in fs::read_dir(r.tmp.join("ready")).unwrap().flatten() {
        let pid = item.file_name().to_str().unwrap().parse::<i32>().unwrap();
        until("released worker exit", || unsafe {
            libc::kill(pid, 0) != 0
        })
    }
}
#[test]
fn test_run_follow_reports_unwritable_output() {
    let mut r = Repo::atm();
    hold(&mut r);
    let p = r.tmp.join("read-only-output");
    write(&p, "");
    let o = r
        .cmd(&["run", "--follow", &r.issue(ISSUE)])
        .stdout(fs::File::open(&p).unwrap())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    contains(&stderr(&o), &["write"]);
    release(&r);
    assert_eq!(attach(&r, "issue-1")["outcome"], "passed")
}
fn skipped(n: &V, reason: &str) {
    if reason.is_empty() {
        assert_eq!(n["result"], "passed");
    } else {
        assert_eq!(n["result"], "skipped");
        assert_eq!(n["reason"], reason);
        assert!(text(&n["started_at"]).is_empty());
    }
}
#[test]
fn test_run_skip_flag() {
    let p = "skipped by flag: --skip ponytail";
    let d = "skipped by flag: --skip delivery";
    let off = "ponytail: false\n";
    for (add, skip, pony, deliver) in [
        ("", vec!["ponytail"], p, ""),
        (off, vec!["ponytail"], p, ""),
        ("", vec!["delivery"], "", d),
        ("", vec!["delivery", "ponytail"], p, d),
        ("", vec![], "", ""),
        (off, vec![], "skipped by configuration: ponytail: false", ""),
    ] {
        let cfg = config(&[(
            "delivery",
            if deliver.is_empty() {
                "printf delivered > delivered"
            } else {
                "no-such-command-for-atm delivered"
            },
        )]) + add;
        let mut r = Repo::new("local", &cfg);
        r.set("FAKE_AGENT_WORK", FIX_WORK);
        let mut args = vec![];
        for s in skip {
            args.extend(["--skip", s])
        }
        let issue = r.issue(ISSUE);
        args.push(&issue);
        r.follow(&args, 0);
        let rep = r.report("issue-1");
        skipped(node(&rep, "ponytail"), pony);
        skipped(node(&rep, "delivery"), deliver);
        for (f, want) in [
            ("brief-ponytail.md", pony),
            ("delivery-output.txt", deliver),
        ] {
            assert_eq!(r.dir("issue-1").join(f).exists(), want.is_empty());
        }
        let o = r
            .cmd(&["attach", "issue-1"])
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(o.status.success());
        assert_eq!(
            stdout(&o).to_lowercase().contains("slop detector"),
            pony.is_empty(),
            "{}",
            stdout(&o)
        );
    }
    let mut r = Repo::new(
        "local",
        &config(&[
            ("typecheck", "echo failed-check-finding; exit 1"),
            ("delivery", "no-such-command-for-atm delivered"),
        ]),
    );
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let server = r.serve();
    let mut live = tty(&r, &["run", "--skip", "delivery", &r.issue(ISSUE)], 100, 24);
    let check = |s: &str| {
        assert!(
            s.lines()
                .any(|l| l.contains("Delivery") && l.contains("skipped")),
            "{s}"
        );
        assert!(
            !s.lines()
                .any(|l| l.contains("pending") && !l.contains("Slop detector")),
            "{s}"
        )
    };
    let shown = left_at_decision(&mut live);
    check(&shown);
    r.run(&["answer", "issue-1", "stop", "--by", "operator"], 0);
    until("stopped", || r.last()["outcome"] == "failed");
    shutdown(&r, server);
    let server = r.serve();
    let mut cold = tty(&r, &["attach", "issue-1"], 100, 24);
    check(&final_screen(&mut cold, 1));
    skipped(node(&r.report("issue-1"), "delivery"), d);
    shutdown(&r, server);
}
#[test]
fn test_run_skip_flag_unknown_step() {
    for step in ["agent", "checks", "nonsense", ""] {
        let r = Repo::new("local", ATM_YAML);
        let o = r.run(&["run", "--skip", step, &r.issue(ISSUE)], 2);
        contains(&stderr(&o), &["delivery, ponytail"]);
        assert!(!r.dir("issue-1").exists())
    }
}
#[test]
fn test_run_skip_flag_delivery_needs_its_command() {
    let r = Repo::new(
        "local",
        &config(&[("delivery", "no-such-command-for-atm delivered")]),
    );
    let o = r.run(&["run", &r.issue(ISSUE)], 2);
    contains(
        &stderr(&o),
        &["preflight: delivery: ", "is not on PATH nor a word of sh"],
    );
    assert!(!r.dir("issue-1").exists())
}
