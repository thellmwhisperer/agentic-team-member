use super::*;
use unicode_width::UnicodeWidthChar;
fn seed(r: &mut Repo, work: &str) {
    r.set("ATM_TEST_OUT", r.tmp.join("delivered"));
    r.set(
        "FAKE_AGENT_WORK",
        format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}{work}"),
    );
}
fn pony(r: &mut Repo, work: &str, paths: &[&str]) {
    r.set("FAKE_PONYTAIL_WORK", work);
    r.set("FAKE_PONYTAIL_REPORT", dependent(paths));
}
fn old_file() -> Repo {
    let mut r = Repo::atm();
    write(r.top.join("old.txt"), "old\n");
    r.git(&["add", "old.txt"]);
    r.git(&["commit", "-q", "--amend", "--no-edit"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.set(
        "FAKE_AGENT_WORK",
        format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}; rm old.txt"),
    );
    r
}
fn restored(r: &Repo, label: &str, n: usize) {
    let mut rows = 0;
    for e in follow_frames(r, label) {
        if !e["check"]
            .as_str()
            .is_some_and(|v| v.starts_with("put back "))
        {
            continue;
        }
        rows += 1;
        assert_eq!(e["step"], "ponytail");
        assert_eq!(e["state"], "passed");
        assert_eq!(e["check"], format!("put back {n} files"));
        assert!(e.get("files").is_none());
    }
    assert_eq!(rows, usize::from(n > 0));
}
fn rejected(r: &Repo, label: &str, path: &str, kept: bool) {
    let n = node(&r.report(label), "ponytail");
    let files = n["rejected_files"].as_array().unwrap();
    assert_eq!(n["kept"], kept);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], path);
}
#[test]
fn test_real_screen_shows_slop_detector_phases() {
    let mut r = old_file();
    pony(
        &mut r,
        "echo fixed > a.txt; echo old > old.txt",
        &["a.txt", "old.txt"],
    );
    let mut p = real_screen(&r);
    for w in [
        "✓ agent reading",
        "✓ 2 findings",
        "✓ judged",
        "1 kept",
        "✓ checks",
        "run 1",
        "✓ commit",
        "1 kept · 1 rejected: adds code",
        "run 1 ok",
        "ponytail: 1 cuts",
        "kept · a.txt",
        "cut a.txt",
        "rejected: adds code · old.txt",
        "cut old.txt",
        "✓ put back 1 files",
    ] {
        p.shown(w);
    }
    assert!(matches(&p.plain(), r"agent reading the diff +[0-9.]+ s"));
    p.exit(0);
    let label = single_run(&r, "passed");
    restored(&r, &label, 1);
    rejected(&r, &label, "old.txt", true);
}
#[test]
fn test_real_screen_preserves_specific_slop_rejection() {
    let mut r = old_file();
    pony(
        &mut r,
        "printf 'fixed\\nchanged\\nmore\\n' > a.txt; echo old > old.txt",
        &["old.txt", "a.txt"],
    );
    let mut p = real_screen(&r);
    for w in [
        "✓ judged",
        "0 kept · 2 rejected: adds code",
        "rejected: adds code · old.txt",
        "rejected: does not shorten",
        "cut a.txt",
        "cut old.txt",
    ] {
        p.shown(w);
    }
    p.exit(0);
    let label = single_run(&r, "");
    let events = follow_frames(&r, &label);
    let v = events
        .iter()
        .rev()
        .find(|e| e["step"] == "ponytail" && e["state"] == "passed")
        .unwrap()["verdicts"]
        .as_array()
        .unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0]["Verdict"], "rejected: adds code");
    assert!(
        v[1]["Verdict"]
            .as_str()
            .unwrap()
            .starts_with("rejected: does not shorten the diff:")
    );
}
#[test]
fn test_real_screen_shows_full_slop_restoration() {
    let b = "; printf 'keep\\nextra\\n' > b.txt";
    let both = "echo fixed > a.txt; echo keep > b.txt";
    for (extra, work, lint, files, check) in [
        (
            "",
            "echo fixed > a.txt",
            "grep -q extra a.txt || { echo failed; exit 1; }",
            vec!["a.txt"],
            "run 1 failed",
        ),
        (
            b,
            "echo keep > b.txt",
            "grep -q extra b.txt || { echo b.txt; exit 1; }",
            vec!["b.txt"],
            "run 1 failed: b.txt",
        ),
        (
            b,
            both,
            "{ grep -q extra a.txt && grep -q extra b.txt; } || { echo a.txt b.txt; exit 1; }",
            vec!["a.txt", "b.txt"],
            "run 1 failed: a.txt, b.txt",
        ),
        (
            b,
            both,
            "grep -q extra b.txt || { echo b.txt; exit 1; }; grep -q extra a.txt || { echo a.txt; exit 1; }",
            vec!["a.txt", "b.txt"],
            "run 2 failed: a.txt",
        ),
        (
            b,
            both,
            "{ grep -q extra a.txt && grep -q extra b.txt; } || { echo failed; exit 1; }",
            vec!["a.txt", "b.txt"],
            "run 3 failed",
        ),
        (
            b,
            both,
            "grep -q extra b.txt || { echo b.txt; exit 1; }; grep -q extra a.txt || { echo failed; exit 1; }",
            vec!["a.txt", "b.txt"],
            "run 2 failed",
        ),
    ] {
        let yaml = cfg(
            &delivery(
                r#"cat a.txt > "$ATM_TEST_OUT"; if test -f b.txt; then cat b.txt >> "$ATM_TEST_OUT"; fi"#,
            ),
            "lint",
            lint,
        );
        let mut r = Repo::new(OWNER, &yaml);
        seed(&mut r, extra);
        pony(&mut r, work, &files);
        let mut p = real_screen(&r);
        p.shown(check);
        if files == ["b.txt"] {
            p.shown("run 1 failed: b.txt");
        }
        p.shown(&format!("✓ put back {} files", files.len()));
        for path in &files {
            p.shown(&format!("discarded: checks failed · {path}"));
        }
        p.exit(0);
        let original = if extra.is_empty() {
            "fixed\nextra\nmore\n"
        } else {
            "fixed\nextra\nmore\nkeep\nextra\n"
        };
        assert_eq!(read(r.tmp.join("delivered")), original);
        let label = single_run(&r, "");
        restored(&r, &label, files.len());
        let n = node(&r.report(&label), "ponytail");
        assert_eq!(n["kept"], false);
        let mut paths = HashSet::new();
        for f in n["rejected_files"].as_array().unwrap() {
            assert!(paths.insert(f["path"].as_str().unwrap()));
            assert!(!f["reason"].as_str().unwrap().is_empty());
        }
        assert_eq!(paths, files.into_iter().collect());
    }
}
fn flattened(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn final_boxes(r: &Repo) -> (String, String) {
    let mut p = real_screen(r);
    p.run_done();
    let s = p.plain();
    let view = &s[s.rfind("╭─ ATM").unwrap()..];
    let mut left = vec![];
    let mut right = vec![];
    for line in view.lines() {
        let cells = line.split('│').collect::<Vec<_>>();
        if cells.len() >= 3 {
            left.push(cells[1]);
        }
        if cells.len() == 5 {
            right.push(cells[3]);
        }
    }
    (left.join("\n"), right.join("\n"))
}
#[test]
fn test_real_screen_shows_complete_slop_references() {
    let path = "internal/run/ponytail.go";
    let restore = format!("echo keep > {path}");
    let fails = format!("grep -q extra {path} || {{ echo failed; exit 1; }}");
    let discarded = "discarded: checks failed";
    for (mut work, lint, verdict, pair) in [
        (
            format!("printf 'changed\\nextra\\n' > {path}"),
            String::new(),
            "rejected: does not shorten the diff: 4 net added lines, 4 before",
            false,
        ),
        (restore.clone(), fails.clone(), discarded, false),
        (
            restore.clone(),
            format!("grep -q extra {path} || {{ echo {path}; exit 1; }}"),
            discarded,
            true,
        ),
        (restore, fails, discarded, true),
    ] {
        let mut files = vec![path];
        if pair {
            work += "; echo fixed > a.txt";
            files.push("a.txt");
        }
        let yaml = cfg(
            &delivery(&format!("cat {path} > \"$ATM_TEST_OUT\"")),
            "lint",
            &lint,
        );
        let mut r = Repo::new(OWNER, &yaml);
        seed(
            &mut r,
            &format!("; mkdir -p internal/run; printf 'keep\\nextra\\n' > {path}"),
        );
        pony(&mut r, &work, &files);
        let (left, right) = final_boxes(&r);
        has(
            &flattened(&right),
            &[&format!("W {verdict} · {path} cut {path}")],
        );
        has(&left, &["✓ put back 1 files"]);
        assert_eq!(left.matches("put back ").count(), 1);
        let label = single_run(&r, "passed");
        restored(&r, &label, 1);
        rejected(&r, &label, path, pair);
        assert_eq!(read(r.tmp.join("delivered")), "keep\nextra\n");
    }
}
#[test]
fn test_real_ponytail_restoration_is_one_row() {
    for count in [1000, 0] {
        let mut r = Repo::new(
            OWNER,
            &delivery(
                r#"for f in .tmp/go-build/*; do
test "$(cat "$f")" = before || exit 1; done; test "$(ls .tmp/go-build | wc -l)" -eq 1001"#,
            ),
        );
        r.set(
            "FAKE_AGENT_WORK",
            format!(
                r#"{FIX_WORK}; mkdir -p .tmp/go-build;
for n in $(seq -f '%04g' 1 1001); do printf before > .tmp/go-build/"$n"; done"#
            ),
        );
        r.set("FAKE_PONYTAIL_WORK",format!(r#"for n in $(seq -f '%04g' 1 1 {count}); do printf changed > .tmp/go-build/"$n"; done"#));
        r.set(
            "FAKE_PONYTAIL_REPORT",
            r#"{"findings": [], "summary": "No findings."}"#,
        );
        r.run(&["run", "--follow", &r.issue(ISSUE)], 0);
        let label = single_run(&r, "passed");
        let mut p = terminal(&r, 60, 50, &["attach", &label]);
        p.shown("q close");
        p.key("q");
        p.exit(0);
        let s = p.plain();
        let left = s[s.rfind("╭─ ATM").unwrap()..].split('╰').next().unwrap();
        let want = format!("✓ put back {count} files");
        assert_eq!(left.matches("put back ").count(), usize::from(count > 0));
        lacks(left, &[".tmp/go-build/"]);
        let mut steps = vec![
            "✓ Issue",
            "✓ Clone",
            "✓ Contract",
            "✓ Agent",
            "✓ Checks",
            "✓ Slop detector",
        ];
        if count > 0 {
            steps.push(&want);
        }
        steps.push("✓ Delivery");
        let mut prev = None;
        for step in steps {
            let i = left
                .find(step)
                .unwrap_or_else(|| panic!("{step} in {left}"));
            assert!(prev.is_none_or(|j| i > j));
            prev = Some(i);
        }
        let n = node(&r.report(&label), "ponytail");
        assert_eq!(n["kept"], false);
        let paths = n["rejected_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                assert_eq!(f["reason"], n["reason"]);
                f["path"].as_str().unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            (1..=count)
                .map(|i| format!(".tmp/go-build/{i:04}"))
                .collect::<Vec<_>>()
        );
        restored(&r, &label, count);
    }
}

fn cut(s: &str, start: usize, end: usize) -> String {
    s.lines()
        .map(|line| {
            let mut col = 0;
            line.chars()
                .filter(|c| {
                    let pos = col;
                    col += c.width().unwrap_or(0);
                    pos >= start && col <= end
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[test]
fn test_real_screen_keeps_every_slop_check_attempt() {
    for named in [true, false] {
        let dir = Signals::new();
        let hold = dir.hold("delivery");
        let failure = if named { "b.txt" } else { "failed" };
        let lint = format!("! grep -q broken b.txt || {{ sleep 0.1; echo {failure}; exit 1; }}");
        let mut r = Repo::new(ORIGIN, &cfg(&delivery(&hold.cat()), "lint", &lint));
        r.set("FAKE_AGENT_WORK",format!("printf 'fixed\\nextra\\nmore\\n' > a.txt{FIX_TEST}; printf 'good\\nextra\\n' > b.txt"));
        pony(
            &mut r,
            "echo fixed > a.txt; echo broken > b.txt",
            &["a.txt", "b.txt"],
        );
        let mut a = real_screen(&r);
        a.frame(&["command", "running"]);
        a.key("\x1b[H");
        let mut s = a.frame(&["✓ Issue"]);
        let attempts = if named { 2 } else { 4 };
        let mut seen = HashSet::new();
        for _ in 0..40 {
            let panel = cut(&s, 2, 36);
            let flat = flattened(&panel);
            for i in 1..=attempts {
                // Without the cuts, the second round of a failure that names no file passes.
                let (state, note) = if i == attempts || !named && i == 2 {
                    ("passed", format!("run {i} ok"))
                } else if named {
                    ("failed", format!("run {i} failed: b.txt"))
                } else {
                    ("failed", format!("run {i} failed"))
                };
                let p = re(&format!(
                    "checks run {i} ([0-9.]+) s {state} {}",
                    regex::escape(&note)
                ));
                if let Some(m) = p.captures(&flat) {
                    let secs = m[1].parse::<f64>().unwrap();
                    assert!(state == "passed" || secs >= 0.1, "{flat}");
                    seen.insert(i);
                }
            }
            if seen.len() == attempts {
                break;
            }
            a.key("\x1b[B");
            s = a.drawn(|s| cut(s, 2, 36) != panel);
        }
        assert_eq!(seen.len(), attempts, "{seen:?}\n{s}");
        hold.free();
        a.exit(0);
    }
}
fn inspect(s: &str, cols: u16, paths: &[String], seen: &mut HashSet<String>) -> String {
    assert!(s.starts_with("╭─ ATM"), "{s}");
    has(s, &["q detach", "╭─ Log"]);
    let view = if cols == 100 {
        cut(s, 40, 100)
    } else {
        s.to_owned()
    };
    let panel = view[view.find("╭─ Findings").unwrap()..]
        .split('╰')
        .next()
        .unwrap();
    let flat = flattened(&panel.replace('│', " "));
    for path in paths {
        let want = format!(
            "W rejected: does not shorten the diff: 12 net added lines, 12 before · {path} cut {path}"
        );
        if flat.contains(&want) {
            seen.insert(path.clone());
        }
    }
    panel.to_owned()
}
#[test]
fn test_real_screen_scrolls_every_slop_finding() {
    for cols in [100, 80] {
        let dir = Signals::new();
        let hold = dir.hold("delivery");
        let mut r = Repo::new(ORIGIN, &delivery(&hold.cat()));
        let mut work = format!("{FIX_WORK}; mkdir -p internal/run");
        let mut after = "true".to_owned();
        let mut paths = vec![];
        for i in 1..=6 {
            let path = format!("internal/run/file{i}.go");
            work += &format!("; printf 'before\\nextra\\n' > {path}");
            after += &format!("; printf 'after\\nextra\\n' > {path}");
            paths.push(path);
        }
        r.set("FAKE_AGENT_WORK", work);
        pony(
            &mut r,
            &after,
            &paths.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let mut a = terminal(&r, cols, 24, &["run", &r.issue(ISSUE)]);
        a.frame(&["Findings - W 6", "Log"]);
        a.key("\t");
        let s = a.frame(&["Findings - W 6*"]);
        let mut seen = HashSet::new();
        let mut previous = inspect(&s, cols, &paths, &mut seen);
        let scroll = |a: &mut Pty, key: &str, previous: &str, seen: &mut HashSet<String>| {
            a.key(key);
            let s = a.drawn(|s| inspect(s, cols, &paths, seen) != previous);
            inspect(&s, cols, &paths, seen)
        };
        for key in [
            "\x1b[H", "\x1b[B", "\x1b[A", "\x1b[6~", "\x1b[5~", "\x1b[F", "\x1b[H",
        ] {
            previous = scroll(&mut a, key, &previous, &mut seen);
        }
        for _ in 0..24 {
            if seen.len() == paths.len() {
                break;
            }
            previous = scroll(&mut a, "\x1b[B", &previous, &mut seen);
        }
        for path in &paths {
            assert!(seen.contains(path), "{path}");
        }
        a.key("\x1b[F");
        let s = a.frame(&["cut internal/run/file6.go"]);
        previous = inspect(&s, cols, &paths, &mut seen);
        let y = row(&s, "╭─ Findings") + 2;
        for button in [64, 65] {
            previous = scroll(
                &mut a,
                &format!("\x1b[<{button};50;{y}M"),
                &previous,
                &mut seen,
            );
        }
        hold.free();
        a.exit(0);
        let s = a.plain();
        let last = s[s.rfind("╭─ ATM").unwrap()..].trim();
        assert!(last.split('\n').count() <= 24, "{last}");
        has(last, &["q close"]);
    }
}
#[test]
fn test_real_findings_focus_follows_visibility() {
    let mut a = Live::new(100, 24);
    a.send(json!({"step":"ponytail","state":"passed","verdicts":[{"file":"a.go","finding":"unused","verdict":"kept"}]}));
    a.frame(&["Findings - W 1"]);
    a.key("\t");
    a.frame(&["Findings - W 1*"]);
    a.send(json!({"step":"agent","state":"started"}));
    a.drawn(|s| s.contains("Agent*") && !s.contains("Findings"));
    a.send_all([
        json!({"step":"agent","state":"passed"}),
        json!({"step":"delivery","state":"started"}),
    ]);
    a.frame(&["ATM*", "Findings - W 1"]);
    a.key("\t");
    a.frame(&["Findings - W 1*", "╭─ Log"]);
    a.send(json!({"step":"delivery","state":"passed"}));
    a.end();
}
