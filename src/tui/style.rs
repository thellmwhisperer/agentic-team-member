// Keep style boundaries when wrapping and truncating grapheme clusters. The
// same lines go to the alternate screen and to the final, persistent view.
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use std::fmt::Write;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) type L = Line<'static>;
pub(super) type S = Span<'static>;
pub(super) const RED: Color = Color::Red;
pub(super) const GREEN: Color = Color::Green;
pub(super) const YELLOW: Color = Color::Yellow;
pub(super) const CYAN: Color = Color::Cyan;
pub(super) const DIM: Color = Color::DarkGray;

pub(super) fn paint(c: Color, t: impl Into<String>) -> S {
    S::styled(t.into(), Style::default().fg(c))
}
pub(super) fn bold(c: Color, t: impl Into<String>) -> S {
    S::styled(
        t.into(),
        Style::default().fg(c).add_modifier(Modifier::BOLD),
    )
}
pub(super) fn key(t: impl Into<String>) -> S {
    S::styled(t.into(), Style::default().add_modifier(Modifier::BOLD))
}
pub(super) fn fold(open: bool) -> S {
    S::styled(
        if open { "▾" } else { "▸" },
        Style::default().add_modifier(Modifier::UNDERLINED),
    )
}
pub(super) fn state(word: &str, spin: usize) -> (&'static str, Color) {
    match word {
        "pending" | "not run" => ("○", DIM),
        "running" => (
            ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][spin % 10],
            Color::Blue,
        ),
        "waiting" => ("⏸", YELLOW),
        "passed" | "approved" => ("✓", GREEN),
        "failed" => ("✗", RED),
        "skipped" => ("–", DIM),
        "unknown" => ("?", YELLOW),
        _ => ("", Color::Reset),
    }
}

pub(super) fn icon(word: &str, spin: usize) -> S {
    let (t, c) = state(word, spin);
    paint(c, t)
}

macro_rules! l {
    ($($p:expr),* $(,)?) => {{
        let mut line=L::default();
        $(line.spans.extend(L::from($p).spans);)*
        line
    }};
}
pub(super) use l;

pub(super) fn take(l: L, width: usize, ending: &str) -> L {
    if l.width() <= width {
        return l;
    }
    if width == 0 {
        return L::default();
    }
    let mut left = width.saturating_sub(ending.width());
    let mut out = L::default();
    for span in l.spans {
        if span.width() <= left {
            left -= span.width();
            out.push_span(span);
            continue;
        }
        let mut text = String::new();
        for g in span.content.graphemes(true) {
            if g.width() > left {
                break;
            }
            left -= g.width();
            text += g;
        }
        text += ending;
        out.push_span(S::styled(text, span.style));
        break;
    }
    out
}

pub(super) fn spread(left: L, right: L, width: usize) -> L {
    let right = take(right, width.saturating_sub(left.width() + 1), "…");
    if right.width() == 0 {
        return left;
    }
    let gap = " ".repeat(width.saturating_sub(left.width() + right.width()).max(1));
    l![left, gap, right]
}

// Break at spaces and hyphens. A word wider than the entire line is split at
// a character boundary. Code keeps leading spaces and can force a hard wrap.
pub(super) fn wrap(l: L, width: usize, hard: bool, keep_spaces: bool) -> Vec<L> {
    let width = width.max(1);
    if l.width() <= width {
        return vec![l];
    }
    let mut chars = vec![];
    for (i, span) in l.spans.iter().enumerate() {
        for g in span.content.graphemes(true) {
            chars.push((g, g.width(), i));
        }
    }
    let mut out = vec![];
    let mut start = 0;
    let mut skipped = 0;
    while start < chars.len() {
        let mut end = start;
        let mut len = 0;
        let mut last = None;
        while end < chars.len() {
            let (g, w, _) = chars[end];
            if !hard && g.trim().is_empty() && end > start {
                last = Some(end);
            }
            if len + w > width && end > start {
                break;
            }
            len += w;
            end += 1;
            if !hard && g == "-" {
                last = Some(end);
            }
        }
        if end < chars.len() {
            end = last.unwrap_or(end);
        }
        let mut next = end;
        if !hard && (!keep_spaces || end < chars.len()) {
            while next < chars.len() && chars[next].0.trim().is_empty() {
                next += 1;
            }
            while end > start && chars[end - 1].0.trim().is_empty() {
                end -= 1;
            }
        }
        // Restore whitespace between code words only if it fits with
        // the next row. A wrap must never leave a space alone on a row.
        if keep_spaces
            && !hard
            && start > skipped
            && chars[skipped..end].iter().map(|c| c.1).sum::<usize>() <= width
        {
            start = skipped;
        }
        skipped = end;
        if end == start {
            start = next;
            continue;
        }
        let mut row = L::default();
        let mut i = start;
        while i < end {
            let span = chars[i].2;
            let mut text = String::new();
            while i < end && chars[i].2 == span {
                text += chars[i].0;
                i += 1;
            }
            row.push_span(S::styled(text, l.spans[span].style));
        }
        out.push(row);
        start = next;
    }
    out
}

// Emit one SGR per span. Preserve ATM's ANSI colours, independent of the host
// terminal's colour profile, including after the alternate screen closes.
pub(super) fn ansi(l: &L) -> String {
    let mut out = String::new();
    for span in &l.spans {
        // A missing agent label still emits a colour opener and reset.
        // These zero-width spans are part of the PTY byte stream.
        let mut codes = vec![];
        let m = span.style.add_modifier;
        if m.contains(Modifier::BOLD) {
            codes.push("1");
        }
        if m.contains(Modifier::ITALIC) {
            codes.push("3");
        }
        if m.contains(Modifier::UNDERLINED) {
            codes.push("4");
        }
        if let Some(c) = span.style.fg {
            let code = match c {
                RED => "31",
                GREEN => "32",
                YELLOW => "33",
                Color::Blue => "34",
                CYAN => "36",
                DIM => "90",
                _ => "",
            };
            if !code.is_empty() {
                codes.push(code);
            }
        }
        if codes.is_empty() {
            out += &span.content;
        } else {
            let _ = write!(out, "\x1b[{}m{}\x1b[0m", codes.join(";"), span.content);
        }
    }
    out
}
