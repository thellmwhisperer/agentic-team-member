use super::*;
#[path = "../common/legacy.rs"]
mod legacy;
use legacy::{rewrite_bundle, saved};
const SESSION: &str =
    "{\"type\":\"session\",\"id\":\"sess-1\",\"session_id\":\"sess-1\",\"thread_id\":\"sess-1\"}\n";
const E2E: &str = "e2e: 'test -f reached || { echo uncovered.go:42; exit 1; }'\n";

pub(super) fn set(yaml: &str, k: &str, v: &str) -> String {
    let mut out = String::new();
    for line in yaml.lines() {
        if line.starts_with(&format!("{k}:")) {
            out.push_str(&format!("{k}: {}", json!(v)))
        } else {
            out.push_str(line)
        }
        out.push('\n')
    }
    out
}
fn failed(r: &Repo, label: &str, args: &[&str], why: &str) -> Output {
    let o = r.direct_cmd(label, args).output().unwrap();
    assert!(!o.status.success(), "{label} {:?}", args);
    contains(&stderr(&o), why);
    o
}
fn e2e_fixture(name: &str, repair: &str) -> (Repo, String) {
    let mut cfg = set(&set(ATM_YAML, "typecheck", "true"), "lint", "true");
    if name == "no_e2e" {
        cfg = set(&cfg, "lint", "exit 1")
    } else {
        cfg += "e2e: 'test -f \"$GOCOVERDIR/test-ran\" && test -f reached || { echo uncovered.go:42; exit 1; }'\n";
        let test = match name {
            "refactor" => {
                r#"sh a_test.sh && if [ -n "$GOCOVERDIR" ] && [ "$GOCOVERDIR" != "$ATM_TEST_INHERITED_GOCOVERDIR" ]; then test -d "$GOCOVERDIR" && test ! -f "$GOCOVERDIR/test-ran" && touch "$GOCOVERDIR/test-ran"; fi"#
            }
            "test" => "echo test-red; exit 1",
            _ => {
                r#"sh a_test.sh && test -d "$GOCOVERDIR" && test ! -f "$GOCOVERDIR/test-ran" && touch "$GOCOVERDIR/test-ran""#
            }
        };
        cfg = set(&cfg, "test", test)
    }
    let mut r = Repo::new("local", &cfg);
    record(&mut r);
    r.set("ATM_TEST_INHERITED_GOCOVERDIR", "");
    if name != "missing_session" {
        r.set("FAKE_AGENT_STREAM", SESSION)
    }
    let (typ, initial, marker) = match name {
        "refactor" => ("refactor", "true", "first-turn"),
        "tests" => ("tests", "true", "first_turn_test.sh"),
        _ => ("fix", FIX_WORK, "first-turn"),
    };
    r.set(
        "FAKE_AGENT_WORK",
        format!("if test -f {marker}; then {repair}; else {initial}; touch {marker}; fi"),
    );
    let issue = r.issue(&ISSUE.replacen("Type: fix", &format!("Type: {typ}"), 1));
    (r, issue)
}
fn red_checks(failed: &str) -> usize {
    match failed {
        "" | "e2e" => 1,
        "test" => 3,
        "lint" => 2,
        _ => panic!("{failed}"),
    }
}
fn timing(ev: &V) {
    assert!(!s(&ev["started_at"]).is_empty(), "{ev}");
    assert!(ev["duration_ms"].as_u64().is_some(), "{ev}");
}
fn rows(report: &V, failed: &str, e2e: bool) {
    let mut want = vec!["test", "typecheck", "lint"];
    if e2e {
        want.insert(1, "e2e")
    }
    if !failed.is_empty() {
        want.truncate(want.iter().position(|name| *name == failed).unwrap() + 1)
    }
    let got = a(&report["commands"])
        .iter()
        .map(|cmd| {
            timing(cmd);
            s(&cmd["name"])
        })
        .collect::<Vec<_>>();
    assert_eq!(got, want.repeat(red_checks(failed)));
    if e2e && failed != "test" {
        let rows = a(&node(report, "checks")["rows"]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "e2e");
        timing(&rows[0]);
    }
}
#[test]
fn test_checks_e2e_row() {
    let r = Repo::new(
        "local",
        &format!("{ATM_YAML}e2e: echo uncovered.go:42; exit 1\n"),
    );
    let clone = r.top.join(".atm/clones/stash");
    r.git(&["clone", "-q", path(&r.top), path(&clone)]);
    let evs = r.direct("@checks", &["", "", "", "", ""], false);
    let cmds = a(&evs[0]["commands"]);
    assert_eq!(cmds.len(), 2);
    assert_eq!(cmds[0]["name"], "test");
    assert_eq!(cmds[0]["result"], "passed");
    assert_eq!(cmds[1]["name"], "e2e");
    assert_eq!(cmds[1]["result"], "failed");
    assert_eq!(cmds[1]["tail"], "uncovered.go:42");
}
#[test]
fn test_real_run_checks_restores_atm_directory() {
    let cfg = set(
        &set(ATM_YAML, "test", "test ! -e .atm && sh a_test.sh"),
        "delivery",
        r#"test "$(cat .atm/marker)" = retained && echo restored"#,
    );
    let mut r = Repo::new("local", &cfg);
    r.set(
        "FAKE_AGENT_WORK",
        format!("{FIX_WORK}; mkdir -p .atm; printf retained > .atm/marker"),
    );
    let server = r.serve();
    r.follow(&[&r.issue(ISSUE)], 0);
    let runs = r.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["outcome"], "passed");
    assert_eq!(
        read(r.dir(s(&runs[0]["run"])).join("delivery-output.txt")).trim(),
        "restored"
    );
    shutdown(&r, server)
}
pub(super) fn shutdown(r: &Repo, mut server: Child) {
    fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
    assert!(server.wait().unwrap().success())
}
#[test]
fn test_resume_e2e_agent_turn() {
    for h in ["claude", "codex", "pi", "cursor", "opencode"] {
        for repair in [false, true] {
            let mut r = Repo::new("local", &format!("{ATM_YAML}{E2E}"));
            record(&mut r);
            r.set("FAKE_AGENT_STREAM", SESSION);
            r.set("FAKE_AGENT_WORK", FIX_WORK);
            failed(&r, "failed", &["--harness", h, &r.issue(ISSUE)], "e2e:");
            if repair {
                r.set("FAKE_AGENT_WORK", "touch reached")
            }
            let turn = usize::from(h != "opencode");
            let green = repair && turn == 1;
            let evs = r.direct("resumed", &["--resume", "failed"], green);
            assert_eq!(workers(&r), 1 + turn);
            let (mut starts, mut ends) = (0, 0);
            for ev in evs.iter().filter(|e| e["step"] == "agent turn after e2e") {
                assert_eq!(ev["harness"], h);
                if ev["state"] == "started" {
                    starts += 1
                } else {
                    ends += 1;
                    timing(ev)
                }
            }
            assert_eq!((starts, ends), (turn, turn));
            assert_eq!(
                node(&r.report("resumed"), "checks")["result"],
                if green { "passed" } else { "failed" }
            );
        }
    }
}
#[test]
fn test_agent_scratch_resume() {
    for h in ["claude", "codex", "pi", "cursor"] {
        let (mut r, issue) = e2e_fixture("red_again", "true");
        r.set("FAKE_WORKER_TMPDIR", "1");
        let original = r.tmp.join("original");
        fs::create_dir(&original).unwrap();
        let env = format!("TMPDIR={}", path(&original));
        for (label, args) in [
            ("failed", vec!["--harness", h, "--env", &env, &issue]),
            ("resumed", vec!["--resume", "failed"]),
            ("repaired", vec!["--resume", "resumed"]),
        ] {
            if label == "repaired" {
                r.set("FAKE_AGENT_WORK", "touch reached");
                r.direct(label, &args, true);
            } else {
                failed(&r, label, &args, "e2e:");
            }
            let c = call(&r, "");
            let scratch = r.dir(label).join("worker-scratch");
            assert!(list(&c["env"]).contains(&format!("TMPDIR={}", path(&scratch)).as_str()));
            contains(&sent(h, &c), &format!("`{}`", path(&scratch)));
            assert!(scratch.join("test.log").exists());
            if label != "repaired" {
                assert_eq!(parse(&read(saved(&r, label)))["env"], json!([env]))
            }
        }
    }
}
#[test]
fn test_e2e_fixture_proof_types() {
    for typ in ["refactor", "tests"] {
        let (r, issue) = e2e_fixture(typ, "true");
        for (label, args) in [
            ("first", vec![issue.as_str()]),
            ("resumed", vec!["--resume", "first"]),
        ] {
            failed(&r, label, &args, "e2e:");
            rows(&r.report(label), "e2e", true);
        }
    }
}
#[test]
fn test_resume_e2e_safeguards() {
    for (name, mode, work, why) in [
        (
            "commit",
            "",
            "git add a.txt; git commit -qm forbidden",
            "made commits",
        ),
        ("invalid_report", "no-report", "true", "e2e:"),
        ("missing_session", "", "true", "e2e:"),
        ("old_bundle", "", "true", "e2e:"),
    ] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}{E2E}"));
        record(&mut r);
        if name != "missing_session" {
            r.set("FAKE_AGENT_STREAM", "{\"session_id\":\"sess-1\"}\n")
        }
        r.direct("failed", &[&r.issue(ISSUE)], false);
        if name == "old_bundle" {
            let p = saved(&r, "failed");
            let mut v = parse(&read(&p));
            for key in [
                "session_id",
                "failed_row",
                "e2e_output",
                "agent",
                "harness_args",
                "env",
            ] {
                v.as_object_mut().unwrap().remove(key);
            }
            write(p, v.to_string());
        }
        r.set("FAKE_AGENT", mode);
        r.set("FAKE_AGENT_WORK", work);
        let out = failed(&r, "resumed", &["--resume", "failed"], why);
        let skip = matches!(name, "missing_session" | "old_bundle");
        if skip {
            contains(&stdout(&out), "resume: no agent turn (")
        }
        assert_eq!(workers(&r), if skip { 1 } else { 2 });
        if name == "invalid_report" {
            let rep = r.report("resumed");
            assert_eq!(node(&rep, "agent")["result"], "passed");
            assert_eq!(node(&rep, "checks")["result"], "failed");
            assert_eq!(rep["failed_node"], "checks");
            assert_eq!(a(&rep["units"]).len(), 1);
            assert_eq!(rep["units"][0]["test_file"], "a_test.sh");
            assert!(
                !stderr(&out).contains("no JSON object")
                    && !stderr(&out).contains("agent left no report")
            )
        }
    }
}

pub(super) fn stop_waiting(r: &Repo, label: &str) {
    r.run(&["answer", label, "stop", "--by", "operator"], 0);
    let (_, end) = screen(r, label);
    assert_eq!(end["run"], label);
    assert_eq!(end["outcome"], "failed");
    assert!(!s(&end["ended"]).starts_with("0001-"));
}
fn check_follow(evs: &[V], h: &str, skip: &str, row: &str) {
    let (mut turns, mut checks, mut msg) = (0, 0, "");
    for e in evs {
        if e["step"] == "agent" && !e["message"].is_null() {
            msg = s(&e["message"])
        }
        if e["state"] != "started" || !e["check"].is_null() {
            continue;
        }
        if e["step"] == "agent turn after e2e" {
            turns += 1;
            assert_eq!(checks, 0);
            assert_eq!(e["harness"], h);
        }
        if e["step"] == "checks" {
            checks += 1
        }
    }
    if !skip.is_empty() {
        assert_eq!(msg, format!("resume: no agent turn ({skip})"))
    }
    assert_eq!(turns, usize::from(skip.is_empty()));
    assert_eq!(checks, red_checks(row));
}
fn verify_turn(r: &Repo, label: &str, h: &str, row: &str, skip: &str, screen: &str) {
    if !skip.is_empty() {
        contains(screen, &format!("resume: no agent turn ({skip})"));
        assert_eq!(workers(r), if red_checks(row) > 1 { 3 } else { 1 });
        return;
    }
    let scratch = r.dir(label).join("worker-scratch");
    let c = call(r, "");
    let want = format!(
        "Checks failed at e2e: these changed lines are not executed by any end-to-end run of the real binary. Delete them, or write the end-to-end test that reaches them from a real command. Do not touch anything else.\nuncovered.go:42\nYour scratch directory for this turn is `{}`, your `$TMPDIR`: use it for logs, outputs and files you set aside, instead of any previous scratch or the system temp directory.",
        path(&scratch)
    );
    assert_eq!(sent(h, &c), want);
    assert!(list(&c["args"]).contains(&"sess-1"));
    assert!(list(&c["env"]).contains(&format!("TMPDIR={}", path(&scratch)).as_str()));
    let log = scratch.join("test.log");
    if r.last()["outcome"] == "passed" {
        contains(
            &read(r.dir(label).join("agent-after-e2e.jsonl")),
            path(&log),
        );
        assert_eq!(
            scratch.symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        )
    } else {
        assert!(log.exists())
    }
    contains(screen, "agent turn after e2e");
    assert_eq!(workers(r), 2)
}
#[test]
fn test_run_e2e_resume() {
    for (name, h, repair, row, skip) in [
        ("green", "claude", "touch reached", "e2e", ""),
        ("codex", "codex", "touch reached", "e2e", ""),
        ("red_again", "claude", "true", "e2e", ""),
        ("refactor", "claude", "true", "e2e", ""),
        ("tests", "claude", "true", "e2e", ""),
        (
            "commits",
            "claude",
            "git add a.txt; git commit -qm forbidden",
            "e2e",
            "",
        ),
        (
            "stash",
            "claude",
            r#"mkdir -p .atm "$TMPDIR/../checks-atm""#,
            "e2e",
            "",
        ),
        ("test", "claude", "true", "test", "failed row is test"),
        (
            "missing_session",
            "claude",
            "true",
            "e2e",
            "no saved session id",
        ),
        (
            "unsupported",
            "opencode",
            "true",
            "e2e",
            "harness opencode cannot resume",
        ),
        ("no_e2e", "claude", "true", "lint", "failed row is lint"),
    ] {
        let (mut r, issue) = e2e_fixture(name, repair);
        r.set("FAKE_WORKER_TMPDIR", "1");
        let server = r.serve();
        let first = stdout(&r.run(&["run", "--harness", h, &issue], 0))
            .trim()
            .to_string();
        r.run(&["attach", &first], 1);
        assert_eq!(r.last()["failed_node"], "checks");
        stop_waiting(&r, &first);
        contains(s(&r.last()["reason"]), &format!("{row}:"));
        let rep = r.report(&first);
        assert_eq!(rep["resumable"], true);
        assert_eq!(rep["resumable_unit"], 1);
        rows(&rep, row, name != "no_e2e");
        let out = r
            .cmd(&["run", "--follow", "--resume", &first])
            .output()
            .unwrap();
        check_follow(&events(&out), h, skip, row);
        let end = r.last();
        let label = s(&end["run"]);
        assert!(!label.is_empty() && label != first);
        let (attach, outcome) = screen(&r, label);
        assert_eq!(outcome["run"], label);
        if end["failed_node"] == "checks" {
            stop_waiting(&r, label)
        }
        verify_turn(&r, label, h, row, skip, &attach);
        let end = r.last();
        let report = r.report(label);
        match name {
            "green" | "codex" => {
                assert_eq!(node(&report, "checks")["result"], "passed");
                rows(&report, "", true)
            }
            "commits" => contains(s(&end["reason"]), "made commits"),
            "stash" => {
                assert_eq!(end["failed_node"], "checks");
                contains(s(&end["reason"]), "checks artefact path already exists: ")
            }
            _ => {
                assert_eq!(end["failed_node"], "checks");
                contains(s(&end["reason"]), &format!("{row}:"))
            }
        }
        shutdown(&r, server);
    }
}
pub(super) fn followed(r: &Repo, args: &[&str], code: i32) -> String {
    let evs = r.follow(args, code);
    for ev in evs
        .iter()
        .filter(|e| e["step"] == "decision" && e["state"] == "waiting")
    {
        stop_waiting(r, s(&ev["run"]))
    }
    let last = r.last();
    assert_eq!(last["outcome"], if code == 0 { "passed" } else { "failed" });
    s(&last["run"]).into()
}
#[test]
fn test_fix_turn_starts_with_read_only_files_in_scratch() {
    let mut r = Repo::new("local", ATM_YAML);
    record(&mut r);
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            r#"{FIX_WORK}; if test -f first-turn; then
  test ! -e "$TMPDIR/cache" || exit 1
else
  mkdir -p "$TMPDIR/cache/module"
  echo cached > "$TMPDIR/cache/module/source.go"
  chmod 444 "$TMPDIR/cache/module/source.go"
  chmod 555 "$TMPDIR/cache/module" "$TMPDIR/cache"
  echo broken > a.txt
  touch first-turn
fi"#
        ),
    );
    let server = r.serve();
    let label = followed(&r, &["--harness", "claude", &r.issue(ISSUE)], 0);
    assert_eq!(workers(&r), 2);
    let rep = r.report(&label);
    assert_eq!(rep["failed_node"], "");
    assert_eq!(node(&rep, "checks")["result"], "passed");
    assert!(rep["decisions"].as_array().is_none_or(|d| d.is_empty()));
    shutdown(&r, server);
}

pub(super) const FOLLOW_ISSUE: &str = "# Retry on timeout\nType: fix\n\n## Acceptance criteria\n\n1. A retry runs once after a\ntimeout.\n2. The retry error is reported.\n";
pub(super) const CUT: &str = r#"{"findings": [{"file": "a.txt", "family": "speculative_feature", "finding": "dropped two lines", "issue_sentence": ""}], "summary": "s"}"#;
const BLOCK: &str = r#"test -z "$ATM_TEST_BLOCK_CHECK""#;
const SCOPE_WORK: &str = r#"if [ -f "$ATM_TEST_RED" ]; then eval "$ATM_TEST_UNIT2"; printf '{"test_file":"a_test.sh","follow_ups":[]}' > .atm/fake-report.json; else printf 'fixed\n' > a.txt; echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh; mkdir -p ".atm/follow-ups/1/$(dirname "$ATM_TEST_RED")"; echo 'grep -q u2 a.txt' > ".atm/follow-ups/1/$ATM_TEST_RED"; printf '{"test_file":"a_test.sh","follow_ups":[%s]}' "$ATM_TEST_FOLLOWUP" > .atm/fake-report.json; fi"#;
fn scope(r: &mut Repo, paths: &str) -> V {
    let followup = format!(
        r#"{{"title":"gap","red_test":"c1_test.sh","criterion":"The android card opens the route.","paths":{paths}}}"#
    );
    r.set("FAKE_AGENT_WORK", SCOPE_WORK);
    r.set("ATM_TEST_RED", "c1_test.sh");
    r.set("ATM_TEST_FOLLOWUP", &followup);
    parse(&followup)
}
// The direct runner also emits live command rows. Only step ends count here.
fn end<'a>(evs: &'a [V], step: &str) -> &'a V {
    let mut matches = evs.iter().filter(|e| {
        e["step"] == step
            && e["check"].is_null()
            && !e["state"].is_null()
            && e["state"] != "started"
    });
    let one = matches.next().unwrap();
    assert_eq!(matches.next(), None);
    one
}
fn absent(p: impl AsRef<Path>) {
    assert_eq!(
        p.as_ref().metadata().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    )
}
fn one_unit(evs: &[V]) {
    let checks = end(evs, "checks");
    assert_eq!(end(evs, "agent")["unit"], 1);
    assert_eq!(checks["unit"], 1);
    assert!(checks["follow_ups"].is_null() && checks["gross_lines"].is_null());
}
fn no_second_worker(r: &Repo, label: &str, evs: &[V]) {
    one_unit(evs);
    let dir = r.dir(label);
    absent(dir.join("worker-unit2.jsonl"));
    absent(r.tmp.join("call.json.scope"));
    let order = read(r.tmp.join("order"));
    assert!(
        !order.is_empty() && order.replace("worker\nponytail\n", "").is_empty(),
        "{order}"
    );
    assert!(!fs::read_dir(&dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("scope-review-unit")
    }));
    absent(dir.join("follow-ups.json"));
    assert_eq!(r.report(label)["failed_node"], "");
    let delivered = read(r.tmp.join("delivered"));
    let (title, rest) = delivered.split_once('\n').unwrap();
    assert!(title.starts_with("chore: "));
    assert_eq!(
        rest.replace("config\n", ""),
        "init\n.atm.yaml\na.txt\na_test.sh\nfixed\n"
    )
}
#[test]
fn test_follow_up_scope_resume_reviews_the_original_issue() {
    let original = "# Android card route\nType: feature\n\nScope: a.txt and c1_test.sh only.\n\n## Acceptance\n\n1. The android card opens the route.\n";
    let changed = original.replacen("a.txt and", "a.txt, b.txt and", 1);
    let cfg = set(
        ATM_YAML,
        "delivery",
        r#"{ git log --format=%s; git ls-files; git show HEAD:a.txt; } > "$ATM_TEST_DELIVERED""#,
    );
    let mut r = Repo::new(ORIGIN, &cfg);
    record(&mut r);
    let mut next = scope(&mut r, r#"["a.txt","b.txt"]"#);
    r.set("ATM_TEST_UNIT2", "echo u2 >> a.txt");
    r.set("ATM_TEST_DELIVERED", r.tmp.join("delivered"));
    r.set("FAKE_SCOPE", "issue");
    let evs = r.direct("t", &[&r.issue(original)], true);
    no_second_worker(&r, "t", &evs);
    r.set("ATM_TEST_BLOCK_CHECK", "1");
    write(r.top.join(".atm.yaml"), set(&cfg, "typecheck", BLOCK));
    r.git(&["add", ".atm.yaml"]);
    r.git(&["commit", "-qm", "config"]);
    let evs = r.direct("failed", &[&r.issue(original)], false);
    end(&evs, "agent");
    let check = end(&evs, "checks");
    assert_eq!(check["state"], "failed");
    assert!(check["follow_ups"].is_null());
    contains(s(&check["error"]), "typecheck");
    assert!(!s(&check["error"]).contains("follow"));
    absent(r.dir("failed").join("follow-ups.json"));
    r.set("ATM_TEST_BLOCK_CHECK", "");
    next["test"] = json!("grep -q u2 a.txt\n");
    next["verified"] = json!(true);
    next["scope"] = json!({"paths":["a.txt","b.txt","c1_test.sh"],"approved":false,"reason":"b.txt is outside Scope: a.txt and c1_test.sh only."});
    let p = saved(&r, "failed");
    let mut point = parse(&read(&p));
    point["follow_up"] = next;
    write(p, point.to_string());
    let evs = r.direct("resumed", &["--resume", "failed", &r.issue(&changed)], true);
    one_unit(&evs);
    let agent = end(&evs, "agent");
    assert!(!agent["resumed_from"].is_null());
    assert_eq!(agent["report"], point["report"]);
    let dir = r.dir("resumed");
    for name in ["follow-ups.json", "brief-unit-2.md", "resume"] {
        absent(dir.join(name))
    }
    no_second_worker(&r, "resumed", &evs);
    let brief = read(dir.join("brief.md"));
    contains(&brief, "a.txt and");
    assert!(!brief.contains("b.txt and"));
}
#[test]
fn test_follow_up_scope_resume_requires_saved_original_issue() {
    let issue = "# Android card route\nType: feature\n\nScope: android/** and the plugin only.\n\n## Acceptance\n\n1. The android card opens the route.\n";
    let mut r = Repo::new(ORIGIN, &set(ATM_YAML, "lint", "false"));
    scope(&mut r, r#"["a.txt"]"#);
    failed(&r, "t", &[&r.issue(issue)], "lint");
    let p = saved(&r, "t");
    let mut point = parse(&read(&p));
    point.as_object_mut().unwrap().remove("original");
    write(p, point.to_string());
    let changed = issue.replacen("android/** and the plugin only", "all files", 1);
    let out = failed(
        &r,
        "resumed",
        &["--resume", "t", &r.issue(&changed)],
        "saved original issue text is missing",
    );
    assert!(out.stdout.is_empty());
    absent(r.dir("resumed"))
}
#[test]
fn test_run_discards_a_cut_that_undoes_an_earlier_unit() {
    let cfg = set(
        &set(
            ATM_YAML,
            "test",
            "for f in *_test.sh; do sh $f || exit 1; done",
        ),
        "delivery",
        "sh regression_test.sh && test ! -e second_test.sh",
    );
    let mut r = Repo::new(ORIGIN, &cfg);
    write(r.top.join("source.txt"), "broken\n");
    r.git(&["add", "source.txt"]);
    r.git(&["commit", "-q", "-m", "source"]);
    r.set("FAKE_AGENT_WORK",r#"if [ -f second_test.sh ]; then echo second >> source.txt; printf '{"test_file":"second_test.sh","follow_ups":[]}' > .atm/fake-report.json; else printf 'fixed\nextra\nmore\n' > source.txt; echo 'grep -q fixed source.txt && ! grep -q broken source.txt' > regression_test.sh; mkdir -p .atm/follow-ups/1; echo 'grep -q second source.txt' > .atm/follow-ups/1/second_test.sh; printf '{"test_file":"regression_test.sh","follow_ups":[{"title":"gap","red_test":"second_test.sh","criterion":"A retry runs once after a timeout."}]}' > .atm/fake-report.json; fi"#);
    r.set(
        "FAKE_PONYTAIL_WORK",
        r#"printf 'broken\nsecond\n' > source.txt"#,
    );
    r.set(
        "FAKE_PONYTAIL_REPORT",
        CUT.replacen("a.txt", "source.txt", 1),
    );
    let evs = r.direct("t", &[&r.issue(FOLLOW_ISSUE)], true);
    let p = end(&evs, "ponytail");
    assert_eq!(p["kept"], false);
    contains(s(&p["reason"]), "test:")
}
#[test]
fn test_resume_keeps_a_failed_units_follow_ups_until_its_report_replaces_them() {
    let cfg = set(
        &set(
            ATM_YAML,
            "delivery",
            r#"git show HEAD:a.txt > "$ATM_TEST_OUT""#,
        ),
        "lint",
        BLOCK,
    );
    let mut r = Repo::new(ORIGIN, &cfg);
    let delivered = r.tmp.join("delivered");
    r.set("ATM_TEST_OUT", &delivered);
    r.set("ATM_TEST_BLOCK_CHECK", "1");
    r.direct("failed", &[&r.issue(FOLLOW_ISSUE)], false);
    // Repo pins the global git config to its own temporary HOME.
    r.git(&["config", "--global", "core.autocrlf", "true"]);
    r.set("ATM_TEST_BLOCK_CHECK", "");
    r.direct("resumed", &["--resume", "failed"], true);
    assert_eq!(read(delivered), "fixed\n");
}

fn historical_refused(r: &Repo, label: &str) {
    let n = r.runs().len();
    let old = label.to_owned() + "-unit2";
    copy_tree(&r.dir(label), &r.dir(&old));
    rewrite_bundle(r, &old, "history");
    let kept = || {
        ["report.json", "resume/resume.json", "resume/work.bundle"]
            .map(|name| fs::read(r.dir(&old).join(name)).unwrap())
    };
    let before = kept();
    let o = r.run(&["run", "--follow", "--resume", &old], 2);
    assert!(!stdout(&o).contains("\"step\""));
    contains(
        &stderr(&o),
        &format!("cannot resume run {old}: it stopped at unit 2"),
    );
    contains(
        &stderr(&o),
        "follow-ups were retired, so launch the issue again",
    );
    assert_eq!(kept(), before);
    assert_eq!(r.runs().len(), n);
    for name in ["call.json", "call.json.ponytail", "delivered"] {
        absent(r.tmp.join(name))
    }
}
#[test]
fn test_resume_historical_unit() {
    let cfg = set(
        &set(
            ATM_YAML,
            "typecheck",
            r#"test ! -f "$ATM_TEST_LINT" && { test ! -f "$ATM_TEST_COMMIT" || git commit --allow-empty -qm lint; }"#,
        ),
        "delivery",
        r#"{ git log --format=%s; cat a.txt; ls; } > "$ATM_TEST_OUT""#,
    );
    let mut r = Repo::new(ORIGIN, &cfg);
    record(&mut r);
    for (key, name) in [
        ("ATM_TEST_LINT", "lint"),
        ("ATM_TEST_COMMIT", "commit"),
        ("ATM_TEST_OUT", "delivered"),
        ("ATM_TEST_STUCK", "stuck"),
    ] {
        r.set(key, r.tmp.join(name))
    }
    let note = r#"printf '{"test_file":"a_test.sh","summary":"The retry error is not reported yet.","follow_ups":[{"title":"gap","red_test":"c1_test.sh","criterion":"A retry runs once after a timeout.","paths":["a.txt"]}]}' > .atm/fake-report.json"#;
    r.set("FAKE_AGENT_WORK",format!(r#"test -f "$ATM_TEST_STUCK" || {{ {FIX_WORK}; mkdir -p .atm/follow-ups/1; echo false > .atm/follow-ups/1/c1_test.sh; {note}; }}"#));
    r.set("FAKE_PONYTAIL_WORK", ": > a.txt");
    r.set("FAKE_PONYTAIL_REPORT", CUT);
    let server = r.serve();
    let lint = r.tmp.join("lint");
    let delivered = r.tmp.join("delivered");
    write(&lint, "");
    let first = followed(&r, &[&r.issue(FOLLOW_ISSUE)], 1);
    let point = legacy::point(&r, &first);
    fs::remove_file(r.tmp.join("call.json")).unwrap();
    historical_refused(&r, &first);
    let again = followed(&r, &["--resume", &first], 1);
    let rep = r.report(&again);
    assert_eq!(rep["failed_node"], "checks");
    contains(s(&rep["reason"]), "typecheck");
    let u = &rep["units"][0];
    assert_eq!(u["test_file"], "a_test.sh");
    assert_eq!(u["base"], point["base"]);
    assert!(u["red"].is_null() && u["green"].is_null());
    absent(&delivered);
    fs::remove_file(lint).unwrap();
    let passed = followed(&r, &["--resume", &again], 0);
    let rep = r.report(&passed);
    let pony = node(&rep, "ponytail");
    assert_eq!(pony["kept"], false);
    contains(s(&pony["reason"]), "test");
    fs::remove_file(&delivered).unwrap();
    write(r.tmp.join("stuck"), "");
    for (change, why) in [
        ("original-regression", "test: exit status 1"),
        ("command-commit", "the commands made commits"),
    ] {
        let label = format!("{first}-{change}");
        copy_tree(&r.dir(&first), &r.dir(&label));
        rewrite_bundle(&r, &label, change);
        let rep = r.report(&followed(&r, &["--resume", &label], 1));
        assert_eq!(rep["failed_node"], "checks");
        contains(s(&rep["reason"]), why);
        absent(&delivered);
    }
    shutdown(&r, server)
}

// Go's internal Attach consumes "line" frames from the server, without the CLI's rendering.
pub(super) fn screen(r: &Repo, label: &str) -> (String, V) {
    let mut c = socket(r);
    writeln!(&mut c, "{}", json!({"cmd":"attach","run":label})).unwrap();
    let mut text = String::new();
    for line in BufReader::new(c).lines() {
        let msg = parse(&line.unwrap());
        assert!(msg["error"].is_null(), "{msg}");
        if let Some(l) = msg["line"].as_str() {
            text.push_str(l);
            text.push('\n')
        }
        if let Some(run) = msg.get("run") {
            return (text, run.clone());
        }
    }
    panic!("Attach ended without outcome for {label}")
}
