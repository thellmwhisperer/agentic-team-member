use super::resume::{CUT, FOLLOW_ISSUE, set, shutdown, stop_waiting};
use super::*;

const FORBIDDEN: &str = r#"echo forbidden {file} >> "$ATM_TEST_TRACE"; exit 73"#;
fn report(test: &str) -> String {
    format!(
        r#"mkdir -p .atm; printf '{{"test_file":"{test}","follow_ups":[]}}' > .atm/fake-report.json"#
    )
}
fn work(r: &mut Repo, extra: bool, test: &str) {
    let work = if extra {
        r.set("FAKE_PONYTAIL_REPORT", CUT);
        r.set("FAKE_PONYTAIL_WORK", "echo fixed > a.txt");
        format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}")
    } else {
        FIX_WORK.into()
    };
    r.set("FAKE_AGENT_WORK", format!("{work}; {}", report(test)))
}
fn launch(r: &Repo, args: &[&str], ok: bool) -> String {
    let out = r
        .cmd(&[&["run", "--follow"][..], args].concat())
        .output()
        .unwrap();
    let text = stdout(&out) + &stderr(&out);
    assert_eq!(out.status.success(), ok, "{text}");
    text
}
fn one(r: &Repo) -> String {
    let runs = r.runs();
    assert_eq!(runs.len(), 1);
    s(&runs[0]["run"]).to_owned()
}
fn finish(r: &Repo, server: Child) {
    for run in r.runs().iter().filter(|v| v["outcome"] == "waiting") {
        stop_waiting(r, s(&run["run"]))
    }
    shutdown(r, server)
}
fn no_proof(rep: &V) {
    assert!(rep.get("type").is_none());
    for key in ["units", "reproofs"] {
        for u in rep[key].as_array().into_iter().flatten() {
            for name in ["type", "red", "green"] {
                assert!(u.get(name).is_none(), "{u}")
            }
        }
    }
}
fn run_type(typ: &str) {
    let mut cfg = set(ATM_YAML, "test_file", FORBIDDEN);
    for name in ["test", "typecheck", "lint", "delivery"] {
        cfg = set(
            &cfg,
            name,
            &format!(r#"echo {name} >> "$ATM_TEST_TRACE"; grep -q fixed a.txt"#),
        );
    }
    cfg += "e2e: 'echo e2e >> \"$ATM_TEST_TRACE\"; grep -q fixed a.txt'\n";
    let mut r = Repo::new("local", &cfg);
    let trace = r.tmp.join("commands");
    r.set("ATM_TEST_TRACE", &trace);
    let extra = matches!(typ, "" | "unknown");
    work(
        &mut r,
        extra,
        if typ == "unknown" { "" } else { "a_test.sh" },
    );
    let mut body = "# Retry\nRetry once.\n".to_string();
    if !typ.is_empty() {
        body += &format!("Type: {typ}\n")
    }
    let server = r.serve();
    let text = launch(&r, &[&r.issue(&body)], true);
    let checks = "test\ne2e\ntypecheck\nlint\n";
    assert_eq!(
        read(trace),
        checks.repeat(if extra { 2 } else { 1 }) + "delivery\n",
        "{typ}"
    );
    let label = one(&r);
    no_proof(&r.report(&label));
    let brief = read(r.dir(&label).join("brief.md"));
    for removed in [
        "Task type:",
        "ATM runs the red test",
        "suite passes before and after",
    ] {
        assert!(!brief.contains(removed), "{brief}")
    }
    contains(&text, r#""step":"ponytail""#);
    finish(&r, server)
}
fn legacy() {
    let cfg = set(
        &set(
            &set(
                ATM_YAML,
                "test",
                r#"echo test >> "$ATM_TEST_TRACE"; grep -q fixed a.txt && test -f "$ATM_TEST_READY""#,
            ),
            "test_file",
            FORBIDDEN,
        ),
        "delivery",
        r#"echo delivery >> "$ATM_TEST_TRACE""#,
    );
    let mut r = Repo::new("local", &cfg);
    let trace = r.tmp.join("commands");
    let ready = r.tmp.join("ready");
    r.set("ATM_TEST_TRACE", &trace);
    r.set("ATM_TEST_READY", &ready);
    work(&mut r, true, "a_test.sh");
    let server = r.serve();
    contains(&launch(&r, &[&r.issue(ISSUE)], false), "test:");
    let label = one(&r);
    assert_eq!(read(&trace), "test\ntest\ntest\n");
    let p = r.dir(&label).join("resume/resume.json");
    let mut point = parse(&read(&p));
    point["original"]["Type"] = json!("fix");
    point["proofs"] = json!([[
        point["base"],
        "a_test.sh",
        "unknown",
        "grep -q fixed a.txt && ! grep -q broken a.txt\n"
    ]]);
    write(p, point.to_string());
    write(ready, "ready");
    let text = launch(&r, &["--resume", &label], true);
    assert_eq!(read(trace), "test\ntest\ntest\ntest\ntest\ndelivery\n");
    assert!(!text.contains("\"red\":") && !text.contains("\"green\":"));
    finish(&r, server)
}
fn external(kind: &str) {
    let mut r = Repo::new("local", ATM_YAML);
    let sentinel = r.tmp.join("sentinel_test.sh");
    write(&sentinel, "innocuous external sentinel\n");
    let mut work = FIX_WORK.to_string();
    let test = match kind {
        "parent" => "../../../../sentinel_test.sh",
        "symlink" => {
            r.set("ATM_TEST_SENTINEL", &sentinel);
            work += r#"; ln -s "$ATM_TEST_SENTINEL" outside_test.sh"#;
            "outside_test.sh"
        }
        _ => path(&sentinel),
    };
    r.set("FAKE_AGENT_WORK", format!("{work}; {}", report(test)));
    let server = r.serve();
    contains(&launch(&r, &[&r.issue(ISSUE)], false), "test_file");
    contains(&launch(&r, &["--resume", &one(&r)], false), "test_file");
    assert_eq!(read(sentinel), "innocuous external sentinel\n");
    finish(&r, server)
}
fn reject_cut() {
    let cfg = set(
        &set(
            ATM_YAML,
            "test",
            "for f in *_test.sh; do sh $f || exit 1; done",
        ),
        "delivery",
        r#"{ git log --format=%s; cat source.txt; } > "$ATM_TEST_OUT""#,
    );
    let mut r = Repo::new("local", &cfg);
    let got = r.tmp.join("delivered");
    r.set("ATM_TEST_OUT", &got);
    write(r.top.join("source.txt"), "broken\n");
    r.git(&["add", "source.txt"]);
    r.git(&["commit", "-qm", "base"]);
    r.set("FAKE_AGENT_WORK",r#"printf 'fixed\nextra\nmore\n' > source.txt; echo 'grep -q fixed source.txt && ! grep -q broken source.txt' > regression_test.sh; mkdir -p .atm; printf '{"test_file":"regression_test.sh"}' > .atm/fake-report.json"#);
    r.set("FAKE_PONYTAIL_WORK", "echo broken > source.txt");
    r.set(
        "FAKE_PONYTAIL_REPORT",
        CUT.replacen("a.txt", "source.txt", 1),
    );
    let server = r.serve();
    launch(&r, &[&r.issue(FOLLOW_ISSUE)], true);
    let rep = r.report(&one(&r));
    let p = node(&rep, "ponytail");
    assert_eq!(p["kept"], false);
    contains(s(&p["reason"]), "test:");
    assert_eq!(
        read(got),
        "chore: Retry on timeout\nbase\ninit\nfixed\nextra\nmore\n"
    );
    finish(&r, server)
}
#[test]
fn test_run_without_types_or_red_green() {
    for typ in [
        "",
        "fix",
        "hotfix",
        "feature",
        "greenfield",
        "refactor",
        "tests",
        "docs",
        "chore",
        "unknown",
    ] {
        run_type(typ)
    }
    legacy();
    reject_cut();
    for kind in ["absolute", "parent", "symlink"] {
        external(kind)
    }
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_AGENT", "no-report");
    r.set("FAKE_AGENT_WORK", "true");
    let server = r.serve();
    contains(&launch(&r, &[&r.issue(ISSUE)], false), "no change to prove");
    finish(&r, server)
}
#[test]
fn test_run_with_no_change_ends_after_the_agent() {
    let mut r = Repo::new(
        "local",
        &set(ATM_YAML, "test", r#"touch "$ATM_TEST_MARKER""#),
    );
    let marker = r.tmp.join("ran");
    r.set("ATM_TEST_MARKER", &marker);
    r.set("FAKE_AGENT_WORK", report(""));
    let server = r.serve();
    contains(&launch(&r, &[&r.issue(ISSUE)], false), "no change to prove");
    assert!(!marker.exists());
    finish(&r, server)
}
