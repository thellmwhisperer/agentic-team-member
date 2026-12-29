use super::*;
const FIND: &str = "failed-check-finding";
const RED: &str = "echo failed-check-finding; exit 1";
const UNTIL: &str = "test -f repaired || { echo failed-check-finding; exit 1; }";
fn decision_repo(yaml: &str) -> Repo {
    let mut r = Repo::new("local", yaml);
    for (k, f) in [
        ("FAKE_AGENT_CALL", "call"),
        ("FAKE_AGENT_ORDER", "order"),
        ("ATM_TEST_OUT", "delivered"),
        ("ATM_TEST_RUNS", "runs"),
        ("ATM_TEST_LINT_OK", "lint-ok"),
    ] {
        r.set(k, r.tmp.join(f))
    }
    r
}
fn simple() -> Repo {
    let mut r = decision_repo(&config(&[
        ("typecheck", UNTIL),
        ("delivery", r#"pwd > "$ATM_TEST_OUT""#),
    ]));
    r.set("FAKE_AGENT_WORK", turns());
    r
}
fn turns() -> String {
    format!("if test -f first-turn; then touch repaired; else {FIX_WORK}; touch first-turn; fi")
}
fn ask(r: &Repo) -> (PathBuf, String) {
    question(r, &["run", "--follow", &r.issue(ISSUE)], FIND, 1)
}
fn next_step(r: &Repo, id: &str, resume: bool) {
    let run = attach(r, id);
    assert_eq!(run["run"], id);
    let mut want = format!("atm answer {id} approve|fix|stop --by <who>");
    if resume {
        want += &format!("; recovery: atm run --resume {id}")
    }
    assert_eq!(run["next_step"], want);
    assert_eq!(r.report(id)["resumable"], resume)
}
fn wait(r: &Repo, id: &str) {
    let rep = r.report(id);
    assert_eq!(rep["resumable"], true);
    assert_eq!(list(&rep["decisions"]).len(), 1);
    assert_eq!(rep["decisions"][0]["answer"], "")
}
fn check_answer(r: &Repo, id: &str, clone: &Path, choice: &str) {
    let rep = r.report(id);
    let ds = list(&rep["decisions"]);
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0]["answer"], choice);
    contains(text(&ds[0]["finding"]), &[FIND]);
    let out = r.tmp.join("delivered");
    if choice == "stop" {
        assert!(!out.exists());
        assert!(clone.join("a.txt").exists())
    } else {
        assert_eq!(read(out).trim(), clone.to_str().unwrap())
    }
}
fn call(r: &Repo) -> V {
    file(r.tmp.join("call"))
}
fn args(v: &V) -> String {
    list(&v["args"])
        .iter()
        .map(text)
        .collect::<Vec<_>>()
        .join(" ")
}
fn prompt(r: &Repo) -> String {
    let v = call(r);
    text(&v["stdin"]).to_string() + &args(&v)
}
fn calls(r: &Repo) -> usize {
    read(r.tmp.join("order"))
        .lines()
        .filter(|l| *l == "worker")
        .count()
}
fn logs(r: &Repo, id: &str) -> usize {
    fs::read_dir(r.dir(id))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_str().unwrap();
            name.starts_with("worker-fix-") && name.ends_with(".jsonl")
        })
        .count()
}
fn rejected(r: &Repo, args: &[&str]) -> String {
    let o = r.cmd(args).output().unwrap();
    assert!(!o.status.success(), "{args:?}");
    stdout(&o) + &stderr(&o)
}
fn decisions(rep: &V) {
    let ds = list(&rep["decisions"]);
    assert_eq!(ds.len(), 2);
    assert_eq!(ds[0]["answer"], "fix");
    assert_eq!(ds[1]["answer"], "stop")
}
#[test]
fn test_run_asks_on_a_failed_check() {
    for choice in ["approve", "fix", "stop"] {
        let r = simple();
        let (clone, id) = ask(&r);
        wait(&r, &id);
        next_step(&r, &id, true);
        assert_eq!(read(clone.join("a.txt")), "fixed\n");
        assert!(!r.tmp.join("delivered").exists());
        for input in [
            vec![id.as_str(), "skip"],
            vec!["missing", "approve"],
            vec![id.as_str()],
        ] {
            rejected(&r, &[&["answer", "--by", "operator"][..], &input].concat());
        }
        answer(&r, &id, choice, (choice == "stop").into());
        check_answer(&r, &id, &clone, choice);
        rejected(&r, &["answer", &id, choice, "--by", "operator"]);
        if choice == "fix" {
            contains(&prompt(&r), &[FIND])
        }
    }
}
fn session(r: &mut Repo, id: &str) {
    r.set(
        "FAKE_AGENT_STREAM",
        format!("{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"{id}\"}}\n"),
    );
    r.set("FAKE_AGENT_WORK", FIX_WORK)
}
#[test]
fn test_run_asks_on_a_failed_check_again() {
    let mut r = decision_repo(&config(&[("typecheck", RED)]));
    session(&mut r, "sess-1");
    let (_, id) = question(
        &r,
        &["run", "--follow", "--harness", "claude", &r.issue(ISSUE)],
        FIND,
        1,
    );
    for a in ["fix", "stop"] {
        answer(&r, &id, a, 1)
    }
    decisions(&r.report(&id));
    let got = call(&r);
    contains(&args(&got), &["--resume sess-1"]);
    contains(text(&got["stdin"]), &[FIND]);
    assert_eq!(logs(&r, &id), 1)
}
#[test]
fn test_run_asks_on_a_failed_check_in_single_unit() {
    for row in ["lint", "typecheck"] {
        let mut r = Repo::new(
            "local",
            &config(&[(
                row,
                "if test -f a_test.sh; then echo failed-check-finding; exit 1; fi",
            )]),
        );
        r.set("FAKE_AGENT_WORK", FIX_WORK);
        let (clone, id) = ask(&r);
        wait(&r, &id);
        answer(&r, &id, "stop", 1);
        let rep = r.report(&id);
        assert_eq!(list(&rep["units"]).len(), 1);
        assert_eq!(rep["units"][0]["unit"], 1);
        assert_eq!(rep["failed_node"], "checks");
        contains(text(&rep["reason"]), &[&format!("{row}:")]);
        assert_eq!(read(clone.join("a.txt")), "fixed\n")
    }
}
fn lint() -> Repo {
    Repo::new("local", &config(&[("lint", RED)]))
}
#[test]
fn test_run_asks_on_a_failed_check_keeps_question_in_history() {
    let r = lint();
    let (_, id) = ask(&r);
    for _ in 0..200 {
        r.run(&["run", "missing-issue.md"], 0);
    }
    r.run(&["answer", &id, "stop", "--by", "operator"], 0);
}
fn saved(r: &Repo, id: &str) -> V {
    file(r.dir(id).join("resume/resume.json"))
}
#[test]
fn test_run_asks_on_a_failed_check_resumes_saved_worker() {
    let mut r = decision_repo(&(config(&[("typecheck", RED)]) + "harness: codex\n"));
    session(&mut r, "saved-session");
    let (_, old) = question(
        &r,
        &[
            "run",
            "--follow",
            "--harness",
            "claude",
            "--model",
            "saved-model",
            "--effort",
            "high",
            "--harness-arg=--verbose",
            "--env",
            "ATM_SAVED_WORKER=yes",
            &r.issue(ISSUE),
        ],
        FIND,
        1,
    );
    next_step(&r, &old, true);
    answer(&r, &old, "stop", 1);
    let (_, id) = question(&r, &["run", "--follow", "--resume", &old], FIND, 1);
    next_step(&r, &id, true);
    for a in ["fix", "stop"] {
        answer(&r, &id, a, 1)
    }
    let v = call(&r);
    contains(
        &args(&v),
        &[
            "--resume saved-session",
            "--model saved-model",
            "--effort high",
            "--verbose",
        ],
    );
    assert!(list(&v["env"]).contains(&json!("ATM_SAVED_WORKER=yes")));
    contains(text(&v["stdin"]), &[FIND]);
    assert_eq!(calls(&r), 2);
    let s = saved(&r, &id);
    for (k, want) in [
        ("Harness", "claude"),
        ("Model", "saved-model"),
        ("Effort", "high"),
    ] {
        assert_eq!(s["agent"][k], want)
    }
    assert_eq!(s["session_id"], "saved-session");
    assert_eq!(s["harness_args"], json!(["--verbose"]));
    assert_eq!(s["env"], json!(["ATM_SAVED_WORKER=yes"]));
    decisions(&r.report(&id))
}
#[test]
fn test_run_asks_on_a_failed_check_during_binary_replacement() {
    for tick in [false, true] {
        let r = simple();
        let (clone, id) = ask(&r);
        let new = r.install("follow-test (unknown) unknown");
        fs::rename(new, &r.bin).unwrap();
        if tick {
            thread::sleep(Duration::from_secs(10))
        }
        answer(&r, &id, "fix", 0);
        check_answer(&r, &id, &clone, "fix")
    }
}
#[test]
fn test_checks_resolves_red_before_asking() {
    let turns = turns();
    let once = r#"echo x >> "$ATM_TEST_RUNS"; test "$(wc -l < "$ATM_TEST_RUNS")" -gt 1 || { echo failed-check-finding; exit 1; }"#;
    for (row, line, lint, work, asks, workers, runs) in [
        ("lint", UNTIL, "", turns.as_str(), false, 2, 0),
        ("lint", RED, "", FIX_WORK, true, 2, 0),
        ("test", once, "", FIX_WORK, false, 1, 2),
        ("test", once, UNTIL, &turns, false, 2, 3),
        (
            "test",
            r#"echo x >> "$ATM_TEST_RUNS"; echo failed-check-finding; exit 1"#,
            "",
            FIX_WORK,
            true,
            2,
            3,
        ),
    ] {
        let mut cfg = config(&[(row, line)]);
        if !lint.is_empty() {
            cfg = set(&cfg, "lint", lint)
        }
        let mut r = decision_repo(&cfg);
        r.set("FAKE_AGENT_WORK", work);
        if asks {
            let (_, id) = ask(&r);
            answer(&r, &id, "stop", 1)
        } else {
            r.follow(&[&r.issue(ISSUE)], 0);
            assert_eq!(r.last()["outcome"], "passed");
            assert_eq!(r.last()["failed_node"], "")
        }
        let rep = last_report(&r);
        let ds = list(&rep["decisions"]);
        assert_eq!(ds.len() == 1 && ds[0]["answer"] == "stop", asks);
        if !asks {
            assert!(ds.is_empty());
            assert_eq!(rep["failed_node"], "")
        }
        assert_eq!(calls(&r), workers);
        assert_eq!(logs(&r, &label(&r)), workers - 1);
        if workers == 2 {
            contains(&prompt(&r), &[FIND])
        }
        assert_eq!(
            fs::read_to_string(r.tmp.join("runs"))
                .unwrap_or_default()
                .matches('x')
                .count(),
            runs
        );
        assert_eq!(
            list(&rep["flaky"])
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join("\n")
                .matches(FIND)
                .count(),
            usize::from(row == "test" && !asks)
        )
    }
}

#[test]
fn test_status_lists_run_waiting_for_answer() {
    let r = lint();
    let (_, id) = ask(&r);
    for cmd in [
        &["status"][..],
        &["axi", "status"],
        &["axi", "status", "--json"],
    ] {
        contains(
            &stdout(&r.run(cmd, 0)),
            &[&id, "waiting: lint: exit status 1"],
        )
    }
    let runs = r.runs();
    assert_eq!(runs[0]["outcome"], "waiting");
    assert!(text(&runs[0]["ended"]).is_empty() || runs[0]["ended"] == "0001-01-01T00:00:00Z");
    answer(&r, &id, "stop", 1)
}
#[test]
fn test_plan_counts_run_waiting_for_answer_as_working() {
    let r = Repo::new("https://github.com/o/r.git", "");
    r.script("gh", r#"echo '{"state":"OPEN","body":""}'"#);
    let path = r.tools.join("plan.json");
    write(
        &path,
        r#"{"version":1,"max_active":3,"tickets":[{"issue":2,"depends_on":[],"conflicts_with":[]}]}"#,
    );
    write(
        r.top.join(".atm/runs.jsonl"),
        "{\"outcome\":\"waiting\",\"run\":\"2-1\",\"issue\":\"2\",\"step\":\"checks\"}\n",
    );
    let o = r.run(&["axi", "plan", "--json", path.to_str().unwrap()], 0);
    assert_eq!(
        stdout(&o) + &stderr(&o),
        "{\"open\":[2],\"ready\":[],\"holds\":[],\"working\":[2],\"free\":3}\n"
    )
}
#[test]
fn test_run_refuses_issue_with_run_waiting_for_answer() {
    let mut r = lint();
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    let path = r.issue(ISSUE);
    let (clone, id) = question(&r, &["run", "--follow", &path], FIND, 1);
    wait(&r, &id);
    let relative = Path::new("..").join(Path::new(&path).strip_prefix(&r.tmp).unwrap());
    for cmd in [
        &["run", path.as_str()][..],
        &["run", "--follow", relative.to_str().unwrap()],
    ] {
        contains(
            &rejected(&r, cmd),
            &[&id, "waiting for an answer", &format!("atm answer {id}")],
        );
        for (p, count) in [("clones", 2), ("runs", 1)] {
            assert_eq!(
                fs::read_dir(r.top.join(".atm").join(p)).unwrap().count(),
                count
            )
        }
        assert_eq!(read(clone.join("a.txt")), "fixed\n");
        wait(&r, &id)
    }
    let (_, other) = ask(&r);
    answer(&r, &other, "stop", 1);
    let (_, resumed) = question(&r, &["run", "--follow", &format!("--resume={id}")], FIND, 1);
    for n in [&resumed, &id] {
        answer(&r, n, "stop", 1)
    }
    let (new, next) = question(&r, &["run", "--follow", &path], FIND, 1);
    assert_ne!(id, next);
    assert_ne!(clone, new);
    assert!(!new.as_os_str().is_empty());
    answer(&r, &next, "stop", 1)
}
#[test]
fn test_resume_reads_config_at_saved_base() {
    let mut r = Repo::new(
        "local",
        &(config(&[
            ("typecheck", r#"test -f "$ATM_TEST_READY""#),
            ("delivery", "echo saved-delivery"),
        ]) + "compile: 'echo saved >> \"$ATM_TEST_COMPILED\"'\n"),
    );
    let ready = r.tmp.join("ready");
    let compiled = r.tmp.join("compiled");
    r.set("ATM_TEST_READY", &ready);
    r.set("ATM_TEST_COMPILED", &compiled);
    r.set("FAKE_AGENT_WORK", FIX_WORK);
    followed(&r, &[&r.issue(ISSUE)], 1);
    assert_eq!(r.last()["outcome"], "failed");
    let id = label(&r);
    write(
        r.top.join(".atm.yaml"),
        config(&[("delivery", "sh deliver.sh")]),
    );
    write(r.top.join("deliver.sh"), "echo current-delivery\n");
    r.git(&["add", ".atm.yaml", "deliver.sh"]);
    r.git(&["commit", "-qm", "change delivery"]);
    write(ready, "");
    followed(&r, &["--resume", &id], 0);
    assert_eq!(r.last()["outcome"], "passed");
    assert_eq!(
        read(r.dir(&label(&r)).join("delivery-output.txt")).trim(),
        "current-delivery"
    );
    assert_eq!(read(compiled).trim(), "saved")
}
fn push(r: &Repo, remote: &str, files: &[(&str, &str)]) -> String {
    for (name, data) in files {
        write(Path::new(remote).join(name), data)
    }
    r.git(&["-C", remote, "add", "-A"]);
    r.git(&["-C", remote, "commit", "-qm", "moved"]);
    r.git(&["-C", remote, "rev-parse", "HEAD"])
}
fn count(p: PathBuf) -> usize {
    fs::read_dir(p).unwrap().count()
}
fn no_scratch(r: &Repo) {
    for entry in fs::read_dir(&r.tmp).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.starts_with("atm-resume-"), "{name} was left behind")
    }
}
#[test]
fn test_a_resumed_run_starts_from_the_remote_head() {
    let moved = || {
        let mut r = decision_repo(&config(&[
            (
                "typecheck",
                r#"echo x >> "$ATM_TEST_RUNS"; test -f uno.txt || { echo failed-check-finding; exit 1; }; cat uno.txt a.txt > "$ATM_TEST_LINT_OK""#,
            ),
            ("delivery", r#"git rev-parse HEAD^ > "$ATM_TEST_OUT""#),
        ]));
        r.set("FAKE_AGENT_WORK", FIX_WORK);
        let old = r.git(&["rev-parse", "HEAD"]);
        let remote = preflight::remote(&r);
        let (_, id) = ask(&r);
        answer(&r, &id, "stop", 1);
        assert_eq!(r.report(&id)["units"][0]["base"], old);
        (r, remote, id)
    };
    let passes = |r: &Repo, id: &str, head: &str| {
        followed(r, &["--resume", id], 0);
        assert_eq!(r.last()["outcome"], "passed");
        assert_eq!(read(r.tmp.join("lint-ok")), "one\nfixed\n");
        let rep = last_report(r);
        assert_eq!(list(&rep["units"]).len(), 1);
        assert_eq!(rep["units"][0]["base"], head);
        assert_eq!(rep["units"][0]["resumed_from"], id);
        assert_eq!(read(r.tmp.join("delivered")).trim(), head);
        assert_eq!(calls(r), 1);
        no_scratch(r)
    };

    // The base branch got a commit in another file.
    let (r, remote, id) = moved();
    let head = push(&r, &remote, &[("uno.txt", "one\n")]);
    passes(&r, &id, &head);

    // That commit changes the same lines as the saved work.
    for (files, named) in [
        (&[("a.txt", "other\n")][..], "a.txt"),
        (
            &[("a.txt", "other\n"), ("a_test.sh", "true\n")],
            "a.txt, a_test.sh",
        ),
    ] {
        let (r, remote, id) = moved();
        let head = push(&r, &remote, files);
        let report = r.report(&id);
        let clones = count(r.top.join(".atm/clones"));
        let o = r.run(&["run", "--resume", &id], 2);
        assert_eq!(
            stderr(&o).lines().last().unwrap(),
            format!(
                "atm: preflight: saved work: the work of run {id} conflicts with {head}, the head of main, in {named}"
            )
        );
        assert_eq!(count(r.top.join(".atm/runs")), 1);
        assert_eq!(count(r.top.join(".atm/clones")), clones);
        assert_eq!(calls(&r), 1);
        assert_eq!(read(r.tmp.join("runs")), "x\n");
        assert_eq!(r.report(&id), report);
        no_scratch(&r);
        // The first run can still be resumed, once the branch takes the change back.
        let head = push(
            &r,
            &remote,
            &[
                ("a.txt", "broken\n"),
                ("a_test.sh", "test -f a.txt\n"),
                ("uno.txt", "one\n"),
            ],
        );
        passes(&r, &id, &head)
    }

    // Git can fail with no conflict: its own reason is the one to show.
    let (r, remote, id) = moved();
    push(&r, &remote, &[("uno.txt", "one\n")]);
    let settings = r.home.join(".gitconfig");
    write(
        &settings,
        read(&settings) + "[commit]\n\tgpgSign = true\n[gpg]\n\tprogram = false\n",
    );
    let err = stderr(&r.run(&["run", "--resume", &id], 2));
    contains(
        &err,
        &["atm: preflight: saved work: env ", "gpg failed to sign"],
    );
    excludes(&err, &["conflicts"]);
    assert_eq!(count(r.top.join(".atm/runs")), 1);
    no_scratch(&r)
}
#[test]
fn test_a_resumed_run_moves_its_saved_commits_to_the_remote_head() {
    // Delivery leaves a merge by another committer on top of ATM's two commits.
    let mut r = decision_repo(
        &(config(&[("typecheck", "test ! -f repaired || test -f uno.txt"), (
            "delivery",
            r#"if test -f uno.txt; then git log --first-parent --format="%cn %s" > "$ATM_TEST_OUT"; git rev-parse HEAD~4 >> "$ATM_TEST_OUT"; exit; fi; side=$(git commit-tree "HEAD^{tree}" -p HEAD~2 -m side) && git reset -q --soft "$(GIT_COMMITTER_NAME=bot git commit-tree "HEAD^{tree}" -p HEAD -p "$side" -m delivery-commit)" || exit; echo delivery-finding; exit 1"#,
        )])
        .replace(r#""**/*_test.sh""#, r#""**/*_test.sh", "**/*_test.go""#)),
    );
    commit(
        &r,
        "b_test.go",
        "package b\nfunc TestA(t *testing.T) {}\nfunc TestB(t *testing.T) {}\n",
    );
    r.set(
        "FAKE_AGENT_WORK",
        format!("if test -f first-turn; then touch repaired; else {FIX_WORK}; echo '// more' >> b_test.go; touch first-turn; fi"),
    );
    // The cut takes a test away, which Checks allows only by the cut's commit.
    r.set(
        "FAKE_PONYTAIL_WORK",
        "sed '/TestB/d' b_test.go > b; mv b b_test.go",
    );
    r.set(
        "FAKE_PONYTAIL_REPORT",
        r#"{"findings": [{"file": "b_test.go", "family": "speculative_feature", "finding": "cut TestB", "issue_sentence": ""}], "summary": "s"}"#,
    );
    let remote = preflight::remote(&r);
    let (_, id) = deliver(&r);
    // Only a turn after the delivery saves the commits.
    for a in ["fix", "stop"] {
        answer(&r, &id, a, 1)
    }
    assert_eq!(list(&saved(&r, &id)["cuts"]).len(), 1);
    let head = push(&r, &remote, &[("uno.txt", "one\n")]);
    followed(
        &r,
        &[
            "--set",
            r#"delivery.allowed_authors=["repository", "bot <atm@example.com>"]"#,
            "--resume",
            &id,
        ],
        0,
    );
    assert_eq!(r.last()["outcome"], "passed");
    assert_eq!(last_report(&r)["units"][0]["base"], head);
    assert_eq!(
        read(r.tmp.join("delivered")),
        format!(
            "atm chore: Retry on timeout\nbot delivery-commit\natm ponytail: 1 cuts\natm chore: Retry on timeout\natm moved\natm b_test.go\natm init\n{head}\n"
        )
    )
}
#[test]
fn test_a_resumed_run_preserves_remote_reverts() {
    for (history, integrate, named) in [
        ("rebase", "git rebase FETCH_HEAD", ""),
        ("merge", "git merge --no-edit FETCH_HEAD", ""),
        (
            "merge-edit",
            "git merge --no-commit FETCH_HEAD && echo own > own.txt && git add own.txt && git commit -qm merge-edit",
            "own.txt",
        ),
        (
            "merge-resolution",
            "git merge --no-commit FETCH_HEAD; echo resolved > x.txt; git add x.txt && git commit -qm merge-resolution",
            "x.txt",
        ),
        (
            "side",
            "git checkout -qb side FETCH_HEAD && echo own > own.txt && git add own.txt && git commit -qm side && git checkout - && git merge --no-edit side",
            "own.txt",
        ),
        (
            "octopus",
            "git branch incoming FETCH_HEAD && git checkout -qb side HEAD^ && echo own > own.txt && git add own.txt && git commit -qm side && git checkout - && git merge --no-edit incoming side",
            "own.txt",
        ),
        (
            "octopus-ours",
            "git branch incoming FETCH_HEAD && git checkout -qb side HEAD^ && echo own > own.txt && git add own.txt && git commit -qm side && git checkout - && git merge -s ours --no-edit incoming side",
            "x.txt",
        ),
    ] {
        let mut r = decision_repo(&config(&[
            (
                "typecheck",
                r#"echo check >> "$ATM_TEST_RUNS"; test ! -f repaired || test -f "$ATM_TEST_LINT_OK" || { echo repair-check-finding; exit 1; }"#,
            ),
            (
                "delivery",
                &format!(
                    r#"if test -f repaired; then cat x.txt a.txt repair.txt > "$ATM_TEST_OUT"; exit; fi; echo 1 > "$ATM_TEST_REMOTE/x.txt"; git -C "$ATM_TEST_REMOTE" add x.txt && git -C "$ATM_TEST_REMOTE" commit -qm upstream && git fetch -q "$ATM_TEST_REMOTE" main && {{ {integrate}; }} || exit; echo delivery-finding; exit 1"#,
                ),
            ),
        ]));
        commit(&r, "x.txt", "0\n");
        let base = r.git(&["rev-parse", "HEAD"]);
        let remote = preflight::remote(&r);
        r.set("ATM_TEST_REMOTE", &remote);
        let change = if history == "merge-resolution" {
            "echo ours > x.txt;"
        } else {
            ""
        };
        r.set(
            "FAKE_AGENT_WORK",
            format!("if test -f first-turn; then touch repaired; echo kept > repair.txt; else {FIX_WORK}; {change} touch first-turn; fi"),
        );
        let (clone, id) = deliver(&r);
        assert_eq!(r.report(&id)["units"][0]["base"], base);
        for action in ["fix", "stop"] {
            answer(&r, &id, action, 1)
        }
        let snapshot = saved(&r, &id);
        let bundle = r.dir(&id).join("resume/work.bundle");
        let bytes = fs::read(&bundle).unwrap();
        let report = r.report(&id);
        r.git(&["-C", &remote, "revert", "--no-edit", "HEAD"]);
        let head = r.git(&["-C", &remote, "rev-parse", "HEAD"]);
        assert_eq!(read(Path::new(&remote).join("x.txt")), "0\n");
        write(r.tmp.join("lint-ok"), "ready");
        if named.is_empty() {
            let ev = followed(&r, &["--resume", &id], 0);
            let new = resumed_clone(&ev, &clone);
            assert_eq!(r.last()["outcome"], "passed");
            assert_eq!(last_report(&r)["units"][0]["base"], head);
            assert_eq!(read(r.tmp.join("delivered")), "0\nfixed\nkept\n");
            assert_eq!(read(new.join("x.txt")), "0\n");
        } else {
            let checks = read(r.tmp.join("runs"));
            let clones = count(r.top.join(".atm/clones"));
            let error = stderr(&r.run(&["run", "--resume", &id], 2));
            contains(
                &error,
                &["preflight: saved work: cannot replay merge", named],
            );
            assert_eq!(count(r.top.join(".atm/runs")), 1);
            assert_eq!(count(r.top.join(".atm/clones")), clones);
            assert_eq!(read(r.tmp.join("runs")), checks);
            assert_eq!(saved(&r, &id), snapshot);
            assert_eq!(fs::read(&bundle).unwrap(), bytes);
            r.git(&["-C", &remote, "update-ref", "refs/heads/main", &base]);
            let ev = followed(&r, &["--resume", &id], 0);
            let new = resumed_clone(&ev, &clone);
            assert_eq!(read(new.join(named)), read(clone.join(named)));
            assert_eq!(read(new.join("repair.txt")), "kept\n");
        }
        assert_eq!(r.report(&id), report);
        assert_eq!(calls(&r), 2);
        no_scratch(&r);
    }
}
fn latest(r: &Repo, id: &str, row: &str, output: &str) {
    let s = saved(r, id);
    assert_eq!(s["failed_row"], row);
    assert_eq!(text(&s["e2e_output"]), output)
}
fn resumed_clone(ev: &[V], old: &Path) -> PathBuf {
    assert!(!ev.iter().any(|v| v["step"] == "agent turn after e2e"));
    let new = PathBuf::from(text(&terminal(ev, "clone")["clone"]));
    assert_ne!(old, new);
    assert!(!new.as_os_str().is_empty());
    new
}
#[test]
fn test_run_asks_on_a_failed_check_resumes_latest_attempt() {
    let mut r = decision_repo(&format!("{ATM_YAML}e2e: '{RED}'\n"));
    session(&mut r, "sess-1");
    r.set("FAKE_AGENT_WORK",format!("if test -f first-turn; then echo broken > a.txt; echo kept > fix-work.txt; else {FIX_WORK}; touch first-turn; fi"));
    let (clone, id) = question(
        &r,
        &["run", "--follow", "--harness", "claude", &r.issue(ISSUE)],
        FIND,
        1,
    );
    latest(&r, &id, "e2e", FIND);
    let prior = r.report(&id);
    for a in ["fix", "stop"] {
        answer(&r, &id, a, 1);
        latest(&r, &id, "test", "")
    }
    let rep = r.report(&id);
    let why = "test: exit status 1";
    assert_eq!(rep["resumable"], true);
    assert_eq!(rep["failed_node"], "checks");
    contains(text(&rep["reason"]), &[why]);
    decisions(&rep);
    for (i, want) in [FIND, why].into_iter().enumerate() {
        contains(text(&rep["decisions"][i]["finding"]), &[want])
    }
    let old = list(&prior["commands"]);
    let new = list(&rep["commands"]);
    assert_eq!(old.len(), 2);
    assert_eq!(old[1]["name"], "e2e");
    assert_eq!(old[1]["result"], "failed");
    assert_eq!(old[1]["tail"], FIND);
    assert_eq!(new.len(), old.len() + 3);
    assert_eq!(new[2]["name"], "test");
    assert_eq!(new[2]["result"], "failed");
    assert_eq!(old, &new[..2]);
    let ev = followed(&r, &["--resume", &id], 1);
    let new = resumed_clone(&ev, &clone);
    assert_eq!(calls(&r), 4);
    assert_eq!(r.last()["outcome"], "failed");
    latest(&r, &label(&r), "test", "");
    let rep = last_report(&r);
    assert_eq!(rep["resumable"], true);
    contains(text(&rep["reason"]), &[why]);
    for dir in [clone, new] {
        assert_eq!(read(dir.join("a.txt")), "broken\n");
        assert_eq!(read(dir.join("fix-work.txt")), "kept\n")
    }
}
#[test]
fn test_run_asks_on_a_failed_check_on_terminal() {
    let r = Repo::new("local", &config(&[("typecheck", RED)]));
    let server = r.serve();
    let path = r.issue(ISSUE);
    for cmd in [["run", &path], ["attach", "issue-1"]] {
        let s = left_at_decision(&mut tty(&r, &cmd, 100, 24));
        contains(
            &s,
            &[
                "Decision",
                "Check failed: typecheck: exit status 1",
                "Answer: atm answer issue-1",
                "approve|fix|stop",
            ],
        );
        excludes(&s, &[FIND])
    }
    r.run(&["answer", "issue-1", "stop", "--by", "operator"], 0);
    let screen = final_screen(&mut tty(&r, &["attach", "issue-1"], 100, 24), 1);
    excludes(&screen, &["Decision", "approve|fix|stop"]);
    assert_eq!(screen.matches("typecheck: exit status 1").count(), 1);
    shutdown(&r, server)
}
#[test]
fn test_run_asks_on_a_failed_check_approval_keeps_valid_cut() {
    let mut r = decision_repo(&config(&[
        (
            "typecheck",
            r#"test -f "$ATM_TEST_LINT_OK" || { touch "$ATM_TEST_LINT_OK"; echo failed-check-finding; exit 1; }"#,
        ),
        ("delivery", r#"cat a.txt > "$ATM_TEST_OUT""#),
    ]));
    r.set(
        "FAKE_AGENT_WORK",
        format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}"),
    );
    r.set("FAKE_PONYTAIL_WORK", "echo fixed > a.txt");
    r.set("FAKE_PONYTAIL_REPORT", text(&data("constants")["cut"]));
    let (_, id) = ask(&r);
    answer(&r, &id, "approve", 0);
    let rep = r.report(&id);
    assert_eq!(list(&rep["decisions"]).len(), 1);
    assert_eq!(rep["decisions"][0]["answer"], "approve");
    assert_eq!(node(&rep, "ponytail")["kept"], true);
    assert_eq!(read(r.tmp.join("delivered")), "fixed\n")
}
#[test]
fn test_run_asks_on_a_failed_check_fix_without_report() {
    let d = data("constants");
    for report in ["Done without JSON.", r#"{"summary":"missing test_file"}"#] {
        for repair in [false, true] {
            let mut r = simple();
            r.set("FAKE_REPORT_1", text(&d["valid"]));
            r.set("FAKE_REPORT_2", report);
            r.set("FAKE_AGENT_WORK",format!("{}\nif test -f first-turn; then echo kept > fix-work.txt; {}else touch first-turn; fi",text(&d["report"]),if repair{"touch repaired; "}else{""}));
            let (clone, id) = ask(&r);
            answer(&r, &id, "fix", (!repair).into());
            assert_eq!(calls(&r), 2);
            let rep = r.report(&id);
            let a = node(&rep, "agent");
            assert_eq!(a["result"], "passed");
            assert!(text(&a["exit"]).is_empty() && a["tail"].is_null());
            if repair {
                check_answer(&r, &id, &clone, "fix")
            } else {
                assert_eq!(rep["resumable"], true);
                assert_eq!(list(&rep["decisions"]).len(), 2);
                assert_eq!(rep["decisions"][1]["answer"], "");
                contains(text(&rep["decisions"][1]["finding"]), &[FIND]);
                assert_eq!(read(clone.join("fix-work.txt")), "kept\n");
                answer(&r, &id, "stop", 1)
            }
        }
    }
}

// The guard must run even if a test panics after opening the question.
struct Pending<'a>(&'a Repo, Option<std::process::Child>);
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let r = self.0;
        for run in r.runs().iter().filter(|run| run["outcome"] == "waiting") {
            let _ = r
                .cmd(&["answer", text(&run["run"]), "stop", "--by", "test cleanup"])
                .output();
        }
        let _ = fs::remove_file(r.top.join(".atm/atm.sock"));
        let mut child = self.1.take().unwrap();
        let start = Instant::now();
        while child.try_wait().ok().flatten().is_none() {
            if start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(20))
        }
        let ok = child.wait().is_ok_and(|s| s.success());
        if !thread::panicking() {
            assert!(ok)
        }
    }
}
#[test]
fn test_run_asks_on_a_failed_check_cleanup_after_assertion() {
    if let Some(marker) = std::env::var_os("ATM_DECISION_CLEANUP_TEST") {
        let r = lint();
        let _server = Pending(&r, Some(r.serve()));
        write(marker, r.top.to_str().unwrap());
        let (_, id) = ask(&r);
        wait(&r, &id);
        panic!("intentional assertion failure with pending question")
    }
    let dir = scratch();
    let marker = dir.join("server-root");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "decision::test_run_asks_on_a_failed_check_cleanup_after_assertion",
    ])
    .env("ATM_DECISION_CLEANUP_TEST", &marker)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("assertion cleanup hung")
        }
        thread::sleep(Duration::from_millis(20))
    }
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    contains(
        &(stdout(&out) + &stderr(&out)),
        &["intentional assertion failure with pending question"],
    );
    assert!(!Path::new(&read(marker)).join(".atm/atm.sock").exists());
    fs::remove_dir_all(dir).unwrap()
}
#[test]
fn test_run_asks_on_a_failed_check_cleanup_stops_pending_run() {
    let mut r = lint();
    r.bin = r.install("follow-test (unknown) unknown");
    let server = Pending(&r, Some(r.serve()));
    let (clone, id) = ask(&r);
    drop(server);
    let rep = r.report(&id);
    let ds = list(&rep["decisions"]);
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0]["answer"], "stop");
    assert_eq!(list(&rep["units"]).len(), 1);
    assert_eq!(rep["resumable"], true);
    assert_eq!(ds[0]["by"], "test cleanup");
    assert!(!text(&ds[0]["at"]).is_empty() && ds[0]["at"] != "0001-01-01T00:00:00Z");
    assert_eq!(read(clone.join("a.txt")), "fixed\n")
}

const DELIVERY: &str = "delivery-finding";
fn deliver(r: &Repo) -> (PathBuf, String) {
    question(r, &["run", "--follow", &r.issue(ISSUE)], DELIVERY, 4)
}
#[test]
fn test_run_asks_after_checks() {
    for (step, pony, cmd, want, code) in [
        ("ponytail", "test -f repaired", "", "ponytail.jsonl", 2),
        (
            "delivery",
            "",
            "test -f repaired || { echo delivery-finding; exit 1; }; ",
            DELIVERY,
            4,
        ),
    ] {
        for a in ["approve", "fix", "stop"] {
            let mut r = decision_repo(&config(&[(
                "delivery",
                &format!("{cmd}pwd > \"$ATM_TEST_OUT\""),
            )]));
            r.set("FAKE_PONYTAIL_WORK", pony);
            r.set(
                "FAKE_AGENT_WORK",
                format!(
                    "test -f first-turn && touch repaired || {{ {FIX_WORK}; touch first-turn; }}"
                ),
            );
            let (clone, id) = question(&r, &["run", "--follow", &r.issue(ISSUE)], want, code);
            wait(&r, &id);
            let out = r.tmp.join("delivered");
            assert!(!out.exists());
            answer(&r, &id, a, if a == "stop" { code } else { 0 });
            let rep = r.report(&id);
            let ds = list(&rep["decisions"]);
            assert_eq!(ds.len(), 1);
            assert_eq!(ds[0]["answer"], a);
            contains(text(&ds[0]["finding"]), &[want]);
            assert_eq!(
                out.exists(),
                a == "fix" || a == "approve" && step == "ponytail"
            );
            if out.exists() {
                assert_eq!(read(out).trim(), clone.to_str().unwrap())
            }
            if a == "stop" {
                assert_eq!(rep["failed_node"], step);
                assert_eq!(read(clone.join("a.txt")), "fixed\n")
            } else if a == "fix" {
                contains(&prompt(&r), &[want])
            }
        }
    }
}
fn cut_work(r: &mut Repo, first: bool, second: bool) -> String {
    if !first && !second {
        return FIX_WORK.into();
    }
    let one = if first {
        "printf 'fixed\\nextra\\n' > a.txt"
    } else {
        ":"
    };
    let two = if second { "echo fixed > a.txt" } else { ":" };
    r.set(
        "FAKE_PONYTAIL_WORK",
        format!("if test -f repaired; then {two}; else {one}; fi"),
    );
    r.set("FAKE_PONYTAIL_REPORT", text(&data("constants")["cut"]));
    format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}")
}
fn boundary(r: &Repo, clone: &Path, base: &str, before: &V, commits: bool) {
    let dir = clone.to_str().unwrap();
    let mut want = r.git(&["-C", dir, "rev-parse", "HEAD"]);
    if commits {
        assert_eq!(
            r.git(&["-C", dir, "log", "-1", "--format=%s"]),
            "delivery-commit"
        );
        want = r.git(&["-C", dir, "rev-parse", "HEAD^"])
    }
    assert_ne!(before["head_sha"], base);
    assert_eq!(before["head_sha"], want)
}
fn repair_question(r: &Repo, id: &str, rep: &V, finding: &str) {
    assert_eq!(rep["failed_node"], "checks");
    let ds = list(&rep["decisions"]);
    assert_eq!(ds.len(), 2);
    assert_eq!(ds[1]["answer"], "");
    contains(text(&ds[1]["finding"]), &[finding]);
    assert!(!r.tmp.join("delivered").exists());
    next_step(r, id, true);
    answer(r, id, "stop", 1)
}
fn metadata(dir: &Path, attempt: &str, cuts: usize) {
    let value = |name: &str| {
        read(dir.join(format!("{attempt}-{name}")))
            .trim_end_matches('\n')
            .to_owned()
    };
    assert_eq!(
        value("ATM_PONYTAIL"),
        "- a.txt: dropped two lines (speculative_feature)\n"
            .repeat(cuts)
            .trim()
    );
    let tombs = value("tombs");
    let tombs = tombs.split_whitespace().collect::<Vec<_>>();
    assert_eq!(tombs.len(), cuts);
    let intent = value("ATM_INTENT");
    let issue = value("ATM_ISSUE_TEXT");
    if cuts == 0 {
        assert_eq!(intent, issue)
    } else {
        assert!(intent.starts_with(&format!("{issue}\n\n## Files ATM adds\n")));
        for t in tombs {
            assert_eq!(intent.matches(&format!("\x60{t}\x60")).count(), 1)
        }
    }
}
fn attempts(r: &Repo, id: &str, before: &V, after: &V) {
    let rows = list(&node(after, "delivery")["rows"]);
    let old = list(&node(before, "delivery")["rows"]);
    assert_eq!(old.len(), 2);
    assert_eq!(rows.len(), 4);
    assert_eq!(old, &rows[..2]);
    let ev = socket(r, &json!({"cmd":"attach","run":id}));
    assert_eq!(ev.last().unwrap()["run"]["outcome"], "passed");
    let emitted = ev
        .iter()
        .map(|x| &x["event"])
        .filter(|v| {
            v["step"] == "delivery"
                && matches!(text(&v["check"]), "commit" | "command")
                && matches!(text(&v["state"]), "passed" | "failed")
        })
        .collect::<Vec<_>>();
    assert_eq!(emitted.len(), 4);
    for (i, result) in ["passed", "failed", "passed", "passed"]
        .into_iter()
        .enumerate()
    {
        let name = ["commit", "command"][i % 2];
        assert_eq!(rows[i]["name"], name);
        assert_eq!(rows[i]["result"], result);
        assert_eq!(emitted[i]["check"], name);
        assert_eq!(emitted[i]["state"], result);
        assert_eq!(rows[i]["duration_ms"], emitted[i]["duration_ms"]);
        assert!(!text(&rows[i]["started_at"]).is_empty())
    }
}
fn repair_case(first: bool, second: bool, repair: &str, finding: &str, commits: bool) {
    let commit = if commits {
        "git commit --allow-empty -qm delivery-commit || exit; "
    } else {
        ""
    };
    let delivery = format!(
        r#"test -f repaired && attempt=second || attempt=first; for field in ATM_PONYTAIL ATM_INTENT ATM_ISSUE_TEXT; do printenv "$field" > "$ATM_TEST_METADATA/$attempt-$field"; done; git ls-files .slop/tombstones > "$ATM_TEST_METADATA/$attempt-tombs"; test -f repaired || {{ {commit}echo delivery-finding; exit 1; }}; cat a.txt > "$ATM_TEST_OUT""#
    );
    let mut r = decision_repo(&config(&[
        (
            "typecheck",
            "test ! -f broken-check || { echo repair-check-finding; exit 1; }",
        ),
        ("delivery", &delivery),
    ]));
    let dir = r.tmp.join("metadata");
    fs::create_dir(&dir).unwrap();
    r.set("ATM_TEST_METADATA", &dir);
    let base = r.git(&["rev-parse", "HEAD"]);
    let work = cut_work(&mut r, first, second);
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "if test -f first-turn; then {}{repair}; else {work}; touch first-turn; fi",
            if first && second { "sleep 1; " } else { "" }
        ),
    );
    let (clone, id) = deliver(&r);
    metadata(&dir, "first", first.into());
    let before = r.report(&id);
    boundary(&r, &clone, &base, &before, commits);
    answer(&r, &id, "fix", (!finding.is_empty()).into());
    let rep = r.report(&id);
    assert_eq!(calls(&r), 2);
    let ds = list(&rep["decisions"]);
    assert_eq!(ds[0]["answer"], "fix");
    contains(text(&ds[0]["finding"]), &[DELIVERY]);
    assert_eq!(list(&rep["units"]).len(), 1);
    assert_eq!(rep["units"][0]["base"], base);
    if !finding.is_empty() {
        repair_question(&r, &id, &rep, finding);
        return;
    }
    assert_eq!(ds.len(), 1);
    assert_eq!(rep["failed_node"], "");
    for n in ["checks", "ponytail", "delivery"] {
        assert_eq!(node(&rep, n)["result"], "passed")
    }
    assert_eq!(
        read(r.tmp.join("order")),
        "worker\nponytail\nworker\nponytail\n"
    );
    metadata(&dir, "second", usize::from(first) + usize::from(second));
    assert_eq!(
        read(r.tmp.join("delivered")),
        if first && !second {
            "fixed\nextra\n"
        } else {
            "fixed\n"
        }
    );
    if second {
        assert_eq!(list(&rep["reproofs"]).len(), 1);
        assert_eq!(rep["reproofs"][0]["base"], base);
        assert_eq!(rep["reproofs"][0]["result"], "passed")
    }
    attempts(&r, &id, &before, &rep)
}
#[test]
fn test_run_delivery_fix_rechecks() {
    for (first, second) in [(false, false), (true, true), (true, false), (false, true)] {
        for (repair, why) in [
            ("touch repaired", ""),
            ("touch repaired broken-check", "repair-check-finding"),
            (
                "touch repaired; git add -A; git commit -qm agent-commit",
                "the agent made commits",
            ),
        ] {
            for commit in [false, true] {
                repair_case(first, second, repair, why, commit)
            }
        }
    }
}
#[test]
fn test_run_delivery_repair_resume_keeps_original_base() {
    let mut r = decision_repo(&config(&[
        (
            "typecheck",
            r#"test ! -f repaired || test -f "$ATM_TEST_LINT_OK" || { echo repair-check-finding; exit 1; }"#,
        ),
        (
            "delivery",
            r#"test -f repaired || { git commit --allow-empty -qm delivery-commit || exit; echo delivery-finding; exit 1; }; cat fix-work.txt a.txt > "$ATM_TEST_OUT""#,
        ),
    ]));
    let work = cut_work(&mut r, false, true);
    r.set("FAKE_AGENT_WORK",format!("if test -f first-turn; then touch repaired; echo kept > fix-work.txt; else {work}; touch first-turn; fi"));
    let base = r.git(&["rev-parse", "HEAD"]);
    let (clone, id) = deliver(&r);
    boundary(&r, &clone, &base, &r.report(&id), true);
    answer(&r, &id, "fix", 1);
    repair_question(&r, &id, &r.report(&id), "repair-check-finding");
    let prior = r.report(&id);
    assert_eq!(prior["resumable"], true);
    decisions(&prior);
    contains(text(&prior["decisions"][0]["finding"]), &[DELIVERY]);
    latest(&r, &id, "typecheck", "");
    write(r.tmp.join("lint-ok"), "ready");
    let ev = followed(&r, &["--resume", &id], 0);
    resumed_clone(&ev, &clone);
    assert_eq!(r.last()["outcome"], "passed");
    let rep = last_report(&r);
    assert_eq!(rep["units"][0]["resumed_from"], id);
    for k in ["units", "reproofs"] {
        assert_eq!(list(&rep[k]).len(), 1);
        assert_eq!(rep[k][0]["base"], base);
        assert_eq!(rep[k][0]["result"], "passed")
    }
    let old = r.report(&id);
    for k in ["decisions", "commands"] {
        assert_eq!(old[k], prior[k])
    }
    assert_eq!(
        node(&old, "delivery")["rows"],
        node(&prior, "delivery")["rows"]
    );
    assert_eq!(calls(&r), 2);
    for (p, want) in [
        (r.tmp.join("delivered"), "kept\nfixed"),
        (clone.join("fix-work.txt"), "kept"),
        (clone.join("a.txt"), "fixed\nextra\nmore"),
    ] {
        assert_eq!(read(p).trim_end_matches('\n'), want)
    }
}
#[test]
fn test_run_delivery_fix_requires_head() {
    let r = decision_repo(&config(&[("delivery", "echo delivery-finding; exit 1")]));
    let (clone, id) = deliver(&r);
    fs::remove_file(clone.join(".git/HEAD")).unwrap();
    answer(&r, &id, "fix", 4);
    let rep = r.report(&id);
    assert_eq!(rep["failed_node"], "delivery");
    contains(text(&rep["reason"]), &["rev-parse --verify HEAD^{commit}"]);
    assert_eq!(list(&rep["decisions"]).len(), 1);
    assert_eq!(rep["decisions"][0]["answer"], "fix");
    assert_eq!(calls(&r), 1);
    assert_eq!(read(clone.join("a.txt")), "fixed\n")
}
#[test]
fn test_checks_after_a_fix_turn_run_the_code_of_that_turn() {
    // Like cargo, `test` rebuilds its git-ignored product only when a source is newer.
    let build = r#"mkdir -p cache; if [ ! -e cache/built ] || [ -n "$(find a.txt -newer cache/built)" ]; then cp a.txt cache/built; fi"#;
    let mut r = decision_repo(&config(&[
        (
            "test",
            &format!(
                r#"{build}; test -e cache/state || echo checks > cache/state; cat cache/built cache/state > "$ATM_TEST_OUT"; sh a_test.sh"#
            ),
        ),
        ("typecheck", UNTIL),
    ]));
    commit(&r, ".gitignore", "cache/\n");
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "if test -f first-turn; then echo second >> a.txt; {build}; echo agent > cache/state; touch repaired; else {FIX_WORK}; touch first-turn; fi"
        ),
    );
    let (_, id) = ask(&r);
    let tested = r.tmp.join("delivered");
    assert_eq!(read(&tested), "fixed\nchecks\n");
    answer(&r, &id, "fix", 0);
    // The code of the fix turn, and the ignored file as it was before that turn.
    assert_eq!(read(&tested), "fixed\nsecond\nchecks\n");
}
#[test]
fn test_checks_after_a_fix_turn_rebuild_by_the_time_of_a_stamp_or_a_directory() {
    // The time that counts is not always that of a file whose content changed.
    let stamp = r#"mkdir -p cache/out; if [ ! -e cache/stamp ] || [ -n "$(find a.txt -newer cache/stamp)" ]; then cat a.txt > cache/out/built; touch cache/stamp; fi"#;
    let folder = r#"mkdir -p cache/out; if [ ! -e cache/out/built ] || [ -n "$(find a.txt -newer cache/out)" ]; then rm -f cache/out/built; cp a.txt cache/out/built; fi"#;
    for (build, turn) in [
        (stamp, stamp),
        (folder, folder),
        // Only putting `built` back gives the directory a new time.
        (folder, "echo agent > cache/out/built"),
    ] {
        let mut r = decision_repo(&config(&[
            (
                "test",
                &format!(r#"{build}; cat cache/out/built > "$ATM_TEST_OUT"; sh a_test.sh"#),
            ),
            ("typecheck", UNTIL),
        ]));
        commit(&r, ".gitignore", "cache/\n");
        r.set(
            "FAKE_AGENT_WORK",
            format!(
                "if test -f first-turn; then echo second >> a.txt; {turn}; touch repaired; else {FIX_WORK}; touch first-turn; fi"
            ),
        );
        let (_, id) = ask(&r);
        let tested = r.tmp.join("delivered");
        assert_eq!(read(&tested), "fixed\n");
        answer(&r, &id, "fix", 0);
        assert_eq!(read(&tested), "fixed\nsecond\n", "{turn}");
    }
}
// The issue gives this test word for word, with a borrow Clippy finds needless.
#[allow(clippy::needless_borrows_for_generic_args)]
#[cfg(target_os = "linux")]
#[test]
fn test_serve_does_not_hold_the_ignored_files_in_memory() {
    let mut r = decision_repo(&config(&[
        ("test", r#"sh "$FILL"; sh a_test.sh"#),
        ("typecheck", UNTIL),
        ("delivery", r#"sh "$PEAK""#),
    ]));
    commit(&r, ".gitignore", "cache/\n");
    let fill = r.tmp.join("fill.sh");
    fs::write(&fill, "mkdir -p cache; for i in $(seq 200); do test -e cache/$i || head -c 1000000 /dev/zero > cache/$i; done\n").unwrap();
    r.set("FILL", &fill);
    // Delivery writes the peak memory of its own `atm serve`, found among its parents.
    let peak = r.tmp.join("peak.sh");
    fs::write(
        &peak,
        r#"p=$$
until tr '\0' ' ' < /proc/$p/cmdline | grep -q ' serve'; do
  p=$(awk '/^PPid/{print $2}' /proc/$p/status)
  test "$p" -gt 1 || exit 1
done
awk '/^VmHWM/{print $2}' /proc/$p/status > "$ATM_TEST_OUT"
"#,
    )
    .unwrap();
    r.set("PEAK", &peak);
    // The fix turn changes one ignored file, so Checks has something to put back.
    r.set(
        "FAKE_AGENT_WORK",
        format!("test ! -f first-turn || echo agent > cache/1; {}", turns()),
    );
    let (_, id) = ask(&r);
    answer(&r, &id, "fix", 0);
    let kb: u64 = read(&r.tmp.join("delivered")).trim().parse().unwrap();
    assert!(
        kb < 100_000,
        "atm serve peaked at {kb} kB with 200 MB of ignored files"
    );
}
#[cfg(target_os = "linux")]
#[test]
fn test_serve_does_not_hold_the_ignored_files_in_memory_in_ponytail() {
    // `atm serve` starts the delivery shell itself, so it is that shell's parent.
    let mut r = decision_repo(&config(&[
        (
            "test",
            r#"mkdir -p cache; for i in $(seq 200); do test -e cache/$i || truncate -s 1000000 cache/$i; done; sh a_test.sh && ! grep broken b.txt"#,
        ),
        (
            "delivery",
            r#"{ cat a.txt b.txt; wc -c < cache/1; grep VmHWM /proc/$PPID/status; } > "$ATM_TEST_OUT""#,
        ),
    ]));
    commit(&r, ".gitignore", "cache/\n");
    let work = cut_work(&mut r, true, false);
    r.set("FAKE_AGENT_WORK", format!("{work}; echo b > b.txt"));
    // Neither file passes alone, so `undo` puts each one back and cuts it again.
    r.set(
        "FAKE_PONYTAIL_WORK",
        "echo broken > a.txt; echo broken > b.txt; echo agent > cache/1",
    );
    r.follow(&[&r.issue(ISSUE)], 0);
    let rep = last_report(&r);
    let pony = node(&rep, "ponytail");
    assert_eq!(pony["kept"], false);
    contains(text(&pony["reason"]), &["test: exit status 1"]);
    let out = read(r.tmp.join("delivered"));
    let (files, peak) = out.split_once("VmHWM:").unwrap();
    assert_eq!(files, "fixed\nextra\nmore\nb\n1000000\n");
    let kb: u64 = peak.trim().trim_end_matches(" kB").parse().unwrap();
    assert!(
        kb < 100_000,
        "atm serve peaked at {kb} kB with 200 MB of ignored files"
    );
}
const OLD_CACHE: &str = r#"test ! -e cache || exit 0
mkdir cache && cd cache
echo same > same; chmod 640 same
printf '$Id: old$\r\n\000' > ident
echo odd > "$(printf 'line\nbreak "quoted" \\ back')"
git init -q nested; echo file > nested/file; chmod 644 nested/file; head -c 2000000 /dev/urandom > nested/big
git init -q nested/inner; echo deep > nested/inner/deep
for d in nested/inner nested; do git -C $d add . && git -C $d commit -qm x; done
find . -name .git -prune -o -type f -exec touch -t 202001010000 {} +
cp -Rp . "$ATM_TEST_RUNS"
"#;
fn old_cache(delivery: &str, turn: &str) -> (Repo, String) {
    let mut r = decision_repo(&config(&[
        ("test", r#"sh "$OLD_CACHE"; sh a_test.sh"#),
        ("typecheck", UNTIL),
        ("delivery", delivery),
    ]));
    commit(&r, ".gitignore", "cache/\n");
    let old = r.tmp.join("old.sh");
    write(&old, OLD_CACHE);
    r.set("OLD_CACHE", &old);
    // The user's git may rewrite the content it adds, such as `$Id: old$`.
    let attributes = r.tmp.join("attributes");
    write(&attributes, "* ident\n");
    r.set("GIT_CONFIG_COUNT", "1");
    r.set("GIT_CONFIG_KEY_0", "core.attributesFile");
    r.set("GIT_CONFIG_VALUE_0", &attributes);
    // ATM reads each answer of git as it comes, whatever this says.
    r.set("GIT_FLUSH", "0");
    r.set(
        "FAKE_AGENT_WORK",
        format!("if test -f first-turn; then {turn}; fi; {}", turns()),
    );
    let (_, id) = ask(&r);
    (r, id)
}
#[test]
fn test_checks_put_back_ignored_files_from_the_copy_on_disk() {
    // Same content, mode and time as before the turn, and nested content stored once.
    let (r, id) = old_cache(
        r#"diff -r -x .git "$ATM_TEST_RUNS" cache && ! find cache -name .git -prune -o -type f -newer "$ATM_TEST_RUNS/same" -print | grep . && test -n "$(find cache/same -perm 640)" && test -n "$(find cache/nested/file -perm 644)" && test "$(du -sk .git/atm-files | cut -f1)" -lt 1000 && echo as before > "$ATM_TEST_OUT""#,
        "echo SAME > cache/same; touch -t 202001010000 cache/same; rm cache/line*; echo agent > cache/ident; chmod 600 cache/nested/file; echo agent > cache/nested/big; echo agent > cache/nested/inner/deep; echo agent > cache/new",
    );
    answer(&r, &id, "fix", 0);
    assert_eq!(read(r.tmp.join("delivered")), "as before\n");
}
#[test]
fn test_checks_stop_when_the_copy_on_disk_is_gone() {
    for (lost, why) in [
        (
            ".git/atm-files",
            "copy of the clone's files: fatal: not a git repository: '.git/atm-files'",
        ),
        (".git/atm-files/objects/*", "cache/same: copy of the file: "),
    ] {
        let (r, id) = old_cache("", &format!("echo agent > cache/same; rm -rf {lost}"));
        answer(&r, &id, "fix", 1);
        let rep = r.report(&id);
        assert_eq!(rep["failed_node"], "checks");
        contains(text(&rep["reason"]), &[why]);
    }
}
