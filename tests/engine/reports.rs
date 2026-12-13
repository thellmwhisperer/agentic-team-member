use super::*;
const NAMES: [&str; 7] = [
    "issue", "clone", "contract", "agent", "checks", "ponytail", "delivery",
];
fn timing(n: &V) {
    assert!(n["duration_ms"].is_u64(), "{n}");
    let stamp = text(&n["started_at"]);
    assert!(
        regex::Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$")
            .unwrap()
            .is_match(stamp),
        "{n}"
    );
    time::OffsetDateTime::parse(stamp, &time::format_description::well_known::Rfc3339).unwrap();
}
#[test]
fn test_run_stops_and_reports() {
    let millis = regex::Regex::new(r"\d ?ms\b").unwrap();
    for (failure, setting, why, code) in [
        ("", None, "", 0),
        ("issue", None, "", 2),
        (
            "clone",
            Some(("install", "echo nope >&2; exit 3")),
            "nope",
            2,
        ),
        ("agent", None, "", 1),
        (
            "checks",
            Some(("typecheck", "seq 100; exit 3")),
            "typecheck",
            1,
        ),
        (
            "",
            Some(("delivery", r#"cp "$ATM_REPORT" "$ATM_TEST_OUT""#)),
            "",
            0,
        ),
        (
            "delivery",
            Some(("delivery", r#"cp "$ATM_REPORT" "$ATM_TEST_OUT"; exit 5"#)),
            "exit status 5",
            4,
        ),
    ] {
        let mut r = Repo::new(ORIGIN, &config(setting.as_slice()));
        let pre = r.tmp.join("pre.json");
        r.set("ATM_TEST_OUT", &pre);
        r.set("ATM_TEST_FRAMES", r.tmp.join("frames"));
        if failure == "agent" {
            r.set("FAKE_AGENT", "fail")
        }
        let issue = if failure == "issue" {
            r.tmp.join("missing.md").display().to_string()
        } else {
            r.issue(ISSUE)
        };
        let out = r.direct_cmd("t", &[&issue]).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{failure}: {}", stderr(&out));
        let rep = r.report("t");
        assert_eq!(rep["failed_node"], failure);
        if !failure.is_empty() {
            assert_eq!(rep["reason"], stderr(&out).trim_end_matches('\n'));
            contains(text(&rep["reason"]), &[why]);
        }
        if failure != "issue" {
            assert!(rep["type"].is_null())
        }
        let ev = steps(&events(&out));
        let mut ev = ev.iter();
        let summary = list(&file(r.tmp.join("frames")))
            .iter()
            .filter_map(|v| v["line"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut failed = false;
        for k in NAMES {
            let n = node(&rep, k);
            let want = if failed {
                "not run"
            } else if k == failure {
                failed = true;
                "failed"
            } else if k == "delivery" && setting.is_none() {
                "skipped"
            } else {
                "passed"
            };
            assert_eq!(n["result"], want, "{k}: {rep}");
            assert!(n["duration_ms"].is_u64());
            let shown = if matches!(want, "passed" | "failed") {
                timing(n);
                for state in ["started", want] {
                    let item = ev.next().unwrap();
                    assert_eq!(item["step"], k);
                    assert_eq!(item["state"], state);
                    if state == want {
                        assert!(item["duration_ms"].is_u64());
                    }
                }
                let ms = n["duration_ms"].as_u64().unwrap();
                format!("{}.{} s", ms / 1000, ms % 1000 / 100)
            } else {
                assert!(n["started_at"].is_null());
                want.to_owned()
            };
            assert!(
                summary
                    .lines()
                    .any(|l| l.starts_with(k) && l.ends_with(&shown)),
                "{k} {shown}: {summary}"
            );
        }
        assert!(ev.next().is_none());
        assert!(!millis.is_match(&summary));
        let cmds = list(&rep["commands"]);
        if failure == "checks" {
            let last = cmds.last().unwrap();
            assert_eq!(last["name"], "typecheck");
            assert_eq!(last["result"], "failed");
            assert_eq!(
                last["tail"],
                (41..=100)
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
        if failure.is_empty() && setting.is_none() {
            assert_eq!(cmds.len(), 1);
            assert_eq!(cmds[0]["name"], "test");
            assert_eq!(cmds[0]["result"], "passed");
        }
        if let Some(("delivery", _)) = setting {
            let before = file(&pre);
            assert_eq!(node(&before, "checks")["result"], "passed");
            assert_eq!(node(&before, "delivery")["result"], "running");
            let last = cmds.last().unwrap();
            assert_eq!(last["name"], "delivery");
            assert_eq!(last["result"], if code == 0 { "passed" } else { "failed" });
        }
    }
}
#[test]
fn test_running_node_is_persisted_with_started_at() {
    let mut r = Repo::new(GH, ATM_YAML);
    r.set("COPY_REPORT", r.tmp.join("running"));
    r.script(
        "gh",
        r#"cp .atm/runs/t/report.json "$COPY_REPORT" || exit 1
printf '%s' '{"title":"Retry","body":"Retry once."}'"#,
    );
    r.direct("t", &["7"], true);
    let running = file(r.tmp.join("running"));
    let issue = node(&running, "issue");
    timing(issue);
    assert_eq!(issue["result"], "running");
    assert_eq!(node(&r.report("t"), "issue")["result"], "passed");
}
#[test]
fn test_timeouts_use_the_formatter() {
    let r = Repo::new(
        ORIGIN,
        &(config(&[("install", "while :; do :; done")]) + "limits:\n  helper_timeout: 2s\n"),
    );
    let (_, e) = direct_out(&r, &[&r.issue(ISSUE)], false);
    contains(&e, &["after 2.0 s"])
}
fn chained(cfg: &str) -> (Repo, V, Vec<V>) {
    let mut r = Repo::new(ORIGIN, cfg);
    let d = data("constants");
    r.set("FAKE_PONYTAIL_REPORT", text(&d["cut"]));
    r.set(
        "FAKE_PONYTAIL_WORK",
        "grep -v extra a.txt > cut; mv cut a.txt",
    );
    r.set("FAKE_AGENT_WORK", text(&d["chain"]));
    r.set("ATM_TEST_CRITERION", "A retry runs once after a timeout.");
    r.set("ATM_TEST_EDIT", "ATM_TEST_CRITERION=none");
    let ev = r.direct("t", &[&r.issue(text(&d["follow"]))], true);
    assert_eq!(terminal(&ev, "ponytail")["kept"], true);
    assert!(ev.iter().all(|v| v["unit"].is_null() || v["unit"] == 1));
    assert!(!r.dir("t").join("brief-unit-2.md").exists());
    let rep = r.report("t");
    (r, rep, ev)
}
fn proofs(rep: &V, sha: &str) {
    for name in ["units", "reproofs"] {
        let units = list(&rep[name]);
        assert_eq!(units.len(), 1);
        let unit = &units[0];
        timing(unit);
        assert_eq!(unit["unit"], 1);
        assert_eq!(unit["base"], sha);
        assert_eq!(unit["test_file"], "a_test.sh");
        assert_eq!(unit["result"], "passed");
        for k in ["type", "red", "green"] {
            assert!(unit.get(k).is_none())
        }
    }
}
#[test]
fn test_report_keeps_when_every_node_trial_and_command_started_and_took() {
    let (r, rep, ev) = chained(&config(&[
        ("install", "true"),
        ("typecheck", "true"),
        ("delivery", "true"),
    ]));
    proofs(&rep, &r.git(&["rev-parse", "main"]));
    for n in list(&rep["nodes"]) {
        timing(n)
    }
    let cmds = list(&rep["commands"]);
    assert_eq!(
        cmds.iter().map(|v| text(&v["name"])).collect::<Vec<_>>(),
        [
            "install",
            "install",
            "test",
            "typecheck",
            "install",
            "test",
            "typecheck",
            "delivery"
        ]
    );
    let mut last = "";
    for span in [
        &cmds[0],
        &rep["units"][0],
        &cmds[1],
        &cmds[2],
        &cmds[3],
        &rep["reproofs"][0],
        &cmds[4],
        &cmds[5],
        &cmds[6],
        &cmds[7],
    ] {
        timing(span);
        let at = text(&span["started_at"]);
        assert!(last <= at, "{last} > {at}");
        last = at
    }
    for e in &ev {
        assert!(!matches!(
            text(&e["check"]),
            "red/green" | "suite on the base" | "test on the base"
        ))
    }
    let units = ev
        .iter()
        .filter(|e| e["step"] == "checks" && e["check"].is_null() && e["state"] == "passed")
        .collect::<Vec<_>>();
    assert_eq!(units.len(), 1);
    assert_eq!(rep["units"][0]["duration_ms"], units[0]["duration_ms"]);
    let rows = ev
        .iter()
        .filter(|e| {
            e["step"] != "delivery"
                && e["duration_ms"].is_number()
                && cmds.iter().any(|c| c["name"] == e["check"])
        })
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), cmds.len() - 1);
    for (row, cmd) in rows.iter().zip(cmds) {
        assert_eq!(row["check"], cmd["name"]);
        assert_eq!(row["duration_ms"], cmd["duration_ms"]);
    }
    assert_eq!(
        cmds[7]["duration_ms"],
        terminal(&ev, "delivery")["commands"][0]["duration_ms"]
    );
}
#[test]
fn test_report_keeps_every_unit_the_reproofs_and_the_install() {
    let (r, rep, _) = chained(&config(&[("install", "true")]));
    proofs(&rep, &r.git(&["rev-parse", "main"]));
    assert!(rep["units"][0]["resumed_from"].is_null());
    let names = list(&rep["commands"])
        .iter()
        .map(|c| {
            if c["name"] == "install" {
                assert_eq!(c["command"], "true");
                assert_eq!(c["result"], "passed");
            }
            text(&c["name"])
        })
        .collect::<Vec<_>>();
    assert_eq!(names.join(" "), "install install test install test")
}
