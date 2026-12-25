use super::*;
use unicode_width::UnicodeWidthStr;
const FINDING: &str = r#"delivery error internal/run/run.go Delivery drops the "gate""#;
const REVIEW: &str = include_str!("../data/run/gate-review.toon");
const SPIN: &str = "[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]";

fn attach_gate(r: Repo, cols: u16, rows: u16) -> Live {
    let mut a = Live::with(r, cols, rows);
    a.delivered();
    a
}
fn step_attach(step: &str, fixture: &str, rows: u16) -> (Live, PathBuf) {
    let (mut r, nm) = gate_repo();
    r.set("FAKE_NM_STEP", step);
    write(nm.join("review.toon"), fixture);
    (attach_gate(r, 120, rows), nm)
}
fn fixing(status: &str) -> (Live, PathBuf) {
    let (r, nm) = gate_repo();
    write(nm.join("fixing"), "");
    write(nm.join("status.toon"), status);
    (attach_gate(r, 120, 40), nm)
}
fn log(header: &str, lines: &str) -> String {
    let n = lines.split('\n').count();
    let mut out = format!("{header}lines: {n} total\nlog[{n}]{{line}}:\n");
    for line in lines.split('\n') {
        out += &format!("  {}\n", json!(line));
    }
    out
}
fn long_log(nm: &Path) -> Vec<String> {
    let mut lines = vec![
        "Reviewing the diff".into(),
        "reading internal/run/run.go".into(),
        "checking the delivery".into(),
    ];
    lines.extend((0..80).map(|i| format!("review-line-{i:02}")));
    let b = REVIEW.split_once("lines:").unwrap().0;
    write(
        nm.join("review.toon"),
        format!(
            "{b}lines: 83 total\nlog[83]{{line}}:\n  **Reviewing the diff**\n  {}\n",
            lines[1..].join("\n  ")
        ),
    );
    lines
}

impl Pty {
    pub(super) fn click(&mut self, y: usize) {
        self.key(&click(60, y + 1));
    }
    fn open_step(&mut self, step: &str) -> String {
        self.frame(&[&format!("▸ ⏸ {step}")]);
        self.click(1);
        self.frame(&[&format!("▾ ⏸ {step}")])
    }
    fn footer(&mut self, want: &str, keys: &[&str]) {
        for k in keys {
            self.key(k)
        }
        self.frame(&[want]);
    }
    fn answers(&mut self, want: &str, keys: &[&str]) {
        for k in keys {
            self.key(k)
        }
        self.drawn(|s| s.contains(want));
    }
    fn awaiting_again(&mut self, nm: &Path) {
        self.drawn(|s| !s.contains("a approve") && !s.contains("fix ›"));
        fs::remove_file(nm.join("fixing")).unwrap();
        self.frame(&["a approve"]);
    }
}
#[test]
fn test_real_attach_paints_the_gate() {
    let (r, nm) = gate_repo();
    let mut a = attach_gate(r, 120, 40);
    let s = a.seen(&[FINDING, "▸ ⏸ review"]);
    for want in [
        r"│ ⏸ review  1\.2 s +waiting │",
        r"│ ○ test +pending │",
        r"│ – lint +skipped │",
        r"│ ▸ ⏸ review +│",
        r"│ ✎ Reviewing the diff +│",
    ] {
        assert!(matches(&s, want), "{want} in {s}");
    }
    lacks(&s, &["reading internal/run/run.go"]);
    lacks(&a.raw(), &["**"]);
    has(&a.raw(), &["\x1b[1mReviewing the diff"]);
    a.key(&click(45, 2));
    a.seen(&[
        "▾ ⏸ review",
        "reading internal/run/run.go",
        "checking the delivery",
        FINDING,
    ]);
    let s = a.frame(&["checking the delivery"]);
    lacks(
        &s,
        &[
            "{",
            "\"findings\"",
            "\"risk_level\"",
            "\\\"",
            "pid=",
            "internal/run/gate_attach_unix_test.go",
        ],
    );
    has(
        &s,
        &[
            "✎ Reviewing the diff",
            "▾ Informe",
            "Review completed.",
            "warning internal/tui/gate.go:17 Keep \"gate\" visible.",
            "Riesgo: low",
            "Only the screen changes.",
            "Gate tests pass.",
            "▸ Ficheros revisados (2)",
        ],
    );
    a.click(row(&s, "▸ Ficheros revisados"));
    let s = a.frame(&["internal/run/gate_attach_unix_test.go"]);
    a.click(row(&s, "▾ Informe"));
    let s = a.frame(&["▸ Informe"]);
    lacks(&s, &["Riesgo: low", "Ficheros revisados"]);
    a.click(row(&s, "▸ Informe"));
    a.frame(&["▾ Ficheros revisados (2)"]);
    write(nm.join("fixing"), "");
    let r = re(&format!(r"│ {SPIN} review  \d+\.\d s +running │"));
    let header = re(&format!(r"│ ▾ {SPIN} review +│"));
    let s = a.drawn(|s| r.is_match(s) && header.is_match(s));
    has(&s, &[FINDING, "▾ Ficheros revisados (2)"]);
    lacks(&s, &["internal/run/run.go:"]);
    let last = a.gate_done(&nm);
    let raw = a.raw();
    let tail = raw.rsplit_once(ALT_END).unwrap().1;
    has(
        tail,
        &["\x1b[1mReviewing the diff", "checking the delivery"],
    );
    lacks(tail, &["**"]);
    has(&last, &["▾ ✓ review"]);
    assert!(matches(&last, r"│ ✓ review  1\.2 s +passed │"));
    assert!(read(nm.join("log")).starts_with(&format!("{} axi status\n", a.clone_dir().display())));
}
#[test]
fn test_real_attach_moves_the_running_gate_step_in_real_time() {
    let (mut a, nm) = fixing("");
    let r = re(&format!(r"│ ({SPIN}) review  (\d+\.\d) s +running │"));
    a.drawn(|s| r.is_match(s));
    let quiet = Held::new(nm.join("wait-status"));
    let mut frames = HashSet::new();
    a.drawn(|s| {
        let Some(cap) = r.captures(s) else {
            return false;
        };
        frames.insert(cap[1].to_string());
        frames.len() > 3 && cap[2].parse::<f64>().unwrap() >= 2.5
    });
    let mut w = quiet.writer();
    fs::remove_file(&quiet.0).unwrap();
    w.write_all(b"\n").unwrap();
    drop(w);
    a.gate_done(&nm);
}
#[test]
fn test_real_attach_shows_a_running_gate_steps_time_so_far() {
    let (mut a, nm) = fixing(
        "  active_steps[1]{step,status,active_for,round_active_for,last_activity,agent_pid,round}:\n    review,fixing,5m3s,1m2s,\"\",\"\",fix 1/3\n",
    );
    let r = re(&format!(r"│ {SPIN} review  5 min 0\d s +running │"));
    a.drawn(|s| r.is_match(s));
    a.gate_done(&nm);
}
#[test]
fn test_real_attach_reads_gate_fix_and_check_logs() {
    for (step, text, want, absent) in [
        (
            "document",
            "updating documentation...\n\nclaude started pid=7\n\nclaude exited pid=7 status=success\n\nno agent changes to commit\n\ndocument findings: 0 unresolved items",
            vec![
                "updating documentation...",
                "no agent changes to commit",
                "document findings: 0 unresolved items",
            ],
            vec!["pid="],
        ),
        (
            "fix",
            r#"codex started pid=2
Fixing **the gate**
{"summary":"Fixed the gate."}
{"findings":[{"severity":"error","file":"gate.go","description":"No position given."}]}
Fix complete
codex exited pid=2 status=success"#,
            vec![
                "✎ Fixing the gate",
                "▾ Informe",
                "Fixed the gate.",
                "error gate.go No position given.",
                "✎ Fix complete",
            ],
            vec![
                "{",
                "pid=",
                "gate.go:",
                "Ficheros revisados",
                "Comandos ejecutados",
                "Test ",
            ],
        ),
        (
            "typecheck",
            "Checking packages\n{not a report}\n{\"packages\":3}\nChecks passed",
            vec![
                "Checking packages",
                "{not a report}",
                "{\"packages\":3}",
                "Checks passed",
            ],
            vec!["✎", "Informe"],
        ),
    ] {
        let (mut a, nm) = step_attach(step, &log(REVIEW.split_once("lines:").unwrap().0, text), 40);
        let s = a.open_step(step);
        has(&s, &want);
        lacks(&s, &absent);
        if step == "document" {
            for pair in want.windows(2) {
                has(s.lines().nth(row(&s, pair[0]) + 1).unwrap(), &[pair[1]]);
            }
        }
        a.gate_done(&nm);
    }
}
#[test]
fn test_real_attach_keeps_gate_finding_paths() {
    let paths = [
        (
            "pkg/__init__.py",
            17,
            "warning pkg/__init__.py:17 Keep path literal.",
        ),
        (
            r"pkg/[a]*(b)`~\c!.go",
            0,
            r"warning pkg/[a]*(b)`~\c!.go Keep path literal.",
        ),
        (
            "pkg/a|b &copy; <c>.go",
            5,
            "warning pkg/a|b &copy; <c>.go:5 Keep path literal.",
        ),
    ];
    for step in ["review", "fix"] {
        let findings=paths.map(|(file,n,_)|json!({"severity":"warning","file":file,"line":n,"description":"Keep **path** literal."}));
        let body =
            json!({"findings":findings,"reviewed_paths":paths.map(|(file,_,_)|file)}).to_string();
        let (mut a, nm) = step_attach(step, &log("", &body), 40);
        let s = a.open_step(step);
        has(&s, &paths.map(|p| p.2));
        a.click(row(&s, "▸ Ficheros revisados"));
        let s = a.frame(&["▾ Ficheros revisados (3)"]);
        for (file, _, _) in paths {
            has(&s, &[&format!("      {file}")]);
        }
        a.gate_done(&nm);
    }
}
#[test]
fn test_real_attach_folds_gate_reports() {
    let report = r#"{"summary":"Report completed.","findings":[{"severity":"warning","file":"gate.go","line":17,"description":"Keep the gate visible."}],"risk_level":"low","reviewed_paths":["reviewed.go"]}"#;
    let hidden = |s: &str| {
        lacks(
            s,
            &[
                "Report completed.",
                "warning gate.go:17",
                "Keep the gate visible.",
                "Riesgo: low",
                "Ficheros revisados",
                "reviewed.go",
                "pid=",
                "{",
            ],
        )
    };
    for step in ["review", "fix"] {
        let fixture = format!(
            "step: {step}\nlines: 3 total\nlog[3]{{line}}:\n  codex started pid=1\n  {}\n  codex exited pid=1 status=success\n",
            json!(report)
        );
        let (mut a, nm) = step_attach(step, &fixture, 40);
        let folded = format!("▸ ⏸ {step}");
        let s = a.frame(&[&folded]);
        assert_eq!(s.matches("Informe").count(), 1);
        hidden(&s);
        let s = a.open_step(step);
        has(
            &s,
            &[
                "▾ Informe",
                "Report completed.",
                "warning gate.go:17 Keep the gate visible.",
                "Riesgo: low",
                "▸ Ficheros revisados (1)",
            ],
        );
        a.click(row(&s, "▸ Ficheros revisados"));
        a.frame(&["reviewed.go"]);
        a.click(1);
        hidden(&a.frame(&[&folded]));
        a.click(1);
        let s = a.frame(&["reviewed.go"]);
        a.click(row(&s, "▾ Informe"));
        hidden(&a.frame(&["▸ Informe"]));
        a.click(1);
        let s = a.open_step(step);
        has(&s, &["▸ Informe"]);
        hidden(&s);
        a.click(row(&s, "▸ Informe"));
        a.frame(&["reviewed.go"]);
        a.gate_done(&nm);
    }
}
#[test]
fn test_real_attach_scrolls_the_full_gate_log() {
    let (r, nm) = gate_repo();
    let mut rows = vec!["▾ ⏸ review".into()];
    rows.extend(long_log(&nm));
    rows.push(FINDING.into());
    let mut a = attach_gate(r, 120, 12);
    let s = a.seen(&["▸ ⏸ review", "Reviewing the diff"]);
    lacks(&s, &["review-line-"]);
    lacks(&a.raw(), &["**"]);
    has(&a.raw(), &["\x1b[1mReviewing the diff"]);
    let index = a.raw().len();
    a.key(&click(45, 2));
    let page = |a: &mut Live, top: usize| {
        a.sees(|s| rows[top..top + 7].iter().all(|w| s.contains(w)));
    };
    let mut top = rows.len() - 7;
    page(&mut a, top);
    a.key("\t\x1b[H");
    has(&a.seen(&["– Issue"]), &["review-line-79"]);
    a.key("\t");
    while top > 0 {
        top = top.saturating_sub(6);
        a.key("\x1b[5~");
        page(&mut a, top);
    }
    let raw = a.raw();
    lacks(&raw[index..], &["**"]);
    has(&raw[index..], &["\x1b[1mReviewing the diff"]);
    a.key("\x1b[F");
    a.seen(&["review-line-79"]);
    a.key("\t\x1b[F");
    a.seen(&["⏸ review  1.2 s"]);
    a.gate_done(&nm);
}
#[test]
fn test_real_attach_keeps_gate_log_position() {
    for step in ["review", "fix"] {
        let mut header = "findings[12]{id,severity,file,action,description}:\n".to_owned();
        for i in 0..12 {
            header += &format!("  finding-{i:02},warning,gate.go,auto-fix,Finding {i:02}\n");
        }
        let log = log(
            &header,
            "Before report\n{\"summary\":\"First report.\"}\nAfter first report\nContinuation after first report\n{\"summary\":\"Second report.\"}\nAfter second report\nContinuation after second report",
        );
        let (mut a, nm) = step_attach(step, &log, 12);
        // The initial frame also says "waiting", before the gate has focus.
        a.frame(&["waiting", "finding-11"]);
        let top = |s: &str| {
            s.lines()
                .nth(1)
                .unwrap()
                .chars()
                .skip(42)
                .collect::<String>()
        };
        a.key("\x1b[H");
        a.drawn(|s| top(s).contains(&format!("▸ ⏸ {step}")));
        a.click(1);
        a.drawn(|s| top(s).contains(&format!("▾ ⏸ {step}")));
        for (i, (n, text)) in [
            (1, "✎ Before report"),
            (4, "✎ After first report"),
            (5, "Continuation after first report"),
            (8, "✎ After second report"),
            (10, "finding-00"),
            (11, "finding-01"),
        ]
        .into_iter()
        .enumerate()
        {
            a.key(&format!("\x1b[H{}", "\x1b[B".repeat(n)));
            a.drawn(|s| top(s).contains(text));
            let state = if i % 2 == 0 {
                write(nm.join("fixing"), "");
                "running"
            } else {
                fs::remove_file(nm.join("fixing")).unwrap();
                "waiting"
            };
            let updated = re(&format!(r"{step}  \d+\.\d s +{state}"));
            let s = a.drawn(|s| updated.is_match(s));
            has(&top(&s), &[text]);
        }
        a.gate_done(&nm);
    }
}
#[test]
fn test_real_attach_shows_gate_findings_without_log_lines() {
    let fixture = format!(
        "{}lines: 0 total\nlog[0]{{line}}:\n",
        REVIEW.split_once("lines:").unwrap().0
    );
    let (mut a, nm) = step_attach("review", &fixture, 40);
    a.seen(&["▸ ⏸ review", FINDING]);
    a.key(&click(45, 2));
    a.seen(&["▾ ⏸ review"]);
    a.gate_done(&nm);
}
#[test]
fn test_real_attach_without_a_gate_quits_at_the_end() {
    let (r, nm) = gate_repo();
    write(nm.join("none"), "");
    let mut a = attach_gate(r, 120, 40);
    a.exit(0);
    has(&read(nm.join("log")), &[" axi status\n"]);
}

fn set_findings(nm: &Path, table: &str) {
    let path = nm.join("review.toon");
    let doc = read(&path);
    let (prefix, rest) = doc.split_once("findings[").unwrap();
    let (_, lines) = rest.split_once("lines:").unwrap();
    write(path, format!("{prefix}{table}lines:{lines}"));
}
#[test]
fn test_real_attach_footer_answers_the_gate() {
    let (r, nm) = gate_repo();
    let findings = r#"  delivery,error,internal/run/run.go,auto-fix,"Delivery drops the \"gate\", verdict and all."
  gate,warning,internal/tui/gate.go,auto-fix,"The footer lacks the gate's keys."
"#;
    set_findings(
        &nm,
        &format!("findings[2]{{id,severity,file,action,description}}:\n{findings}"),
    );
    let mut a = attach_gate(r, 200, 40);
    a.drawn(|s| s.contains("x abort") && !s.contains("a approve"));
    a.frame(&[
        "delivery error internal/run/run.go",
        "gate warning internal/tui/gate.go",
        "a approve",
    ]);
    a.click(1);
    a.frame(&["▾ ⏸ review"]);
    a.answers("{axi}{respond}{--action}{approve} ", &["a"]);
    a.awaiting_again(&nm);
    a.answers(
        "{axi}{respond}{--action}{fix}{--findings}{delivery,gate} ",
        &["f", "\r", "\r"],
    );
    a.awaiting_again(&nm);
    a.answers("{axi}{respond}{--action}{skip} ", &["s"]);
    a.awaiting_again(&nm);
    a.footer("fix › █", &["\r"]);
    a.footer("fix › oops█", &["oops"]);
    a.footer("a approve", &["\x1b"]);
    a.footer("enter fix with a line", &["f"]);
    a.footer("fix › █", &["\r"]);
    a.footer("fix › keep it shorx█", &["keep it", " ", "shorx"]);
    a.footer("fix › keep it short█", &["\x7f", "t"]);
    a.answers(
        "{--findings}{delivery,gate}{--instructions}{keep it short} ",
        &["\r"],
    );
    a.awaiting_again(&nm);
    a.footer(
        "fix › gate: only the footer█",
        &["\r", "gate: only the footer"],
    );
    a.answers(
        "{--findings}{gate}{--ignore}{delivery}{--instructions}{only the footer} ",
        &["\r"],
    );
    a.awaiting_again(&nm);
    let long = "keep 界é ".repeat(20) + "visible tail";
    a.resize(80, 40);
    a.footer("visible tail█", &["f", "\r", &long]);
    let s = a.screen();
    let line = s.trim_end_matches('\n').lines().last().unwrap();
    has(line, &["fix › "]);
    assert!(line.width() <= 80, "{line}");
    lacks(line, &[&long]);
    a.key("\r");
    a.awaiting_again(&nm);
    a.resize(200, 40);
    set_findings(
        &nm,
        &format!(
            "findings[4]{{id,severity,file,action,description}}:\n  question-q1,warning,,ask,\"Keep the old name?\"\n  question-q2,warning,,ask,\"Keep the old layout?\"\n{findings}"
        ),
    );
    a.frame(&["question-q1", "enter answer"]);
    a.footer("answer › rejected█", &["\r", "rejected"]);
    a.answers("Answer refused", &["\r"]);
    a.footer("answer › keep it█", &["\r", "keep it"]);
    a.answers(
        "{axi}{answer}{--question}{question-q1}{--answer}{keep it} ",
        &["\r"],
    );
    a.footer("y abort the gate", &["x"]);
    a.footer("enter answer", &["n"]);
    a.keep_layout();
    a.footer("y abort the gate", &["x"]);
    a.key("y");
    a.closes();
    let log = read(nm.join("log"));
    let clone = a.clone_dir();
    assert_eq!(log.matches(" axi respond ").count(), 6, "{log}");
    for key in [
        "--question question-q1 --answer keep it\n",
        "--question question-q2 --answer keep layout\n",
    ] {
        assert_eq!(log.matches(key).count(), 1, "{log}");
    }
    has(
        &log,
        &[
            &format!("--instructions {long}\n"),
            &format!("{} axi respond --action approve\n", clone.display()),
            &format!("{} axi abort\n", clone.display()),
        ],
    );
}
#[test]
fn test_real_attach_footer_keeps_navigation() {
    for mode in ["abort", "text"] {
        let (r, nm) = gate_repo();
        long_log(&nm);
        let mut a = attach_gate(r, 120, 12);
        a.footer("a approve", &[]);
        a.key(&click(45, 2));
        a.footer("review-line-79", &[]);
        let confirm = |a: &mut Live| {
            if mode == "abort" {
                a.footer("y abort the gate", &["x"]);
            }
        };
        confirm(&mut a);
        if mode == "text" {
            a.footer("fix › thq█", &["\r", "thq"]);
        }
        a.key("\t\x1b[H");
        has(&a.frame(&["– Issue"]), &["review-line-79"]);
        a.key("\t");
        confirm(&mut a);
        a.key("\x1b[A");
        a.drawn(|s| !s.contains("delivery error") && s.contains("review-line-79"));
        confirm(&mut a);
        a.key("\x1b[B");
        a.footer("delivery error", &[]);
        confirm(&mut a);
        if mode == "abort" {
            a.key("q");
        } else {
            a.footer("fix › thq█", &[]);
            a.key("\x03");
        }
        a.exit(0);
        lacks(&read(nm.join("log")), &[" axi abort", " axi respond"]);
    }
}
#[test]
fn test_a_key_sent_with_a_resize_is_read() {
    let (r, _nm) = gate_repo();
    let mut a = attach_gate(r, 200, 40);
    a.frame(&["a approve"]);
    for i in 0..150u64 {
        a.resize(if i % 2 == 0 { 120 } else { 200 }, 40);
        // Spread the key over the moment the signal arrives.
        let t = Instant::now();
        while t.elapsed() < Duration::from_micros(i % 50 * 4) {}
        a.key("x");
        let t = Instant::now();
        while !a.screen().contains("y abort the gate") {
            a.read_for(Duration::from_millis(50));
            assert!(
                t.elapsed() < Duration::from_secs(30),
                "key lost at round {i}"
            );
        }
        a.footer("a approve", &["n"]);
    }
}
#[test]
fn test_real_attach_footer_answers_status_questions() {
    let (r, nm) = gate_repo();
    write(
        nm.join("status.toon"),
        "gate:
  step: review
  findings[3]{id,severity,file,action,description}:
    delivery,error,internal/run/run.go,auto-fix,Status copy
    question-q1,warning,,ask,Keep the old name?
    question-q2,warning,,ask,Keep the old layout?
",
    );
    let mut a = attach_gate(r, 200, 40);
    let s = a.frame(&["question-q1", "question-q2", "enter answer"]);
    assert_eq!(s.matches("delivery error internal/run/run.go").count(), 1);
    lacks(&s, &["Status copy"]);
    a.click(1);
    a.frame(&["▾ ⏸ review"]);
    a.footer("answer › keep name█", &["\r", "keep name"]);
    a.answers(
        "{axi}{answer}{--question}{question-q1}{--answer}{keep name} ",
        &["\r"],
    );
    a.keep_layout();
    a.key("q");
    a.exit(0);
}

// vt100 0.15 ignores DEC mode 7. Track it from the actual output and
// pin overflowing characters to the right edge while wrapping is disabled.
struct Grid {
    parser: vt100::Parser,
    wrap: bool,
    cols: u16,
}
impl Grid {
    fn process(&mut self, raw: &str) {
        for token in re(r"(?s)\x1b\[[0-?]*[ -/]*[@-~]|.").find_iter(raw) {
            let c = token.as_str();
            match c {
                "\x1b[?7l" => self.wrap = false,
                "\x1b[?7h" => self.wrap = true,
                _ if !self.wrap && !c.starts_with('\x1b') => {
                    let width = c.width() as u16;
                    if width > 0 && self.parser.screen().cursor_position().1 + width > self.cols {
                        self.parser
                            .process(format!("\x1b[{}G", self.cols - width + 1).as_bytes());
                    }
                }
                _ => (),
            }
            self.parser.process(c.as_bytes());
        }
    }
    fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }
}
fn one_key_line(a: &Live, key: &str) -> Grid {
    let mut grid = Grid {
        parser: vt100::Parser::new(a.rows, a.cols, 0),
        wrap: true,
        cols: a.cols,
    };
    grid.process(&a.raw());
    let text = grid.screen().rows(0, a.cols).collect::<Vec<_>>().join("\n");
    assert_eq!(
        text.lines()
            .filter(|line| line.contains("q detach") || line.contains("q close"))
            .count(),
        1,
        "{text}"
    );
    has(&text, &[key]);
    grid
}
#[test]
fn test_real_attach_shows_one_key_line() {
    let wide = "👩‍💻".repeat(20);
    for (cols, rows) in [(60, 40), (120, 40), (60, 24), (120, 24)] {
        let (r, nm) = gate_repo();
        let mut a = Live::with(r, cols, rows);
        a.until("q detach");
        a.send_all([
            json!({"step":"agent","state":"started"}),
            json!({"step":"agent","says":wide}),
        ]);
        a.until("show thinking");
        a.send(json!({"step":"agent","says":"working\n".repeat(45)+"Agent is working"}));
        a.until("Agent is working");
        a.key("t");
        a.until("hide tool use");
        one_key_line(&a, "q detach");
        a.send(json!({"step":"agent","state":"passed"}));
        write(
            nm.join("review.toon"),
            format!(
                "findings[0]{{id,severity,file,action,description}}:\nlines: 1 total\nlog[1]{{line}}:\n  {wide}\n"
            ),
        );
        a.delivered();
        a.frame(&[&wide, "q close"]);
        one_key_line(&a, "q close");
        a.gate_done(&nm);
        one_key_line(&a, "q close");
        let mut grid = one_key_line(&a, "q close");
        grid.process(&format!("\x1b[H{}wrap", " ".repeat(cols.into())));
        assert_eq!(grid.screen().cell(1, 0).unwrap().contents(), "w");
    }
}

fn pipeline(s: &str, delivery: bool) {
    if !delivery {
        assert!(
            !matches(
                s,
                r"(?m)^│ \S+ (intent|rebase|review|test|document|lint|push|pr|ci)\b"
            ),
            "{s}"
        );
        return;
    }
    let rows = re(r"(?m)^│ ○ (intent|rebase|review|test|document|lint|push|pr|ci) +pending │");
    let found = rows
        .captures_iter(s)
        .map(|m| m[1].to_string())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        found, "intent rebase review test document lint push pr ci",
        "{s}"
    );
    let delivery = re(r"(?m)^│ \S+ Delivery\b").find(s).unwrap();
    assert!(delivery.start() <= s.find("○ intent").unwrap(), "{s}");
}
#[test]
fn test_real_screen_shows_the_whole_pipeline_from_the_start() {
    let (r, nm) = gate_repo();
    write(nm.join("none"), "");
    let holds = ["status", "logs"].map(|cmd| (cmd, Held::new(nm.join(format!("wait-{cmd}")))));
    write(r.top.join(".atm.yaml"), delivery("echo delivered"));
    r.git(&["add", ".atm.yaml"]);
    r.git(&["commit", "-qm", "Configure delivery"]);
    write(
        r.top.join(".atm/runs.jsonl"),
        format!(
            "{}\n",
            json!({"run":"live-run","base_sha":r.git(&["rev-parse","HEAD"])})
        ),
    );
    let mut a = Live::with(r, 120, 50);
    pipeline(&a.seen(&["○ Delivery", "q detach"]), true);
    a.send_all([
        json!({"step":"agent","state":"started"}),
        json!({"step":"agent","says":"working-before-delivery"}),
    ]);
    pipeline(&a.seen(&["working-before-delivery"]), true);
    assert!(!nm.join("log").try_exists().unwrap());
    fs::remove_file(nm.join("none")).unwrap();
    a.send(json!({"step":"agent","state":"passed"}));
    a.delivered();
    for (cmd, hold) in holds {
        wait_for(|| {
            a.read_for(Duration::from_millis(5));
            fs::read_to_string(nm.join("log"))
                .unwrap_or_default()
                .contains(&format!(" axi {cmd}"))
        });
        pipeline(&a.frame(&["q close"]), true);
        hold.free();
        fs::remove_file(&hold.0).unwrap();
    }
    let gate = a.sees(|s| {
        matches(s, r"(?m)^│ ⏸ review  1\.2 s +waiting │")
            && s.contains("– lint")
            && !s.contains("○ ci")
    });
    assert_eq!(
        re(r"(?m)^│ \S+ review\b[^│\n]*│").find_iter(&gate).count(),
        1
    );
    lacks(&gate, &["○ intent", "○ ci"]);
    let last = a.gate_done(&nm);
    for s in [&gate, &last] {
        for pattern in [r"(?m)^│ ○ test +pending │", r"(?m)^│ – lint +skipped │"] {
            assert!(matches(s, pattern), "{s}");
        }
    }
    for pattern in [r"(?m)^│ ✓ Delivery\b", r"(?m)^│ ✓ review  1\.2 s +passed │"] {
        assert!(matches(&last, pattern), "{last}");
    }
    let mut a = Live::new(120, 50);
    a.send_all([
        json!({"step":"agent","state":"started"}),
        json!({"step":"agent","says":"working-without-delivery"}),
    ]);
    pipeline(&a.seen(&["working-without-delivery"]), false);
    a.end();
}
#[test]
fn test_real_screen_uses_run_delivery_config() {
    for (base, working) in [("echo delivered", ""), ("", "echo delivered")] {
        let mut r = Repo::new(ORIGIN, &delivery(base));
        let barrier = Barrier::new(&mut r);
        let mut server = r.serve();
        write(r.top.join(".atm.yaml"), delivery(working));
        let label = stdout(&r.run(&["run", &r.issue(ISSUE)], 0));
        barrier.wait();
        r.git(&["add", ".atm.yaml"]);
        r.git(&["commit", "-qm", "Change delivery after launch"]);
        let mut a = terminal(&r, 120, 50, &["attach"]);
        for frame in [a.seen(&["q detach"]), a.seen(&["╭─ Agent"])] {
            pipeline(&frame, !base.is_empty());
        }
        a.key("q");
        a.exit(0);
        barrier.free();
        r.run(&["attach", label.trim()], 0);
        fs::remove_file(r.top.join(".atm/atm.sock")).unwrap();
        server.wait().unwrap();
    }
}
#[test]
fn test_real_run_keeps_its_screen_while_delivery_holds_the_gate() {
    let (_r, nm, mut sc) = gate_run(
        r#"printf "run: running\n  review: running\n"; until [ -f "$FAKE_NM/done" ]; do sleep 0.1; done; printf "run: completed\n""#,
    );
    sc.sees(|s| matches(s, r"Delivery  \d+\.\d s +running") && s.contains("⏸ review"));
    lacks(&sc.raw(), &[ALT_END]);
    write(nm.join("done"), "");
    sc.shown("✓ passed");
    sc.exit(0);
    has(&sc.plain(), &["✓ Delivery"]);
    lacks(&sc.plain(), &["run: running"]);
    assert_eq!(sc.raw().matches(ALT_END).count(), 1);
}
#[test]
fn test_run_process_ends_when_the_run_ends() {
    let (_r, nm, mut sc) = gate_run("echo delivered");
    sc.seen(&["✓ passed", "⏸ review"]);
    let start = Instant::now();
    write(nm.join("done"), "");
    assert!(
        sc.wait(Duration::from_secs(5).saturating_sub(start.elapsed()))
            .success()
    );
    let last = sc.left();
    has(&last, &["✓ passed"]);
    assert!(matches(&last, r"│ ✓ \S+  1\.2 s +passed │"), "{last}");
}

impl Pty {
    fn keep_layout(&mut self) {
        self.footer("answer › keep layout█", &["\r", "keep layout"]);
        self.answers(
            "{axi}{answer}{--question}{question-q2}{--answer}{keep layout} ",
            &["\r"],
        );
        self.drawn(|s| !s.contains("enter answer") && !s.contains("a approve"));
    }
}
