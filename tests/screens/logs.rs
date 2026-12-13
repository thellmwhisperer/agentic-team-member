use super::*;
fn markdown_run(dir: &Signals, hold_agent: bool) -> (Repo, Held, Held, Pty) {
    let checks = dir.hold("checks");
    let agent = dir.hold("agent");
    let cmd = r#"printf "%s\n" "**Running tests**"; seq -f "line-%02g" 1 28; printf "%s\n" "\`code-span\`"; sh a_test.sh"#;
    let mut r = Repo::new(
        ORIGIN,
        &cfg(&cfg(ATM_YAML, "test", cmd), "typecheck", &checks.cat()),
    );
    if hold_agent {
        let thinking = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"**Running tests**\n\nthe agent thinks on\n\n"}]}}"#;
        r.set(
            "FAKE_AGENT_STREAM",
            format!("{thinking}\n{}", tool_call("claude")),
        );
        r.set("FAKE_AGENT_WORK", format!("{}; {FIX_WORK}", agent.cat()));
    }
    let a = terminal(&r, 120, 50, &["run", &r.issue(ISSUE)]);
    (r, agent, checks, a)
}
fn column(s: &str) -> String {
    s.chars().skip(42).collect()
}
impl Pty {
    fn bold_row(&self, s: &str, mark: &str) {
        let mut found = false;
        let styled = self.styled();
        for (line, style) in s.lines().zip(styled.lines()) {
            if all(line, &[mark, "Running tests"]) {
                found = true;
                lacks(line, &["**Running tests**"]);
                has(style, &["\x1b[1mRunning tests"]);
            }
        }
        assert!(found, "{mark} in {s}");
    }
    fn folded_log(&mut self) -> usize {
        let s = self.check_started(&[]);
        let mut header = None;
        for (i, ln) in s.lines().enumerate() {
            let l = column(ln);
            lacks(&l, &["line-", "code-span"]);
            if all(&l, &["test", "passed"]) {
                assert!(header.is_none());
                has(&l, &["▸ "]);
                header = Some(i);
            }
        }
        self.bold_row(&s, "▸ ");
        header.unwrap()
    }
    fn unfold(&mut self, y: usize) {
        self.click(y);
        let s = self.frame(&["line-28"]);
        has(&s, &["line-01", "code-span", "Running tests"]);
        lacks(&s, &["`code-span`"]);
        self.bold_row(&s, "│ ");
    }
    fn fenced_code(&self) -> Vec<String> {
        let styled = self.styled();
        let n = re(r"literal-\d+").find_iter(&strip(&styled)).count();
        let rows = extract(r"\x1b\[33m\*\*literal-\d+\*\*", &styled);
        assert!(n > 0 && rows.len() == n, "{styled:?}");
        rows
    }
}
#[test]
fn test_real_atm_log_header_and_fold_with_thirty_check_lines() {
    let dir = Signals::new();
    let (_r, _agent, checks, mut a) = markdown_run(&dir, false);
    let header = a.folded_log();
    a.click(49);
    a.unfold(header);
    a.key("\t");
    a.frame(&["Log*"]);
    a.resize(80, 50);
    a.drawn(|s| matches(s, r"(?m)^╭─ Log\* ") && s.contains("line-28"));
    checks.free();
    a.run_done();
    let mut live = Live::new(120, 40);
    live.send_all([
        json!({"step":"agent","state":"started"}),
        json!({"step":"agent","output":"**Running tests**"}),
    ]);
    let s = live.drawn(|s| matches(s, r"▾ \S Agent · unit 1"));
    live.bold_row(&s, "│   ");
    live.send(json!({"step":"agent","says":"**Running tests**"}));
    let s = live.frame(&["✎ Running tests"]);
    live.bold_row(&s, "✎ ");
    let s = live.frame(&["Agent · unit 1"]);
    live.click(row(&s, "Agent · unit 1"));
    let s = live.drawn(|s| matches(s, r"▸ \S Agent · unit 1 · Running tests"));
    live.bold_row(&s, "▸ ");
    live.end();
}
#[test]
fn test_real_atm_folded_rows_render_markdown() {
    let dir = Signals::new();
    let (_r, agent, checks, mut a) = markdown_run(&dir, true);
    let s = a.frame(&["∴ ", "Running tests", "1 tool: Read"]);
    a.bold_row(&s, "∴ ");
    a.click(row(&s, "▸ ∴ "));
    let s = a.frame(&["▾ ∴ Running tests", "the agent thinks on"]);
    a.bold_row(&s, "▾ ∴ ");
    let first = row(&s, "▾ ∴ Running tests");
    let last = row(&s, "the agent thinks on");
    assert_eq!(last, first + 2);
    assert_eq!(row(&s, "1 tool: Read"), last + 1);
    assert_eq!(
        column(s.lines().nth(first + 1).unwrap())
            .trim_matches('│')
            .trim(),
        ""
    );
    agent.free();
    let y = a.folded_log();
    a.unfold(y);
    checks.free();
    a.run_done();
}
fn extract(pattern: &str, s: &str) -> Vec<String> {
    re(pattern)
        .find_iter(s)
        .map(|m| m.as_str().to_owned())
        .collect()
}
fn log_box(cols: u16) -> Live {
    let mut a = Live::new(cols, 40);
    a.send_all([
        json!({"step":"checks","state":"started"}),
        json!({"step":"checks","check":"test","state":"started"}),
    ]);
    a
}
impl Live {
    fn output(&mut self, text: &str) {
        self.send(json!({"step":"checks","check":"test","output":text}));
    }
    fn log_focus(&mut self, key: &str, tail: &str) -> String {
        self.frame(&[tail]);
        self.key("\t");
        self.frame(&["Log*"]);
        self.key(key);
        self.drawn(|s| !s.contains(tail) && s.contains("Log*"))
    }
    fn appended(&mut self) -> String {
        self.send(json!({"step":"checks","check":"appended","state":"started"}));
        self.frame(&["appended"])
    }
}
#[test]
fn test_real_atm_log_scroll_holds_across_eviction() {
    for (n, cols, kind) in [
        (60, 120, "60-to-110"),
        (200, 120, "200-to-250"),
        (200, 80, "wrapped-stacked"),
        (200, 120, "fenced"),
    ] {
        let mut a = log_box(cols);
        let output = |a: &mut Live, i: usize| {
            let line = format!("log line {i:03}");
            let text = match kind {
                "wrapped-stacked" => format!("{line} {}\n**continuation**", "word ".repeat(30)),
                "fenced" => format!("```\n{line}\n```"),
                _ => line,
            };
            a.output(&text);
        };
        for i in 0..n {
            output(&mut a, i);
        }
        let key = if kind == "wrapped-stacked" {
            "\x1b[5~"
        } else {
            "\x1b[A"
        };
        let s = a.log_focus(key, &format!("log line {:03}", n - 1));
        let held = extract(r"log line \d+", &s);
        assert!(!held.is_empty(), "{s}");
        for i in n..n + 50 {
            output(&mut a, i);
        }
        let s = a.appended();
        assert_eq!(extract(r"log line \d+", &s), held, "{s}");
        a.key("\x1b[F");
        a.frame(&[&format!("log line {:03}", n + 49)]);
        output(&mut a, n + 50);
        a.frame(&[&format!("log line {:03}", n + 50)]);
        a.end();
    }
}
#[test]
fn test_real_atm_log_fence_context_survives_eviction() {
    for (opening, closing, cols) in [("```go", "```", 120), ("~~~~text", "~~~~", 80)] {
        let mut a = log_box(cols);
        a.output(opening);
        for i in 1..200 {
            a.output(&format!("**literal-{i:03}**"));
        }
        a.log_focus("\x1b[A", "literal-199");
        let held = a.fenced_code();
        for i in 200..250 {
            a.output(&format!("**literal-{i:03}**"));
        }
        a.appended();
        assert_eq!(a.fenced_code(), held);
        a.send(json!({"step":"checks","check":"test","state":"passed"}));
        let s = a.frame(&["▸ ", "literal-050"]);
        assert_eq!(a.fenced_code().len(), 1);
        a.click(row(&s, "▸ "));
        a.frame(&["literal-249"]);
        a.fenced_code();
        a.key("\x1b[H");
        a.frame(&["▾ ", "literal-050"]);
        a.fenced_code();
        a.key("\x1b[F");
        a.frame(&["literal-249"]);
        a.fenced_code();
        for wrong in ["~~~", "``", &format!("{closing}info")] {
            a.output(wrong);
        }
        a.output("**literal-250**");
        a.frame(&["literal-250"]);
        a.fenced_code();
        a.output(closing);
        a.output("**after fence**");
        a.frame(&["after fence"]);
        has(&a.styled(), &["\x1b[1mafter fence"]);
        lacks(&strip(&a.styled()), &["**after fence**"]);
        a.output(opening);
        a.send_all([
            json!({"step":"checks","check":"next","state":"started"}),
            json!({"step":"checks","check":"next","output":"**Running tests**"}),
        ]);
        let s = a.frame(&["Running tests"]);
        a.bold_row(&s, "│ ");
        a.end();
    }
}
