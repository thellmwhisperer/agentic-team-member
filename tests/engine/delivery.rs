use super::*;
fn env_repo(origin: &str, command: &str) -> Repo {
    let mut r = Repo::new(origin, &config(&[("delivery", command)]));
    let d = r.tmp.join("delivered");
    fs::create_dir(&d).unwrap();
    r.set("ATM_TEST_OUT", d);
    r.set("ATM_TEST_FRAMES", r.tmp.join("frames"));
    r
}
fn value(r: &Repo, name: &str) -> String {
    read(r.tmp.join("delivered").join(name))
        .trim_end_matches('\n')
        .to_string()
}
fn no_identity(r: &mut Repo) {
    for k in [
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_COMMITTER_NAME",
        "GIT_COMMITTER_EMAIL",
        "EMAIL",
    ] {
        r.env.remove(k);
    }
}
fn developer(r: &mut Repo) {
    no_identity(r);
    r.git(&["config", "user.name", "Repo Dev"]);
    r.git(&["config", "user.email", "dev@example.com"]);
}
fn with_cut(r: &mut Repo) {
    r.set(
        "FAKE_AGENT_WORK",
        format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}"),
    );
    r.set("FAKE_PONYTAIL_WORK", "echo fixed > a.txt");
    r.set("FAKE_PONYTAIL_REPORT", text(&data("constants")["cut"]));
}
fn summary(r: &Repo) -> String {
    list(&file(r.tmp.join("frames")))
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
#[test]
fn test_run_delivers_the_branch() {
    let branch_name = regex::Regex::new(r"^atm/retry-on-timeout-\d{8}-\d{6}$").unwrap();
    for kept in [false, true] {
        let mut r = env_repo(GH, text(&data("constants")["delivery"]));
        developer(&mut r);
        let bare = r.tmp.join("bare");
        let arg = if kept {
            gh_issue(
                &mut r,
                r#"{"title":"Retry on timeout","body":"Type: fix\nRetry once."}"#,
                false,
            );
            with_cut(&mut r);
            "7".into()
        } else {
            r.git(&["init", "-q", "--bare", bare.to_str().unwrap()]);
            r.git(&["remote", "set-url", "origin", bare.to_str().unwrap()]);
            r.issue(ISSUE)
        };
        let ev = r.direct("t", &[&arg], true);
        let get = |name: &str| value(&r, name);
        let branch = get("branch");
        assert!(branch_name.is_match(&branch));
        assert_eq!(get("ATM_BRANCH"), branch);
        assert_eq!(get("status"), "");
        let dev = "Repo Dev <dev@example.com>|Repo Dev <dev@example.com>";
        assert_eq!(
            get("log"),
            if kept {
                format!("ponytail: 1 cuts|{dev}\nchore: Retry on timeout|{dev}")
            } else {
                format!(
                    "chore: Retry on timeout|{dev}\ninit|atm <atm@example.com>|atm <atm@example.com>"
                )
            }
        );
        assert_eq!(
            get("origin"),
            if kept { GH } else { bare.to_str().unwrap() }
        );
        let clone = PathBuf::from(get("ATM_CLONE"));
        assert_eq!(clone.parent().unwrap(), r.top.join(".atm/clones"));
        assert!(
            clone
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("atm-run-")
        );
        if !kept {
            assert_eq!(
                read(clone.with_extension("delivered")),
                format!("{branch} main\n")
            );
            assert_eq!(r.git(&["-C", bare.to_str().unwrap(), "for-each-ref"]), "");
        }
        assert_eq!(get("ATM_TITLE"), "Retry on timeout");
        assert_eq!(get("ATM_ISSUE"), if kept { "7" } else { "" });
        assert_eq!(
            get("ATM_PONYTAIL"),
            if kept {
                "- a.txt: dropped two lines (speculative_feature)"
            } else {
                ""
            }
        );
        assert_eq!(
            Path::new(&get("ATM_REPORT")),
            r.dir("t").join("report.json")
        );
        for report in [r.report("t"), file(r.tmp.join("delivered/report.json"))] {
            assert_eq!(report["head_sha"], get("head"))
        }
        for output in [summary(&r), read(r.dir("t").join("delivery-output.txt"))] {
            contains(&output, &["out-line", "err-line"]);
        }
        let end = ev.last().unwrap();
        assert_eq!(end["step"], "delivery");
        assert_eq!(end["state"], "passed");
    }
}
#[test]
fn test_run_delivers_a_conventional_unit_commit() {
    for typ in ["fix", "feature"] {
        let r = env_repo(ORIGIN, text(&data("constants")["delivery"]));
        r.direct(
            "t",
            &[&r.issue(&ISSUE.replace("Type: fix", &format!("Type: {typ}")))],
            true,
        );
        assert_eq!(
            r.git(&["-C", &value(&r, "ATM_CLONE"), "log", "-1", "--format=%B"]),
            "chore: Retry on timeout"
        );
    }
}
#[test]
fn test_run_delivery_does_not_get_ignored_file_from_rejected_ponytail() {
    let mut r = env_repo(ORIGIN, text(&data("constants")["delivery"]));
    developer(&mut r);
    commit(&r, ".gitignore", "cache/\n");
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    r.set(
        "FAKE_PONYTAIL_WORK",
        "echo fixed > a.txt; mkdir cache; echo injected > cache/injected.txt",
    );
    r.set("FAKE_PONYTAIL_REPORT", text(&data("constants")["cut"]));
    r.direct("t", &[&r.issue(ISSUE)], true);
    assert_eq!(value(&r, "injected"), "absent");
    assert!(
        !Path::new(&value(&r, "ATM_CLONE"))
            .join("cache/injected.txt")
            .exists()
    );
}
#[test]
fn test_foreign_allows_no_commits_without_identity() {
    let mut r = Repo::new("local", "");
    no_identity(&mut r);
    let p = r.tmp.join("clone");
    r.git(&["clone", "-q", r.top.to_str().unwrap(), p.to_str().unwrap()]);
    r.direct("@foreign", &[p.to_str().unwrap()], true);
}
#[test]
fn test_run_fails_on_a_foreign_commit() {
    let commit = "git -c user.name=Agent -c user.email=agent@localhost commit -q";
    let committing = format!("sh a_test.sh && git add -A && {commit} -m indirect-agent-commit");
    let suite = |commands: &str| format!("; printf '%s\\n' '{commands}' > suite.sh");
    for (failed, work, pony) in [
        ("checks", suite(&committing), String::new()),
        (
            "ponytail",
            suite("sh a_test.sh' '# padding' '# padding"),
            suite(&committing),
        ),
        (
            "delivery",
            format!(
                "{}; hook=.git/hooks/post-checkout; printf '%s\\n' '#!/bin/sh' '[ \"$3\" = 1 ] || exit 0' '{commit} --allow-empty -m hook-commit' > $hook; chmod +x $hook",
                suite("sh a_test.sh")
            ),
            String::new(),
        ),
    ] {
        let mut r = Repo::new(
            "local",
            &config(&[
                ("test", "sh suite.sh"),
                ("delivery", text(&data("constants")["delivery"])),
            ]),
        );
        no_identity(&mut r);
        r.git(&["config", "user.name", "Repo Identity"]);
        r.git(&["config", "user.email", "repo@example.test"]);
        r.set("ATM_TEST_OUT", r.tmp.clone());
        r.set("FAKE_AGENT_WORK", format!("{FIX_WORK}{work}"));
        if !pony.is_empty() {
            r.set("FAKE_PONYTAIL_WORK", pony.trim_start_matches("; "));
            r.set("FAKE_PONYTAIL_REPORT",r#"{"findings": [{"file": "suite.sh", "family": "speculative_feature", "finding": "dropped the padding", "issue_sentence": ""}], "summary": "s"}"#);
        }
        let (_, e) = direct_out(&r, &[&r.issue(ISSUE)], false);
        assert_eq!(r.report("t")["failed_node"], failed, "{e}");
        if failed == "delivery" {
            contains(&e, &["not the repository's identity"])
        }
        assert!(!r.tmp.join("branch").exists());
    }
}
#[test]
fn test_run_delivery_gets_the_issue_text() {
    let body = "Type: fix\n\n## Acceptance criteria\n\n1. Retry once on a timeout.";
    for git in [false, true] {
        let mut r = env_repo(
            GH,
            r#"printenv ATM_ISSUE_TEXT > "$ATM_TEST_OUT/text"; true"#,
        );
        let arg = if git {
            gh_issue(
                &mut r,
                &json!({"title":"Retry on timeout","body":body}).to_string(),
                false,
            );
            "7".into()
        } else {
            r.issue(&format!("# Retry on timeout\n{body}\n"))
        };
        r.direct("t", &[&arg], true);
        let got = value(&r, "text");
        contains(&got, &["Retry on timeout", body]);
        if git {
            assert_eq!(got, format!("# Retry on timeout\n\n{body}"))
        }
    }
}
#[test]
fn test_run_delivery_gets_the_intent() {
    for kept in [false, true] {
        let mut r = env_repo(
            GH,
            r#"printenv ATM_INTENT > "$ATM_TEST_OUT/intent"; printenv ATM_ISSUE_TEXT > "$ATM_TEST_OUT/text"; git show --name-only --format= HEAD -- .slop/tombstones > "$ATM_TEST_OUT/tombs""#,
        );
        if kept {
            with_cut(&mut r)
        }
        r.direct("t", &[&r.issue(ISSUE)], true);
        let intent = value(&r, "intent");
        let text = value(&r, "text");
        let tomb = value(&r, "tombs");
        if !kept {
            assert_eq!(intent, text);
            continue;
        }
        assert!(tomb.starts_with(".slop/tombstones/T-PONYTAIL-") && !tomb.contains('\n'));
        assert_eq!(
            intent,
            format!(
                "{text}\n\n## Files ATM adds\n\n`{tomb}`: ATM's slop detector records each cut it kept here, as slopslint tombstones. They are not part of the issue's scope surface and never a split trigger."
            )
        );
    }
}
#[test]
fn test_run_delivery_needs_an_origin() {
    let r = env_repo(ORIGIN, text(&data("constants")["delivery"]));
    r.git(&["remote", "remove", "origin"]);
    let o = r.direct_cmd("t", &[&r.issue(ISSUE)]).output().unwrap();
    assert_eq!(o.status.code(), Some(4));
    contains(&stderr(&o), &["origin"]);
    assert_eq!(r.report("t")["failed_node"], "delivery");
    assert!(!r.tmp.join("delivered/branch").exists())
}

fn rows() -> (Vec<V>, V, String) {
    let r = env_repo("local", "echo delivery-output-once");
    let ev = r.direct("t", &[&r.issue(ISSUE)], true);
    (ev, r.report("t"), summary(&r))
}
fn check_rows(ev: &[V]) {
    let mut rows = vec![];
    for v in ev
        .iter()
        .filter(|v| v["step"] == "delivery" && !v["check"].is_null() && v["output"].is_null())
    {
        if v["state"] != "started" {
            assert!(v["duration_ms"].is_u64(), "{v}");
        }
        rows.push((text(&v["check"]), text(&v["state"])));
    }
    assert_eq!(
        rows,
        [
            ("commit", "started"),
            ("commit", "passed"),
            ("command", "started"),
            ("command", "passed")
        ]
    )
}
fn check_report(rep: &V) {
    let rows = list(&node(rep, "delivery")["rows"]);
    assert_eq!(rows.len(), 2);
    for (row, name) in rows.iter().zip(["commit", "command"]) {
        assert_eq!(row["name"], name);
        assert_eq!(row["result"], "passed");
        assert!(row["duration_ms"].is_u64())
    }
    let cmds = list(&rep["commands"])
        .iter()
        .filter(|c| c["name"] == "delivery")
        .collect::<Vec<_>>();
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0]["command"], "echo delivery-output-once");
    assert_eq!(cmds[0]["result"], "passed");
    contains(text(&cmds[0]["tail"]), &["delivery-output-once"])
}
#[test]
fn test_delivery_emits_a_row_per_part() {
    check_rows(&rows().0)
}
#[test]
fn test_delivery_rows_survive_in_report_json() {
    check_report(&rows().1)
}
#[test]
fn test_delivery_command_output_is_not_duplicated() {
    let (ev, _, shown) = rows();
    assert_eq!(shown.matches("delivery-output-once").count(), 1);
    let outputs = ev
        .iter()
        .filter(|v| text(&v["output"]).contains("delivery-output-once"))
        .collect::<Vec<_>>();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0]["check"], "delivery");
    assert!(outputs[0]["state"].is_null());
}
#[test]
fn test_skipped_delivery_has_no_saved_rows() {
    let r = Repo::new("local", ATM_YAML);
    let ev = r.direct("t", &[&r.issue(ISSUE)], true);
    let rep = r.report("t");
    let d = node(&rep, "delivery");
    assert_eq!(d["result"], "skipped");
    assert!(d["rows"].is_null());
    assert!(
        !ev.iter()
            .any(|v| v["step"] == "delivery" && !v["check"].is_null())
    )
}
#[test]
fn test_delivery_command_runs_below_the_screen() {
    let r = env_repo("local", "test -t 1 || echo delivery-below-the-screen");
    let ev = r.direct("t", &[&r.issue(ISSUE)], true);
    assert_eq!(summary(&r).matches("delivery-below-the-screen").count(), 1);
    assert!(
        !ev.iter()
            .any(|v| v["check"] == "command" && !v["output"].is_null())
    );
}
fn names(follow: bool) {
    let cfg = config(&[
        ("install", "echo out-install"),
        ("test", "echo out-test; sh a_test.sh"),
        ("typecheck", "echo out-typecheck"),
        ("lint", "echo out-lint"),
        ("test_file", "echo out-red/green; sh {file}"),
        ("delivery", "echo out-delivery"),
    ]);
    let mut r = Repo::new("local", &cfg);
    r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
    let path = r.issue(ISSUE);
    let ev = if follow {
        r.follow(&[&path], 0)
    } else {
        r.direct("t", &[&path], true)
    };
    let mut seen = vec![];
    for v in &ev {
        assert_ne!(v["check"], "red/green");
        if let Some(out) = v["output"].as_str()
            && matches!(text(&v["step"]), "checks" | "delivery")
        {
            assert!(!text(&v["check"]).is_empty());
            if let Some(name) = out.strip_prefix("out-") {
                assert_eq!(v["check"], name);
                seen.push(name)
            }
        }
    }
    for k in ["install", "test", "typecheck", "lint", "delivery"] {
        assert!(seen.contains(&k), "{seen:?}");
    }
    if follow {
        assert_eq!(seen.iter().filter(|s| **s == "delivery").count(), 1);
        check_rows(&ev)
    }
}
#[test]
fn test_output_event_names_its_command() {
    names(false)
}
#[test]
fn test_run_follow_output_names_its_command() {
    names(true)
}
#[test]
fn test_delivery_rows_through_real_binary_and_cold_attach() {
    let mut r = env_repo("local", "echo delivery-output-once");
    r.set("FAKE_NM", r.tmp.clone());
    write(r.tmp.join("none"), "");
    r.script("no-mistakes", text(&data("constants")["gate"]));
    let server = r.serve();
    let ev = r.follow(&[&r.issue(ISSUE)], 0);
    let rep = last_report(&r);
    check_report(&rep);
    assert!(rep.get("gate").is_none());
    assert!(!list(&rep["nodes"]).iter().any(|n| n["name"] == "gate"));
    assert!(!ev.iter().any(|v| v["step"] == "gate"));
    shutdown(&r, server);
    let server = r.serve();
    let mut p = tty(&r, &["attach", &label(&r)], 60, 50);
    let shown = p.drawn(|s| s.contains("q close"));
    p.key("q");
    p.exit(0);
    contains(&shown, &["✓ commit  ", "✓ command  ", "✓ Delivery"]);
    let mut previous = shown.find("✓ Delivery").unwrap();
    for name in [
        "intent", "rebase", "review", "test", "document", "lint", "push", "pr", "ci",
    ] {
        let re = regex::Regex::new(&format!(r"(?m)^│ \? {name} +unknown │")).unwrap();
        let mut found = re.find_iter(&shown);
        let i = found
            .next()
            .unwrap_or_else(|| panic!("missing {name}: {shown}"))
            .start();
        assert!(i > previous && found.next().is_none());
        previous = i;
    }
    shutdown(&r, server)
}
#[test]
fn test_delivery_outlasts_the_ceiling_and_dies_on_interrupt() {
    for sig in [0, libc::SIGINT, libc::SIGTERM] {
        let cfg = config(&[(
            "delivery",
            r#"cat "$ATM_TEST_GATE" & echo $! > "$ATM_TEST_PID"; wait $!"#,
        )]) + "limits:\n  helper_timeout: 2s\n";
        let mut r = Repo::new(ORIGIN, &cfg);
        let gate = r.tmp.join("gate");
        let pid = r.tmp.join("pid");
        assert!(
            r.command("mkfifo")
                .arg(&gate)
                .arg(&pid)
                .status()
                .unwrap()
                .success()
        );
        r.set("ATM_TEST_GATE", &gate);
        r.set("ATM_TEST_PID", &pid);
        let child = r
            .direct_cmd("t", &[&r.issue(ISSUE)])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(read(pid));
        });
        let grandchild = rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        if sig != 0 {
            assert_eq!(unsafe { libc::kill(child.id() as i32, sig) }, 0)
        } else {
            thread::sleep(Duration::from_secs(4));
            write(gate, "");
        }
        let o = child.wait_with_output().unwrap();
        let ev = events(&o);
        let end = ev.last().unwrap_or_else(|| {
            panic!(
                "no delivery events for signal {sig}: {:?} {}",
                o.status,
                stderr(&o)
            )
        });
        assert_eq!(end["step"], "delivery");
        if sig == 0 {
            assert_eq!(o.status.code(), Some(0));
            assert_eq!(end["state"], "passed")
        } else {
            assert_eq!(o.status.code(), Some(4));
            contains(&stderr(&o), &["interrupted"]);
            until("delivery grandchild exited", || unsafe {
                libc::kill(grandchild, 0) != 0
            });
        }
    }
}
#[test]
fn test_own_delivery_line_launches_the_gate() {
    let d = data("constants");
    let script = text(&d["own_delivery"]);
    let cfg: V = serde_yaml::from_str(&read(".atm.yaml")).unwrap();
    assert_eq!(cfg["delivery"], "sh scripts/deliver.sh");
    assert_eq!(read("scripts/deliver.sh"), script);
    for existing in ["", ".atm.yaml", "scripts/deliver.sh", "both"] {
        let r = Repo::new("local", "");
        let files = [".atm.yaml", "scripts/deliver.sh"];
        for name in files {
            if existing == name || existing == "both" {
                write(r.top.join(name), format!("existing {name}\n"));
            }
        }
        for _ in 0..2 {
            r.run(&["init"], 0);
            for name in files {
                let got = read(r.top.join(name));
                if existing == name || existing == "both" {
                    assert_eq!(got, format!("existing {name}\n"))
                } else if name == ".atm.yaml" {
                    let init: V = serde_yaml::from_str(&got).unwrap();
                    assert_eq!(init["delivery"], "sh scripts/deliver.sh")
                } else {
                    assert_eq!(got, script)
                }
            }
        }
    }
    for file in [false, true] {
        let r = Repo::new("local", "");
        let p = r.top.join("scripts");
        if file {
            write(&p, "keep this file\n")
        } else {
            fs::create_dir(&p).unwrap();
            chmod(&p, 0o555)
        }
        let o = r.cmd(&["init"]).output().unwrap();
        assert!(!o.status.success());
        contains(&stderr(&o), &["scripts"]);
        if !file {
            chmod(&p, 0o755)
        }
    }
    for fail in [false, true] {
        let mut r = env_repo("local", text(&cfg["delivery"]));
        r.set("FAKE_NM", r.tmp.clone());
        r.script("no-mistakes", text(&d["nm"]));
        r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
        write(r.top.join("scripts/deliver.sh"), script);
        r.git(&["add", "scripts/deliver.sh"]);
        r.git(&["commit", "--amend", "-q", "--no-edit"]);
        if fail {
            r.set("FAKE_NM_INIT_EXIT", "7")
        }
        let server = r.serve();
        r.follow(&[&r.issue(ISSUE)], if fail { 4 } else { 0 });
        let calls = read(r.tmp.join("delivery-calls"));
        let id = label(&r);
        if fail {
            assert_eq!(calls, "init\n");
            assert_eq!(r.last()["outcome"], "waiting");
            assert_eq!(r.last()["failed_node"], "delivery");
            r.run(&["answer", &id, "stop", "--by", "operator"], 0);
            until("failed", || r.last()["outcome"] == "failed");
        } else {
            assert_eq!(calls, "init\naxi run --intent\n");
            assert_eq!(read(r.tmp.join("intent")), ISSUE);
            assert_eq!(node(&last_report(&r), "delivery")["result"], "passed");
            let mut p = tty(&r, &["attach", &id], 120, 40);
            let shown = p.drawn(|s| s.contains("│ ⏸ review") && s.contains("✓ Delivery"));
            assert!(shown.find("✓ Delivery").unwrap() < shown.find("│ ⏸ review").unwrap());
            write(r.tmp.join("done"), "");
            p.exit(0);
        }
        shutdown(&r, server);
    }
}
