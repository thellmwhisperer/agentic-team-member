use super::*;
use std::os::unix::fs::PermissionsExt;
const PROJECT: &str = "https://example.com/owner/repo.git";
const CUT: &str = r#"{"findings": [{"file": "a.txt", "family": "speculative_feature", "finding": "dropped two lines", "issue_sentence": ""}], "summary": "s"}"#;
const TWO: &str = r#"{"findings": [{"file": "a.txt", "family": "speculative_feature", "finding": "dropped two lines", "issue_sentence": ""},{"file": "c.txt", "family": "speculative_feature", "finding": "touches the issue", "issue_sentence": "Retry once."}], "summary": "s"}"#;
const FIX: &str = "echo fixed > a.txt";
const WORK: &str = "printf 'fixed\\nextra\\nmore\\n' > a.txt";
const CHANGED: &str = "unit 1: test a_test.sh changed since it was recorded";
fn quoted() -> String {
    CUT.replace(
        r#""issue_sentence": """#,
        r#""issue_sentence": "Retry once.""#,
    )
}
fn missing() -> String {
    CUT.replace(r#", "issue_sentence": """#, "")
}
fn steps(out: &Output) -> Vec<V> {
    events(out)
        .into_iter()
        .filter(|e| e["state"].is_string() && e.get("check").is_none())
        .collect()
}
fn end(out: &Output) -> V {
    let ev = steps(out);
    assert_eq!(ev.len(), 12, "{ev:?}");
    assert_eq!(ev[9]["step"], "checks");
    assert_eq!(ev[9]["state"], "passed");
    assert_eq!(ev[10]["step"], "ponytail");
    assert_eq!(ev[10]["state"], "started");
    assert_eq!(ev[11]["step"], "ponytail");
    ev[11].clone()
}
#[test]
fn test_run_ponytail_follows_the_checks() {
    for harness in ["claude", "codex", "opencode", "pi"] {
        let r = Repo::new(PROJECT, ATM_YAML);
        let out = output(
            &mut r.direct_cmd("t", &["--harness", harness, &r.issue(ISSUE)]),
            0,
        );
        let e = end(&out);
        let dir = r.dir("t");
        let log = dir.join("ponytail.jsonl");
        assert_eq!(e["state"], "passed");
        assert_eq!(e["kept"], false);
        assert!(log.is_file());
        assert_eq!(e["log"], path(&log));
        let brief = read(dir.join("brief-ponytail.md")).replace("\r\n", "\n");
        for want in [
            "### Retry on timeout\n\nType: fix\nRetry once.",
            "-broken\n+fixed",
            "`ponytail-review`",
            "`speculative_feature`",
            "no new files",
            "`git commit`",
            "Never cut code that does what a sentence of the issue asks",
            "\"issue_sentence\"",
            "## SCOPE\n- Read, search and run only inside this clone: never the repository around it, `.atm/runs/` or another clone.\n- No network, except the project's package manager installing a dependency.",
            "- Writing or changing files through shell commands (heredocs, `cat >`, `sed -i`, `python -c` and the like). Use your edit and write tools.",
            "- A URL inside any shell command. ATM ends the run on it, even with no network access. A URL may appear only in files written with your edit tools.",
            "- Running a command in the background, or ending your turn while one runs. Run every command in the foreground. Your turn ends only with the report.",
        ] {
            contains(&brief, want);
        }
    }
}
#[test]
fn test_run_skips_ponytail_when_a_checks_fails() {
    let mut r = Repo::new(PROJECT, &config(ATM_YAML, "lint", "false"));
    r.set("FAKE_AGENT_CALL", r.tmp.join("call.json"));
    let out = output(&mut r.direct_cmd("t", &[&r.issue(ISSUE)]), 1);
    assert!(stderr(&out).trim_start().starts_with("lint: "), "{out:?}");
    let ev = steps(&out);
    assert!(ev.len() >= 10);
    assert_eq!(ev[7]["step"], "agent");
    assert_eq!(ev[7]["state"], "passed");
    assert_eq!(ev[8]["step"], "checks");
    assert_eq!(ev[8]["state"], "started");
    assert_eq!(ev[9]["step"], "checks");
    assert_eq!(ev[9]["state"], "failed");
    assert_eq!(ev.last().unwrap()["step"], "checks");
    assert_eq!(ev.last().unwrap()["state"], "failed");
    assert!(!r.tmp.join("call.json.ponytail").exists());
}
#[test]
fn test_run_dies_when_the_ponytail_agent_fails() {
    let finding = |file: &str, family: &str| {
        format!(
            r#"{{"findings": [{{"file": "{file}", "family": "{family}", "finding": "f"}}], "summary": "s"}}"#
        )
    };
    for (mode, work, report, why) in [
        ("fail", "", "", "exit code 3"),
        ("hang", "", "", "hung"),
        ("no-report", "", "", "no report"),
        ("", "", r#"{"findings": []}"#, "summary"),
        (
            "",
            "",
            r#"{"findings": [], "summary": "s", "cuts": 1}"#,
            "cuts",
        ),
        ("", "", &finding("a.txt", "bloat"), "bloat"),
        ("", "", &finding("c.txt", "speculative_feature"), "c.txt"),
        ("", "", &CUT.replace("dropped", r"a\nb"), "one line"),
        (
            "",
            "echo fixed > a.txt; git add -A; git commit -qm cut",
            CUT,
            "commits",
        ),
    ] {
        let mut cfg = ATM_YAML.to_string();
        if mode == "hang" {
            cfg += "limits:\n  hang: 3s\n";
        }
        let mut r = Repo::new(PROJECT, &cfg);
        r.set("FAKE_PONYTAIL", mode);
        r.set("FAKE_PONYTAIL_WORK", work);
        r.set("FAKE_PONYTAIL_REPORT", report);
        let out = output(&mut r.direct_cmd("t", &[&r.issue(ISSUE)]), 2);
        contains(&stderr(&out), why);
        let e = end(&out);
        assert_eq!(e["state"], "failed");
        assert_eq!(e["error"], stderr(&out).trim_end());
        assert_eq!(
            fs::read_dir(r.top.join(".atm/clones"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| f.path().is_dir())
                .count(),
            0
        );
    }
}
#[test]
fn test_ponytail_brief_names_the_frozen_test() {
    let mut r = Repo::new(PROJECT, ATM_YAML);
    r.set("FAKE_AGENT_WORK",r#"echo fixed > a.txt; echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > regression_test.sh; mkdir -p .atm; printf '{"test_file":"regression_test.sh","follow_ups":[]}' > .atm/fake-report.json"#);
    r.direct("t", &[&r.issue(ISSUE)], true);
    contains(
        &read(r.dir("t").join("brief-ponytail.md")).replace("\r\n", "\n"),
        "- Do not change `regression_test.sh`: the test the worker reported as its proof stays byte for byte",
    );
}
struct Unit {
    r: Repo,
    dir: PathBuf,
    sha: String,
    settings: V,
}
impl Unit {
    fn new(work: &str, report: &str) -> Self {
        let mut r = Repo::new(PROJECT, ATM_YAML);
        write(r.top.join("b.txt"), "b\n");
        r.git(&["add", "b.txt"]);
        r.git(&["commit", "-q", "-m", "b"]);
        let sha = r.git(&["rev-parse", "HEAD"]);
        let dir = r.top.join(".atm/clones/unit");
        r.git(&["clone", "-q", "--no-local", "-b", "main", ".", path(&dir)]);
        r.git(&["-C", path(&dir), "checkout", "-q", "--detach", &sha]);
        let exclude = dir.join(".git/info/exclude");
        write(
            &exclude,
            fs::read_to_string(&exclude).unwrap_or_default() + "\n/.atm/\n",
        );
        output(
            r.command("sh")
                .current_dir(&dir)
                .args(["-c", &format!("{WORK}{FIX_TEST}")]),
            0,
        );
        r.set("FAKE_PONYTAIL_WORK", work);
        r.set("FAKE_PONYTAIL_REPORT", report);
        Self {
            r,
            dir,
            sha,
            settings: json!({}),
        }
    }
    fn git(&self, args: &[&str]) -> String {
        stdout(&output(
            self.r.command("git").current_dir(&self.dir).args(args),
            0,
        ))
        .trim()
        .to_owned()
    }
    fn sh(&self, script: &str) {
        output(
            self.r
                .command("sh")
                .current_dir(&self.dir)
                .args(["-c", script]),
            0,
        );
    }
    fn state(&self) -> String {
        let head = self.git(&["rev-parse", "HEAD"]);
        let staged = self.git(&["diff", "--cached", "--name-status"]);
        self.git(&["add", "-A"]);
        let tree = self.git(&["write-tree"]);
        self.git(&["reset", "-q"]);
        format!("{head}\n{staged}\n{tree}")
    }
    fn no_identity(&mut self) {
        for name in [
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_COMMITTER_NAME",
            "GIT_COMMITTER_EMAIL",
            "EMAIL",
        ] {
            self.r.env.remove(name);
        }
        self.r.set("XDG_CONFIG_HOME", self.r.tmp.join("xdg"));
        self.r.set("GIT_CONFIG_NOSYSTEM", "1");
    }
    fn identity(&mut self) {
        self.no_identity();
        self.r.git(&["config", "user.name", "Repo Dev"]);
        self.r.git(&["config", "user.email", "dev@example.com"]);
    }
    fn hook(&mut self, script: &str) {
        self.identity();
        let p = self.r.top.join(".git/hooks/commit-msg");
        write(&p, format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
        self.settings["delivery"]["commit_hooks"] = json!("run");
    }
    fn execute(&self, mode: &str, code: i32) -> Output {
        output(
            &mut self.r.direct_cmd(
                "@cuts",
                &[
                    mode,
                    &self.settings.to_string(),
                    path(&self.r.tmp.join("proof")),
                ],
            ),
            code,
        )
    }
    fn ev(&self, mode: &str) -> V {
        events(&self.execute(mode, 0)).pop().unwrap()
    }
    fn run(&self) -> V {
        self.ev("run")
    }
    fn report(&self) -> V {
        self.execute("report", 0);
        node(&self.r.report("t"), "ponytail").clone()
    }
    fn kept(&self, extra: bool) {
        assert_eq!(self.git(&["rev-parse", "HEAD~2"]), self.sha);
        assert_eq!(self.git(&["show", "HEAD~1:a.txt"]), "fixed\nextra\nmore");
        assert_eq!(self.git(&["show", "HEAD:a.txt"]), "fixed");
        let msg = if extra {
            "ponytail: 2 cuts\n\n- a.txt: dropped two lines (speculative_feature)\n- c.txt: touches the issue (speculative_feature)"
        } else {
            "ponytail: 1 cuts\n\n- a.txt: dropped two lines (speculative_feature)"
        };
        assert_eq!(self.git(&["log", "-1", "--format=%B"]), msg);
        let diff = self.git(&["diff", "--name-only", "HEAD~1", "HEAD"]);
        contains(&diff, "a.txt");
        for name in diff.lines() {
            assert!(
                name == "a.txt"
                    || extra && name == "c.txt"
                    || name.starts_with(".slop/tombstones/"),
                "{name}"
            )
        }
        assert_eq!(self.git(&["status", "--porcelain"]), "");
    }
}
#[test]
fn test_ponytail_keeps_a_shorter_green_cut() {
    let mut u = Unit::new(FIX, CUT);
    u.identity();
    let ev = u.run();
    assert_eq!(ev["kept"], true, "{ev}");
    u.kept(false);
    assert_eq!(
        u.git(&["log", "-1", "--format=%B", "HEAD~1"]),
        "chore: Retry on timeout"
    );
    let files = u.git(&["show", "--name-only", "--format=", "HEAD"]);
    let names = files.split_whitespace().collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    assert!(names[0].starts_with(".slop/tombstones/T-PONYTAIL-"));
    assert_eq!(names[1], "a.txt");
    let tomb = u.git(&["show", &format!("HEAD:{}", names[0])]);
    for want in [
        "family: speculative_feature",
        "artifact: \"a.txt\"",
        "\"dropped two lines\"",
    ] {
        contains(&tomb, want)
    }
    let id = "Repo Dev <dev@example.com> Repo Dev <dev@example.com>";
    assert_eq!(
        u.git(&["log", "-2", "--format=%an <%ae> %cn <%ce>"]),
        format!("{id}\n{id}")
    );
}
#[test]
fn test_tombstones_name_no_producer() {
    let u = Unit::new("", "");
    write(u.dir.join("a.txt"), "fixed\n");
    let ev = u.ev("tomb");
    assert_eq!(arr(&ev["tombstones"]).len(), 1);
    let text = read(u.dir.join(s(&ev["tombstones"][0])));
    contains(
        &text,
        "  what_went_wrong: \"A coding agent wrote it and the ponytail pass cut it before delivery.\"\n",
    );
    assert!(!text.to_lowercase().contains("atm"));
}
#[test]
fn test_reprove_fails_when_a_prior_unit_test_commits() {
    let mut u = Unit::new(FIX, "");
    u.settings["test"] = json!(
        "sh a_test.sh && git -c user.name=Test -c user.email=test@example.com commit --allow-empty -qm test"
    );
    let ev = u.ev("reprove");
    contains(s(&ev["reason"]), "the commands made commits");
    assert_ne!(u.git(&["rev-parse", "HEAD"]), u.sha);
}
#[test]
fn test_reprove_hides_atm_from_an_earlier_unit() {
    let u = Unit::new("", "");
    u.sh("mkdir -p .atm/follow-ups/1; echo f > .atm/follow-ups/1/fixture.txt; echo 'grep -q fixed a.txt && ! grep -q broken a.txt && cat .atm/follow-ups/1/fixture.txt' > a_test.sh");
    let ev = u.ev("reprove");
    assert!(s(&ev["reason"]).starts_with("test:"), "{ev}");
    assert_eq!(read(u.dir.join(".atm/follow-ups/1/fixture.txt")), "f\n");
}
#[test]
fn test_ponytail_discards_cut_when_a_chained_unit_changes_earlier_test() {
    let u = Unit::new(FIX, CUT);
    let proof = read(u.dir.join("a_test.sh"));
    write(u.r.tmp.join("proof"), &proof);
    write(u.dir.join("a_test.sh"), proof + "# unit 2\n");
    let before = u.state();
    let ev = u.ev("earlier");
    assert_eq!(ev["kept"], false);
    contains(s(&ev["reason"]), "unit 1: test a_test.sh changed");
    assert_eq!(u.state(), before);
}

#[test]
fn test_ponytail_discards_a_cut_that_does_not_hold() {
    let inject = "; echo injected > cache/injected.txt; echo new > cache/old.txt";
    for (work, report, why) in [
        ("echo extra >> a.txt", CUT, "shorten"),
        (FIX, "", "no finding"),
        ("echo broken > a.txt", CUT, "test:"),
        (&format!("{FIX}{inject}"), CUT, ""),
        (&format!("echo extra >> a.txt{inject}"), CUT, "shorten"),
        ("rm a.txt", CUT, "deletes a.txt"),
        (
            FIX,
            &CUT.replace(
                r#""issue_sentence": """#,
                r#""issue_sentence": "token() never returns an expired token""#,
            ),
            "",
        ),
        (FIX, &missing(), "lacks issue_sentence"),
    ] {
        let u = Unit::new(work, report);
        u.sh("echo cache/ >> .git/info/exclude; mkdir cache; echo old > cache/old.txt");
        let old = read(u.dir.join("cache/old.txt"));
        let before = u.state();
        let ev = u.run();
        assert!(!u.dir.join("cache/injected.txt").exists());
        assert_eq!(ev["kept"], why.is_empty(), "{work}: {ev}");
        if why.is_empty() {
            u.kept(false);
            continue;
        }
        contains(s(&ev["reason"]), why);
        assert_eq!(u.state(), before);
        assert_eq!(read(u.dir.join("cache/old.txt")), old);
        assert!(!u.dir.join(".slop").exists());
    }
}
#[test]
fn test_ponytail_keeps_a_cut_under_the_delivery_rules() {
    let mut u = Unit::new(FIX, CUT);
    let hooked = u.r.tmp.join("hooked");
    u.hook(&format!("head -n 1 \"$1\" >> '{}'", hooked.display()));
    u.settings["delivery"]["checks_may_commit"] = json!(true);
    u.settings["lint"] = json!(
        "git -c user.name=Check -c user.email=check@example.com commit -q --allow-empty -m check-commit"
    );
    let ev = u.run();
    assert_eq!(ev["kept"], true);
    assert_eq!(
        u.git(&["log", "--format=%s", &format!("{}..HEAD", u.sha)]),
        "ponytail: 1 cuts\nchore: Retry on timeout\ncheck-commit"
    );
    assert_eq!(read(hooked), "chore: Retry on timeout\nponytail: 1 cuts\n");
}
#[test]
fn test_ponytail_leaves_no_commit_when_a_hook_refuses_the_cut() {
    let mut u = Unit::new(FIX, CUT);
    u.hook("! grep -q '^ponytail:' \"$1\"");
    u.execute("run", 1);
    assert_eq!(u.git(&["rev-parse", "HEAD"]), u.sha);
    assert_eq!(u.git(&["diff", "--cached", "--name-only"]), "");
}
#[test]
fn test_ponytail_dies_without_the_repository_identity_before_committing() {
    for (email, why) in [("", "identity"), ("atm@localhost", "@localhost")] {
        let mut u = Unit::new(FIX, CUT);
        u.no_identity();
        if !email.is_empty() {
            u.r.git(&["config", "user.name", "atm"]);
            u.r.git(&["config", "user.email", email]);
        }
        contains(&stderr(&u.execute("run", 1)), why);
        assert_eq!(u.git(&["rev-parse", "HEAD"]), u.sha);
    }
}
#[test]
fn test_ponytail_restores_rejected_test_bytes() {
    for autocrlf in ["false", "true"] {
        for eol in ["\n", "\r\n"] {
            for work in ["echo bad > a_test.sh", "rm a_test.sh"] {
                let u = Unit::new(&format!("{FIX}; {work}"), CUT);
                u.git(&["config", "core.autocrlf", autocrlf]);
                let path = u.dir.join("a_test.sh");
                let want = format!("grep -q fixed a.txt && ! grep -q broken a.txt # proof{eol}");
                write(&path, &want);
                let ev = u.run();
                assert_eq!(ev["kept"], true, "{ev}");
                assert_eq!(read(path), want);
                u.kept(false);
            }
        }
    }
}
#[test]
fn test_ponytail_judges_a_cut_per_file() {
    let longer = format!(
        "printf 'fixed\\nextra\\nmore\\n{}' > a.txt; echo x > a_test.sh",
        "extra\\n".repeat(5)
    );
    for (work, report, why, seed, body) in [
        ("echo fixed > a.txt; echo bad > a_test.sh", CUT, "", "", ""),
        (
            "echo fixed > a.txt; echo cut > c.txt",
            TWO,
            "",
            "c.txt",
            "stay\n",
        ),
        ("echo fixed > a.txt; echo c > c.txt", CUT, "", "", ""),
        ("echo fixed > a.txt; rm b.txt", CUT, "", "", ""),
        (FIX, &quoted(), "", "", ""),
        (
            &longer,
            CUT,
            "shorten",
            "a_test.sh",
            &"grep -q fixed a.txt && ! grep -q broken a.txt\n".repeat(10),
        ),
        (
            "echo broken > a.txt; echo bad > a_test.sh",
            CUT,
            "test:",
            "",
            "",
        ),
    ] {
        let u = Unit::new(work, report);
        if !seed.is_empty() {
            write(u.dir.join(seed), body);
        }
        let before = u.state();
        let ev = u.run();
        assert_eq!(ev["kept"], why.is_empty(), "{work}: {ev}");
        if !why.is_empty() {
            contains(s(&ev["reason"]), why);
            assert_eq!(u.state(), before);
            continue;
        }
        if report == TWO {
            assert_eq!(u.git(&["show", "HEAD:c.txt"]), "cut");
            assert!(
                u.git(&["log", "-1", "--format=%B"])
                    .starts_with("ponytail: 2 cuts")
            );
        }
        u.kept(report == TWO);
    }
}
#[test]
fn test_ponytail_keeps_a_cut_that_quotes_the_issue() {
    let u = Unit::new(FIX, &quoted());
    assert_eq!(u.run()["kept"], true);
    u.kept(false);
}
#[test]
fn test_ponytail_decision_persists_in_report() {
    for (work, report, why, after) in [
        (FIX, CUT, "", 0),
        (
            "",
            CUT,
            "the cut does not shorten the diff: 2 net added lines, 2 before",
            2,
        ),
        (FIX, &quoted(), "", 0),
        ("echo bad > a_test.sh", CUT, CHANGED, 0),
        (
            "echo fixed > a.txt; mkdir -p .atm; echo injected > .atm/injected.txt",
            CUT,
            "",
            0,
        ),
        ("echo broken > a.txt", CUT, "test: exit status 1", 0),
    ] {
        let u = Unit::new(work, report);
        if why == CHANGED {
            u.sh("echo fixed > a.txt; printf 'true\ntrue\n' >> a_test.sh");
        }
        let n = u.report();
        assert_eq!(n["kept"], why.is_empty(), "{n}");
        assert_eq!(n["reason"], why);
        assert_eq!(n["net_lines"], json!([2, after]));
        assert_eq!(
            n["findings"],
            serde_json::from_str::<V>(report).unwrap()["findings"]
        );
        if why.is_empty() {
            assert_eq!(n["rejected_files"], json!([]));
        }
    }
}
#[test]
fn test_ponytail_rejected_files_in_report() {
    let test = json!({"path":"a_test.sh","reason":CHANGED});
    for (work, report, kept, rejected) in [
        (FIX, CUT, true, json!([])),
        ("", CUT, false, json!([])),
        (
            "echo fixed > a.txt; echo bad > a_test.sh",
            CUT,
            true,
            json!([test]),
        ),
        (
            "echo fixed > a.txt; rm b.txt",
            CUT,
            true,
            json!([{"path":"b.txt","reason":"the cut deletes b.txt"}]),
        ),
        (
            "echo fixed > a.txt; echo new > c.txt",
            CUT,
            true,
            json!([{"path":"c.txt","reason":"the cut adds c.txt"}]),
        ),
        (
            "echo fixed > a.txt; echo changed > b.txt",
            CUT,
            true,
            json!([{"path":"b.txt","reason":"the cut touches b.txt, outside the run's diff"}]),
        ),
        (FIX, &quoted(), true, json!([])),
        (
            "echo broken > a.txt; echo bad > a_test.sh",
            CUT,
            false,
            json!([{"path":"a.txt","reason":"test: exit status 1"},test]),
        ),
    ] {
        let n = Unit::new(work, report).report();
        assert_eq!(n["kept"], kept, "{work}: {n}");
        assert_eq!(n["rejected_files"], rejected, "{work}");
        assert_eq!(n["reason"].as_str().unwrap().is_empty(), kept);
    }
}
const SEED: &str = "printf 'package pair\\nfunc x(unused int) int {\\n return 1\\n}\\n' > x.go; printf 'package pair\\nfunc y() int {\\n return x(1)\\n}\\n' > y.go; printf 'v1\\nextra\\n' > z.txt";
const X: &str = "printf 'package pair\\nfunc x() int { return 1 }\\n' > x.go";
const Y: &str = "printf 'package pair\\nfunc y() int { return x() }\\n' > y.go";
const NAMED: &str = r#"! grep -q broken z.txt || { echo "z.txt:1: broken"; exit 1; }"#;
const ANON: &str = r#"! grep -q broken z.txt || { echo "a line is broken"; exit 1; }"#;
const NONE: &str = r#"grep -q unused x.go || { echo "a line is broken"; exit 1; }"#;
const BUILD: &str = "go test x.go y.go";
fn pair_tools(r: &mut Repo) {
    r.set("ATM_TEST_CUT_DRIVER", env!("CARGO_BIN_EXE_atm-direct"));
    r.script("go", r#"exec "$ATM_TEST_CUT_DRIVER" @cuts pair "$@""#);
    let lint = r.script(
        "slopslint.sh",
        r#"exec "$ATM_TEST_CUT_DRIVER" @cuts lint "$@""#,
    );
    r.set("ATM_TEST_SLOPSLINT", lint);
}
#[test]
fn test_ponytail_judges_dependent_cuts_together() {
    let xy = ["x.go", "y.go"];
    let xyz = ["x.go", "y.go", "z.txt"];
    for (lint, files, kept, reason) in [
        ("", &xy[..], true, ""),
        (
            NAMED,
            &xyz[..],
            true,
            "lint: exit status 1\nz.txt:1: broken",
        ),
        (
            ANON,
            &xyz[..],
            true,
            "lint: exit status 1\na line is broken",
        ),
        (NONE, &xyz[..], false, "a line is broken"),
    ] {
        let mut u = Unit::new(&format!("{X}; {Y}; echo broken > z.txt"), &dependent(files));
        pair_tools(&mut u.r);
        u.sh(SEED);
        for change in ["true", X, Y] {
            let out =
                u.r.command("sh")
                    .current_dir(&u.dir)
                    .args(["-c", &format!("{change}; {BUILD}")])
                    .output()
                    .unwrap();
            assert_eq!(out.status.success(), change == "true", "{out:?}");
            if change != "true" {
                contains(&stderr(&out), "y.go:");
            }
            u.sh(SEED);
        }
        if files.len() == 2 {
            u.r.set("FAKE_PONYTAIL_WORK", format!("{X}; {Y}"));
        }
        let counter = u.r.tmp.join("reproofs");
        u.settings = json!({"install":format!("echo >> '{}'",counter.display()),"typecheck":BUILD,"lint":lint});
        let before = u.state();
        let ev = u.run();
        assert_eq!(ev["kept"], kept, "{ev}");
        let rejected = if !kept {
            &xyz[..]
        } else if !reason.is_empty() {
            &["z.txt"][..]
        } else {
            &[]
        };
        assert_eq!(arr(&ev["rejected_files"]).len(), rejected.len(), "{ev}");
        for f in arr(&ev["rejected_files"]) {
            assert!(rejected.contains(&s(&f["path"])));
            contains(s(&f["reason"]), reason);
        }
        assert!(read(counter).matches('\n').count() <= 2 * files.len() + 1);
        if !kept {
            assert_eq!(u.state(), before);
            continue;
        }
        assert_eq!(
            u.git(&["show", "HEAD:x.go"]),
            "package pair\nfunc x() int { return 1 }"
        );
        assert_eq!(
            u.git(&["show", "HEAD:y.go"]),
            "package pair\nfunc y() int { return x() }"
        );
        assert_eq!(u.git(&["show", "HEAD:z.txt"]), "v1\nextra");
        assert_eq!(
            u.git(&["log", "-1", "--format=%B"]),
            "ponytail: 2 cuts\n\n- x.go: cut x.go (speculative_feature)\n- y.go: cut y.go (speculative_feature)"
        );
        assert_eq!(u.git(&["status", "--porcelain"]), "");
    }
}

#[path = "ponytail_real.rs"]
mod real;
