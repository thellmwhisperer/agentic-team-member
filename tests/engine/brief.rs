use super::*;
const BRIEF: &str = r#"install: "true"
test: sh a_test.sh
typecheck: sh -n a_test.sh
lint: ""
test_file: sh {file}
test_patterns: ["**/*_test.sh"]
docs_patterns: ["**/*.md", "docs/**"]
delivery: ""
"#;
fn render(body: &str) -> String {
    let r = Repo::new(ORIGIN, BRIEF);
    let ev = steps(&r.direct("t", &[&r.issue(&format!("# Retry\n{body}\n"))], true));
    assert_eq!(ev[5]["step"], "contract");
    assert_eq!(ev[5]["state"], "passed");
    read(r.dir("t").join("brief.md")).replace("\r\n", "\n")
}
#[test]
fn test_run_writes_the_contract_for_the_task_type() {
    for typ in [
        "",
        "fix",
        "feature",
        "greenfield",
        "refactor",
        "tests",
        "docs",
        "chore",
    ] {
        let mut body = "Retry once on timeout.".to_owned();
        if !typ.is_empty() {
            body += &format!("\n\nType: {typ}");
        }
        let got = render(&body);
        contains(
            got.lines().next().unwrap(),
            &["`AGENTS.md`", "this brief wins"],
        );
        contains(
            &got,
            &[
                "The issue, verbatim:",
                &format!("### Retry\n\n{body}\n"),
                "Implement the issue",
                "`**/*_test.sh`",
                "`**/*.md`, `docs/**`",
                "- Test: the tests of each package",
                "- Typecheck: `sh -n a_test.sh`",
                "- Lint: none",
                "`git commit`, `git push`, `git rebase`, any `gh` command",
                "`sleep` in tests",
                "\"test_file\"",
                "summary, as a note",
                "- Read, search and run only inside this clone; you may also read and write your scratch directory below.\n  Never access the repository around it, the rest of `.atm/runs/` or another clone.",
                "- No network, except the project's package manager installing a dependency.",
            ],
        );
        excludes(
            &got,
            &[
                "`ponytail` skill",
                "CLAUDE.md",
                "Allowed paths",
                "{{",
                "`sh a_test.sh`",
                "follow_ups",
                "FOLLOW-UPS",
                "Task type:",
                "red test",
            ],
        );
    }
}
fn section<'a>(s: &'a str, start: &str, end: &str) -> &'a str {
    s.split_once(start).unwrap().1.split_once(end).unwrap().0
}
#[test]
fn test_brief_forbids_deleting_tests() {
    let got = render("Retry once on timeout.");
    contains(
        section(&got, "## FORBIDDEN\n", "\n## "),
        &[
            "- Deleting or shortening an existing test, subtest or assertion. A test the change invalidates is updated to\n  expect the new behaviour. The only exception is a test the issue names as one to remove.\n",
        ],
    )
}
#[test]
fn test_brief_red_requires_execution() {
    for typ in ["fix", "feature", "greenfield"] {
        let got = render(&format!("Retry once.\n\nType: {typ}"));
        let a = section(&got, "## ACCEPTANCE\n", "\n## VERIFY\n");
        assert_eq!(
            a,
            "1. Implement the issue and cover the changed behaviour with tests.\n2. Then every command in VERIFY passes.\n"
        );
        excludes(
            a,
            &[
                "ATM runs the red test with your source changes reverted to the base commit",
                "1. Write a test",
            ],
        );
    }
}
#[test]
fn test_suite_runs_once() {
    let cfg: V = serde_yaml::from_str(&read(".atm.yaml")).unwrap();
    assert_eq!(cfg["test"], "scripts/test.sh");
    assert!(!cfg["test_file"].is_null());
    let gate: V = serde_yaml::from_str(&read(".no-mistakes.yaml")).unwrap();
    assert!(gate["commands"].get("test").is_none());
    for typ in [
        "",
        "fix",
        "feature",
        "greenfield",
        "refactor",
        "tests",
        "docs",
        "chore",
        "unknown",
    ] {
        let r = Repo::new(
            ORIGIN,
            &config(&[
                ("test", "scripts/test.sh"),
                ("test_file", text(&cfg["test_file"])),
            ]),
        );
        commit(&r, "scripts/test.sh", "#!/bin/sh\nsh a_test.sh\n");
        chmod(r.top.join("scripts/test.sh"), 0o755);
        r.git(&["add", "scripts/test.sh"]);
        r.git(&["commit", "--amend", "-q", "--no-edit"]);
        r.direct(
            "t",
            &[&r.issue(&format!("# Retry\nRetry once.\nType: {typ}"))],
            true,
        );
        let got = read(r.dir("t").join("brief.md"));
        contains(&got, &["- Test: the tests of each package"]);
        excludes(&got, &["scripts/test.sh"])
    }
}
#[test]
fn test_brief_rule_reaches_worker_cli() {
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
    r.follow(
        &[&r.issue("# Retry\nRetry once. Remove obsolete_test.sh.\n\nType: fix\n")],
        0,
    );
    let w = file(r.tmp.join("call.json"));
    let got = text(&w["stdin"]);
    contains(got, &["Remove obsolete_test.sh."]);
    contains(
        section(got, "## FORBIDDEN\n", "\n## REPORT"),
        &[
            "Deleting or shortening an existing test, subtest or assertion",
            "A test the change invalidates is updated to\n  expect the new behaviour",
            "The only exception is a test the issue names as one to remove",
        ],
    );
    let p = file(r.tmp.join("call.json.ponytail"));
    let review = text(&p["stdin"]);
    contains(review, &["You may only cut: delete, shrink"]);
    excludes(review, &["Deleting or shortening an existing test"]);
}
#[test]
fn test_brief_checklist_reaches_worker_cli() {
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
    r.follow(&[&r.issue("# Retry\nRetry once.\n\nType: fix\n")], 0);
    let w = file(r.tmp.join("call.json"));
    let got = text(&w["stdin"]);
    let verify = got.find("\n## VERIFY\n").expect("VERIFY section");
    let check = got.find("\n## BEFORE YOU REPORT\n").expect("checklist");
    let forbidden = got.find("\n## FORBIDDEN\n").expect("FORBIDDEN section");
    assert!(verify < check && check < forbidden, "order in {got}");
    assert_eq!(
        section(got, "## BEFORE YOU REPORT\n", "\n## "),
        "1. For each sentence of the issue that says must, never, only, always, unchanged or keeps, name the test or command that proves it. A sentence with no proof means the work is not done.
2. A test's expected value is written by hand from the issue, never computed by the code, constant or file under test, and never a search in source text. Break each line you changed for a moment: some test must fail.
3. Every input you read or parse rejects with an explicit error what is empty, repeated, `../`, of the wrong type, or a key without `=`; dates are checked at the end of a month and across a clock change. Nothing is ignored silently.
4. When you fix a rule or a bug, search for the same logic in the other paths (another harness, resume, dry run and apply, a twin map or table) and change it too, or say in the summary why not.
5. If you read state, wait (timer, lock, loop) and then act, read the state again after the wait.
6. When you move or rename a file, function or folder, or change a behaviour, search the old name or sentence in the whole clone, docs and config included, and update every hit. A hit in a file under Not touched goes in the summary instead.
7. When you change something other tests pin (a menu, a list of commands, a count, a hash, help text), run those tests and update them, unless they are under Not touched: then report it.
8. After your last edit, and after each fix, run VERIFY again and look for the same mistake in the rest of your diff.
"
    );
    contains(
        section(got, "## FORBIDDEN\n", "\n## REPORT"),
        &[
            "\n- Files the issue lists under Not touched, and flags, helpers, timeouts or test-harness changes the issue does not ask for.\n",
        ],
    );
}
#[test]
fn test_worker_brief_comes_from_installed_file() {
    let mut r = Repo::new("local", ATM_YAML);
    let tmpl = r.tmp.join("prefix/share/atm/brief.md.tmpl");
    write(&tmpl, format!("INSTALLED BRIEF MARKER\n{}", read(&tmpl)));
    let path = r.tmp.join("call.json");
    r.set("FAKE_AGENT_CALL", &path);
    let child = r
        .cmd(&[
            "run",
            "--follow",
            "--skip",
            "ponytail",
            "--skip",
            "delivery",
            &r.issue("# Retry\nRetry once.\n\nType: fix\n"),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    until("valid worker call", || {
        fs::read(&path)
            .ok()
            .is_some_and(|b| serde_json::from_slice::<V>(&b).is_ok())
    });
    assert!(child.wait_with_output().unwrap().status.success());
    contains(
        text(&file(path)["stdin"]),
        &["INSTALLED BRIEF MARKER\n", "Retry once."],
    );
}
