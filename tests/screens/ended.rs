use super::*;
const ENDEDGATENM: &str = r###"#!/bin/sh
echo "$PWD $*" >>"$FAKE_NM/log"
case "$*" in
"axi status --run archived-gate"|"axi status")
	if [ -f "$FAKE_NM/absent" ]; then printf 'run: null\n'; exit 0; fi
	if [ "$*" = "axi status --run archived-gate" ]; then
		printf 'current_branch: main\n'
		sed '1s/^run:/other_branch_run:/' "$FAKE_NM/status"
	else
		cat "$FAKE_NM/status"
	fi ;;
"axi logs --step "*" --full --run archived-gate"|"axi logs --step "*" --full")
	printf 'log[2]{line}:\n  %s summary\n  %s details\n' "$4" "$4" ;;
*) exit 2 ;;
esac
"###;
const GATEAGENTSYAML: &str = r###"agent: claude
agent_config:
  claude: {model: opus, effort: medium}
review_agents:
  reviewer: {agent: claude, model: opus, effort: high}
  fixer: {agent: codex, model: gpt-5.4, effort: xhigh}
"###;
const GATEAGENTSSTATUS: &str = r###"run:
  id: "01M5D0SWRMZ44NM79H2NNC3YZ8"
  status: completed
  steps[6]{step,status,findings,duration_ms}:
    rebase,completed,0,1200
    review,completed,0,1200
    test,completed,0,1200
    document,completed,0,1200
    lint,completed,0,1200
    push,completed,0,1200
"###;
const GATEAGENTSNM: &str = r###"#!/bin/sh
case "$*" in
"axi run")
	touch "$FAKE_NM/launched"
	cat "$FAKE_NM/status" ;;
"axi status --run 01M5D0SWRMZ44NM79H2NNC3YZ8")
	test -f "$FAKE_NM/launched" && cat "$FAKE_NM/status" ;;
"axi logs --step "*" --full --run 01M5D0SWRMZ44NM79H2NNC3YZ8") exit 0 ;;
*) exit 2 ;;
esac
"###;
const NAMES: &str = "intent rebase review test document lint push pr ci";
fn fixture(mode: &str) -> (Repo, PathBuf, PathBuf) {
    let mut r = Repo::atm();
    let nm = r.tmp.join("nm");
    let dir = r.dir("ended-run");
    let clone = r.tmp.join("gone");
    fs::create_dir(&clone).unwrap();
    fs::remove_dir_all(&clone).unwrap();
    let nodes = [
        "issue", "clone", "contract", "agent", "checks", "ponytail", "delivery",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, name)| json!({"name":name,"result":"passed","duration_ms":i*1100,"clone":clone}))
    .collect::<Vec<_>>();
    let report = dir.join("report.json");
    write(&report, json!({"nodes":nodes}).to_string());
    let outcome = json!({"run":"ended-run","outcome":"passed","report":report,"started":"2026-01-01T00:00:00Z","ended":"2026-01-01T00:01:00Z"});
    write(
        r.top.join(".atm/runs.jsonl"),
        format!(
            "{{\"run\":\"other-run\",\"outcome\":\"failed\",\"ended\":\"2025-01-01T00:00:00Z\"}}\n{outcome}\n"
        ),
    );
    if mode != "missing output" {
        write(
            dir.join("delivery-output.txt"),
            if mode == "missing id" {
                "delivery finished without an id\n"
            } else {
                "delivery output\nrun:\n  id: \"archived-gate\"\n  status: completed\n"
            },
        );
    }
    let mut status="run:\n  id: \"archived-gate\"\n  status: completed\n  steps[9]{step,status,findings,duration_ms}:\n".to_owned();
    for (i, name) in NAMES.split_whitespace().enumerate() {
        status += &format!("    {name},completed,0,{}\n", i * 1200);
    }
    write(nm.join("status"), status);
    r.script("no-mistakes", ENDEDGATENM);
    if mode == "missing run" {
        write(nm.join("absent"), "");
    }
    r.set("FAKE_NM", &nm);
    (r, report, nm)
}
fn rows(shown: &str, gate: &str, tty: bool) {
    let check = |label: &str, state: &str, n: usize| {
        let (icon, took) = if state == "passed" {
            ("✓", format!("{}.{} s", n / 10, n % 10))
        } else {
            ("?", String::new())
        };
        let pattern = if tty {
            format!(
                "{} +{} +{state} │",
                regex::escape(&format!("{icon} {label}")),
                regex::escape(&took)
            )
        } else {
            let took = if took.is_empty() { "-" } else { &took };
            format!(
                "(?m)^{}$",
                regex::escape(&format!(
                    "{}  {icon}  {took}  {state}",
                    label.to_lowercase()
                ))
            )
        };
        assert!(matches(shown, &pattern), "{pattern}\n{shown}");
    };
    for (i, label) in [
        "Issue",
        "Clone",
        "Contract",
        "Agent",
        "Checks",
        "Slop detector",
        "Delivery",
    ]
    .into_iter()
    .enumerate()
    {
        check(label, "passed", i * 11);
    }
    for (i, name) in NAMES.split_whitespace().enumerate() {
        check(name, gate, i * 12);
    }
    lacks(shown, &["pending"]);
}
fn open_logs(a: &mut Pty) {
    for name in NAMES.split_whitespace() {
        let folded = format!("▸ ✓ {name}");
        let details = format!("{name} details");
        let s = a.frame(&[&folded]);
        lacks(&s, &[&details]);
        a.click(row(&s, &folded));
        let s = a.frame(&[&details]);
        a.click(row(&s, &format!("▾ ✓ {name}")));
        a.drawn(|s| !s.contains(&details));
    }
}
#[test]
fn test_real_attach_ended_run_without_clone() {
    for mode in ["completed", "missing run", "missing id", "missing output"] {
        let (r, report, nm) = fixture(mode);
        let mut a = terminal(&r, 120, 55, &["attach", "ended-run"]);
        let state = if mode == "completed" {
            "passed"
        } else {
            "unknown"
        };
        rows(&a.frame(&["q close", state]), state, true);
        if mode == "completed" {
            open_logs(&mut a);
        }
        a.key("q");
        a.exit(0);
        let o = r.run(&["attach", "ended-run"], 0);
        let plain = stdout(&o) + &stderr(&o);
        rows(&plain, state, false);
        let lines = plain.trim().split('\n').collect::<Vec<_>>();
        assert_eq!(lines.len(), 18, "{plain}");
        assert_eq!(lines[16], "RESULT  passed");
        assert_eq!(lines[17], format!("report  {}", report.display()));
        let log = nm.join("log");
        if matches!(mode, "missing id" | "missing output") {
            assert!(!log.try_exists().unwrap());
        } else {
            let dir = report.parent().unwrap().display();
            let mut want = format!("{dir} axi status --run archived-gate\n");
            if mode == "completed" {
                for name in NAMES.split_whitespace() {
                    want += &format!("{dir} axi logs --step {name} --full --run archived-gate\n");
                }
            }
            assert_eq!(read(log), want.repeat(2));
        }
        assert!(!r.top.join(".atm/atm.sock").try_exists().unwrap());
    }
}
#[test]
fn test_real_attach_ended_run_reads_a_gate_of_another_branch() {
    let (r, _, _) = fixture("completed");
    let mut a = terminal(&r, 95, 55, &["attach", "ended-run"]);
    let s = a.frame(&["q close"]);
    rows(&s, "passed", true);
    lacks(&s, &["unknown"]);
    a.key("q");
    a.exit(0);
}
#[test]
fn test_real_attach_ended_run_fits_narrow_screen() {
    for mode in ["completed", "missing id"] {
        let (r, _, _) = fixture(mode);
        let mut a = terminal(&r, 60, 50, &["attach", "ended-run"]);
        rows(
            &a.frame(&["q close"]),
            if mode == "completed" {
                "passed"
            } else {
                "unknown"
            },
            true,
        );
        a.key("q");
        a.exit(0);
    }
}
fn live_gate() -> (Repo, PathBuf, PathBuf, String, Pty) {
    let (r, report, nm) = fixture("completed");
    let clone = r.tmp.join("live");
    fs::create_dir(&clone).unwrap();
    let mut data: Value = serde_json::from_str(&read(&report)).unwrap();
    data["nodes"][1]["clone"] = json!(clone);
    write(report, data.to_string());
    let status = read(nm.join("status"));
    write(
        nm.join("status"),
        status
            .replacen("status: completed", "status: running", 1)
            .replacen("review,completed", "review,running", 1),
    );
    let mut a = terminal(&r, 120, 55, &["attach", "ended-run"]);
    a.frame(&["review summary", "running"]);
    wait_for(|| {
        all(
            &fs::read_to_string(nm.join("log")).unwrap_or_default(),
            &[
                &format!("{} axi status\n", clone.display()),
                &format!("{} axi logs --step review --full\n", clone.display()),
            ],
        )
    });
    (r, nm, clone, status, a)
}
#[test]
fn test_real_attach_ended_atm_run_keeps_its_gate_live() {
    let (_r, nm, _, status, mut a) = live_gate();
    write(nm.join("status"), status);
    a.exit(0);
}
#[test]
fn test_real_run_screen_outlives_its_clone() {
    for absent in [false, true] {
        let (_r, nm, clone, status, mut a) = live_gate();
        let before = read(nm.join("log"));
        fs::remove_dir_all(clone).unwrap();
        if absent {
            write(nm.join("absent"), "");
            a.frame(&["? review", "unknown"]);
            a.key("q");
        } else {
            write(nm.join("status"), status);
        }
        a.exit(0);
        let last = a.left();
        if !absent {
            assert!(matches(&last, r"│ ✓ review  2\.4 s +passed │"), "{last}");
        }
        lacks(&last, &["running"]);
        has(
            &read(nm.join("log"))[before.len()..],
            &[" axi status --run archived-gate\n"],
        );
    }
}
#[test]
fn test_real_attach_gate_steps_name_their_agent() {
    let origin = scratch();
    let mut r = Repo::new(origin.to_str().unwrap(), &delivery("no-mistakes axi run"));
    let config = r.home.join(".no-mistakes/config.yaml");
    let nm = r.tmp.join("nm");
    let at = OffsetDateTime::parse("2026-10-20T16:02:40.532Z", &Rfc3339).unwrap();
    let update = |text: &str, secs: i64| {
        write(&config, text);
        let ts = std::time::SystemTime::from(at + time::Duration::seconds(secs));
        File::open(&config)
            .unwrap()
            .set_times(fs::FileTimes::new().set_accessed(ts).set_modified(ts))
            .unwrap();
    };
    update(GATEAGENTSYAML, -1);
    write(nm.join("status"), GATEAGENTSSTATUS);
    r.script("no-mistakes", GATEAGENTSNM);
    r.set("FAKE_NM", &nm);
    r.run(&["run", "--follow", &r.issue(ISSUE)], 0);
    let runs = r.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["outcome"], "passed");
    let show = || {
        let mut a = terminal(&r, 95, 55, &["attach", runs[0]["run"].as_str().unwrap()]);
        let s = a.frame(&["▸ ✓ push", "q close"]);
        a.key("q");
        a.exit(0);
        s
    };
    has(
        &show(),
        &[
            "▸ ✓ review · reviewer: claude opus high · fixer: codex gpt-5.4 xhigh",
            "▸ ✓ rebase · claude opus medium",
            "▸ ✓ test · claude opus medium",
            "▸ ✓ document · claude opus medium",
            "▸ ✓ lint · claude opus medium",
        ],
    );
    update(&GATEAGENTSYAML.replace("opus", "sonnet"), 1);
    let s = show();
    for n in ["review", "rebase", "test", "document", "lint"] {
        has(&s, &[&format!("▸ ✓ {n} · config changed")]);
    }
    lacks(&s, &["opus", "sonnet", "gpt-5.4"]);
    for text in ["agent: [", "agent_config: {}"] {
        update(text, -1);
        lacks(&show(), &["▸ ✓ review · ", "▸ ✓ test · "]);
    }
    fs::remove_dir_all(origin).unwrap();
}
