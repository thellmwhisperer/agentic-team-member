use super::*;
use std::os::unix::fs::PermissionsExt;
const CLIENT: &str = "https://example.com/client/project.git";
fn machine_repo(r: &Repo, key: &str, config: &str) {
    machine(
        r,
        &format!(
            "harness: claude\nrepository_overrides:\n  {key}:\n    {}\n",
            config.trim().replace('\n', "\n    ")
        ),
    )
}
#[test]
fn test_machine_repo_config_runs_without_committed_config() {
    for committed in [false, true] {
        let r = Repo::new(CLIENT, if committed { ATM_YAML } else { "" });
        let mut cfg = config(ATM_YAML, "install", "printf installed > installed");
        cfg = config(&cfg, "test", "sh a_test.sh && test -f installed");
        cfg = config(&cfg, "typecheck", "test -f installed");
        cfg = config(&cfg, "lint", "test -f installed");
        cfg += "harness: codex\nmodel: machine-repo-model\neffort: high\ne2e: test -f installed\ncompile: test ! -e .atm.yaml\nagent_timeout: 1\ncheck_timeout: 1\n";
        machine_repo(
            &r,
            "client/project",
            if committed {
                "invalid_override_key: ignored\n"
            } else {
                &cfg
            },
        );
        contains(&stdout(&r.run(&["doctor"], 0)), "ok .atm.yaml");
        let out = r.run(&["run", "--follow", &r.issue(ISSUE)], 0);
        let rep = r.report("issue-1");
        assert_eq!(rep["failed_node"], "");
        for step in ["clone", "checks"] {
            assert_eq!(node(&rep, step)["result"], "passed")
        }
        if !committed {
            let mut names = vec![];
            for c in arr(&rep["commands"]) {
                assert_eq!(c["result"], "passed");
                names.push(s(&c["name"]));
            }
            assert_eq!(names.join(" "), "install install test e2e typecheck lint");
            assert_eq!(rep["agent"]["harness"], "codex");
            assert_eq!(rep["agent"]["model"], "machine-repo-model");
            assert_eq!(rep["agent"]["effort"], "high");
            assert!(!stderr(&out).contains("working tree's .atm.yaml differs"));
            assert!(!r.top.join(".atm.yaml").exists());
        }
    }
}
#[test]
fn test_machine_repo_config_rejects_missing_or_invalid_entries() {
    let unknown = format!("{ATM_YAML}unknown: true\n");
    for (origin, key, cfg, want) in [
        (CLIENT, "client/another", ATM_YAML, "config incomplete"),
        ("local", "client/project", ATM_YAML, "config incomplete"),
        (
            "git@example.com:client/project.git",
            "client/project",
            &unknown,
            "unknown",
        ),
        (
            "ssh://git@example.com/client/project.git/",
            "client/project",
            "test: true\n",
            "config incomplete",
        ),
    ] {
        let r = Repo::new(origin, "");
        machine_repo(&r, key, cfg);
        stopped(&r, "config", want);
    }
}
#[test]
fn test_set_flag_overrides_the_policy_for_one_run() {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}ponytail: false\nsandbox: {{write_allowed: [clone, scratch]}}\n"),
    );
    let defaults = install::sandbox(&mut r);
    let file = r.tmp.join("worker-output");
    let command = format!("printf outside > {file:?}");
    r.set("FAKE_AGENT_WORK", format!("{command} && {FIX_WORK}"));
    r.set("FAKE_AGENT_STREAM",format!("{}\n",json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":command}}]}})));
    let set = "sandbox.write_allowed=any";
    followed(&r, &["--set", set, &r.issue(ISSUE)], 0);
    let rep = r.report(&last(&r, "passed"));
    assert_eq!(node(&rep, "agent")["result"], "passed");
    assert_eq!(
        node(&rep, "agent")["reason"],
        format!("sandbox.write_allowed: any, from --set {set}")
    );
    assert_eq!(read(&file), "outside");
    let label = ask(
        &r,
        &[&r.issue(ISSUE)],
        "the agent reached outside its clone",
        1,
    );
    let rep = r.report(&label);
    assert_eq!(rep["failed_node"], "agent");
    assert_eq!(node(&rep, "agent")["result"], "failed");
    answer(&r, &label, "stop", 1);
    assert!(s(&node(&rep, "agent")["reason"]).ends_with(":.atm.yaml"));
    for (set,want) in [("sandbox.read_allowed=any",format!("--set sandbox.read_allowed: {} has no key sandbox.read_allowed",defaults.display())),("sandbox.write_allowed=anywhere","--set sandbox.write_allowed=anywhere: sandbox.write_allowed: want any or [clone, scratch]".into())]{
        let mut other=Repo::new("local",ATM_YAML);
        other.bin=r.bin.clone();
        let out=other.run(&["run","--follow","--set",set,&other.issue(ISSUE)],2);
        contains(&stderr(&out),&want);
        assert!(other.runs().is_empty());
        assert_eq!(fs::read_dir(other.top.join(".atm/clones")).into_iter().flatten().count(),0);
    }
}
#[test]
fn test_set_changes_only_the_key_it_names() {
    let mut base = Repo::atm();
    let defaults = install::sandbox(&mut base);
    let initial = read(&defaults);
    let ran = base.tmp.join("ran");
    let command = format!("touch {}", ran.display());
    let area = |key: &str| {
        format!(
            "--set {key}: {key} is an area of {}: set one of its keys",
            defaults.display()
        )
    };
    let project = "--set delivery: delivery.command is a project key: put it in .atm.yaml";
    let config = format!("{ATM_YAML}ponytail: false\n");
    for (installed, set, want) in [
        (
            None,
            format!("delivery.command={command}"),
            format!(
                "--set delivery.command: {} has no key delivery.command",
                defaults.display()
            ),
        ),
        (None, format!("delivery={command}"), area("delivery")),
        (
            None,
            format!("limits.hang=5m}}, delivery: \"{command}\", decisions: {{flaky_reruns: 1"),
            "--set limits.hang=5m}".into(),
        ),
        (
            None,
            format!("limits.hang=5m\ndelivery: {command}"),
            "--set limits.hang=5m".into(),
        ),
        (
            None,
            format!("delivery={{command: {command}}}"),
            project.into(),
        ),
        (
            None,
            format!("delivery=!command {command}"),
            "--set delivery=!command".into(),
        ),
        (None, "delivery=".into(), area("delivery")),
        (None, "limits".into(), area("limits")),
        (None, "harnesses.pi=[]".into(), area("harnesses.pi")),
        (None, "limits.hang=".into(), "--set limits.hang=".into()),
        (None, "limits.hang".into(), "--set limits.hang".into()),
        (
            Some("delivery: \"\"\n"),
            format!("delivery={command}"),
            area("delivery"),
        ),
        (
            Some("delivery: null\n"),
            format!("delivery={command}"),
            area("delivery"),
        ),
        (
            Some("ponytail: false\n"),
            "ponytail=false".into(),
            area("ponytail"),
        ),
    ] {
        write(&defaults, installed.unwrap_or(&initial));
        let mut r = Repo::new("local", &config);
        r.bin = base.bin.clone();
        r.set("FAKE_AGENT_WORK", FIX_WORK);
        let out = r.run(&["run", "--follow", "--set", &set, &r.issue(ISSUE)], 2);
        contains(&stderr(&out), "atm: preflight: config: ");
        contains(&stderr(&out), &want);
        assert!(!ran.exists(), "{set}");
        assert!(!r.top.join(".atm").exists(), "{set}");
    }
    write(&defaults, &initial);
    let mut r = Repo::new(
        "local",
        &config.replace(
            "delivery: \"\"",
            "delivery: git log -1 --format=%s > \"$ATM_TEST_OUT\"",
        ),
    );
    r.bin = base.bin.clone();
    let subject = r.tmp.join("subject");
    let hooked = r.tmp.join("hooked");
    let hook = r.top.join(".git/hooks/commit-msg");
    write(&hook, format!("#!/bin/sh\ntouch '{}'\n", hooked.display()));
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    r.set("ATM_TEST_OUT", &subject);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let allowed = "sandbox.write_allowed=[clone, scratch]";
    let mut args = vec!["--set", allowed, "--set", "delivery.commit_hooks=run"];
    args.extend(["--set", "delivery.commit_message='set: {title}'"]);
    args.extend(["--set", "limits={hang: 5m}"]);
    let issue = r.issue(ISSUE);
    args.push(&issue);
    followed(&r, &args, 0);
    let rep = r.report(&last(&r, "passed"));
    contains(
        s(&node(&rep, "agent")["reason"]),
        &format!("sandbox.write_allowed: [clone, scratch], from --set {allowed}"),
    );
    assert_eq!(read(subject), "set: Retry on timeout\n");
    assert!(hooked.exists());
}
const ID: &str = "atm <atm@example.com>";
const SECOND: &str = "Second <second@example.com>";
fn commit_line(subject: &str, who: &str) -> String {
    format!("{subject}|{who}|{who}")
}
fn commit_as(who: &str) -> String {
    let (name, email) = who.trim_end_matches('>').split_once(" <").unwrap();
    format!(
        "{FIX_WORK}; GIT_AUTHOR_NAME={name} GIT_AUTHOR_EMAIL={email} GIT_COMMITTER_NAME={name} GIT_COMMITTER_EMAIL={email} git commit -qam 'agent commit'"
    )
}
#[derive(Default)]
struct Delivery<'a> {
    rules: &'a str,
    defaults: &'a str,
    work: String,
    set: Option<(&'a str, &'a str)>,
    localhost: bool,
    branch: &'a str,
    log: Vec<String>,
    hooked: bool,
    refused: &'a str,
    foreign: String,
}
#[test]
fn test_delivery_rules_come_from_config() {
    let mut base = Repo::atm();
    let defaults = install::sandbox(&mut base);
    let initial = read(&defaults);
    let unit = || commit_line("chore: Retry on timeout", ID);
    let check = || commit_line("check-commit", ID);
    let pattern = r"atm/retry-on-timeout-\d{8}-\d{6}";
    for case in [
        Delivery {
            log: vec![unit()],
            ..Default::default()
        },
        Delivery {
            defaults: "delivery:\n  commit_message: 'build: {title}'\n",
            log: vec![commit_line("build: Retry on timeout", ID)],
            ..Default::default()
        },
        Delivery {
            rules: "branch: 'work/{slug40}-at-{time}'\ncommit_message: 'fix: {title}'",
            branch: r"work/retry-on-timeout-at-\d{8}-\d{6}",
            log: vec![commit_line("fix: Retry on timeout", ID)],
            ..Default::default()
        },
        Delivery {
            rules: "commit_hooks: run",
            hooked: true,
            log: vec![unit()],
            ..Default::default()
        },
        Delivery {
            rules: "agent_may_commit: true",
            work: commit_as(ID),
            log: vec![commit_line("agent commit", ID)],
            ..Default::default()
        },
        Delivery {
            rules: "checks_may_commit: true",
            set: Some(("lint", "git commit -q --allow-empty -m check-commit")),
            log: vec![unit(), check()],
            ..Default::default()
        },
        Delivery {
            rules: "checks_may_commit: true",
            set: Some((
                "test",
                r#"git commit -q --allow-empty -m check-commit && { test -e "$(git rev-parse --git-dir)/flaked" || { touch "$(git rev-parse --git-dir)/flaked"; exit 1; }; } && sh a_test.sh"#,
            )),
            log: vec![unit(), check(), check()],
            ..Default::default()
        },
        Delivery {
            rules: "agent_may_commit: true\nallowed_authors: [repository, 'Second <second@example.com>']",
            work: commit_as(SECOND),
            log: vec![commit_line("agent commit", SECOND)],
            ..Default::default()
        },
        Delivery {
            rules: "agent_may_commit: true",
            work: commit_as(SECOND),
            foreign: format!("is by {SECOND}, {SECOND}, not the repository's identity {ID}"),
            ..Default::default()
        },
        Delivery {
            rules: "refuse_localhost_identity: false",
            localhost: true,
            log: vec![commit_line(
                "chore: Retry on timeout",
                "atm <atm@localhost>",
            )],
            ..Default::default()
        },
        Delivery {
            rules: "commit_hooks: maybe",
            refused: "delivery.commit_hooks: want skip or run",
            ..Default::default()
        },
        Delivery {
            defaults: "delivery:\n  command: 'true'\n",
            refused: "delivery.command is a project key: put it in .atm.yaml",
            ..Default::default()
        },
    ] {
        write(
            &defaults,
            if case.defaults.is_empty() {
                &initial
            } else {
                case.defaults
            },
        );
        let got = base.tmp.join("got");
        if got.exists() {
            fs::remove_dir_all(&got).unwrap();
        }
        let script = got.join("deliver.sh");
        write(
            &script,
            r#"git rev-parse --abbrev-ref HEAD > "$ATM_TEST_OUT/branch"
git log --format='%s|%an <%ae>|%cn <%ce>' > "$ATM_TEST_OUT/log"
"#,
        );
        let mut rules = format!("delivery:\n  command: sh {}\n", script.display());
        for line in case.rules.lines() {
            rules += &format!("  {line}\n")
        }
        let mut cfg = ATM_YAML.replace("delivery: \"\"\n", &rules) + "ponytail: false\n";
        if let Some((k, v)) = case.set {
            cfg = config(&cfg, k, v)
        }
        let mut r = Repo::new("local", &cfg);
        r.bin = base.bin.clone();
        if case.localhost {
            r.set("GIT_AUTHOR_EMAIL", "atm@localhost");
            r.set("GIT_COMMITTER_EMAIL", "atm@localhost");
        }
        let hook = r.top.join(".git/hooks/commit-msg");
        write(
            &hook,
            format!("#!/bin/sh\ncp \"$1\" '{}/hooked'\n", got.display()),
        );
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        r.set("ATM_TEST_OUT", &got);
        r.set(
            "FAKE_AGENT_WORK",
            if case.work.is_empty() {
                FIX_WORK
            } else {
                &case.work
            },
        );
        if !case.refused.is_empty() {
            stopped(&r, "config", case.refused);
            continue;
        }
        if !case.foreign.is_empty() {
            let label = ask(&r, &[&r.issue(ISSUE)], &case.foreign, 4);
            let rep = r.report(&label);
            assert_eq!(rep["failed_node"], "delivery");
            contains(s(&rep["reason"]), &case.foreign);
            answer(&r, &label, "stop", 4);
            continue;
        }
        let rep = passed(&r);
        for step in ["checks", "delivery"] {
            assert_eq!(node(&rep, step)["result"], "passed")
        }
        let pattern = if case.branch.is_empty() {
            pattern
        } else {
            case.branch
        };
        let branch = read(got.join("branch"));
        assert!(
            regex::Regex::new(&format!("^{pattern}$"))
                .unwrap()
                .is_match(branch.trim()),
            "{branch}"
        );
        let mut log = case.log;
        log.push(commit_line("init", ID));
        assert_eq!(read(got.join("log")).trim(), log.join("\n"));
        if case.hooked {
            assert_eq!(read(got.join("hooked")), "chore: Retry on timeout\n")
        } else {
            assert!(!got.join("hooked").exists())
        }
    }
    write(defaults, initial);
    let mut r = Repo::new(
        "local",
        &(config(ATM_YAML, "delivery", "no-mistakes attach") + "ponytail: false\n"),
    );
    r.bin = base.bin.clone();
    let called = r.tmp.join("called");
    r.script(
        "no-mistakes",
        &format!("echo \"$@\" > '{}'\n", called.display()),
    );
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    assert_eq!(node(&passed(&r), "delivery")["result"], "passed");
    assert_eq!(read(called), "attach\n");
}

const CHECKS: &str = r#"install: ""
test: sh a_test.sh
typecheck: ""
lint: ""
test_patterns: ["**/*_test.sh", "**/*_test.go"]
docs_patterns: ["**/*.md"]
delivery: ""
ponytail: false
"#;
const TWO_CASES: &str = "package b\n\nfunc TestB(t *testing.T) {\n\tt.Run(\"first case\", func(t *testing.T) {})\n\tt.Run(\"second case\", func(t *testing.T) {})\n}\n";
const RETRY: &str = "Retry once.\n";
fn check_rules_run(
    cfg: &str,
    issue: &str,
    code: i32,
    base: &[(&str, &str)],
    vars: &[(&str, &str)],
) -> V {
    let mut r = Repo::new("https://example.com/owner/repo.git", cfg);
    amend(&r, base);
    for (k, v) in vars {
        r.set(k, v);
    }
    let order = r.tmp.join("order");
    r.set("FAKE_AGENT_ORDER", &order);
    followed(
        &r,
        &[&r.issue(&format!("# Retry\nType: fix\n{issue}"))],
        code,
    );
    let rep = r.report(&last(&r, if code == 0 { "passed" } else { "failed" }));
    if r.env.get("FAKE_AGENT").is_some_and(|a| a == "no-test-file") {
        assert_eq!(read(order).matches('\n').count(), 1);
    }
    rep
}
fn rows(rep: &V) -> String {
    arr(&rep["commands"])
        .iter()
        .map(|c| format!("{}={}", s(&c["name"]), s(&c["result"])))
        .collect::<Vec<_>>()
        .join(" ")
}
fn lint_red() -> String {
    config(CHECKS, "lint", "echo lint-red; exit 1")
}
fn resume_first_red() {
    for (first, order, want, turns) in [
        ("e2e", "e2e, lint", "e2e-red", 1),
        ("lint", "lint, e2e", "", 0),
    ] {
        let cfg = format!(
            "{}e2e: 'echo e2e-red; exit 1'\nchecks: {{order: [{order}], stop_on_first_red: false}}\n",
            lint_red()
        );
        let mut r = Repo::new("local", &cfg);
        let call = r.tmp.join("call");
        r.set("FAKE_AGENT_CALL", &call);
        r.set(
            "FAKE_AGENT_STREAM",
            "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"sess-1\"}\n",
        );
        r.set("FAKE_AGENT_WORK", FIX_WORK);
        let saved = |label: &str| {
            let v: V =
                serde_json::from_str(&read(r.dir(label).join("resume/resume.json"))).unwrap();
            assert_eq!(v["failed_row"], first);
            assert_eq!(s(&v["e2e_output"]), want);
        };
        followed(&r, &[&r.issue(ISSUE)], 1);
        let label = last(&r, "failed");
        saved(&label);
        let rep = r.report(&label);
        assert!(
            s(&rep["reason"]).starts_with(&format!("{first}: ")),
            "{rep}"
        );
        contains(&rows(&rep), "e2e=failed");
        contains(&rows(&rep), "lint=failed");
        let evs = followed(&r, &["--resume", &label], 1);
        assert_eq!(
            evs.iter()
                .filter(|ev| ev["step"] == "agent turn after e2e" && ev["state"] == "started")
                .count(),
            turns
        );
        if first == "e2e" {
            let v: V = serde_json::from_str(&read(call)).unwrap();
            let prompt = s(&v["stdin"]);
            contains(prompt, "\ne2e-red\n");
            assert!(!prompt.contains("lint-red"));
        }
        saved(&last(&r, "failed"));
    }
}
fn ignored_and_coverage() {
    let cfg = config(
        &config(
            CHECKS,
            "install",
            "test -f cache.txt || echo base > cache.txt",
        ),
        "test",
        r#"grep -q worker cache.txt && test -n "$GOCOVERDIR" && sh a_test.sh"#,
    ) + "checks: {restore_ignored_files: false, coverage_env: always}\n";
    let base = [(".gitignore", "cache.txt\n")];
    let rep = check_rules_run(
        &cfg,
        RETRY,
        0,
        &base,
        &[(
            "FAKE_AGENT_WORK",
            &format!("echo worker > cache.txt; {FIX_WORK}"),
        )],
    );
    assert_eq!(node(&rep, "checks")["result"], "passed");
    for (row, cmd, want) in [
        (
            "test",
            r#"test -f repaired && grep -q worker cache.txt && test -n "$GOCOVERDIR" && sh a_test.sh"#,
            "install=passed install=passed test=failed install=passed test=failed install=passed test=passed",
        ),
        (
            "lint",
            "test -f repaired",
            "install=passed install=passed test=passed lint=failed install=passed test=passed lint=passed",
        ),
    ] {
        let work = format!(
            "if test -f first-turn; then touch repaired; else echo worker > cache.txt; {FIX_WORK}; touch first-turn; fi"
        );
        let rep = check_rules_run(
            &config(&cfg, row, cmd),
            RETRY,
            0,
            &base,
            &[("FAKE_AGENT_WORK", &work)],
        );
        assert_eq!(rows(&rep), want);
        assert_eq!(node(&rep, "checks")["result"], "passed");
    }
}
fn preflight() {
    let root = "git@github.com:owner/repo.git";
    let both = "base_green_workflows: [Build, Integration]";
    for (keys, runs, why) in [
        (
            "preflight: [worker_files, delivery, compile]",
            r#"[{"workflowName":"Go","conclusion":"failure"}]"#,
            "",
        ),
        (
            "base_green_workflows: [Go]",
            r#"[{"workflowName":"Docs","conclusion":"failure"},{"workflowName":"Go","conclusion":"success"}]"#,
            "",
        ),
        (
            both,
            r#"[{"workflowName":"Docs","conclusion":"failure"},{"workflowName":"Build","conclusion":"success"},{"workflowName":"Integration","conclusion":"skipped"},{"workflowName":"Build","conclusion":"failure"}]"#,
            "",
        ),
        (
            both,
            r#"[{"workflowName":"Build","conclusion":"success"}]"#,
            "no completed CI run for Integration on ",
        ),
        (
            both,
            r#"[{"workflowName":"Integration","conclusion":"success"}]"#,
            "no completed CI run for Build on ",
        ),
        (
            both,
            r#"[{"workflowName":"Build","conclusion":"success"},{"workflowName":"Integration","conclusion":"failure"}]"#,
            "Integration on ",
        ),
        (
            both,
            r#"[{"workflowName":"Docs","conclusion":"success"}]"#,
            "no completed CI run on ",
        ),
    ] {
        let mut r = Repo::new(root, &format!("{CHECKS}checks: {{{keys}}}\n"));
        r.set("FAKE_GH_OUT", runs);
        if !why.is_empty() {
            stopped(&r, "base green", why);
            continue;
        }
        let label = stdout(&r.run(&["run", &r.issue(ISSUE)], 0));
        r.run(&["attach", label.trim()], 0);
        assert_eq!(r.last()["outcome"], "passed");
    }
    for (name, order, why) in [
        (
            "compile",
            "compile, base_green, worker_files, delivery",
            "compile-red",
        ),
        (
            "delivery",
            "delivery, compile, base_green, worker_files",
            "no-such-delivery",
        ),
        (
            "worker files",
            "worker_files, delivery, compile, base_green",
            "missing-skill.md",
        ),
        (
            "base green",
            "base_green, worker_files, delivery, compile",
            "Go on ",
        ),
    ] {
        let cfg = format!(
            "{}compile: 'echo compile-red; exit 1'\nchecks: {{preflight: [{order}]}}\n",
            config(CHECKS, "delivery", "no-such-delivery")
        );
        let mut r = Repo::new(root, &cfg);
        r.set(
            "FAKE_GH_OUT",
            r#"[{"workflowName":"Go","conclusion":"failure"}]"#,
        );
        let err = stderr(&r.run(
            &[
                "run",
                "--harness-arg",
                "--skill=missing-skill.md",
                &r.issue(ISSUE),
            ],
            2,
        ));
        contains(&err, &format!("atm: preflight: {name}: "));
        contains(&err, why);
        assert!(!r.top.join(".atm").exists());
    }
}
#[test]
fn test_check_rules_come_from_config() {
    let cfg = lint_red()
        + "checks:\n  order: [lint, test]\n  stop_on_first_red: false\n  extra: {spell: echo spelled}\n";
    let rep = check_rules_run(&cfg, RETRY, 1, &[], &[]);
    assert_eq!(rep["failed_node"], "checks");
    assert!(s(&rep["reason"]).starts_with("lint: "));
    let once = "lint=failed test=passed spell=passed";
    assert_eq!(rows(&rep), format!("{once} {once}"));
    resume_first_red();
    let rep = check_rules_run(
        &format!("{CHECKS}checks: {{require_change: false}}\n"),
        RETRY,
        0,
        &[],
        &[("FAKE_AGENT_WORK", ":")],
    );
    assert_eq!(node(&rep, "checks")["result"], "passed");
    assert_eq!(rows(&rep), "test=passed");
    for (keys, issue) in [
        ("guard_test_count: false", RETRY),
        ("test_count_languages: []", RETRY),
        (
            "removal_phrases: [elimina el subtest]",
            "Elimina el subtest `second case`.\n",
        ),
    ] {
        let work = format!("{FIX_WORK}; sed '/second case/d' b_test.go > b && mv b b_test.go");
        let rep = check_rules_run(
            &format!("{CHECKS}checks: {{{keys}}}\n"),
            issue,
            0,
            &[("b_test.go", TWO_CASES)],
            &[("FAKE_AGENT_WORK", &work)],
        );
        assert_eq!(node(&rep, "checks")["result"], "passed");
    }
    let rep = check_rules_run(
        &format!("{CHECKS}checks: {{require_test_file: false}}\n"),
        RETRY,
        0,
        &[],
        &[("FAKE_AGENT", "no-test-file")],
    );
    assert_eq!(node(&rep, "checks")["result"], "passed");
    assert_ne!(node(&rep, "agent")["report"], "missing");
    let keys = "checks: {failure_tail_lines: 5, agent_tail_lines: 5}\n";
    let rep = check_rules_run(
        &(config(CHECKS, "typecheck", "seq 1 10; exit 1") + keys),
        RETRY,
        1,
        &[],
        &[],
    );
    let last = arr(&rep["commands"]).last().unwrap();
    assert_eq!(last["name"], "typecheck");
    assert_eq!(last["tail"], "6\n7\n8\n9\n10");
    let rep = check_rules_run(
        &format!("{CHECKS}{keys}"),
        RETRY,
        1,
        &[],
        &[
            ("FAKE_AGENT", "fail"),
            (
                "FAKE_AGENT_STREAM",
                "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\n",
            ),
        ],
    );
    assert_eq!(s(&node(&rep, "agent")["tail"]).matches('\n').count(), 4);
    ignored_and_coverage();
    preflight();
    for (keys, why) in [
        (
            "order: [spell]",
            r#"checks.order: "spell": want one of [test, e2e, typecheck, lint]"#,
        ),
        (
            "extra: {lint: x}",
            "checks.extra: lint is a command of .atm.yaml",
        ),
        (
            "test_count_languages: [rust]",
            r#"checks.test_count_languages: "rust": want one of [go]"#,
        ),
        (
            "coverage_env: sometimes",
            r#"checks.coverage_env: "sometimes": want one of [e2e, always, never]"#,
        ),
        (
            "preflight: [config]",
            r#"checks.preflight: "config": want one of"#,
        ),
        (
            "failure_tail_lines: -1",
            "checks: failure_tail_lines and agent_tail_lines want 0 or more",
        ),
    ] {
        let r = Repo::new("local", &format!("{CHECKS}checks: {{{keys}}}\n"));
        stopped(&r, "config", why);
    }
    let rep = check_rules_run(CHECKS, RETRY, 0, &[], &[]);
    assert_eq!(node(&rep, "checks")["result"], "passed");
}
