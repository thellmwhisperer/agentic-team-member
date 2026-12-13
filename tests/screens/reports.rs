use super::*;
fn setup(dir: &Signals) -> (Repo, Held) {
    let checks = dir.hold("checks");
    (
        Repo::new(ORIGIN, &cfg(ATM_YAML, "typecheck", &checks.cat())),
        checks,
    )
}
fn script(prefix: &str, msg: &str) -> String {
    format!(
        "{prefix}{FIX_WORK}; mkdir -p .atm; cat > .atm/fake-report.json <<'REPORT'\n{msg}\nREPORT\n"
    )
}
fn message(h: &str, text: &str) -> String {
    let message = match h {
        "codex" => json!({"type":"item.completed","item":{"type":"agent_message","text":text}}),
        "opencode" => json!({"type":"text","part":{"text":text}}),
        _ => {
            json!({"type":if h=="pi"{"message_end"}else{"assistant"},"message":{"role":"assistant","content":[{"type":"text","text":text}]}})
        }
    };
    format!("{message}\n")
}
fn final_message(r: &Repo, h: &str, expected: &str) {
    let paths = fs::read_dir(r.top.join(".atm/runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("worker.jsonl"))
        .filter(|p| p.exists())
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 1, "{paths:?}");
    let lines = read(&paths[0]);
    let mut got = String::new();
    for line in lines.lines() {
        let ev: Value = serde_json::from_str(line).unwrap();
        if h == "codex" && ev["type"] == "item.completed" && ev["item"]["type"] == "agent_message" {
            got = ev["item"]["text"].as_str().unwrap().trim().to_owned();
        } else if h == "claude" && ev["type"] == "result" {
            got = ev["result"].as_str().unwrap().trim().to_owned();
        }
    }
    if h == "codex" {
        has(lines.lines().last().unwrap(), &["\"turn.completed\""]);
    }
    assert_eq!(got, expected);
}

#[test]
fn test_real_screen_shows_the_report_as_rows() {
    for (h, prose) in [("claude", "Hecho."), ("codex", "Hecho."), ("codex", "")] {
        let dir = Signals::new();
        let (mut r, checks) = setup(&dir);
        let agent = dir.hold("agent");
        let call = r.tmp.join("call");
        r.set("FAKE_AGENT_CALL", &call);
        let report = json!({"changed_files":["a.txt","b.txt","c.txt"],"commands_run":["sh a_test.sh"],"findings":[{"description":"rompe si falta","file":"a.txt","severity":"warning"}],"summary":"Arreglo de **a.txt**. \"Listo\".\n\n| Fichero | Cambio |\n|---|---|\n| `a.txt` | **fixed** |","test_file":"a_test.sh"});
        let final_text = format!("{prose}\n{report}").trim().to_owned();
        if h == "claude" {
            r.set("FAKE_AGENT_FINAL_STREAM", message(h, &final_text));
        }
        r.set(
            "FAKE_AGENT_WORK",
            script(&format!("{}; ", agent.cat()), &final_text),
        );
        r.set("FAKE_AGENT_STREAM", tool_call(h));
        let mut a = terminal(&r, 120, 50, &["run", &r.issue(ISSUE), "--harness", h]);
        let tool = if h == "claude" {
            "▸ · 1 tool: Read"
        } else {
            "▸ · 1 tool: shell"
        };
        a.frame(&[tool]);
        let call: Value = serde_json::from_str(&read(call)).unwrap();
        has(
            call["stdin"].as_str().unwrap(),
            &["Write `summary` in Markdown, not HTML."],
        );
        agent.free();
        let s = a.check_started(&["Hallazgos (1)", tool]);
        let mut titles = vec![tool];
        if !prose.is_empty() {
            assert!(matches(&s, r"✎ Hecho\. +│"), "{s}");
            titles.push("✎ Hecho.");
        } else {
            lacks(&s, &["✎"]);
        }
        for pattern in [
            r"▾ Informe",
            r"Arreglo de a\.txt\.",
            r"Fichero +Cambio",
            r"a\.txt +fixed",
            r"▸ Ficheros cambiados \(3\)",
            r"▸ Comandos ejecutados \(1\)",
            r"▸ Test a_test\.sh",
            r"▸ Hallazgos \(1\)",
        ] {
            assert!(matches(&s, pattern), "{pattern}\n{s}");
        }
        titles.extend([
            "▾ Informe",
            "Arreglo de a.txt.",
            "Ficheros cambiados (3)",
            "Comandos ejecutados (1)",
            "Test a_test.sh",
            "Hallazgos (1)",
        ]);
        let mut previous = None;
        for t in titles {
            let at = s.find(t).unwrap();
            assert!(previous.is_none_or(|p| p < at));
            assert_eq!(s.matches(t).count(), 1, "{t}\n{s}");
            previous = Some(at);
        }
        lacks(
            &s,
            &[
                "{",
                "\"summary\"",
                "\"test_file\"",
                "\\\"",
                "|",
                "---",
                "**",
            ],
        );
        a.click(row(&s, "▸ Hallazgos"));
        let s = a.drawn(|s| {
            matches(
                s,
                r"▾ Hallazgos \(1\) +│\n +│ {7}warning a\.txt rompe si falta",
            )
        });
        a.click(row(&s, "▾ Informe"));
        a.drawn(|s| s.contains("▸ Informe") && !s.contains("Hallazgos"));
        for title in [
            "Ficheros cambiados",
            "Comandos ejecutados",
            "Test a_test.sh",
        ] {
            let s = a.frame(&["▸ Informe"]);
            a.click(row(&s, "▸ Informe"));
            let folded = format!("▸ {title}");
            let s = a.frame(&[&folded]);
            a.click(row(&s, &folded));
            let s = a.frame(&[&format!("▾ {title}")]);
            a.click(row(&s, "▾ Informe"));
        }
        final_message(&r, h, &final_text);
        a.frame(&["▸ Informe"]);
        a.resize(80, 50);
        a.frame(&["▸ Informe", "Log"]);
        checks.free();
        a.run_done();
    }
}
#[test]
fn test_real_screen_report_scope_and_markdown() {
    for (h, summary, want, absent) in [
        (
            "claude",
            "Split summary.\n\n| Value | Change |\n|---|---|\n| a\\|b | **fixed** |",
            vec![r"Split summary\.", r"Value +Change", r"a\|b +fixed"],
            vec![r"a\|b", "|---|", "**"],
        ),
        (
            "claude",
            "Code cells.\n\n| `a\\|b` | Change |\n|---|---|\n| `a\\|b` | **fixed** |",
            vec![r"a\|b +Change", r"a\|b +fixed"],
            vec!["`", r"a\|b", "|---|", "**"],
        ),
        (
            "codex",
            "Optional pipes.\n\nFichero | Cambio\n--- | ---\na.txt | fixed",
            vec![r"Optional pipes\.", r"Fichero +Cambio", r"a\.txt +fixed"],
            vec!["Fichero | Cambio", "--- | ---"],
        ),
        (
            "opencode",
            "Literal table.\n\n```\n| Literal | Code |\n|---|---|\n| a\\|b | **fixed** |\n```\n\nAfter **code**.\n\n| Real | Table |\n|---|---|\n| yes | rendered |",
            vec![
                r"\| Literal \| Code \|",
                r"\|---\|---\|",
                r"\| a\\\|b \| \*\*fixed\*\* \|",
                r"After code\.",
                r"Real +Table",
                r"yes +rendered",
            ],
            vec!["```", "| Real | Table |"],
        ),
        (
            "pi",
            "| Header | Empty |\n|---|---|",
            vec![r"Header +Empty"],
            vec!["| Header | Empty |", "|---|---|"],
        ),
        (
            "cursor",
            "Only **prose**.",
            vec![r"Only prose\."],
            vec!["**"],
        ),
    ] {
        let dir = Signals::new();
        let (mut r, checks) = setup(&dir);
        let worker = dir.hold("worker");
        let ponytail = dir.hold("ponytail");
        let report = json!({"changed_files":["a.txt"],"commands_run":["sh a_test.sh"],"summary":summary,"test_file":"a_test.sh"});
        let final_text = format!("All green.\n{report}");
        r.set(
            "FAKE_AGENT_WORK",
            script(&format!("{}; ", worker.cat()), &final_text),
        );
        r.set("FAKE_PONYTAIL_WORK", ponytail.cat());
        let first = r#"Config is {"summary":"cache state","enabled":true}; next I will test it"#;
        let pony = r#"{"summary":"Lean already.","findings":[]}"#;
        r.set("FAKE_PONYTAIL_REPORT", pony);
        r.set(
            "FAKE_AGENT_STREAM",
            message(h, first) + &message(h, pony) + tool_call(h),
        );
        if h == "claude" {
            let blocks = json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"All green."},{"type":"text","text":report.to_string()}]}});
            r.set("FAKE_AGENT_FINAL_STREAM", format!("{blocks}\n"));
        }
        let mut a = terminal(&r, 180, 60, &["run", "--harness", h, &r.issue(ISSUE)]);
        let s = a.frame(&[first, "1 tool:"]);
        has(&s, &[pony]);
        lacks(&s, &["Informe"]);
        worker.free();
        let s = a.check_started(&["Hallazgos (0)"]);
        for pattern in want {
            assert!(matches(&s, pattern), "{pattern}\n{s}");
        }
        lacks(&s, &absent);
        lacks(&s, &["\"test_file\"", "\"commands_run\""]);
        if h == "claude" {
            for needle in ["✎ All green.", "▾ Informe"] {
                assert_eq!(s.matches(needle).count(), 1, "{s}");
            }
        }
        has(&s, &[first, pony]);
        checks.free();
        let s = a.drawn(|s| all(s, &["Slop detector", pony]) && !s.contains("Informe"));
        lacks(
            &s,
            &["Ficheros cambiados", "Comandos ejecutados", "Hallazgos"],
        );
        ponytail.free();
        a.run_done();
    }
}

#[test]
fn test_real_screen_final_report_keyboard_scroll_during_checks() {
    let dir = Signals::new();
    let (mut r, checks) = setup(&dir);
    let files = (1..=32)
        .map(|n| format!("file-{n:02}.txt"))
        .collect::<Vec<_>>();
    let summary = (1..=16)
        .map(|n| format!("summary-row-{n:02}"))
        .collect::<Vec<_>>();
    let report = json!({"changed_files":files,"commands_run":["sh a_test.sh"],"summary":summary.join("\n\n"),"test_file":"a_test.sh"});
    r.set("FAKE_AGENT_WORK", script("", &report.to_string()));
    let mut a = terminal(&r, 120, 24, &["run", &r.issue(ISSUE)]);
    let s = a.check_started(&["Hallazgos (0)"]);
    lacks(&s, &["summary-row-01", "▾ Informe"]);
    let focus = "Agent · claude default*";
    for key in ["Log*", "ATM*", focus] {
        a.key("\t");
        a.frame(&[key]);
    }
    let s = a.frame(&[focus]);
    a.click(row(&s, "▸ Ficheros cambiados (32)"));
    let mut s = a.frame(&["file-32.txt"]);
    lacks(&s, &["file-01.txt"]);
    let pattern = re(r"summary-row-\d+|file-\d+\.txt|▾ Informe|Hallazgos \(0\)");
    let visible = |s: &str| {
        pattern
            .find_iter(s)
            .map(|m| m.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    for (key, stop, edge) in [
        ("\x1b[5~", "▾ Informe", "summary-row-01"),
        ("\x1b[6~", "Hallazgos (0)", "file-32.txt"),
    ] {
        let mut seen = HashSet::new();
        for i in 0..=20 {
            for item in files.iter().chain(summary.iter()) {
                if s.contains(item) {
                    seen.insert(item);
                }
            }
            if s.contains(stop) || i == 20 {
                break;
            }
            let before = visible(&s);
            a.key(key);
            s = a.drawn(|s| visible(s) != before && s.contains(focus));
        }
        has(&s, &[stop, edge]);
        for item in files.iter().chain(summary.iter()) {
            assert!(seen.contains(item), "{key:?} skipped {item}");
        }
    }
    checks.free();
    a.exit(0);
}
