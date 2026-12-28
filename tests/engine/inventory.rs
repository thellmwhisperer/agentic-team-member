use super::*;

fn with_tests(cfg: &str, origin: &str, body: &str) -> Repo {
    let r = Repo::new(
        origin,
        &cfg.replace(r#""**/*_test.sh""#, r#""**/*_test.sh", "**/*_test.go""#),
    );
    write(r.top.join("b_test.go"), body);
    r.git(&["add", "b_test.go"]);
    r.git(&["commit", "--amend", "--no-edit", "-q"]);
    r
}
fn check_reason(rep: &V, why: &str) {
    assert_eq!(rep["failed_node"], "checks", "{rep}");
    contains(text(&rep["reason"]), &[why])
}
fn change(body: &str, work: &str, issue: &str, why: &str) {
    let mut r = with_tests(ATM_YAML, ORIGIN, body);
    r.set("FAKE_AGENT_WORK", format!("{FIX_WORK}; {work}"));
    followed(&r, &[&r.issue(issue)], i32::from(!why.is_empty()));
    assert_eq!(
        r.last()["outcome"],
        if why.is_empty() { "passed" } else { "failed" }
    );
    let rep = last_report(&r);
    if !why.is_empty() {
        check_reason(&rep, why)
    }
}
#[test]
fn test_run_test_inventory_ignores_non_subtest_calls() {
    let d = data("inventory");
    let body = text(&d["tests"]);
    change(
        body,
        "sed '/ordinary call/d' b_test.go > b && mv b b_test.go",
        ISSUE,
        "",
    );
    change(
        body,
        "sed '/t.Run/d' b_test.go > b && mv b b_test.go",
        ISSUE,
        "the test file b_test.go loses tests: 2 before, 1 after",
    )
}
#[test]
fn test_run_fails_checks_when_a_test_file_loses_tests() {
    let cases = data("lost_tests");
    assert_eq!(list(&cases).len(), 22);
    for c in list(&cases) {
        let mut issue = text(&c["issue"]).to_string();
        if !issue.starts_with("# Retry") {
            issue.insert_str(0, "# Retry\nType: fix\n")
        }
        let body = text(&c["base"]);
        change(
            if body.is_empty() {
                "package b\n\nfunc TestB(t *testing.T) {\n\tt.Run(\"first case\", func(t *testing.T) {})\n\tt.Run(\"second case\", func(t *testing.T) {})\n}\n"
            } else {
                body
            },
            text(&c["work"]),
            &issue,
            text(&c["why"]),
        );
    }
}
#[test]
fn test_run_follows_tests_moved_between_files() {
    for c in list(&data("test_moves")) {
        let mut r = with_tests(ATM_YAML, ORIGIN, text(&c["base"]));
        base(&r, &c["files"]);
        r.set(
            "FAKE_AGENT_WORK",
            format!("{FIX_WORK}; {}", text(&c["work"])),
        );
        let why = text(&c["why"]);
        followed(&r, &[&r.issue(ISSUE)], i32::from(!why.is_empty()));
        assert_eq!(
            r.last()["outcome"],
            if why.is_empty() { "passed" } else { "failed" },
            "{}",
            text(&c["name"])
        );
        if !why.is_empty() {
            check_reason(&last_report(&r), why)
        }
    }
}
#[test]
fn test_run_moved_subtests_keep_their_full_names() {
    let subtests = "package b\nfunc TestB(t *testing.T) {}\nfunc TestA(t *testing.T) {\n\tt.Run(\"\", func(t *testing.T) {})\n\tt.Run(`raw`, func(t *testing.T) {})\n\tt.Run(\"twice\", func(t *testing.T) {})\n\tt.Run(\"twice\", func(t *testing.T) {})\n}\n";
    let moved = "{ echo 'package b'; sed '1,2d' b_test.go; } > c_test.go; sed '3,$d' b_test.go > b; mv b b_test.go";
    change(subtests, moved, ISSUE, "");
    change(
        subtests,
        &format!(
            "{moved}; sed 's/\"twice\"/\"once\"/' c_test.go | sed '6s/once/twice/' > b; mv b c_test.go"
        ),
        ISSUE,
        "the test file b_test.go loses tests: 6 before, 1 after",
    );
    for (body, work) in [
        // A subtest under another test.
        (
            "package b\nfunc TestA(t *testing.T) { t.Run(\"case\", func(t *testing.T) {}) }\nfunc TestB(t *testing.T) {}\n",
            "printf 'package b\nfunc TestA(t *testing.T) {}\n' > b_test.go; printf 'package b\nfunc TestB(t *testing.T) { t.Run(\"case\", func(t *testing.T) {}) }\n' > c_test.go",
        ),
        // A helper's subtest with the name of a deleted function.
        (
            "package b\nfunc TestA(t *testing.T) {}\nfunc TestB(t *testing.T) {}\nfunc TestC(t *testing.T) {}\n",
            "printf 'package b\nfunc TestB(t *testing.T) {}\n' > b_test.go; printf 'package b\nfunc TestC(t *testing.T) {}\nfunc helper(t *testing.T) { t.Run(\"TestA\", func(t *testing.T) {}) }\n' > c_test.go",
        ),
        // A subtest under a computed name.
        (
            "package b\nfunc TestA(t *testing.T) {}\nfunc TestB(t *testing.T) { t.Run(\"/x\", func(t *testing.T) {}) }\n",
            "printf 'package b\nfunc TestA(t *testing.T) {}\n' > b_test.go; printf 'package b\nfunc TestB(t *testing.T) { t.Run(name, func(t *testing.T) { t.Run(\"x\", func(t *testing.T) {}) }) }\n' > c_test.go",
        ),
    ] {
        change(
            body,
            work,
            ISSUE,
            "the test file b_test.go loses tests: 3 before, 1 after",
        )
    }
}
#[test]
fn test_run_moved_test_and_a_named_removal_still_stop() {
    change(
        "package b\nfunc TestA(t *testing.T) {}\nfunc TestB(t *testing.T) {}\nfunc TestC(t *testing.T) {}\n",
        "printf 'package b\nfunc TestC(t *testing.T) {}\n' > b_test.go; printf 'package b\nfunc TestB(t *testing.T) {}\n' > c_test.go",
        "# Retry\nType: fix\nRemove TestA.\n",
        "the test file b_test.go loses tests: 2 before, 1 after",
    )
}
fn delivery_question(r: &Repo) -> (PathBuf, String) {
    question(
        r,
        &["run", "--follow", &r.issue(ISSUE)],
        "delivery-finding",
        4,
    )
}
fn original(rep: &V, base: &str) {
    assert_eq!(list(&rep["units"]).len(), 1);
    assert_eq!(rep["units"][0]["base"], base)
}
fn resume(r: &Repo, id: &str, code: i32) -> V {
    followed(r, &["--resume", id], code);
    assert_eq!(
        r.last()["outcome"],
        if code == 0 { "passed" } else { "failed" }
    );
    last_report(r)
}
#[test]
fn test_run_lost_tests_after_delivery_commit_and_resume() {
    let mut r = with_tests(
        &config(&[(
            "delivery",
            "rm b_test.go; git add -A; git commit -qm removed; echo delivery-finding; exit 1",
        )]),
        "local",
        "package b\nfunc TestKept(t *testing.T) {}\n",
    );
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let base = r.git(&["rev-parse", "HEAD"]);
    let (clone, id) = delivery_question(&r);
    assert_ne!(
        r.git(&["-C", clone.to_str().unwrap(), "rev-parse", "HEAD"]),
        base
    );
    answer(&r, &id, "fix", 1);
    let why = "the test file b_test.go loses tests: 1 before, 0 after";
    check_reason(&r.report(&id), why);
    answer(&r, &id, "stop", 1);
    let rep = resume(&r, &id, 1);
    check_reason(&rep, why);
    original(&rep, &base)
}
fn cuts(files: &[&str]) -> String {
    let findings=files.iter().enumerate().map(|(i,f)|format!(r#"{{"file": "{f}", "family": "speculative_feature", "finding": "cut {f}", "issue_sentence": "{}"}}"#,if i==0{"Retry once."}else{""})).collect::<Vec<_>>().join(", ");
    format!(r#"{{"findings": [{findings}], "summary": "s"}}"#)
}
#[test]
fn test_run_helper_cut_after_rename_preserves_test_requirement() {
    for erase in [false, true] {
        let mut r = with_tests(
            &config(&[(
                "delivery",
                "test -f repaired || { echo delivery-finding; exit 1; }",
            )]),
            "local",
            &format!(
                "package b\nimport \"testing\"\nfunc TestB(t *testing.T) {{\n{}}}\nfunc helper() {{\n{}}}\n",
                "t.Run(\"case\", func(t *testing.T) {})\n".repeat(3),
                "println(\"large helper implementation\")\n".repeat(80)
            ),
        );
        let repair = if erase {
            "touch repaired; printf 'package b\\n' > moved_test.go"
        } else {
            "touch repaired"
        };
        r.set("FAKE_AGENT_WORK",format!("if test -f first-turn; then {repair}; else {FIX_WORK}; mv b_test.go moved_test.go; touch first-turn; fi"));
        r.set(
            "FAKE_PONYTAIL_WORK",
            "sed '/^func helper/,$d' moved_test.go > b; mv b moved_test.go",
        );
        r.set("FAKE_PONYTAIL_REPORT", cuts(&["moved_test.go"]));
        let base = r.git(&["rev-parse", "HEAD"]);
        let (clone, id) = delivery_question(&r);
        assert_eq!(
            r.git(&[
                "-C",
                clone.to_str().unwrap(),
                "diff",
                "--name-status",
                "-M",
                &base,
                "HEAD",
                "--",
                "*_test.go"
            ]),
            "D\tb_test.go\nA\tmoved_test.go"
        );
        assert_eq!(node(&r.report(&id), "ponytail")["kept"], true);
        answer(&r, &id, "fix", erase.into());
        if erase {
            let validate = |rep: &V| {
                original(rep, &base);
                check_reason(rep, "b_test.go loses tests: 4 before, 0 after")
            };
            validate(&r.report(&id));
            answer(&r, &id, "stop", 1);
            validate(&resume(&r, &id, 1))
        }
    }
}
#[test]
fn test_run_accepted_test_cuts_survive_repair_and_resume() {
    let cases = data("accepted_test_cuts");
    assert_eq!(list(&cases).len(), 12);
    for c in list(&cases) {
        let initial = text(&c["initial"]);
        let repair = text(&c["repair"]);
        let mut cut = text(&c["cut"]);
        let why = text(&c["why"]);
        let again = c["resume"] == true;
        if cut.is_empty() {
            cut = "sed '/cut me/d' b_test.go > b; mv b b_test.go"
        }
        let delivery = format!(
            "if test -f repaired && test -f repeat-cut; then rm repeat-cut; echo delivery-finding; exit 1; fi; test -f repaired || {{ {}echo delivery-finding; exit 1; }}; for f in $(git ls-files \"*_test.go\"); do cat \"$f\"; done > \"$ATM_TEST_DELIVERED\"",
            text(&c["delivery"])
        );
        let mut r = with_tests(
            &config(&[
                (
                    "typecheck",
                    r#"test ! -f repaired || test -f "$ATM_TEST_READY" || { echo repair-lint; exit 1; }"#,
                ),
                ("delivery", &delivery),
            ]),
            "local",
            text(&data("inventory")["accepted"]),
        );
        base(&r, &c["files"]);
        let ready = r.tmp.join("ready");
        let delivered = r.tmp.join("delivered");
        r.set("ATM_TEST_READY", &ready);
        r.set("ATM_TEST_DELIVERED", &delivered);
        r.set("FAKE_AGENT_WORK",format!("if test -f first-turn; then test ! -e .claude/skills/ponytail-review || exit 1; touch repaired; {repair}\nelse {FIX_WORK}; touch first-turn; echo '// worker' >> b_test.go; {initial}\nfi"));
        r.set("FAKE_PONYTAIL_WORK",format!("if test ! -f repaired; then {cut}; elif test -f repeat-cut; then sed '/TestRestored/d' b_test.go > b; mv b b_test.go; fi"));
        r.set(
            "FAKE_PONYTAIL_REPORT",
            cuts(&[if repair.starts_with("mv b_test.go") {
                "a.txt"
            } else if initial.contains("mv b_test.go") {
                "moved_test.go"
            } else {
                "b_test.go"
            }]),
        );
        let base = r.git(&["rev-parse", "HEAD"]);
        if !again {
            write(&ready, "ready")
        }
        let (_, id) = delivery_question(&r);
        assert_eq!(node(&r.report(&id), "ponytail")["kept"], true);
        if initial == "touch repeat-cut" {
            answer(&r, &id, "fix", 4)
        }
        answer(&r, &id, "fix", (again || !why.is_empty()).into());
        let mut rep = r.report(&id);
        if again {
            check_reason(&rep, if why.is_empty() { "repair-lint" } else { why });
            answer(&r, &id, "stop", 1);
            write(&ready, "ready");
            rep = resume(&r, &id, (!why.is_empty()).into())
        }
        original(&rep, &base);
        if why.is_empty() {
            assert!(text(&rep["failed_node"]).is_empty());
            assert!(!read(delivered).contains("cut me") || cut.contains("TestExtra"))
        } else {
            check_reason(&rep, &format!("b_test.go loses tests: {why}"))
        }
    }
}

#[test]
fn test_run_signs_slopslint_on_darwin() {
    let d = data("inventory");
    let mut r = Repo::new(
        ORIGIN,
        &config(&[("lint", r#"bash "$ATM_TEST_SLOPSLINT_FIXTURES/check""#)]),
    );
    let fixtures = r.tmp.join("fixtures");
    r.set("ATM_TEST_SLOPSLINT_FIXTURES", &fixtures);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    write(fixtures.join("slopslint.sh"), read("scripts/slopslint.sh"));
    write(fixtures.join("check"), text(&data("constants")["slop"]));
    for k in ["asset", "uname", "curl", "codesign"] {
        let p = fixtures.join(k);
        write(&p, text(&d[k]));
        chmod(&p, 0o700)
    }
    followed(&r, &[&r.issue(ISSUE)], 0);
    assert_eq!(r.last()["outcome"], "passed")
}
#[test]
fn test_run_allows_deleted_or_shorter_base_tests() {
    let d = data("inventory");
    for (keep, fail) in [(false, false), (true, false), (false, true)] {
        let mut r = Repo::new(
            ORIGIN,
            &config(&[
                (
                    "test",
                    &format!(
                        "test ! -f \"$ATM_TEST_SUITE_FAILS\" && {}",
                        text(&d["suite"])
                    ),
                ),
                ("delivery", r#"ls > "$ATM_TEST_OUT""#),
            ]),
        );
        let out = r.tmp.join("delivered");
        let fails = r.tmp.join("fails");
        r.set("ATM_TEST_OUT", &out);
        r.set("ATM_TEST_SUITE_FAILS", &fails);
        r.set(
            "FAKE_AGENT_WORK",
            format!(
                "echo fixed > a.txt; {} a_test.sh{}",
                if keep { ": >" } else { "rm" },
                text(&d["report"])
            ),
        );
        if fail {
            write(fails, "")
        }
        followed(
            &r,
            &[&r.issue("# Retry\nType: feature\nRetry once.\n")],
            fail.into(),
        );
        if fail {
            assert_eq!(r.last()["outcome"], "failed");
            let rep = last_report(&r);
            assert_eq!(rep["failed_node"], "checks");
            assert!(text(&rep["reason"]).starts_with("test: "));
            assert!(!out.exists())
        } else {
            assert_eq!(r.last()["outcome"], "passed");
            let files = read(out);
            let files = files.split_whitespace().collect::<Vec<_>>();
            assert!(files.contains(&"regression_test.sh"));
            assert_eq!(files.contains(&"a_test.sh"), keep)
        }
    }
}
fn rejection(n: &V, path: &str, why: &str) {
    let files = n["rejected_files"].as_array().unwrap();
    assert_eq!(files.len(), usize::from(!path.is_empty()));
    if !path.is_empty() {
        assert_eq!(files[0]["path"], path);
        contains(text(&files[0]["reason"]), &[why])
    }
}
#[test]
fn test_run_ponytail_allows_deleted_or_shorter_tests() {
    let d = data("inventory");
    for (action, expected) in [
        ("rm redundant_test.sh", "deleted\n"),
        ("echo true > redundant_test.sh", "true\n"),
    ] {
        for mode in ["passing checks", "failing suite", "changed proof"] {
            let fails = mode == "failing suite";
            let proof = mode == "changed proof";
            let test = format!(
                "{}{}",
                if fails {
                    "grep -q required redundant_test.sh && "
                } else {
                    ""
                },
                text(&d["suite"])
            );
            let mut r = Repo::new(
                ORIGIN,
                &config(&[
                    ("test", &test),
                    (
                        "delivery",
                        r#"{ if git cat-file -e HEAD:redundant_test.sh 2>/dev/null; then git show HEAD:redundant_test.sh; else echo deleted; fi; git show HEAD:a_test.sh; git log -1 --format=%s; } > "$ATM_TEST_OUT"; if [ -d .slop/tombstones ]; then cat .slop/tombstones/*.yml > "$ATM_TEST_OUT.tombstone"; bash "$ATM_TEST_SLOPSLINT" tombstone check --repo-root "$PWD"; fi"#,
                    ),
                ]),
            );
            let out = r.tmp.join("delivered");
            r.set("ATM_TEST_OUT", &out);
            r.set("ATM_TEST_CUT_DRIVER", env!("CARGO_BIN_EXE_atm-direct"));
            let checker = r.script(
                "slopslint",
                r#"exec "$ATM_TEST_CUT_DRIVER" @cuts lint "$@""#,
            );
            r.set("ATM_TEST_SLOPSLINT", checker);
            r.set(
                "FAKE_AGENT_WORK",
                format!("{FIX_WORK}; echo true >> redundant_test.sh"),
            );
            r.set(
                "FAKE_PONYTAIL_WORK",
                format!(
                    "{action}{}",
                    if proof { "; echo true > a_test.sh" } else { "" }
                ),
            );
            r.set("FAKE_PONYTAIL_REPORT", cuts(&["redundant_test.sh"]));
            write(r.top.join("redundant_test.sh"), "true\ntrue # required\n");
            r.git(&["add", "redundant_test.sh"]);
            r.git(&["commit", "--amend", "--no-edit", "-q"]);
            real_pony(&r);
            let rep = passed_report(&r);
            let n = node(&rep, "ponytail");
            assert_eq!(n["kept"], !fails);
            let redundant = "true\ntrue # required\ntrue\n";
            let proven = "grep -q fixed a.txt && ! grep -q broken a.txt\n";
            if fails {
                rejection(n, "redundant_test.sh", "test: ");
                assert_eq!(
                    read(out),
                    format!("{redundant}{proven}chore: Retry on timeout\n")
                );
                continue;
            }
            if proof {
                rejection(
                    n,
                    "a_test.sh",
                    "unit 1: test a_test.sh changed since it was recorded",
                )
            } else {
                rejection(n, "", "")
            }
            assert_eq!(read(&out), format!("{expected}{proven}ponytail: 1 cuts\n"));
            let tomb: V = serde_yaml::from_str(&read(out.with_extension("tombstone"))).unwrap();
            let mut example = "cut redundant_test.sh\nissue_sentence: Retry once.".to_string();
            let mut artifact = "redundant_test.sh".to_string();
            if expected == "deleted\n" {
                example += &format!("\nDeleted redundant_test.sh:\n{redundant}");
                artifact = format!(".slop/tombstones/{}.yml", text(&tomb["id"]))
            }
            let ev = list(&tomb["incident"]["evidence"]);
            assert_eq!(ev.len(), 1);
            assert_eq!(ev[0]["example"], example);
            assert_eq!(ev[0]["artifact"], artifact);
            assert_eq!(tomb["match"]["artifact"], artifact)
        }
    }
}
#[test]
fn test_run_ponytail_backtracks_a_deleted_test() {
    let d = data("inventory");
    let mut r = Repo::new(
        ORIGIN,
        &config(&[
            ("test", text(&d["suite"])),
            (
                "lint",
                r#"{ if test -e a_redundant_test.sh; then printf "present "; else printf "absent "; fi; head -n 1 z.txt; } >> "$ATM_TEST_TRACE"; ! grep -q broken z.txt || { echo "a line is broken"; exit 1; }"#,
            ),
            (
                "delivery",
                r#"test ! -e a_redundant_test.sh && { cat z.txt; git show HEAD:z.txt; git log -1 --format=%s; git diff --name-status HEAD~1 HEAD -- a_redundant_test.sh z.txt; } > "$ATM_TEST_OUT""#,
            ),
        ]),
    );
    let out = r.tmp.join("delivered");
    let trace = r.tmp.join("checks");
    r.set("ATM_TEST_OUT", &out);
    r.set("ATM_TEST_TRACE", &trace);
    r.set(
        "FAKE_AGENT_WORK",
        format!("{FIX_WORK}; echo true > a_redundant_test.sh; printf 'good\\nextra\\n' > z.txt"),
    );
    r.set(
        "FAKE_PONYTAIL_WORK",
        "rm a_redundant_test.sh; echo broken > z.txt",
    );
    r.set(
        "FAKE_PONYTAIL_REPORT",
        cuts(&["a_redundant_test.sh", "z.txt"]),
    );
    let rep = passed_report(&r);
    let n = node(&rep, "ponytail");
    assert_eq!(n["kept"], true);
    assert_eq!(node(&rep, "delivery")["result"], "passed");
    rejection(n, "z.txt", "a line is broken");
    assert_eq!(
        read(out),
        "good\nextra\ngood\nextra\nponytail: 1 cuts\nD\ta_redundant_test.sh\n"
    );
    assert_eq!(
        read(trace),
        "present good\nabsent broken\npresent good\npresent broken\nabsent good\n"
    )
}

fn passed_report(r: &Repo) -> V {
    followed(r, &[&r.issue(ISSUE)], 0);
    assert_eq!(r.last()["outcome"], "passed");
    last_report(r)
}
