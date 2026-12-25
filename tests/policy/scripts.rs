//! Script twins run the repository scripts with local stand-ins.
use super::*;
use std::collections::BTreeSet;
const OLD: &str = "1111111111111111111111111111111111111111";
const HEAD: &str = "2222222222222222222222222222222222222222";
const LOW: &str = "## Risk Assessment\nLow\n";
const HIGH: &str = "## Risk Assessment\nHigh\n";
const ARMED: &str = "pr merge 7 --auto --squash --match-head-commit 2222222222222222222222222222222222222222 --repo owner/repo";
const DISARM: &str = "pr merge 7 --disable-auto --repo owner/repo";
const LABELS: [&str; 2] = ["review-required", "review-completed"];
struct Pr {
    head: &'static str,
    live: &'static str,
    body: String,
    branch: &'static str,
    labels: Vec<&'static str>,
    subjects: Vec<String>,
    files: Vec<&'static str>,
    comments: Vec<(&'static str, String)>,
    auto: bool,
    fail: bool,
}
struct ResultGh {
    out: String,
    calls: String,
    ok: bool,
}
impl ResultGh {
    fn held(&self) {
        assert!(
            self.ok
                && self
                    .calls
                    .contains("pr edit 7 --repo owner/repo --add-label review-required")
                && !self.calls.contains("--auto"),
            "{}: {}",
            self.calls,
            self.out
        );
    }
    fn yes(&self) {
        assert!(self.ok, "{}: {}", self.calls, self.out);
        contains(&self.calls, ARMED);
    }
    fn unchanged(&self) {
        self.yes();
        assert!(!self.calls.contains("pr edit"));
    }
    fn high(&self) {
        assert!(
            self.ok && !self.calls.contains("pr merge"),
            "{}",
            self.calls
        );
        contains(&self.out, "risk high");
    }
}
impl Pr {
    fn new(subjects: &[&str]) -> Self {
        Self {
            head: HEAD,
            live: "",
            body: LOW.into(),
            branch: "feat/unit",
            labels: vec![],
            subjects: subjects.iter().map(|s| s.to_string()).collect(),
            files: vec![],
            comments: vec![],
            auto: false,
            fail: false,
        }
    }
    fn nm(category: &str) -> Self {
        Self::new(&[
            "feat: the unit",
            "ponytail: cut",
            &format!("no-mistakes({category}): added by the gate"),
        ])
    }
    fn release() -> Self {
        Self {
            body: ":robot: I have created a release".into(),
            branch: "release-please--branches--main--components--atm",
            files: vec![
                ".release-please-manifest.json",
                "CHANGELOG.md",
                "Cargo.lock",
                "Cargo.toml",
            ],
            ..Self::new(&["chore(main): release 1.1.3"])
        }
    }
    fn arm(&self, event: &str) -> ResultGh {
        self.run(&format!("scripts/arm-auto-merge.sh 7 {event}"))
    }
    fn run(&self, command: &str) -> ResultGh {
        let r = Repo::new("local", "");
        let log = r.tmp.join("gh.log");
        fake_cli(&r, "gh");
        let mut view = format!("armed {}\n", self.auto);
        for label in &self.labels {
            view += &format!("label {label}\n");
        }
        let mut changes = format!("branch {}\n", self.branch);
        for file in &self.files {
            changes += &format!("file {file}\n");
        }
        let mut talk = format!("head {}\n", self.head);
        for (login, body) in &self.comments {
            for line in body.split('\n') {
                talk += &format!("comment {login} {line}\n")
            }
        }
        let commits = self
            .subjects
            .iter()
            .map(|subject| format!("commit {subject}"))
            .collect::<Vec<_>>()
            .join("\n");
        let o = r
            .command("sh")
            .current_dir(script_data(""))
            .args(["-c", command])
            .env("GITHUB_REPOSITORY", "owner/repo")
            .env("GH_TOKEN", "token")
            .env("FAKE_GH_LOG", &log)
            .env("FAKE_GH_HEAD_READ", self.head)
            .env("FAKE_GH_COMMENTS", talk)
            .env("FAKE_GH_COMMITS", commits)
            .env("FAKE_GH_TOTAL", self.subjects.len().to_string())
            .env(
                "FAKE_GH_HEAD",
                if self.live.is_empty() {
                    self.head
                } else {
                    self.live
                },
            )
            .env("FAKE_GH_BODY", &self.body)
            .env("FAKE_GH_LABELS", view)
            .env("FAKE_GH_FILES", changes)
            .env("FAKE_GH_FAIL", if self.fail { "1" } else { "" })
            .output()
            .unwrap();
        ResultGh {
            out: stdout(&o) + &stderr(&o),
            calls: read(log).replace("\r\n", "\n"),
            ok: o.status.success(),
        }
    }
}
#[test]
fn test_arm_ignores_no_mistakes_mentions_outside_the_subject_prefix() {
    Pr::new(&["feat: x", "fix: mention no-mistakes(review) in docs"])
        .arm("opened")
        .unchanged();
}
#[test]
fn test_arm_labels_each_no_mistakes_category() {
    for category in ["review", "ci", "lint", "document", "test"] {
        Pr::nm(category).arm("opened").held();
    }
}
fn many(n: usize) -> Pr {
    let mut p = Pr::new(&vec!["feat: ordinary commit"; n]);
    p.subjects[n - 1] = "no-mistakes(ci): added by the gate".into();
    p
}
#[test]
fn test_arm_labels_no_mistakes_commit_after_first_hundred() {
    let r = many(101).arm("opened");
    r.held();
    contains(&r.calls, "--paginate");
}
#[test]
fn test_arm_fails_closed_beyond_git_hub_commit_limit() {
    let mut p = many(251);
    p.labels.push("review-completed");
    let r = p.arm("labeled");
    r.held();
    contains(&r.out, "commit list is incomplete: saw 250 of 251 commits");
}
#[test]
fn test_arm_waits_for_review_completed_whatever_the_comments() {
    let cleared = |head: &str| {
        (
            "teseo",
            format!("No-mistakes reviewed: {head}\r\nabc1234: kept - meets criterion 1"),
        )
    };
    for comments in [
        vec![],
        vec![cleared(HEAD)],
        vec![cleared(OLD)],
        vec![("javi", format!("No-mistakes reviewed: {HEAD}"))],
    ] {
        let mut p = Pr::nm("review");
        p.comments = comments;
        p.labels.push("review-required");
        p.arm("labeled").held();
    }
}
#[test]
fn test_arm_arms_when_review_completed_is_added() {
    let mut p = Pr::nm("ci");
    p.labels = LABELS.to_vec();
    let r = p.arm("labeled");
    r.yes();
    assert!(!r.calls.contains("--remove-label"));
}
#[test]
fn test_arm_fails_when_git_hub_does_not_answer() {
    let mut p = Pr::nm("ci");
    p.labels.push("review-completed");
    p.fail = true;
    let r = p.arm("labeled");
    assert!(!r.ok && !r.calls.contains("--auto"));
}
#[test]
fn test_arm_without_no_mistakes_commits_is_unchanged() {
    let mut p = Pr::new(&["feat: x"]);
    for e in ["opened", "labeled", "synchronize"] {
        p.arm(e).unchanged();
    }
    p.body = HIGH.into();
    p.arm("opened").high();
}
#[test]
fn test_arm_keeps_high_risk_clearance() {
    let mut p = Pr::nm("document");
    p.body = HIGH.into();
    p.labels = LABELS.to_vec();
    let r = p.arm("labeled");
    assert!(r.ok && !r.calls.contains("pr merge"));
    p.labels.push("risk-reviewed");
    p.arm("labeled").yes();
}
#[test]
fn test_arm_arms_a_release_please_pr() {
    let mut p = Pr::release();
    p.files.reverse();
    p.arm("opened").unchanged();
    let release_body = p.body.clone();
    for body in [
        HIGH,
        "## Risk Assessment\n",
        "## Risk Assessment\n\n## Notes\nLow\n",
    ] {
        p.body = body.into();
        p.arm("reopened").high();
    }
    p.body = release_body;
    p.files.push("src/lib.rs");
    p.arm("opened").high();
    p.auto = true;
    for e in [
        "opened",
        "reopened",
        "ready_for_review",
        "labeled",
        "synchronize",
    ] {
        let r = p.arm(e);
        assert!(r.ok && !r.calls.contains("--auto ") && !r.calls.contains("pr edit"));
        contains(&r.calls, DISARM);
        contains(&r.out, "risk high");
    }
    p.auto = false;
    p.files = vec!["Cargo.toml"];
    p.arm("opened").high();
}
#[test]
fn test_arm_arms_a_release_please_pr_with_risk_clearance() {
    let mut p = Pr::release();
    p.files.push("src/lib.rs");
    p.auto = true;
    p.labels.push("risk-reviewed");
    let check = |r: ResultGh| {
        r.yes();
        assert!(!r.calls.contains(DISARM));
    };
    check(p.arm("synchronize"));
    p.labels.clear();
    for level in ["Low", "Medium"] {
        p.body = format!("## Risk Assessment\n{level}\n");
        check(p.arm("synchronize"));
    }
    p.branch = "feat/unit";
    p.body = HIGH.into();
    p.arm("synchronize").high();
}
#[test]
fn test_arm_never_arms_a_discarded_pr() {
    for mut p in [Pr::nm("review"), Pr::new(&["feat: x"])] {
        p.labels = vec![
            "review-required",
            "review-completed",
            "risk-reviewed",
            "pr-discarded",
        ];
        for auto in [false, true] {
            p.auto = auto;
            let r = p.arm("labeled");
            assert!(r.ok && !r.calls.contains("--auto "));
            assert_eq!(r.calls.contains(DISARM), auto);
        }
    }
}
#[test]
fn test_any_push_removes_review_completed() {
    let mut p = Pr::nm("lint");
    p.labels = LABELS.to_vec();
    for auto in [false, true] {
        p.auto = auto;
        let r = p.arm("synchronize");
        r.held();
        contains(
            &r.calls,
            "pr edit 7 --repo owner/repo --remove-label review-completed",
        );
        assert_eq!(r.calls.contains(DISARM), auto);
    }
}
fn ends<'a>(labels: &[&'a str], calls: &'a str) -> Vec<&'a str> {
    let re = regex::Regex::new(r"^api -X DELETE \S+/labels/(\S+)$").unwrap();
    let mut set = labels.iter().copied().collect::<BTreeSet<_>>();
    for call in calls.lines() {
        let args = call.split_whitespace().collect::<Vec<_>>();
        let after = |flag: &str| args.windows(2).find(|a| a[0] == flag).map(|a| a[1]);
        if let Some(label) = after("--add-label") {
            set.insert(label);
        }
        if let Some(label) = after("--remove-label") {
            set.remove(label);
        }
        if let Some(m) = re.captures(call) {
            set.remove(&m[1]);
        }
    }
    set.into_iter().collect()
}
#[test]
fn test_pr_ends_with_only_one_review_label() {
    let mut p = Pr::nm("review");
    p.labels = LABELS.to_vec();
    for (event, armed, want) in [
        ("labeled", true, "review-completed"),
        ("synchronize", false, "review-required"),
    ] {
        let r = p.arm(event);
        assert!(r.ok);
        assert_eq!(r.calls.contains(ARMED), armed);
        assert_eq!(ends(&LABELS, &r.calls), [want]);
    }
}
#[test]
fn test_arm_never_arms_a_head_detection_did_not_read() {
    let mut p = Pr::nm("review");
    p.head = OLD;
    p.live = HEAD;
    p.labels.push("review-completed");
    let r = p.arm("labeled");
    assert!(!r.ok);
    contains(&r.calls, &format!("--match-head-commit {OLD}"));
}
#[test]
fn test_rust_checks_run_no_no_mistakes_review_step() {
    let w = workflow("rust");
    let summary = &w["jobs"]["summary"];
    assert_eq!(w["name"], "Rust");
    assert_eq!(summary["name"], "Go checks");
    let runs = arr(&summary["steps"])
        .iter()
        .map(|v| s(&v["run"]))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(
        runs,
        [r#"scripts/ci-summary.sh "${{ needs.changes.result }}" "${{ needs.test.result }}""#]
    );
}
#[test]
fn test_auto_merge_runs_the_gate_for_each_event() {
    let w = workflow("auto-merge");
    let types = arr(&w["on"]["pull_request"]["types"]);
    assert!(
        types.contains(&json!("synchronize"))
            && types.contains(&json!("labeled"))
            && !types.contains(&json!("unlabeled"))
    );
    let run = s(&arr(&w["jobs"]["arm"]["steps"]).last().unwrap()["run"]);
    let expr = regex::Regex::new(r"\$\{\{\s*(.+?)\s*\}\}").unwrap();
    let expand = |action: &str| {
        expr.replace_all(run, |m: &regex::Captures| match &m[1] {
            "github.event.pull_request.number" => "7",
            "github.event.action" => action,
            _ => panic!("{m:?}"),
        })
        .to_string()
    };
    let mut p = Pr::nm("review");
    p.run(&expand("synchronize")).held();
    p.labels = LABELS.to_vec();
    p.run(&expand("labeled")).yes();
    let r = p.run(&expand("synchronize"));
    r.held();
    contains(&r.calls, "--remove-label review-completed");
}
#[test]
fn test_generated_files_are_marked() {
    let r = Repo::new("local", "");
    write(
        r.top.join(".gitattributes"),
        include_str!("../../.gitattributes"),
    );
    assert_eq!(
        r.git(&["check-attr", "linguist-generated", "--", "Cargo.lock"]),
        "Cargo.lock: linguist-generated: set"
    );
    let dir = r.tmp.join("staged");
    for (name, content) in [
        (".gitattributes", "Cargo.lock linguist-generated\n"),
        ("Cargo.lock", "generated\n"),
        ("main.rs", "fn main() {}\n"),
    ] {
        write(dir.join(name), content);
    }
    r.git(&["-C", path(&dir), "init", "-q"]);
    r.git(&["-C", path(&dir), "add", "."]);
    let out = r.git(&[
        "-C",
        path(&dir),
        "diff",
        "--cached",
        "--stat",
        "--",
        ".",
        ":(exclude,attr:linguist-generated)",
    ]);
    contains(&out, "main.rs");
    assert!(!out.contains("Cargo.lock"));
}
#[test]
fn test_review_label_blocks_review_required() {
    let r = Repo::new("local", "");
    for (labels, blocked) in [
        ("", false),
        ("review-completed", false),
        ("review-required", true),
        ("risk-reviewed,review-required", true),
        ("not-review-required", false),
    ] {
        let out = r
            .command("sh")
            .arg(script_data("scripts/review-label.sh"))
            .arg(labels)
            .output()
            .unwrap();
        assert_eq!(!out.status.success(), blocked, "{labels}");
    }
}
#[test]
fn test_test_script_execution() {
    for (shards, threads, expected) in [("1", "", "1"), ("", "", "8"), ("3", "4", "4")] {
        for status in [0, 1] {
            let r = Repo::new("local", "");
            r.script("cargo", r#"echo "$RUST_TEST_THREADS $*"; exit "$STATUS""#);
            let out = output(
                r.command("sh")
                    .arg(script_data("scripts/test.sh"))
                    .env("ATM_TEST_SHARDS", shards)
                    .env("RUST_TEST_THREADS", threads)
                    .env("STATUS", status.to_string()),
                status,
            );
            assert_eq!(stdout(&out), format!("{expected} test --locked\n"));
        }
    }
}
#[test]
fn test_cover_diff_names_the_uncovered_changed_lines() {
    let r = Repo::new("local", "");
    let src = r.top.join("src/main.rs");
    write(&src, "fn main() {\n    println!(\"base\");\n}\n");
    r.git(&["add", "src"]);
    r.git(&["commit", "-qm", "base"]);
    write(
        &src,
        "fn main() {\n    if std::env::args().len()>1 {\n        println!(\"a\");\n    } else {\n        println!(\"b\");\n        return;\n    }\n}\n",
    );
    write(r.top.join("tests/extra.rs"), "#[test] fn check() {}\n");
    r.git(&["add", "tests"]);
    write(r.tmp.join("atm.profraw"), "sample");
    let tools = r.tmp.join("lib/rustlib/sample/bin");
    r.script(
        "rustc",
        r#"if [ "$1" = "-vV" ]; then echo "host: sample"; else echo "$TMPDIR"; fi"#,
    );
    fs::create_dir_all(&tools).unwrap();
    for (name, cmd) in [
        ("llvm-profdata", "test \"$1\" = merge"),
        (
            "llvm-cov",
            r#"printf "SF:%s/src/main.rs\nDA:2,1\nDA:3,1\nDA:5,0\nDA:6,0\nend_of_record\n" "$PWD""#,
        ),
    ] {
        fs::rename(r.script(name, cmd), tools.join(name)).unwrap();
    }
    let check = || {
        let out = output(
            r.command("sh")
                .arg(script_data("scripts/cover-diff.sh"))
                .env("GOCOVERDIR", &r.tmp)
                .env("ATM_COVER_BASE", "HEAD"),
            1,
        );
        (stdout(&out) + &stderr(&out)).replace("\r\n", "\n")
    };
    let first = check();
    assert_eq!(
        first,
        "cover-diff: these changed lines are not executed by any end-to-end run of the real atm binary. Delete them, or write the end-to-end test that reaches them from a real atm command.\nsrc/main.rs:5\nsrc/main.rs:6\n"
    );
    assert_eq!(check(), first);
}
