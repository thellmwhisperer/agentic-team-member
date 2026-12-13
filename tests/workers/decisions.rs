use super::*;

fn status(r: &Repo, label: &str, resumable: bool) {
    let end = r.last();
    assert_eq!(end["run"], label);
    let mut want = format!("atm answer {label} approve|fix|stop --by <who>");
    if resumable {
        want += &format!("; recovery: atm run --resume {label}")
    }
    assert_eq!(end["next_step"], want);
    assert_eq!(r.report(label)["resumable"], resumable)
}
fn outside(r: &Repo) -> String {
    bash("claude", &format!("printf x > {}/out", r.tmp.display()), "")
}
#[test]
fn test_run_asks_at_the_agent() {
    for (mode, finding, choice, node_name, checks, code) in [
        ("", OUTSIDE, "approve", "ponytail", "passed", 2),
        ("fail", "exit code 3", "stop", "agent", "not run", 1),
    ] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}{RESTRICT}"));
        r.set("FAKE_AGENT", mode);
        if mode.is_empty() {
            r.set("FAKE_AGENT_STREAM", outside(&r))
        }
        let label = question(&r, &[], finding);
        status(&r, &label, false);
        assert!(Path::new(s(&node(&r.report(&label), "clone")["clone"])).exists());
        answer(&r, &label, choice, code);
        let mut rep = r.report(&label);
        let count = if mode.is_empty() {
            let d = a(&rep["decisions"]);
            assert_eq!(d.len(), 2);
            assert_eq!(d[0]["answer"], "approve");
            contains(s(&d[0]["finding"]), finding);
            assert_eq!(node(&rep, "checks")["result"], "passed");
            assert_eq!(rep["failed_node"], "ponytail");
            assert_eq!(d[1]["answer"], "");
            contains(s(&d[1]["finding"]), finding);
            status(&r, &label, true);
            answer(&r, &label, "stop", 2);
            rep = r.report(&label);
            assert_eq!(rep["decisions"][1]["answer"], "stop");
            contains(s(&rep["decisions"][1]["finding"]), finding);
            2
        } else {
            1
        };
        let d = a(&rep["decisions"]);
        assert_eq!(d.len(), count);
        assert_eq!(d[0]["answer"], choice);
        contains(s(&d[0]["finding"]), finding);
        assert_eq!(rep["failed_node"], node_name);
        assert_eq!(node(&rep, "checks")["result"], checks);
    }
}
#[test]
fn test_run_asks_at_the_agent_after_fix() {
    for finding in [OUTSIDE, "exit code 3"] {
        let yaml = ATM_YAML.replace(
            "typecheck: \"\"",
            "typecheck: 'echo failed-check-finding; exit 1'",
        );
        let mut r = Repo::new("local", &format!("{yaml}{RESTRICT}"));
        let script = r.script(
            "agent.sh",
            &format!(
                r#"cat > /dev/null
if test -f first-turn; then
  printf '%s\n' "$ATM_TEST_FAILURE_EVENT"
  exit 3
fi
{FIX_WORK}
touch first-turn
printf '%s\n' '{{"type":"result","result":"{{\"test_file\":\"a_test.sh\"}}"}}'
"#
            ),
        );
        r.set("REJECTION_SCRIPT", script);
        r.set(
            "ATM_TEST_FAILURE_EVENT",
            if finding == OUTSIDE {
                outside(&r)
            } else {
                String::new()
            },
        );
        let label = question(&r, &["--harness", "claude"], "failed-check-finding");
        status(&r, &label, true);
        answer(&r, &label, "fix", 1);
        status(&r, &label, false);
        let rep = r.report(&label);
        let d = a(&rep["decisions"]);
        assert_eq!(rep["failed_node"], "agent");
        assert_eq!(d.len(), 2);
        assert_eq!(d[0]["answer"], "fix");
        assert_eq!(d[1]["answer"], "");
        contains(s(&d[1]["finding"]), finding);
        answer(&r, &label, "stop", 1);
    }
}
#[test]
fn test_run_fixes_agent_failure() {
    for (event, finding) in [("outside", OUTSIDE), ("exit", "exit code 3")] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}{RESTRICT}"));
        let script = r.script(
            "agent.sh",
            &format!(
                r#"brief=$(cat)
case "$brief" in *ponytail-review*)
  printf '%s\n' '{{"type":"result","result":"{{\"findings\":[],\"summary\":\"Lean already.\"}}"}}'
  exit 0
esac
if test ! -f first-turn; then
  touch first-turn
  if test "$ATM_TEST_FAILURE" = outside; then
    printf '%s\n' "$ATM_TEST_FAILURE_EVENT"
    exit 0
  fi
  exit 3
fi
{FIX_WORK}
printf '%s\n' '{{"type":"result","result":"{{\"test_file\":\"a_test.sh\"}}"}}'
"#
            ),
        );
        r.set("REJECTION_SCRIPT", script);
        r.set("ATM_TEST_FAILURE", event);
        r.set("ATM_TEST_FAILURE_EVENT", outside(&r));
        let label = question(&r, &["--harness", "claude"], finding);
        status(&r, &label, false);
        answer(&r, &label, "fix", 0);
        let rep = r.report(&label);
        assert_eq!(rep["failed_node"], "");
        assert_eq!(a(&rep["decisions"]).len(), 1);
        assert_eq!(rep["decisions"][0]["answer"], "fix");
        assert_eq!(node(&rep, "checks")["result"], "passed");
    }
}
