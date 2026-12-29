use super::*;
const BAD: &str = "no-such-delivery";
fn saved(r: &Repo, base: &str, issue: &str, args: &[&str]) {
    let dir = r.dir("failed-1");
    write(dir.join("report.json"), r#"{"resumable":true}"#);
    write(dir.join("resume/resume.json"),json!({"base":base,"base_ref":"main","issue":issue,"unit":1,"harness_args":args,"original":{"Title":"Retry on timeout","Text":ISSUE}}).to_string());
}
fn refused(r: &Repo, args: &[&str], why: &str, n: usize) {
    let o = r.run(&[&["run"][..], args].concat(), 2);
    contains(&stderr(&o), &[why]);
    let atm = r.top.join(".atm");
    assert_eq!(fs::read_dir(atm.join("runs")).map_or(0, |v| v.count()), n);
    assert!(!atm.join("clones").exists() && !atm.join("serve.log").exists());
}
fn stopped(r: &Repo, args: &[&str], check: &str, why: &str) {
    let mut args = [&["run"][..], args].concat();
    let p = r.issue(ISSUE);
    args.push(&p);
    let mut cmd = r.cmd(&args);
    if r.top.join("subdir").exists() {
        cmd.current_dir(r.top.join("subdir"));
    }
    let o = cmd.output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    contains(&stderr(&o), &[&format!("atm: preflight: {check}: "), why]);
    assert!(!r.top.join(".atm").exists())
}
fn main_sha(r: &Repo) -> String {
    r.git(&["rev-parse", "main"])
}
fn finished(r: &Repo, args: &[&str]) -> V {
    let server = r.serve();
    let id = start(r, args);
    let end = attach(r, &id);
    shutdown(r, server);
    end
}
fn remote(r: &Repo) -> String {
    let path = r.tmp.join("remote").display().to_string();
    r.git(&["clone", "-q", r.top.to_str().unwrap(), &path]);
    r.git(&["remote", "set-url", "origin", &path]);
    path
}
fn update(r: &Repo, p: &str, cfg: &str, msg: &str) {
    write(Path::new(p).join(".atm.yaml"), cfg);
    r.git(&["-C", p, "add", ".atm.yaml"]);
    r.git(&["-C", p, "commit", "-q", "--allow-empty", "-m", msg]);
}
#[test]
fn test_run_starts_from_the_base_ref_the_repository_names() {
    for (setting, head, want, args) in [
        ("base_ref: integration\n", "main", "integration", vec![]),
        (
            "base_ref: integration\n",
            "main",
            "main",
            vec!["--base-ref", "main"],
        ),
        ("", "integration", "main", vec!["--"]),
    ] {
        let cfg =
            config(&[("install", r#"git rev-parse HEAD > "$ATM_TEST_OUT""#)]) + "ponytail: false\n";
        let mut r = Repo::new("local", &cfg);
        let observed = r.tmp.join("clone-head");
        r.set("ATM_TEST_OUT", &observed);
        let p = remote(&r);
        r.git(&["-C", &p, "checkout", "-q", "-b", "integration"]);
        update(
            &r,
            &p,
            &format!("{cfg}# integration tree\n"),
            "integration tree",
        );
        r.git(&["-C", &p, "checkout", "-q", "main"]);
        update(&r, &p, &format!("{cfg}{setting}"), "main tree");
        r.git(&["-C", &p, "checkout", "-q", head]);
        if !setting.is_empty() {
            write(r.top.join(".atm.yaml"), format!("{cfg}base_ref: main\n"));
        }
        let want = r.git(&["-C", &p, "rev-parse", want]);
        let mut args = args;
        let path = r.issue(ISSUE);
        args.push(&path);
        let end = finished(&r, &args);
        assert_eq!(end["outcome"], "passed");
        assert_eq!(read(observed).trim(), want);
        let rep = last_report(&r);
        assert_eq!(list(&rep["units"]).len(), 1);
        assert_eq!(rep["units"][0]["base"], want)
    }
}
#[test]
fn test_run_rejects_invalid_base_ref() {
    let r = Repo::new("local", &format!("{ATM_YAML}base_ref: [integration]\n"));
    stopped(
        &r,
        &[],
        "config",
        "origin/HEAD:.atm.yaml: yaml: unmarshal errors",
    );
    let r = Repo::new("local", &format!("{ATM_YAML}base_ref: main\n"));
    r.run(&["doctor"], 0);
    contains(
        &stderr(&r.run(&["run", "--base-ref", "", &r.issue(ISSUE)], 2)),
        &["want a branch name"],
    )
}
#[test]
fn test_preflight_refuses_when_tests_do_not_compile() {
    let r = Repo::new(
        "local",
        &format!(
            "{ATM_YAML}compile: 'test -f a_test.sh && echo create_test.go:267:27: undefined: syscall.PathMax; exit 1'\n"
        ),
    );
    stopped(
        &r,
        &[],
        "compile",
        "create_test.go:267:27: undefined: syscall.PathMax",
    );
    for extra in ["compile: 'test -f a_test.sh'\n", ""] {
        let r = Repo::new("local", &format!("{ATM_YAML}{extra}"));
        assert_eq!(finished(&r, &[&r.issue(ISSUE)])["outcome"], "passed");
    }
    let r = Repo::new(
        "local",
        &format!(
            "{ATM_YAML}compile: 'test ! -f broken_test.sh || {{ echo broken_test.sh; exit 1; }}'\n"
        ),
    );
    write(r.top.join("broken_test.sh"), "");
    r.git(&["add", "broken_test.sh"]);
    r.git(&["commit", "-qm", "broken"]);
    let sha = main_sha(&r);
    r.git(&["rm", "-q", "broken_test.sh"]);
    r.git(&["commit", "-qm", "fixed"]);
    saved(&r, &sha, "7", &[]);
    refused(&r, &["--resume", "failed-1"], "preflight: compile:", 1);
    contains(
        &stderr(&r.run(&["run", "--resume", "failed-1"], 2)),
        &["broken_test.sh"],
    );
    help(&r, &["\n  compile "]);
}
fn help(r: &Repo, want: &[&str]) {
    let out = r.cmd(&["run", "--help"]).output().unwrap();
    contains(&(stdout(&out) + &stderr(&out)), want)
}
fn configuration() {
    let missing = ATM_YAML.replace("delivery: \"\"\n", "");
    for cfg in [missing.as_str(), ""] {
        let r = Repo::new("local", cfg);
        write(r.top.join(".atm.yaml"), ATM_YAML);
        let sha = main_sha(&r);
        let why = if cfg.is_empty() {
            format!(
                "base ref \"{sha}\": config incomplete: no .atm.yaml, and origin names no owner/name to look up in {} repository_overrides",
                r.home.join(".config/atm/config.yaml").display()
            )
        } else {
            format!("{sha}:.atm.yaml lacks delivery")
        };
        stopped(&r, &[], "config", &why);
    }
    let r = Repo::new("local", ATM_YAML);
    stopped(&r, &["--base-ref", "nope"], "config", "nope");
    write(r.top.join(".atm.yaml"), "harness: [\n");
    let server = r.serve();
    let out = r.run(&["run", &r.issue(ISSUE)], 0);
    let e = stderr(&out);
    assert_eq!(e.matches("preflight: config: warning: the working tree's .atm.yaml differs from main's, which the run uses\n").count(),1);
    contains(
        &e,
        &["preflight: base green: skipped, origin is not on GitHub\n"],
    );
    assert_eq!(attach(&r, stdout(&out).trim())["outcome"], "passed");
    shutdown(&r, server)
}
fn green() {
    for (out, why) in [
        (
            r#"[{"workflowName":"Go","conclusion":"failure"}]"#,
            "Go on ",
        ),
        ("[]", "no completed CI run on "),
        ("", "gh run list"),
    ] {
        let mut r = Repo::new(GH, ATM_YAML);
        gh_issue(&mut r, out, out.is_empty());
        stopped(&r, &[], "base green", why);
        assert_eq!(
            read(r.tmp.join("args")),
            format!(
                "run list --repo owner/repo --commit {} --status completed --json workflowName,conclusion",
                main_sha(&r)
            )
        );
    }
    let mut r = Repo::new(GH, &config(&[("delivery", BAD)]));
    gh_issue(
        &mut r,
        r#"[{"workflowName":"Go","conclusion":"success"},{"workflowName":"Go","conclusion":"failure"}]"#,
        false,
    );
    stopped(&r, &[], "delivery", BAD);
}
fn resources() {
    for mode in ["missing", "inline", "unreadable", "present"] {
        let r = Repo::new("local", &config(&[("delivery", "no-such-delivery --now")]));
        let p = r.tmp.join("settings.json");
        let file = p.to_str().unwrap();
        if matches!(mode, "unreadable" | "present") {
            write(&p, "{}");
            chmod(&p, if mode == "present" { 0o600 } else { 0 });
        }
        let opt = format!("--settings={file}");
        let mut a = if mode == "inline" {
            vec!["--harness-arg", &opt[..]]
        } else {
            vec!["--harness-arg", "--settings", "--harness-arg", file]
        };
        if mode == "present" {
            a.extend(["--harness-arg", r#"--settings={"model":"m"}"#]);
            stopped(&r, &a, "delivery", BAD)
        } else {
            stopped(&r, &a, "worker files", &format!("--settings: open {file}"))
        }
    }
    let r = Repo::new("local", ATM_YAML);
    let f = r.tmp.join("settings.json").display().to_string();
    saved(&r, &main_sha(&r), "7", &["--settings", &f]);
    refused(
        &r,
        &["--resume", "failed-1"],
        &format!("preflight: worker files: --settings: open {f}"),
        1,
    );
    for flag in ["--settings", "--skill"] {
        for tracked in [false, true] {
            let r = Repo::new("local", &config(&[("delivery", BAD)]));
            write(r.top.join("resource"), "{}");
            if tracked {
                commit(&r, "resource", "{}");
                fs::create_dir(r.top.join("subdir")).unwrap();
            }
            let mut a = vec!["--harness", "pi", "--harness-arg"];
            if flag == "--settings" {
                a.extend(["--settings", "--harness-arg", "resource"])
            } else {
                a.push("--skill=resource")
            }
            if tracked {
                stopped(&r, &a, "delivery", BAD)
            } else {
                stopped(&r, &a, "worker files", &format!("{flag}: git cat-file"))
            }
        }
    }
    let r = Repo::new("local", ATM_YAML);
    for path in [
        r.tmp.join("SKILL.md").display().to_string(),
        "{missing-skill}".into(),
    ] {
        stopped(
            &r,
            &[
                "--harness",
                "pi",
                "--harness-arg",
                &format!("--skill={path}"),
            ],
            "worker files",
            "--skill:",
        )
    }
    for save in [false, true] {
        for present in [false, true] {
            let r = Repo::new("local", &config(&[("delivery", BAD)]));
            if present {
                commit(&r, "worker.json", "{}")
            }
            let base = main_sha(&r);
            if present {
                r.git(&["rm", "-q", "worker.json"]);
                r.git(&["commit", "-qm", "change current resource"]);
            } else {
                commit(&r, "worker.json", "{}")
            }
            let mut a = vec!["--resume", "failed-1"];
            if !save {
                a.extend(["--harness-arg", "--skill", "--harness-arg", "worker.json"])
            }
            saved(
                &r,
                &base,
                "7",
                if save {
                    &["--skill", "worker.json"]
                } else {
                    &[]
                },
            );
            refused(
                &r,
                &a,
                if present {
                    "preflight: delivery:"
                } else {
                    "preflight: worker files: --skill:"
                },
                1,
            );
        }
    }
}
fn shell_words() {
    for line in [
        "true; echo done",
        "'true'; echo done",
        "\"true\" && echo done",
        "  true|cat",
        "true&",
        "true>/dev/null",
        "true</dev/null",
        "true()",
        "if true; then true; fi",
        "cd .",
        "true; touch \"$ATM_MARK\"",
    ] {
        let cfg = config(&[("install", "exit 37")])
            .replace("delivery: \"\"", &format!("delivery: {}", json!(line)));
        let mut r = Repo::new("local", &cfg);
        let marker = r.tmp.join("executed");
        r.set("ATM_MARK", &marker);
        let end = finished(&r, &[&r.issue(ISSUE)]);
        assert_eq!(end["failed_node"], "clone");
        contains(text(&end["reason"]), &["37"]);
        assert!(!marker.exists())
    }
}
fn fetched() {
    let install = r#"git rev-parse HEAD > "$ATM_TEST_OBSERVED_HEAD"; exit 37"#;
    for name in [
        "config",
        "CI",
        "clone and background config",
        "custom branch",
        "resume",
    ] {
        let cfg = config(&[("install", install)]);
        let mut r = Repo::new("local", if name == "resume" { &cfg } else { ATM_YAML });
        let observed = r.top.join("observed-head");
        r.set("ATM_TEST_OBSERVED_HEAD", &observed);
        let old = main_sha(&r);
        let remote = remote(&r);
        assert_eq!(r.git(&["rev-parse", "origin/main"]), old);
        let missing = ATM_YAML.replace("delivery: \"\"\n", "");
        let new = match name {
            "config" => &missing,
            "custom branch" | "clone and background config" => &cfg,
            _ => ATM_YAML,
        };
        update(&r, &remote, new, "remote base");
        let latest = r.git(&["-C", &remote, "rev-parse", "main"]);
        assert_eq!(r.git(&["rev-parse", "origin/main"]), old);
        match name {
            "config" => stopped(
                &r,
                &[],
                "config",
                &format!("{latest}:.atm.yaml lacks delivery"),
            ),
            "CI" => {
                r.git(&["remote", "set-url", "origin", GH]);
                r.git(&["config", "atm.test-origin", GH]);
                r.git(&["config", "atm.test-fetch", &remote]);
                gh_issue(
                    &mut r,
                    r#"[{"workflowName":"Go","conclusion":"failure"}]"#,
                    false,
                );
                stopped(&r, &[], "base green", &latest);
                contains(&read(r.tmp.join("args")), &[&format!("--commit {latest} ")]);
            }
            _ => {
                let path = r.issue(ISSUE);
                let mut a = vec![path.as_str()];
                if name == "custom branch" {
                    r.git(&["-C", &remote, "branch", "release", &latest]);
                    a = vec!["--base-ref", "release", &path];
                }
                if name == "resume" {
                    saved(&r, &old, &path, &[]);
                    a = vec!["--resume", "failed-1"]
                }
                let end = finished(&r, &a);
                assert_eq!(end["failed_node"], "clone");
                contains(text(&end["reason"]), &["37"]);
                assert_eq!(
                    read(observed).trim(),
                    if name == "resume" { &old } else { &latest }
                );
            }
        }
        assert_eq!(main_sha(&r), old);
    }
    for resume in [false, true] {
        let r = Repo::new("local", ATM_YAML);
        r.git(&[
            "remote",
            "set-url",
            "origin",
            r.tmp.join("missing-remote").to_str().unwrap(),
        ]);
        if resume {
            saved(&r, &main_sha(&r), "7", &[]);
            refused(
                &r,
                &["--resume", "failed-1"],
                "preflight: config: git fetch",
                1,
            )
        } else {
            stopped(&r, &[], "config", "git ls-remote");
            refused(
                &r,
                &[&r.issue(ISSUE)],
                "preflight: config: git ls-remote",
                0,
            )
        }
    }
}
#[test]
fn test_preflight() {
    configuration();
    green();
    resources();
    let r = Repo::new(
        "local",
        &config(&[("delivery", "no-such-delivery --now && true")]),
    );
    stopped(&r, &[], "delivery", "\"no-such-delivery\"");
    help(
        &r,
        &[
            "\n  config ",
            "\n  base green ",
            "\n  worker files ",
            "\n  delivery ",
        ],
    );
    fetched();
    shell_words();
}
#[test]
fn test_preflight_ends_a_git_that_never_answers() {
    for (op, installed, args) in [
        ("ls-remote", "2s", vec![]),
        ("fetch", "2s", vec![]),
        ("fetch", "2s", vec!["--base-ref", "main"]),
        ("fetch", "1h", vec!["--set", "limits.helper_timeout=2s"]),
    ] {
        let mut r = Repo::new("local", ATM_YAML);
        write(
            r.tmp.join("prefix/share/atm/defaults.yaml"),
            format!("limits:\n  helper_timeout: {installed}\n"),
        );
        remote(&r);
        let pids = r.tmp.join("pids");
        r.set("ATM_TEST_PIDS", &pids);
        r.set("ATM_TEST_HANG", op);
        r.set("ATM_TEST_GIT", r.tools.join("answering-git"));
        fs::rename(r.tools.join("git"), r.tools.join("answering-git")).unwrap();
        r.script(
            "git",
            r#"if [ "$1" = "$ATM_TEST_HANG" ]; then echo $$ >> "$ATM_TEST_PIDS"; fi
ATM_TEST_OP=$1 exec "$ATM_TEST_GIT" "$@""#,
        );
        // The remote's side of the real git: it takes the call and says nothing.
        let silent = r.script(
            "silent-remote",
            r#"if [ "$ATM_TEST_OP" = "$ATM_TEST_HANG" ]; then
    echo $$ >> "$ATM_TEST_PIDS"
    exec tail -f /dev/null
fi
exec git-upload-pack "$@""#,
        );
        r.git(&[
            "config",
            "remote.origin.uploadpack",
            silent.to_str().unwrap(),
        ]);
        let issue = r.issue(ISSUE);
        let child = r
            .cmd(&[&["run"][..], &args, &[&issue]].concat())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let waiter = thread::spawn(move || tx.send(child.wait_with_output().unwrap()));
        let out = rx.recv_timeout(Duration::from_secs(20));
        let left = read(&pids)
            .lines()
            .map(|l| l.parse::<i32>().unwrap())
            .collect::<Vec<_>>();
        if out.is_err() {
            for pid in &left {
                unsafe { libc::kill(*pid, libc::SIGKILL) };
            }
        }
        waiter.join().unwrap().unwrap();
        assert_eq!(left.len(), 2, "git {op} and its remote: {left:?}");
        let out = out.unwrap_or_else(|_| panic!("atm run waits without end for git {op}"));
        assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
        contains(
            &stderr(&out),
            &[
                &format!("atm: preflight: config: git {op} "),
                "timed out after 2.0 s (limits.helper_timeout)",
            ],
        );
        for pid in left {
            until("git to die", || unsafe { libc::kill(pid, 0) != 0 });
        }
        assert!(!r.top.join(".atm").exists());
    }
    let r = Repo::new("local", ATM_YAML);
    let defaults = r.tmp.join("prefix/share/atm/defaults.yaml");
    write(&defaults, "limits:\n  helper_timeout: -1s\n");
    stopped(
        &r,
        &[],
        "config",
        "defaults.yaml: limits.helper_timeout must be nonnegative",
    );
}
