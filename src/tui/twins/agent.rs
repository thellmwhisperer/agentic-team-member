use super::*;
use ratatui::style::Modifier;

fn check_events(name: &str, expected: &[&str], n: usize) {
    let mut m = agent(240);
    m.replay(event_golden(name));
    assert_eq!(m.lines(240), expected);
    m.apply(json!({"step":"agent","state":"passed","unit":1,"duration_ms":1000}));
    has(
        &m.text(),
        &["✓ Agent  1.0 s", &format!("{n} tools · passed")],
    );
}
#[test]
fn test_agent_box_renders_run_parser_event_goldens() {
    check_events(
        "pi-6-2.events.jsonl",
        &[
            "✎ I'll start by reading the project instructions and the ponytail skill, then look at the analytics package.",
            "▸ · 1 tool: read",
            "▸ ∴ Exploring the packages directory, particularly the analytics package, to understand existing patterns.",
            "▸ ⠋ 1 tool: bash · ls packages",
        ],
        2,
    );
    check_events(
        "claude-261.events.jsonl",
        &[
            "✎ Writing the red tests first, then the fix in reset.",
            "▸ · 1 tool: Edit",
        ],
        1,
    );
}
#[test]
fn test_agent_box_renders_cursor_tool_start_order() {
    check_events(
        "cursor.events.jsonl",
        &[
            "▸ ∴ I'll run the failing command, read hello.txt, and reply DONE.",
            "✎ I'll run the failing cat, then read hello.txt.",
            "✗ failed shell cat nope.txt · cat: nope.txt: No such file or directory",
            "▸ · 1 tool: read",
            "▸ ∴ The first command failed as expected.",
            "✎ DONE",
        ],
        2,
    );
}
#[test]
fn test_agent_box_renders_the_same_story_for_both_harnesses() {
    for name in [
        "same-story-claude.events.jsonl",
        "same-story-pi.events.jsonl",
    ] {
        check_events(
            name,
            &[
                "▸ ∴ Exploring the packages directory, particularly the analytics package, to understand existing patterns.",
                "✎ Writing the red tests first, then the fix in reset.",
                "▸ · 1 tool: Edit",
            ],
            1,
        )
    }
}

struct BoxOutput {
    rows: Vec<L>,
    lines: Vec<String>,
    raw: String,
    plain: String,
}
fn says(width: usize, text: &str) -> BoxOutput {
    let mut m = agent(width as u16);
    m.apply(json!({"says":text}));
    let rows = m.panel(HISTORY, width, 40);
    BoxOutput {
        lines: m.lines(width),
        raw: rows.iter().map(ansi).collect::<Vec<_>>().join("\n"),
        plain: rows
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        rows,
    }
}
#[test]
fn test_agent_box_renders_markdown_bold() {
    let b = says(60, "**Evaluating helper fallback**");
    assert_eq!(b.lines, ["✎ Evaluating helper fallback"]);
    has(&b.raw, &["\x1b[1mEvaluating"]);
}
#[test]
fn test_agent_box_renders_underscore_and_variable_backtick_markdown() {
    let b = says(
        100,
        "__Bold__ and _emphasis_ with ``a `tick` and  double spaces``.",
    );
    assert_eq!(
        b.lines,
        ["✎ Bold and emphasis with a `tick` and  double spaces."]
    );
    has(&b.raw, &["\x1b[1mBold", "\x1b[3memphasis"]);
}
#[test]
fn test_agent_box_renders_nested_and_triple_emphasis() {
    for (text, want, italic) in [
        ("**bold _italic_**", "✎ bold italic", false),
        ("- ***bold italic***", "✎ • bold italic", true),
    ] {
        let b = says(60, text);
        assert_eq!(b.lines, [want]);
        for (word, italics) in [("bold", italic), ("italic", true)] {
            let span = b
                .rows
                .iter()
                .flat_map(|l| &l.spans)
                .find(|s| s.content.contains(word))
                .unwrap();
            let flags = span.style.add_modifier;
            assert!(flags.contains(Modifier::BOLD));
            assert_eq!(flags.contains(Modifier::ITALIC), italics);
        }
    }
}
#[test]
fn test_agent_box_keeps_fenced_markdown_literal_and_wraps_at_panel_width() {
    let b = says(
        32,
        "```\n**literal**\n- x\n\t123456789012345678901234567890123456\n```",
    );
    assert_eq!(
        b.lines,
        [
            "✎ **literal**",
            "- x",
            "123456789012345678",
            "901234567890123456"
        ]
    );
    for line in b.rows {
        assert_eq!(line.width(), 32)
    }
    lacks(&b.raw, &["\t"]);
}
#[test]
fn test_agent_box_renders_auto_links_and_html_source_in_lists_and_text() {
    for (text, want) in [
        ("<https://example.org>", "https://example.org"),
        ("- <https://example.org>", "• https://example.org"),
        ("<div>text</div>", "<div>text</div>"),
        ("- <div>text</div>", "• <div>text</div>"),
    ] {
        has(&says(60, text).plain, &[want]);
    }
}
#[test]
fn test_agent_box_classifies_indented_code_before_list_markers() {
    for (text, want) in [
        ("    - x", "✎     - x"),
        ("\t- x", "✎         - x"),
        (" - x", "✎  • x"),
    ] {
        let b = says(60, text);
        has(&b.plain, &[want]);
        lacks(&b.raw, &["\t"]);
    }
}
#[test]
fn test_agent_box_preserves_inline_code_whitespace_when_wrapping() {
    for text in [
        "`abcdefghijklmnopqrst  abcdefghijklmnop`",
        "- `abcdefghijklmnopqrst  abcdefghijklmnop`",
    ] {
        let b = says(32, text);
        let mut rendered = String::new();
        for l in b.plain.lines().filter_map(|l| l.strip_prefix("│ ")) {
            let mut l = l.strip_suffix(" │").unwrap().trim_end_matches(' ');
            if l.is_empty() {
                continue;
            }
            if rendered.is_empty() {
                l = l.strip_prefix("✎ ").unwrap_or(l);
                l = l.strip_prefix("• ").unwrap_or(l);
            } else {
                l = l.strip_prefix("  ").unwrap_or(l);
                if text.starts_with('-') {
                    l = l.strip_prefix("  ").unwrap_or(l);
                }
            }
            rendered += l;
        }
        assert_eq!(rendered, "abcdefghijklmnopqrst  abcdefghijklmnop");
    }
}
#[test]
fn test_agent_box_preserves_code_source_whitespace_and_expands_tabs() {
    for (text, want) in [
        ("    x\tz", "✎     x   z"),
        ("` x `", "✎  x "),
        ("`x\tz`", "x       z"),
    ] {
        has(&says(60, text).plain, &[want]);
    }
}
#[test]
fn test_agent_box_only_closes_fence_with_matching_marker_and_length() {
    let b = says(60, "````go\n~~~\n```\n  kept  \n````\nafter");
    assert_eq!(b.lines, ["✎ ~~~", "```", "kept", "after"]);
    has(&b.plain, &["  kept  "]);
}
#[test]
fn test_agent_box_renders_markdown_within_a_narrow_panel() {
    let b = says(
        32,
        "Plan for *the* fix:\n- read `view.go` and the tests around it\n- fix\n\n```go\nif  x {\n\treturn 1 // a long code line that has to wrap\n}\n```\nDone.",
    );
    assert_eq!(
        b.lines,
        [
            "✎ Plan for the fix:",
            "• read view.go and the",
            "tests around it",
            "• fix",
            "if  x {",
            "return 1 // a long",
            "code line that has to wra",
            "p",
            "}",
            "Done."
        ]
    );
    for line in b.rows {
        assert_eq!(line.width(), 32)
    }
    has(
        &b.plain,
        &["│           return 1", "│      tests around it"],
    );
}
#[test]
fn test_agent_box_does_not_pass_terminal_controls_through() {
    let b = says(60, "safe\x1b]0;title\x07 \x1b[2Jtext\r\x08");
    assert_eq!(b.lines, ["✎ safe text"]);
    lacks(&b.raw, &["\x1b]", "\x1b[2J", "\x07", "\r", "\x08"]);
}
#[test]
fn test_agent_box_does_not_decode_markdown_entities_into_terminal_controls() {
    let b = says(60, "safe&#x1b;[2Jtext");
    assert_eq!(b.lines, ["✎ safe[2Jtext"]);
    lacks(&b.raw, &["\x1b[2J"]);
}

#[test]
fn test_wrap_markdown_no_orphan_row() {
    for (input, width, want) in [
        ("aaaa bbbb", 4, "aaaa|bbbb"),
        (
            "go test ./internal/run -run TestX",
            10,
            "go test|./internal|/run -run| TestX",
        ),
        ("    indented code here", 12, ""),
    ] {
        let rows = wrap(input.into(), width, false, true);
        for r in &rows {
            assert!(r.width() <= width);
        }
        let lines = rows
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("|");
        if want.is_empty() {
            assert!(lines.starts_with("    "));
        } else {
            assert_eq!(lines, want);
        }
    }
}
#[test]
fn test_agent_box_code_line_wraps_without_orphan_row() {
    let (a, b, c) = ("a".repeat(20), "b".repeat(12), "c".repeat(13));
    assert_eq!(
        says(32, &format!("`{a} {b} {c}`")).lines,
        [format!("✎ {a}"), format!("{b} {c}")]
    );
}
