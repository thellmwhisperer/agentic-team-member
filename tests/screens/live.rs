use super::*;
const CONTRACT: &str = r"Contract · [0-9.]+ s";
fn issue(a: &mut Live, n: i32, title: &str) {
    a.send_all([
        json!({"step":"issue","state":"started"}),
        json!({"step":"issue","state":"passed","title":title,"number":n}),
    ]);
}

#[test]
fn test_real_attach_shows_every_running_step() {
    let mut a = Live::new(120, 40);
    a.send(json!({"step":"issue","state":"started"}));
    a.until(r"Issue · [0-9.]+ s");
    a.send_all([
        json!({"step":"issue","state":"passed","title":"Screen","number":7}),
        json!({"step":"contract","state":"started"}),
    ]);
    a.until(CONTRACT);
    a.send(json!({"step":"contract","output":"contract-output-line"}));
    a.until("contract-output-line");
    for _ in 0..2 {
        lacks(&a.until(r"Contract  [0-9.]+ s"), &["Contract · "]);
    }
    a.send_all([
        json!({"step":"contract","state":"passed"}),
        json!({"step":"agent","state":"started"}),
        json!({"step":"agent","says":"agent-says-hello"}),
    ]);
    a.until("✎ agent-says-hello");
    a.send_all([json!({"step":"agent","state":"passed"}),json!({"step":"ponytail","state":"started"}),
 json!({"step":"ponytail","state":"passed","kept":true,"report":{"findings":[{"file":"a.go","family":"dead code","finding":"unused helper"}]},
 "verdicts":[{"file":"a.go","finding":"unused helper","verdict":"kept"}]})]);
    a.until("Findings - W 1");
    a.send(json!({"step":"delivery","state":"started"}));
    a.until(r"Delivery · [0-9.]+ s");
    a.end();
}
#[test]
fn test_real_attach_names_agent_settings() {
    for (cols, effort, want) in [
        (120, "max", r"Agent · pi zai/glm-5\.3 · max"),
        (60, "", r"Agent · pi zai/glm-5\.3\*? ─"),
    ] {
        let mut a = Live::new(cols, 40);
        a.send_all([json!({"step":"issue","state":"started","agent":{"harness":"pi","model":"zai/glm-5.3","effort":effort,"harness_args":[]}}),
 json!({"step":"issue","state":"passed"}),json!({"step":"agent","state":"started"})]);
        a.until(want);
        a.end();
    }
}

fn agent_rows(s: &str, want: &str) {
    for name in ["Agent", "Slop detector"] {
        has(line(s, &format!(" {name}  ")), &[want]);
    }
    for name in ["Checks", "Delivery"] {
        lacks(line(s, &format!(" {name}  ")), &["claude", "opus", "high"]);
    }
}
#[test]
fn test_real_attach_rows_name_their_agent() {
    for (init, model) in [
        (
            "{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"claude-opus-5-5\"}\n",
            "claude-opus-5-5",
        ),
        ("", "opus"),
    ] {
        let mut r = Repo::new("local", &delivery("read -r release < \"$DELIVERY_FIFO\""));
        let nm = gate_fake(&mut r);
        write(nm.join("none"), "");
        let [worker, slop, deliver] =
            ["worker", "slop", "delivery"].map(|path| Held::new(r.tmp.join(path)));
        r.set("DELIVERY_FIFO", &deliver.0);
        r.set(
            "FAKE_AGENT_WORK",
            format!("{FIX_WORK}; {}", worker.command()),
        );
        r.set("FAKE_PONYTAIL_WORK", slop.command());
        r.set("FAKE_AGENT_STREAM",format!("{init}{}\n",json!({"type":"assistant","message":{"content":[{"type":"text","text":"model metadata sent"}]}})));
        let out = r.run(
            &[
                "run",
                "--harness",
                "claude",
                "--model",
                "opus",
                "--effort",
                "high",
                &r.issue(ISSUE),
            ],
            0,
        );
        let label = stdout(&out);
        let mut a = terminal(&r, 95, 65, &["attach", label.trim()]);
        let want = format!("claude {model} · high");
        for (name, marker, wait) in [
            ("Agent", "model metadata sent", worker),
            ("Slop detector", "model metadata sent", slop),
            ("Delivery", "Delivery", deliver),
        ] {
            let running = re(&format!(r"(?m)^│ \S+ {name}  .* running │$"));
            let s = a.drawn(|s| running.is_match(s) && s.contains(marker));
            if name == "Delivery" {
                agent_rows(&s, &want)
            } else {
                has(line(&s, &format!(" {name}  ")), &[&want])
            }
            wait.free();
        }
        a.frame(&["q close"]);
        a.key("q");
        a.exit(0);
        assert_eq!(r.last()["outcome"], "passed");
        let mut b = terminal(&r, 95, 65, &["attach", label.trim()]);
        agent_rows(&b.frame(&["q close"]), &want);
        b.key("q");
        b.exit(0);
    }
}

#[test]
fn test_real_screen_folds_the_title() {
    let title =
        "The issue title folds to one line with the arrow and an ellipsis; i or a click unfolds it";
    let mut a = Live::new(60, 40);
    issue(&mut a, 467, title);
    let folded = re(r"(?m)^│ ▸ #467 The issue title[^…▾]*… +\S+ \w+ │$");
    let unfolded = |s: &str| {
        let mut words = vec![];
        for (i, line) in s.lines().skip_while(|l| !l.contains("▾ #467")).enumerate() {
            let fields = line
                .trim_matches(['│', ' '])
                .split_whitespace()
                .collect::<Vec<_>>();
            if fields.is_empty() {
                break;
            }
            if i == 0 && fields.len() < 3 {
                return false;
            }
            if i == 0 {
                words.extend_from_slice(&fields[1..fields.len() - 2]);
            } else {
                words.extend(fields)
            }
        }
        words.join(" ") == format!("#467 {title}")
    };
    let arrow = click(3, 2);
    a.sees(|s| folded.is_match(s));
    for k in ["i", &arrow] {
        a.key(k);
        a.sees(unfolded);
        a.key(k);
        a.sees(|s| folded.is_match(s));
    }
    a.send(json!({"step":"contract","state":"started"}));
    a.sees(|s| matches(s, CONTRACT));
    for (x, y) in [(55, 2), (12, 2), (2, 2), (4, 2), (3, 1), (3, 3)] {
        let seq = click(x, y) + "i\t";
        a.key(&seq);
        a.sees(|s| s.contains("Log*") && unfolded(s));
        a.key(&seq);
        a.sees(|s| s.contains("ATM*") && folded.is_match(s));
    }
    lacks(&a.plain(), &["unfold title"]);
    a.end();
    for cols in [60, 120] {
        let mut b = Live::new(cols, 40);
        issue(&mut b, 467, title);
        b.send(json!({"step":"contract","state":"started"}));
        b.sees(|s| s.contains("▸ #467") && matches(s, CONTRACT));
        b.send(json!({"step":"issue","state":"passed","title":"Short title","number":467}));
        let s = b.sees(|s| s.contains("#467 Short title") && matches(s, CONTRACT));
        lacks(line(&s, "#467 Short title"), &["▸", "▾", "…"]);
        b.key(&format!("{arrow}\t"));
        b.seen(&["Log*"]);
        b.send(json!({"step":"issue","state":"passed","title":title,"number":467}));
        b.seen(&["▸ #467"]);
        b.key(&arrow);
        b.seen(&["▾ #467", "unfolds it"]);
        b.key(&arrow);
        b.seen(&["▸ #467"]);
        b.end();
    }
}

fn words(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("w{i:02}")).collect()
}
#[test]
fn test_real_attach_wraps_and_folds_issue_title() {
    let mut a = Live::new(60, 40);
    issue(&mut a, 7, "A short title, tail-short");
    lacks(&a.until("tail-short"), &["▸", "▾", "…"]);
    a.end();
    let mut a = Live::new(60, 40);
    issue(&mut a, 8, &("long words wrap ".repeat(15) + "tail-long"));
    lacks(&a.until(r"▸ #8 long words[^\n]*…"), &["tail-long"]);
    a.key("i");
    a.until("▾ #8 long words");
    a.until("tail-long");
    a.key("i");
    a.until(r"▸ #8 long words[^\n]*…");
    a.end();
    for n in [30, 50] {
        let mut a = Live::new(60, 30);
        let words = words(n);
        issue(&mut a, 7, &words.join(" "));
        a.send(json!({"step":"contract","state":"started"}));
        let s = a.sees(|s| {
            words[..10].iter().all(|word| s.contains(word))
                && matches(s, CONTRACT)
                && s.contains("▸ #7 w00")
        });
        assert_eq!(re(r"(?m)^.*\bw\d\d\b.*$").find_iter(&s).count(), 1);
        assert!(!words[10..].iter().any(|w| s.contains(w)));
        a.end();
    }
    for cols in [120, 60] {
        let mut a = Live::new(cols, 9);
        let mut tokens = words(40);
        issue(&mut a, 8, &tokens.join(" "));
        a.send(json!({"step":"contract","state":"started"}));
        tokens.extend(["▾".into(), "▸".into()]);
        let mut seen = HashSet::new();
        for end in [1, 41] {
            loop {
                let s = a.sees(|s| {
                    s.contains("#8 w00")
                        && matches(s, CONTRACT)
                        && tokens.iter().any(|w| !seen.contains(w) && s.contains(w))
                });
                for w in &tokens {
                    if s.contains(w) {
                        seen.insert(w.clone());
                    }
                }
                if tokens[..end].iter().all(|w| seen.contains(w)) {
                    break;
                }
                a.key("\x1b[B");
            }
            if end == 1 {
                a.key("\x1b[H");
                assert!(seen.contains("▸"));
                a.key("i");
                a.key("\x1b[H");
            }
        }
        a.end();
    }
}

#[test]
fn test_real_screen_agent_row_has_no_unit() {
    let mut r = Repo::new(
        OWNER,
        &delivery(r#"git log -1 --format=%B > "$ATM_TEST_OUT""#),
    );
    let file = r.tmp.join("delivered");
    r.set("ATM_TEST_OUT", &file);
    let mut a = real_screen(&r);
    a.shown("q close");
    let s = a.plain();
    a.exit(0);
    has(&s, &["✓ Agent  "]);
    lacks(&s, &["unit"]);
    assert_eq!(read(file).trim_end_matches('\n'), "chore: Retry on timeout");
}
#[test]
fn test_real_screen_agent_failure_keeps_unit_in_findings() {
    for (check, want) in [
        ("", "E Agent · unit 1"),
        ("validation", "E Agent · unit 1 · validation"),
    ] {
        let mut a = Live::new(120, 40);
        a.send(json!({"step":"agent","state":"started"}));
        if !check.is_empty() {
            a.send(json!({"step":"agent","check":check,"state":"failed"}));
        }
        a.send(json!({"step":"agent","state":"failed","duration_ms":1000,"error":"agent failed"}));
        has(
            &a.frame(&["Findings - E 1"]),
            &["✗ Agent  1.0 s", want, "agent failed"],
        );
        a.end();
    }
}
#[test]
fn test_real_run_checks_delivery_commands() {
    for command in [
        r#"'no-mistakes' "attach""#,
        "/tools/no-mistakes \\\n\tattach --run example",
        r#"printf '%s' "$(no-mistakes attach)""#,
        r#"no-mistakes axi run --intent "$ATM_TITLE""#,
        r"printf '%s\n' 'no-mistakes attach'",
        "true # no-mistakes attach",
        "cat <<'EOF'\nno-mistakes attach\nEOF\n",
        "true && (",
    ] {
        let r = Repo::new("local", &delivery(command));
        let out = r.run(
            &[
                "run",
                "--harness-arg",
                "--settings=missing.json",
                &r.issue(ISSUE),
            ],
            2,
        );
        has(
            &(stdout(&out) + &stderr(&out)),
            &["atm: preflight: worker files: ", "--settings:"],
        );
        assert!(!r.top.join(".atm").exists());
    }
}
#[test]
fn test_real_run_screen_quits_when_the_run_ends() {
    let mut r = Repo::new(ORIGIN, &delivery("echo delivered"));
    let hold = Barrier::new(&mut r);
    let mut a = real_screen(&r);
    a.shown("Agent");
    hold.wait();
    let plain = || {
        let mut c = r.cmd(&["attach"]);
        c.env("NO_COLOR", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    };
    let attach = plain().spawn().unwrap();
    hold.free();
    assert!(a.wait(Duration::from_secs(120)).success());
    has(&a.plain(), &["q close"]);
    for out in [
        attach.wait_with_output().unwrap(),
        plain().output().unwrap(),
    ] {
        let s = stdout(&out) + &stderr(&out);
        assert!(out.status.success(), "{s}");
        has(&s, &["delivery"]);
        lacks(&s, &["\x1b"]);
    }
}
#[test]
fn test_real_attach_without_a_run() {
    let mut r = Repo::new(ORIGIN, ATM_YAML);
    r.set("NO_COLOR", "1");
    let path = r.top.join(".atm");
    write(&path, "not a directory\n");
    for want in [".atm", "no run yet"] {
        let o = r.cmd(&["attach"]).output().unwrap();
        assert!(!o.status.success());
        has(&(stdout(&o) + &stderr(&o)), &[want]);
        if want == ".atm" {
            fs::remove_file(&path).unwrap();
        }
    }
}
#[test]
fn test_real_doctor_reads_the_machine_config() {
    let r = Repo::new(ORIGIN, ATM_YAML);
    let machine = r.home.join(".config/atm/config.yaml");
    let prefix = format!("fail .atm.yaml: {}:", machine.display());
    for (data, out, err) in [
        (
            "harness: codex\nretired_key: ATM\n",
            "ok .atm.yaml: every key declared".into(),
            "config: ignored key retired_key\n",
        ),
        (
            "test: npm test\n",
            format!("{prefix} test is a project key: put it in .atm.yaml"),
            "",
        ),
        (
            "delivery: sh scripts/deliver.sh\n",
            format!("{prefix} delivery.command is a project key: put it in .atm.yaml"),
            "",
        ),
        ("harness: [\n", prefix, ""),
    ] {
        write(&machine, data);
        let o = r.cmd(&["doctor"]).output().unwrap();
        has(&stdout(&o), &[&out]);
        has(&stderr(&o), &[err]);
        assert_eq!(
            stderr(&o).matches("config: ignored key").count(),
            err.matches("config: ignored key").count()
        );
    }
}
#[test]
fn test_real_attach_ignores_unknown_steps() {
    let r = Repo::atm();
    let listener = listen(&r);
    let mut a = terminal(&r, 60, 50, &["attach", "old-run"]);
    let mut c = accept(listener);
    for event in [
        json!({"step":"delivery","state":"passed"}),
        json!({"step":"external-stage","state":"started"}),
        json!({"step":"external-stage","check":"external-check","state":"failed"}),
    ] {
        writeln!(c, "{}", json!({"event":event})).unwrap();
    }
    writeln!(
        c,
        "{}",
        json!({"run":{"run":"old-run","outcome":"passed","ended":now()}})
    )
    .unwrap();
    drop(c);
    a.shown("q close");
    a.key("q");
    a.exit(0);
    let s = a.plain();
    has(&s, &["✓ Delivery"]);
    lacks(&s, &["external-"]);
}

#[test]
fn test_show_cold_completed_run_quits_leaving_its_screen() {
    let r = Repo::atm();
    let report = r.dir("297-65").join("report.json");
    write(&report, include_str!("../data/completed.json"));
    let listener = listen(&r);
    let mut p = terminal(&r, 69, 39, &["attach", "297-65"]);
    let mut c = accept(listener);
    writeln!(
        c,
        "{}",
        json!({"run":{"run":"297-65","outcome":"passed","report":report,"ended":now()}})
    )
    .unwrap();
    drop(c);
    assert!(p.wait(Duration::from_secs(3)).success());
    has(&p.raw(), &["\x1b[?1049h"]);
    has(&p.left(), &["q close", "21 min 58 s"]);
    lacks(&p.left(), &["the run goes on: atm attach"]);
}
