use super::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
struct Fixture(PathBuf);
impl Fixture {
    fn new(plan: &str, runs: &[&str]) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".scratch")
            .join(format!(
                "plan-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(path.join(".atm")).unwrap();
        fs::write(path.join("plan.json"), plan).unwrap();
        fs::write(path.join(".atm/runs.jsonl"), runs.join("\n")).unwrap();
        Self(path)
    }
    fn path(&self) -> String {
        self.0.join("plan.json").to_str().unwrap().to_owned()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn status(plan: &str, runs: &[&str], closed: &[i64], body: &str) -> Value {
    let f = Fixture::new(plan, runs);
    let p = load(&f.path()).unwrap();
    let mut issue = |n| {
        Ok(
            json!({"state":if closed.contains(&n){"CLOSED"}else{"OPEN"},"body":if n==2{body}else{""}}),
        )
    };
    read(&p, &f.0, &mut issue, "Depends on").unwrap()
}
#[test]
fn test_depends_on_keeps_references_until_next_section() {
    let body = "## Depends on\n#12\n### More\n#13\n## Notes\n#99\n";
    let plan = r#"{"version":1,"max_active":2,"tickets":[{"issue":2}]}"#;
    assert_eq!(status(plan, &[], &[], body)["ready"], json!([]));
    assert_eq!(status(plan, &[], &[12, 13], body)["ready"], json!([2]));
}
#[test]
fn test_read_says_which_tickets_can_launch() {
    let line = |issue: &str, outcome: &str, step: &str| {
        format!(r#"{{"outcome":"{outcome}","run":"{issue}-1","issue":"{issue}","step":"{step}"}}"#)
    };
    let want = |open: &[i32], ready: &[i32], holds: &[i32], working: &[i32], free: i32| json!({"open":open,"ready":ready,"holds":holds,"working":working,"free":free});
    let conflict =
        r#"{"version":1,"max_active":2,"tickets":[{"issue":1,"conflicts_with":[2]},{"issue":2}]}"#;
    let empty = r#"{"version":1,"max_active":4,"tickets":[]}"#;
    for (name, closed, body, plan, runs, expected) in [
        (
            "an open dependency blocks",
            vec![],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":2,"depends_on":[1]}]}"#,
            vec![],
            want(&[2], &[], &[], &[], 2),
        ),
        (
            "closed dependencies do not",
            vec![1, 3],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":2,"depends_on":[1,3]}]}"#,
            vec![],
            want(&[2], &[2], &[], &[], 2),
        ),
        (
            "a dependency only in the issue's Depends on blocks",
            vec![1],
            "Type: feature\n\n## Depends on\n\n- #1\n- #4\n\n## Notes\n\n#5\n",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":2,"depends_on":[]}]}"#,
            vec![],
            want(&[2], &[], &[], &[], 2),
        ),
        (
            "a running ticket that names it in conflicts_with blocks",
            vec![],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1},{"issue":2,"conflicts_with":[1]}]}"#,
            vec![line("2", "running", "agent")],
            want(&[1, 2], &[], &[], &[2], 1),
        ),
        (
            "runs in delivery take no slot",
            vec![],
            "",
            empty,
            vec![
                line("7", "running", "agent"),
                line("8", "running", "agent"),
                line("9", "running", "delivery"),
            ],
            want(&[], &[], &[], &[], 2),
        ),
        (
            "only runs in their agent take a slot",
            vec![],
            "",
            empty,
            vec![
                line("7", "running", "agent"),
                line("8", "running", "checks"),
                line("9", "running", "delivery"),
            ],
            want(&[], &[], &[], &[], 3),
        ),
        (
            "holds wait on the CoS or on Javi",
            vec![],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1,"hold":"PR first"},{"issue":2,"hold":"his call","hold_owner":"javi"}]}"#,
            vec![],
            want(&[1, 2], &[], &[1, 2], &[], 2),
        ),
        (
            "closed and excluded tickets are in no list",
            vec![1],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1},{"issue":2,"hold":"x"},{"issue":3}],"excluded":[2,3]}"#,
            vec![],
            want(&[], &[], &[], &[], 2),
        ),
        (
            "a passed ticket with its issue open goes on and blocks",
            vec![],
            "",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1,"conflicts_with":[2]},{"issue":2},{"issue":3}]}"#,
            vec![
                line("2", "running", "agent"),
                line("2", "passed", "delivery"),
                line("3", "failed", "agent"),
            ],
            want(&[1, 2, 3], &[3], &[], &[2], 2),
        ),
        (
            "a passed ticket with its issue closed is gone",
            vec![2],
            "",
            conflict,
            vec![line("2", "passed", "delivery")],
            want(&[1], &[1], &[], &[], 2),
        ),
        (
            "a running ticket with its issue closed is gone",
            vec![2],
            "",
            conflict,
            vec![line("2", "running", "delivery")],
            want(&[1], &[1], &[], &[], 2),
        ),
    ] {
        assert_eq!(
            status(
                plan,
                &runs.iter().map(String::as_str).collect::<Vec<_>>(),
                &closed,
                body
            ),
            expected,
            "{name}"
        );
    }
}
#[test]
fn test_load_names_the_field_that_makes_the_plan_invalid() {
    for (plan, field) in [
        (r#"{"max_active":2,"tickets":[]}"#, "version"),
        (r#"{"version":2,"max_active":2,"tickets":[]}"#, "version"),
        (r#"{"version":1,"tickets":[]}"#, "max_active"),
        (r#"{"version":1,"max_active":0,"tickets":[]}"#, "max_active"),
        (
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1},{"depends_on":[1]}]}"#,
            "tickets[1]",
        ),
    ] {
        let f = Fixture::new(plan, &[]);
        let e = load(&f.path()).unwrap_err();
        assert!(e.contains(field), "{plan}: {e}");
        assert_eq!(crate::invalid(e).0, 2);
    }
}
struct Lines<'a> {
    minute: &'a Cell<u64>,
    out: Vec<String>,
    part: Vec<u8>,
}
impl Write for Lines<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.part.extend_from_slice(b);
        if self.part.ends_with(b"\n") {
            self.part.pop();
            self.out.push(format!(
                "{} {}",
                self.minute.get(),
                std::str::from_utf8(&self.part).unwrap()
            ));
            self.part.clear();
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
#[test]
fn test_follow_writes_when_the_plan_changes_until_it_closes() {
    let ready = r#"{"open":[1],"ready":[1],"holds":[],"working":[],"free":2}"#;
    let blocked = r#"{"open":[2],"ready":[],"holds":[],"working":[],"free":2}"#;
    let javi = r#"{"open":[3],"ready":[],"holds":[3],"working":[],"free":2}"#;
    let closed = r#"{"event":"plan_closed"}"#;
    let hold = r#"{"version":1,"max_active":2,"tickets":[{"issue":3,"hold":"his call","hold_owner":"javi"}]}"#;
    for (name, plan, changes, fail, expect, stderr) in [
        (
            "a ticket that can launch is repeated every 30 minutes, not before",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":1}]}"#,
            vec![(61, 1)],
            false,
            vec![
                format!("0 {ready}"),
                format!("30 {ready}"),
                format!("60 {ready}"),
                format!("61 {closed}"),
            ],
            "",
        ),
        (
            "a dependency that closes makes its ticket ready",
            r#"{"version":1,"max_active":2,"tickets":[{"issue":2,"depends_on":[1]}]}"#,
            vec![(5, 1), (10, 2)],
            false,
            vec![
                format!("0 {blocked}"),
                format!("5 {}", blocked.replace(r#""ready":[]"#, r#""ready":[2]"#)),
                format!("10 {closed}"),
            ],
            "",
        ),
        (
            "holds are repeated regardless of owner",
            hold,
            vec![(90, 3)],
            false,
            vec![
                format!("0 {javi}"),
                format!("30 {javi}"),
                format!("60 {javi}"),
                format!("90 {closed}"),
            ],
            "",
        ),
        (
            "a gh that fails once does not end it",
            hold,
            vec![(3, 3)],
            true,
            vec![format!("0 {javi}"), format!("3 {closed}")],
            "atm: gh: rate limited\n",
        ),
    ] {
        let f = Fixture::new(plan, &[]);
        let minute = Cell::new(0);
        let start = Instant::now();
        let mut lines = Lines {
            minute: &minute,
            out: vec![],
            part: vec![],
        };
        let mut errors = vec![];
        let mut issue = |n| {
            if fail && minute.get() == 1 {
                return Err("gh: rate limited".into());
            }
            let closed = changes
                .iter()
                .any(|&(time, id)| time <= minute.get() && id == n);
            Ok(json!({"state": if closed{"CLOSED"}else{"OPEN"}}))
        };
        let mut watch = Watch {
            root: &f.0,
            path: &f.path(),
            limits: &config::builtin()["limits"],
            issue: &mut issue,
        };
        watch
            .follow(
                load(&f.path()).unwrap(),
                || start + Duration::from_secs(minute.get() * 60),
                |d| {
                    assert_eq!(d, Duration::from_secs(60));
                    minute.set(minute.get() + 1);
                    assert!(minute.get() <= 1440, "{name}: still following after a day");
                },
                &mut lines,
                &mut errors,
            )
            .unwrap();
        assert_eq!(lines.out, expect, "{name}");
        assert!(lines.part.is_empty());
        assert_eq!(errors, stderr.as_bytes(), "{name}");
    }
}
#[test]
fn test_follow_returns_when_plan_becomes_invalid() {
    let f = Fixture::new(
        r#"{"version":1,"max_active":2,"tickets":[{"issue":2}]}"#,
        &[],
    );
    let mut sleeps = 0;
    let mut out = vec![];
    let mut err = vec![];
    let mut watch = Watch {
        root: &f.0,
        path: &f.path(),
        limits: &config::builtin()["limits"],
        issue: &mut |_| Ok(json!({"state":"OPEN"})),
    };
    let failure = watch
        .follow(
            load(&f.path()).unwrap(),
            Instant::now,
            |_| {
                sleeps += 1;
                assert_eq!(sleeps, 1);
                fs::write(f.path(), r#"{"max_active":2,"tickets":[{"issue":2}]}"#).unwrap()
            },
            &mut out,
            &mut err,
        )
        .unwrap_err();
    assert!(failure.contains("version"), "{failure}");
    assert_eq!(crate::invalid(failure).0, 2);
    assert_eq!(sleeps, 1);
    assert!(String::from_utf8(out).unwrap().contains(r#""open":[2]"#));
    assert!(err.is_empty());
}
