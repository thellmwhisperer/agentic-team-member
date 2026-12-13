use super::*;
use pulldown_cmark::{Event as Md, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use regex::Regex;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthChar;

pub(super) type Fence = Option<(char, usize)>;

fn clean(text: &str) -> String {
    static ESC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|.)").unwrap()
    });
    ESC.replace_all(text, "")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn display(line: &str) -> String {
    let mut out = String::new();
    let mut col = 0;
    for c in line.chars() {
        if c == '\t' {
            let n = 8 - col % 8;
            out += &" ".repeat(n);
            col += n;
        } else if !c.is_control() {
            col += c.width().unwrap_or(0);
            out.push(c);
        }
    }
    out
}

pub(super) fn one(text: &str) -> String {
    display(&clean(text.split('\n').next().unwrap_or_default()))
}

fn token(l: &mut L, style: &mut Style, ev: Md<'_>) {
    match ev {
        Md::Start(Tag::Strong) => *style = style.add_modifier(Modifier::BOLD),
        Md::End(TagEnd::Strong) => *style = style.remove_modifier(Modifier::BOLD),
        Md::Start(Tag::Emphasis) => *style = style.add_modifier(Modifier::ITALIC),
        Md::End(TagEnd::Emphasis) => *style = style.remove_modifier(Modifier::ITALIC),
        Md::Text(t) | Md::Html(t) | Md::InlineHtml(t) => {
            l.push_span(S::styled(display(&t), *style))
        }
        Md::Code(t) => l.push_span(paint(YELLOW, display(&t))),
        _ => (),
    }
}

fn inline(line: &str) -> L {
    let mut styled = L::default();
    let mut style = Style::default();
    for (e, source) in Parser::new(line).into_offset_iter() {
        // CommonMark trims one padding space on both sides of inline code.
        // ATM displays the original source between the delimiters instead.
        if matches!(e, Md::Code(_)) {
            styled.push_span(paint(YELLOW, display(line[source].trim_matches('`'))));
        } else {
            token(&mut styled, &mut style, e);
        }
    }
    styled
}

pub(super) fn first(text: &str) -> L {
    inline(&one(text))
}

fn transition(fence: &mut Fence, line: &str) -> bool {
    let trim = line.trim_start_matches(' ');
    if line.len() - trim.len() > 3 {
        return false;
    }
    let Some(marker @ ('`' | '~')) = trim.chars().next() else {
        return false;
    };
    let len = trim.chars().take_while(|c| *c == marker).count();
    if len < 3 {
        return false;
    }
    match *fence {
        Some((m, n)) if marker == m && len >= n && trim[len..].trim().is_empty() => *fence = None,
        Some(_) => return false,
        None => *fence = Some((marker, len)),
    }
    true
}

pub(super) fn next_fence(text: &str, mut f: Fence) -> Fence {
    for line in clean(text).split('\n') {
        transition(&mut f, line);
    }
    f
}

fn prose(line: &str, width: usize) -> Vec<L> {
    static LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^( {0,3})([-*+]|\d+[.)])[ \t]+(.*)$").unwrap());
    if line.starts_with("    ") || line.starts_with('\t') {
        return wrap(display(line).into(), width, false, true);
    }
    let mut lead = String::new();
    let mut body = line;
    if let Some(m) = LIST.captures(line) {
        let marker = match &m[2] {
            "-" | "*" | "+" => "•",
            n => n,
        };
        lead = format!("{}{marker} ", &m[1]);
        body = m.get(3).unwrap().as_str();
    }
    let len = lead.width();
    let mut lines = wrap(
        inline(body),
        width.saturating_sub(len),
        false,
        body.contains('`'),
    );
    for (i, row) in lines.iter_mut().enumerate() {
        if !lead.is_empty() {
            row.spans.insert(
                0,
                S::raw(if i == 0 {
                    lead.clone()
                } else {
                    " ".repeat(len)
                }),
            );
        }
    }
    lines
}

pub(super) fn text(prefix: L, body: &str, width: usize, mut fence: Fence) -> Vec<(usize, L)> {
    let mut result = vec![];
    let width = width.saturating_sub(6).max(1);
    for (i, line) in clean(body).split('\n').enumerate() {
        if transition(&mut fence, line) {
            continue;
        }
        let rows = if fence.is_some() {
            wrap(paint(YELLOW, display(line)).into(), width, true, true)
        } else {
            prose(line, width)
        };
        for row in rows {
            let p = if result.is_empty() {
                prefix.clone()
            } else {
                "  ".into()
            };
            result.push((i, l![p, row]));
        }
    }
    result
}

fn table(rows: Vec<Vec<L>>, out: &mut Vec<L>) {
    let mut widths = vec![];
    for row in &rows {
        for (idx, cell) in row.iter().enumerate() {
            if widths.len() == idx {
                widths.push(cell.width())
            } else {
                widths[idx] = widths[idx].max(cell.width());
            }
        }
    }
    for row in rows {
        let mut line = L::from("  ");
        let n = row.len();
        for (i, cell) in row.into_iter().enumerate() {
            let gap = widths[i] + 2 - cell.width();
            line.spans.extend(cell.spans);
            if i + 1 < n {
                line.push_span(" ".repeat(gap));
            }
        }
        out.push(line);
    }
}

pub(super) fn summary(text_in: &str, width: usize) -> Vec<L> {
    let text_in = clean(text_in);
    let mut out = vec![];
    let mut start = 0;
    let mut rows: Vec<Vec<L>> = vec![];
    let mut style = Style::default();
    let mut in_table = false;
    for (e, range) in Parser::new_ext(&text_in, Options::ENABLE_TABLES).into_offset_iter() {
        match e {
            Md::Start(Tag::Table(_)) => {
                if start < range.start {
                    out.extend(
                        text("  ".into(), &text_in[start..range.start], width, None)
                            .into_iter()
                            .map(|(_, l)| l),
                    );
                }
                in_table = true;
            }
            Md::Start(Tag::TableHead | Tag::TableRow) => rows.push(vec![]),
            Md::Start(Tag::TableCell) => rows.last_mut().unwrap().push(L::default()),
            Md::End(TagEnd::Table) => {
                table(std::mem::take(&mut rows), &mut out);
                in_table = false;
                start = range.end;
                if start < text_in.len() && text_in[..start].ends_with('\n') {
                    start -= 1;
                }
            }
            _ if in_table => {
                if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                    token(cell, &mut style, e);
                }
            }
            _ => (),
        }
    }
    if start < text_in.len() {
        out.extend(
            text("  ".into(), &text_in[start..], width, None)
                .into_iter()
                .map(|(_, l)| l),
        );
    }
    out
}
