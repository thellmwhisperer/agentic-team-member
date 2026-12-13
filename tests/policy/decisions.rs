use super::*;
#[path = "../common/legacy.rs"]
mod legacy;
const VALID: &str = r#"{"test_file":"a_test.sh","changed_files":["a.txt"],"summary":"s","commands_run":[],"follow_ups":[]}"#;
const ALL: &str = "approve, fix, stop";
fn calls(r: &Repo) -> usize {
    read(r.tmp.join("order"))
        .lines()
        .filter(|&l| l == "worker")
        .count()
}
fn question(r: &Repo, args: &[&str], choices: &str) -> V {
    let start = Instant::now();
    let evs = r.follow(args, 1);
    assert!(start.elapsed() < Duration::from_secs(30));
    let ev = evs
        .into_iter()
        .find(|e| e["step"] == "decision" && e["state"] == "waiting")
        .expect("waiting for decision");
    assert_eq!(ev["choices"], choices);
    ev
}
fn check(r: &Repo, args: &[&str], want: &str) {
    let o = r.cmd(args).output().unwrap();
    assert_eq!(o.status.success(), want.is_empty(), "{args:?} {o:?}");
    contains(&(stdout(&o) + &stderr(&o)), want);
}
fn red(policy: &str) -> (Repo, String) {
    let cfg = config(ATM_YAML, "typecheck", "echo failed-check-finding; exit 1");
    let r = Repo::new(
        "local",
        &format!("{cfg}ponytail: false\ndecisions:\n  {policy}\n"),
    );
    let issue = r.issue(ISSUE);
    (r, issue)
}
fn report_retries() {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}ponytail: false\ndecisions:\n  report_retries: 2\n"),
    );
    let defaults = install::sandbox(&mut r);
    write(defaults, "decisions:\n  report_retries: 0\n");
    r.set("FAKE_AGENT_ORDER", r.tmp.join("order"));
    r.set("FAKE_REPORT_1", "first invalid report");
    r.set("FAKE_REPORT_2", VALID);
    r.set("FAKE_AGENT_WORK", REPORT_WORK.replace("!= 1", "-gt 2"));
    let issue = r.issue(ISSUE);
    followed(&r, &[&issue], 0);
    let label = last(&r, "passed");
    let rep = r.report(&label);
    let log = read(r.dir(&label).join("worker.jsonl"));
    assert_eq!(calls(&r), 3);
    assert_eq!(log.matches(r#""type":"report_rejected""#).count(), 2);
    assert_eq!(rep["units"][0]["test_file"], "a_test.sh");
    followed(&r, &["--set", "decisions.report_retries=0", &issue], 0);
    assert_eq!(calls(&r), 4);
    assert_eq!(
        node(&r.report(&last(&r, "passed")), "agent")["report"],
        "missing"
    );
    let empty = r.tmp.join("empty");
    write(&empty, "");
    followed(&r, &["--rejection-message", path(&empty), &issue], 0);
    assert_eq!(calls(&r), 5);
    assert_eq!(
        node(&r.report(&last(&r, "passed")), "agent")["report"],
        "missing"
    );
}
fn rejection_log_failure() {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}decisions:\n  report_retries: 2\n"),
    );
    r.set("FAKE_AGENT_WORK", r#"rm "$TMPDIR/../worker.jsonl""#);
    r.set("FAKE_AGENT", "no-report");
    followed(&r, &[&r.issue(ISSUE)], 1);
    let rep = r.report(&last(&r, "failed"));
    assert_eq!(rep["failed_node"], "agent");
    contains(s(&rep["reason"]), "no such file or directory");
}
fn check_retries() {
    let cfg = config(
        ATM_YAML,
        "test",
        r#"echo run >> "$CHECK_ATTEMPTS"; test "$(wc -l < "$CHECK_ATTEMPTS")" -gt 2 && sh a_test.sh"#,
    );
    let cfg = config(&cfg, "typecheck", "test -f repaired")
        + "ponytail: false\ndecisions:\n  flaky_reruns: 2\n  auto_fix_rows: [typecheck]\n";
    let mut r = Repo::new("local", &cfg);
    r.set("FAKE_AGENT_ORDER", r.tmp.join("order"));
    r.set("CHECK_ATTEMPTS", r.tmp.join("test-attempts"));
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "{FIX_WORK}; if test -f first-turn; then touch repaired; else touch first-turn; fi"
        ),
    );
    followed(&r, &[&r.issue(ISSUE)], 0);
    let rep = r.report(&last(&r, "passed"));
    let rows = |name: &str| {
        arr(&rep["commands"])
            .iter()
            .filter(|c| c["name"] == name)
            .map(|c| s(&c["result"]))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows("test"), ["failed", "failed", "passed", "passed"]);
    assert_eq!(rows("typecheck"), ["failed", "passed"]);
    assert_eq!(calls(&r), 2);
    assert_eq!(arr(&rep["flaky"]).len(), 1);
    assert!(arr(&rep["decisions"]).is_empty());
}
fn fix_rounds() {
    let (r, path) = red("max_fix_rounds: 1");
    let label = ask(&r, &[&path], "failed-check-finding", 1);
    let fix = ["answer", &label, "fix", "--by", "operator"];
    check(&r, &fix, "");
    check(
        &r,
        &["attach", &label],
        &format!("Answer: atm answer {label} approve|stop --by"),
    );
    check(&r, &fix, "answer must be one of: approve, stop");
    check(&r, &["run", &path], "approve|stop --by");
    answer(&r, &label, "stop", 1);
    let rep = r.report(&label);
    assert_eq!(arr(&rep["decisions"]).len(), 2);
    assert_eq!(rep["decisions"][0]["answer"], "fix");
    assert_eq!(rep["decisions"][1]["answer"], "stop");
}
fn answer_timeout() {
    let (r, path) = red("answer_timeout: 2s");
    let ev = question(&r, &[&path], ALL);
    let label = s(&ev["run"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "answer timeout failed");
        sleep(Duration::from_millis(25));
        let runs = r.runs();
        if runs.len() == 1 && runs[0]["outcome"] == "failed" {
            break;
        }
    }
    let rep = r.report(label);
    let decisions = arr(&rep["decisions"]);
    assert_eq!(decisions.len(), 1);
    let d = &decisions[0];
    assert_eq!(d["answer"], "stop");
    assert_eq!(d["by"], "decisions.answer_timeout");
    assert_eq!(rep["resumable"], true);
    let parse = |v: &V| {
        time::OffsetDateTime::parse(s(v), &time::format_description::well_known::Rfc3339).unwrap()
    };
    assert!(parse(&d["at"]) - parse(&ev["ts"]) >= time::Duration::seconds(2));
    check(
        &r,
        &["answer", label, "approve", "--by", "operator"],
        "is not waiting for an answer",
    );
}
fn answers() {
    let (r, path) = red("answers: [fix, stop]");
    let ev = question(&r, &[&path], "fix, stop");
    let label = s(&ev["run"]);
    check(
        &r,
        &["answer", label, "approve", "--by", "operator"],
        "answer must be one of: fix, stop",
    );
    answer(&r, label, "stop", 1);
    let evs = followed(&r, &["--set", "decisions.answers=[]", &path], 1);
    assert!(!evs.iter().any(|e| e["step"] == "decision"));
    last(&r, "failed");
}
fn resume_agent() {
    let mut r = Repo::new(
        "local",
        &format!(
            "{ATM_YAML}ponytail: false\ndecisions:\n  askable_steps: [agent]\n  resumable_steps: [agent]\n  resume_any_unit: true\n"
        ),
    );
    let script = r.tmp.join("worker.sh");
    let prompt = r.tmp.join("prompt");
    r.set("REJECTION_SCRIPT", &script);
    r.set("RESUME_PROMPT_CAPTURE", &prompt);
    write(
        script,
        [
            r#"cat > "$RESUME_PROMPT_CAPTURE"
if ! test -f partial; then
  touch partial
  printf '%s\n' '{"type":"result","is_error":true,"result":"provider refused the turn"}'
  exit 0
fi
"#,
            FIX_WORK,
            r#"
if grep -q 'WITHHOLD REPORT' "$RESUME_PROMPT_CAPTURE"; then exit 0; fi
test_file=a_test.sh
if test -f c1_test.sh; then
  printf 'u2\n' >> a.txt
  test_file=c1_test.sh
fi
printf '%s[{"type":"text","text":"{\\"test_file\\":\\"%s\\"}"}]}}\n' \
  '{"type":"assistant","message":{"role":"assistant","content":' "$test_file"
"#,
        ]
        .concat(),
    );
    let issue = r.issue(ISSUE);
    let refusal = "provider refused the turn";
    followed(
        &r,
        &[
            "--set",
            "decisions.askable_steps=[]",
            "--set",
            "decisions.resumable_steps=[]",
            "--harness",
            "cursor",
            &issue,
        ],
        1,
    );
    let rep = r.report(&last(&r, "failed"));
    assert_eq!(rep["resumable"], false);
    assert!(arr(&rep["decisions"]).is_empty());
    contains(s(&rep["reason"]), refusal);
    let ev = question(&r, &["--harness", "cursor", &issue], ALL);
    let label = s(&ev["run"]);
    assert_eq!(ev["resumable"], true);
    contains(s(&ev["finding"]), refusal);
    answer(&r, label, "stop", 1);
    let resume = |test: &str, marker: &str, extra: &[&str]| {
        followed(&r, &[&["--resume", label][..], extra].concat(), 0);
        let rep = r.report(&last(&r, "passed"));
        let got = read(&prompt);
        contains(&got, marker);
        contains(&got, refusal);
        assert_eq!(rep["units"][0]["resumed_from"], label);
        assert_eq!(rep["units"][0]["test_file"], test);
    };
    resume("a_test.sh", "The previous agent turn failed.", &[]);
    legacy::point(&r, label);
    legacy::rewrite_bundle(&r, label, "history");
    check(
        &r,
        &[
            "run",
            "--resume",
            label,
            "--set",
            "decisions.resume_any_unit=false",
        ],
        "it stopped at unit 2",
    );
    let file = r.tmp.join("resume.md");
    write(&file, "CUSTOM RESUME PROMPT\n{{.Finding}}\n{{.Scratch}}\n");
    resume(
        "c1_test.sh",
        "CUSTOM RESUME PROMPT",
        &["--resume-prompt", path(&file)],
    );
    write(&file, "WITHHOLD REPORT");
    followed(&r, &["--resume", label, "--resume-prompt", path(&file)], 0);
    let rep = r.report(&last(&r, "passed"));
    assert_eq!(node(&rep, "agent")["report"], "missing");
    assert_eq!(s(&rep["units"][0]["test_file"]), "");
    write(&file, "{{");
    followed(
        &r,
        &[
            "--resume",
            label,
            "--resume-prompt",
            path(&file),
            "--set",
            "decisions.askable_steps=[]",
        ],
        1,
    );
    contains(
        s(&r.report(&last(&r, "failed"))["reason"]),
        "resume-prompt:",
    );
}
fn skip_checks() {
    let cfg = config(ATM_YAML, "test", "echo must-not-run; exit 1")
        + "ponytail: false\ndecisions:\n  skippable_steps: [checks]\n";
    let r = Repo::new("local", &cfg);
    let issue = r.issue(ISSUE);
    check(
        &r,
        &["run", "--skip", "delivery", &issue],
        r#"--skip: unknown step "delivery"; it accepts: checks"#,
    );
    followed(&r, &["--skip", "checks", &issue], 0);
    let rep = r.report(&last(&r, "passed"));
    let n = node(&rep, "checks");
    assert_eq!(n["result"], "skipped");
    assert_eq!(n["reason"], "skipped by flag: --skip checks");
    assert!(s(&n["started_at"]).is_empty());
    assert!(arr(&rep["commands"]).is_empty());
    assert_eq!(rep["units"][0]["test_file"], "a_test.sh");
}
fn invalid_rules() {
    let r = Repo::new("local", ATM_YAML);
    let issue = r.issue(ISSUE);
    for (set, msg) in [
        (
            "decisions.flaky_reruns=-1",
            "decisions.flaky_reruns must be nonnegative",
        ),
        (
            "decisions.answers=[skip]",
            r#"decisions.answers: unknown value "skip""#,
        ),
    ] {
        check(&r, &["run", "--set", set, &issue], msg);
    }
}
#[test]
fn test_decision_rules_come_from_config() {
    report_retries();
    rejection_log_failure();
    check_retries();
    fix_rounds();
    answer_timeout();
    answers();
    resume_agent();
    skip_checks();
    invalid_rules();
}
