use super::*;
fn repo(cfg: &str, ignore: &str) -> (Repo, PathBuf) {
    let mut r = Repo::new(ORIGIN, cfg);
    commit(&r, ".gitignore", ignore);
    let dir = r.top.join(".atm/clones/stash");
    r.git(&[
        "clone",
        "-q",
        r.top.to_str().unwrap(),
        dir.to_str().unwrap(),
    ]);
    write(dir.join(".git/info/exclude"), "/.atm/\n");
    let ext = r.tmp.join("external");
    fs::create_dir(&ext).unwrap();
    r.set("EXT", ext);
    (r, dir)
}
fn checks(r: &Repo, args: &[&str], want: &str) {
    let o = r.direct_cmd("@checks", args).output().unwrap();
    assert_eq!(
        o.status.success(),
        want.is_empty(),
        "{args:?}: {} {}",
        stderr(&o),
        stdout(&o)
    );
    contains(&stderr(&o), &[want])
}
#[test]
fn test_checks_restores_its_stash() {
    let (mut r, dir) = repo(
        &config(&[(
            "test",
            r#"while [ ! -f "$ATM_TEST_READY" ]; do sleep 0.01; done; test ! -e .atm"#,
        )]),
        "",
    );
    let ready = r.dir("t").join("continue-checks");
    r.set("ATM_TEST_READY", &ready);
    let artifact = dir.join(".atm/follow-ups/1/artifact.txt");
    write(&artifact, "follow-up\n");
    let mut child = r
        .direct_cmd("@checks", &["", "", "", "", ""])
        .env("ATM_TEST_NOTIFY_CHECKS", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Go starts waitForChecksStashHidden after preparing the clone and
    // config. Keep the helper startup and git snapshot outside that window.
    let entered = r.dir("t").join("enter-checks");
    let startup = Instant::now();
    while !entered.exists() && startup.elapsed() < Duration::from_secs(90) {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let start = Instant::now();
    while dir.join(".atm").exists() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(1));
    }
    let hidden = !dir.join(".atm").exists();
    let stash = r.dir("t").join("checks-atm").exists();
    write(ready, "");
    let o = child.wait_with_output().unwrap();
    assert!(entered.exists(), "Checks did not start: {}", stderr(&o));
    assert!(hidden, "Checks did not hide .atm: {}", stderr(&o));
    assert!(stash, "Checks stash missing");
    assert!(o.status.success(), "{} {}", stderr(&o), stdout(&o));
    assert_eq!(read(artifact), "follow-up\n")
}
#[test]
fn test_missing_report_keeps_available_proofs() {
    for (_typ, file, content, suite, want) in [
        ("refactor", "a_test.sh", "echo changed\n", "", ""),
        ("refactor", "a.txt", "changed\n", "false", "test:"),
        ("tests", "a.txt", "changed\n", "", ""),
        ("docs", "a.txt", "changed\n", "", ""),
        ("fix", "", "", "", "no change to prove"),
        ("tests", "", "", "", "no change to prove"),
    ] {
        let (r, _) = repo(
            &config(&[(
                "test",
                if suite.is_empty() {
                    "sh a_test.sh"
                } else {
                    suite
                },
            )]),
            "",
        );
        let line = if file.is_empty() {
            String::new()
        } else {
            format!("printf '%s' '{content}' > {file}")
        };
        checks(&r, &["", &line, "", "", "required"], want)
    }
}
fn unmade(old: &str, work: &str, kept: &str, proof: bool, want: &str) {
    let (r, dir) = repo(ATM_YAML, "cache/\n.tmp/\ndebris\n");
    let line = format!(
        r#"set -x; is() {{ printf '%s\n' "$2" | cmp - "$1"; }}; ro() {{ test -n "$(find "$1" -prune -perm 555)"; }}; {kept} && touch installed"#
    );
    let output = r
        .direct_cmd(
            "@checks",
            &[old, work, &line, if proof { "a_test.sh" } else { "" }, ""],
        )
        .output()
        .unwrap();
    let stuck = dir.join("cache/stuck");
    if stuck.exists() {
        assert!(
            r.command("chflags")
                .arg("nouchg")
                .arg(stuck)
                .status()
                .unwrap()
                .success()
        )
    }
    let _ = r.command("chmod").args(["-R", "u+w"]).arg(&r.tmp).status();
    assert_eq!(
        output.status.success(),
        want.is_empty(),
        "{old} {work}: {} {}",
        stderr(&output),
        stdout(&output)
    );
    contains(&stderr(&output), &[want]);
    assert_eq!(dir.join("installed").exists(), !want.contains("permitted"));
    if kept.contains("observation") {
        assert!(!read(r.tmp.join("external/observation")).is_empty());
    }
}
#[test]
fn test_unmade_keeps_what_was_and_removes_what_is_new() {
    let cases = data("unmade");
    assert_eq!(list(&cases).len(), 8);
    for c in list(&cases) {
        let proof = c["proof"] == true;
        unmade(
            text(&c["old"]),
            text(&c["work"]),
            text(&c["kept"]),
            proof,
            if proof { "test:" } else { "" },
        )
    }
}
#[test]
#[cfg(target_os = "macos")]
fn test_unmade_failure_blocks_install_and_proof() {
    unmade(
        "",
        "mkdir cache && echo x > cache/stuck && chflags uchg cache/stuck",
        "true",
        false,
        "permitted",
    )
}
#[test]
fn test_install_sees_ignored_files_as_before_recorded_them() {
    unmade(
        "echo dep/ >> .git/info/exclude && mkdir dep && echo old > dep/state",
        r#"echo new > dep/state && touch dep/link && echo fixed > a.txt && echo 'test -e dep/link && test "$(cat a.txt)" = fixed' > a_test.sh"#,
        "{ grep -q old dep/state && touch dep/link || true; }",
        true,
        "",
    )
}
#[test]
fn test_install_sees_ignored_nested_repository_as_before_recorded_it() {
    let d = data("constants");
    unmade(
        text(&d["nested"]),
        "echo agent > cache/nested/untracked.txt && echo agent > cache/nested/tracked.txt",
        text(&d["nested_kept"]),
        false,
        "",
    )
}
#[test]
fn test_unmade_with_no_remaining_nested_repositories() {
    for recapture in [false, true] {
        let (r, dir) = repo(ATM_YAML, "cache/\n");
        let old = format!("{} && chmod 755 .", text(&data("constants")["nested"]));
        checks(
            &r,
            &[
                &old,
                "rm -rf cache/nested",
                "",
                "",
                if recapture { "recapture" } else { "restore" },
            ],
            "",
        );
        let p = dir.join("cache/nested");
        if recapture {
            assert!(!p.exists())
        } else {
            assert_eq!(read(p.join("tracked.txt")), "tracked\n");
            assert_eq!(read(p.join("untracked.txt")), "untracked\n")
        }
    }
}
#[test]
fn test_checks_restores_ignored_bytes_before_install() {
    for op in [
        "echo new > \"$name\"",
        "rm \"$name\"",
        "rm \"$name\" && ln -s ../a.txt \"$name\"",
    ] {
        let (r, dir) = repo(ATM_YAML, "dep/\n");
        let old = r#"mkdir dep; echo old > dep/state; printf 'old\r\n\000\377\n' > 'dep/state [x] file'; cp 'dep/state [x] file' expected"#;
        let work = format!(
            r#"for name in dep/state 'dep/state [x] file'; do {op}; done; printf agent-created > dep/link; echo fixed > a.txt; echo 'test -e dep/link && test "$(cat a.txt)" = fixed' > a_test.sh"#
        );
        checks(
            &r,
            &[
                old,
                &work,
                "set -x; test ! -e dep/link && cmp expected 'dep/state [x] file' && test ! -L dep/state && { grep -q old dep/state && touch dep/link || true; }",
                "a_test.sh",
                "",
            ],
            "",
        );
        assert_eq!(
            fs::read(dir.join("dep/state [x] file")).unwrap(),
            b"old\r\n\0\xff\n"
        );
    }
}
#[test]
fn test_checks_nested_install_preserves_bytes_and_git_data() {
    for mutation in [
        "echo agent > cache/nested/tracked.txt && echo agent > cache/nested/untracked.txt && echo agent > 'cache/nested/sub/state [x]'",
        "rm cache/nested/tracked.txt cache/nested/untracked.txt",
        r#"rm cache/nested/tracked.txt cache/nested/untracked.txt && ln -s "$EXT/sentinel" cache/nested/tracked.txt && ln -s "$EXT/sentinel" cache/nested/untracked.txt"#,
        "rm -r cache/nested/sub",
    ] {
        let old = format!(
            r#"({}) && chmod 755 cache/nested && mkdir cache/nested/sub && printf 'old\r\n\000\377\n' > 'cache/nested/sub/state [x]' && cp 'cache/nested/sub/state [x]' "$EXT/expected" && echo sentinel > "$EXT/sentinel" && cp -R cache/nested/.git "$EXT/git-before" && chmod 555 cache/nested"#,
            text(&data("constants")["nested"])
        );
        let work = format!(
            "chmod 755 cache/nested && {mutation} && echo debris > cache/nested/new-helper && chmod 555 cache/nested"
        );
        let kept = r#"diff -r "$EXT/git-before" cache/nested/.git && is cache/nested/tracked.txt tracked && is cache/nested/untracked.txt untracked && test ! -L cache/nested/tracked.txt && test ! -L cache/nested/untracked.txt && cmp "$EXT/expected" 'cache/nested/sub/state [x]' && is "$EXT/sentinel" sentinel && ro cache/nested && test ! -e cache/nested/new-helper && { printf 'install observed tracked='; cat cache/nested/tracked.txt; printf 'install observed untracked='; cat cache/nested/untracked.txt; printf 'binary bytes='; od -An -tx1 'cache/nested/sub/state [x]'; printf 'Git data unchanged; directory mode 555; agent helper absent; link target untouched\n'; } > "$EXT/observation""#;
        unmade(&old, &work, kept, false, "")
    }
}
#[test]
fn test_run_passes_with_an_empty_nested_repository() {
    let changed =
        "echo changed > .tmp/llama.cpp/f; rm .tmp/llama.cpp/g; echo new > .tmp/llama.cpp/new; ";
    let c = data("constants");
    let cut = text(&c["cut"]);
    let kept = cut.replace(
        r#""issue_sentence": """#,
        r#""issue_sentence": "Retry once.""#,
    );
    for dirty in [false, true] {
        for (work, report, keep) in [
            ("", "", false),
            ("echo fixed > a.txt", kept.as_str(), true),
            ("echo broken > a.txt", cut, false),
        ] {
            let cfg = config(&[
                (
                    "test",
                    r#"test -d .tmp/llama.cpp || { git init -q .tmp/llama.cpp && echo partial > .tmp/llama.cpp/f && printf "old\r\n\000\377\n" > .tmp/llama.cpp/g && cp -R .tmp/llama.cpp "$ATM_TEST_OUT.before"; } && sh a_test.sh"#,
                ),
                (
                    "delivery",
                    r#"diff -r "$ATM_TEST_OUT.before" .tmp/llama.cpp && { git log -1 --format=%s; ls -A .tmp/llama.cpp; cat .tmp/llama.cpp/f; git --git-dir=.tmp/llama.cpp/.git rev-parse -q --verify HEAD || echo no commit; } > "$ATM_TEST_OUT""#,
                ),
            ]);
            let mut r = Repo::new(ORIGIN, &cfg);
            let out = r.tmp.join("delivered");
            r.set("ATM_TEST_OUT", &out);
            r.set(
                "FAKE_AGENT_WORK",
                format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}"),
            );
            r.set(
                "FAKE_PONYTAIL_WORK",
                format!("{}{work}", if dirty { changed } else { "" }),
            );
            r.set("FAKE_PONYTAIL_REPORT", report);
            commit(&r, ".gitignore", "/.tmp/\n");
            real_pony(&r);
            r.follow(&[&r.issue(ISSUE)], 0);
            assert_eq!(r.runs().len(), 1);
            assert_eq!(r.last()["outcome"], "passed");
            let rep = last_report(&r);
            assert!(rep["decisions"].is_null());
            assert_eq!(node(&rep, "ponytail")["kept"], keep);
            let message = if keep {
                "ponytail: 1 cuts"
            } else {
                "chore: Retry on timeout"
            };
            assert_eq!(
                read(&out),
                format!("{message}\n.git\nf\ng\npartial\nno commit\n")
            );
        }
    }
}
