use super::*;
use ratatui::style::Color;

const BORDER: usize = 2;
const MIN_BOX: usize = 3;

fn tokens(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    let (v, suffix) = if n >= 999500 {
        (n as f64 / 1e6, 'M')
    } else {
        (n as f64 / 1e3, 'K')
    };
    let digits = if v >= 99.95 {
        0
    } else if v >= 9.995 {
        1
    } else {
        2
    };
    let number = format!("{v:.digits$}");
    let number = if digits > 0 {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        &number
    };
    format!("{number}{suffix}")
}

pub(super) fn context(row: &Row, room: usize) -> L {
    let used = row.context["used"].as_u64().unwrap_or(0);
    if used == 0 || !matches!(row.state.as_str(), "running" | "passed" | "failed") {
        return L::default();
    }
    let window = row.context["window"]
        .as_u64()
        .filter(|&n| n > 0)
        .map(tokens)
        .unwrap_or("?".into());
    let mut value = format!("{} / {window}", tokens(used));
    if row.state != "running"
        && let Some(n) = row.context["compactions"].as_u64()
    {
        value += &format!(" · {n} compaction{}", if n == 1 { "" } else { "s" });
    }
    let text = l!["  ", paint(DIM, value)];
    if text.width() >= room {
        L::default()
    } else {
        text
    }
}

fn frame(title: L, content: Vec<L>, w: usize, border: Color) -> Vec<L> {
    let inner = w - 4;
    let fill = "─".repeat(w.saturating_sub(5 + title.width()).max(1));
    let mut lines = vec![l![
        paint(border, "╭─ "),
        title,
        " ",
        paint(border, fill + "╮")
    ]];
    for row in content {
        let row = take(row, inner, "…");
        let pad = " ".repeat(inner.saturating_sub(row.width()) + 1);
        lines.push(l![paint(border, "│"), " ", row, pad, paint(border, "│")]);
    }
    if lines.len() == 1 {
        lines.push(l![
            paint(border, "│"),
            " ".repeat(w - 2),
            paint(border, "│")
        ]);
    }
    lines.push(paint(border, format!("╰{}╯", "─".repeat(w - 2))).into());
    lines
}

impl Model {
    fn border(&self, id: usize) -> Color {
        if self.focused() == id { CYAN } else { DIM }
    }
    fn mark(&self, id: usize) -> &'static str {
        if self.focused() == id { "*" } else { "" }
    }

    pub fn row_line(&self, r: &Row, label: L, width: usize) -> L {
        let mut word = r.state.as_str();
        if word == "failed"
            && r.step == "delivery"
            && (self.gate_live() || self.asking && !self.gate_answered)
        {
            word = "running";
        }
        let prefix = l![if r.child { "  " } else { "" }, icon(word, self.spin), " "];
        let mut suffix = if r.elapsed.is_some() || word == "running" {
            l!["  ", paint(DIM, human(r.duration(self.now)))]
        } else {
            L::default()
        };
        let status = if word == "approved" {
            format!("{word} {}", r.by).trim().to_owned()
        } else {
            word.to_owned()
        };
        let mut status = L::from(bold(state(word, 0).1, status));
        let room =
            width.saturating_sub(prefix.width() + label.width() + suffix.width() + status.width());
        let ctx = context(r, room);
        let room = room.saturating_sub(ctx.width());
        suffix = l![ctx, suffix];
        if !r.child
            && matches!(r.step.as_str(), "agent" | "ponytail")
            && matches!(word, "running" | "passed" | "failed")
        {
            let agent = self.agent_label(&r.model);
            if agent.width() < room {
                suffix.push_span(paint(DIM, agent));
            }
        }
        if r.step == "ponytail" && r.child {
            return l![prefix, label, suffix, " ", status];
        }
        if !r.note.is_empty() && word != "approved" {
            let room = width.saturating_sub(
                prefix.width() + label.width() + suffix.width() + status.width() + 4,
            );
            if room > 0 {
                let note = take(r.note.clone().into(), room, "…").to_string();
                status = l![paint(DIM, note + " · "), status];
            }
        }
        let room = width.saturating_sub(status.width() + 1);
        let label = take(
            label,
            room.saturating_sub(prefix.width() + suffix.width()),
            "…",
        );
        let left = take(l![prefix, label, suffix], room, "…");
        spread(left, status, width)
    }

    pub(super) fn pipeline(&mut self, w: usize, h: usize) -> Vec<L> {
        let inner = w - 4;
        let issue = if self.title.is_empty() {
            &self.label
        } else {
            &self.title
        };
        let status = l![
            icon(&self.state, self.spin),
            " ",
            bold(state(&self.state, 0).1, self.state.clone())
        ];
        let room = inner.saturating_sub(status.width() + 1).max(1);
        self.title_arrow = issue.width() > room;
        let mut head = if self.title_arrow {
            let title = paint(DIM, issue.clone()).into();
            let limit = room.saturating_sub(2).max(1);
            let lines = if self.unfold_title {
                wrap(title, limit, false, false)
            } else {
                vec![take(title, limit, "…")]
            };
            lines
                .into_iter()
                .enumerate()
                .map(|(i, l)| {
                    if i == 0 {
                        l![fold(self.unfold_title), " ", l]
                    } else {
                        l!["  ", l]
                    }
                })
                .collect()
        } else {
            vec![L::from(paint(DIM, issue.clone()))]
        };
        head[0] = spread(std::mem::take(&mut head[0]), status, inner);
        head.push(L::default());
        let mut rows = vec![];
        if head.len() + 1 > h.saturating_sub(BORDER) {
            for (i, l) in head.drain(1..).enumerate() {
                rows.push(Entry::new(format!("title:{i}"), l));
            }
        }
        for (i, r) in self.rows.iter().enumerate() {
            let k = format!("row:{}:{}", r.step, r.label);
            if i > 0 && !r.child && self.size.1 >= 30 {
                rows.push(Entry::new(format!("connector:{k}"), paint(DIM, "│")).under(&k));
            }
            let label = if !r.child && r.step == "agent" {
                "Agent".to_string()
            } else {
                r.label.clone()
            };
            let line = self.row_line(r, label.into(), inner);
            if r.step == "ponytail" && r.child {
                let rest = L::from(line.spans[3..].to_vec());
                for (n, l) in wrap(rest, inner.saturating_sub(4), false, false)
                    .into_iter()
                    .enumerate()
                {
                    let prefix = if n == 0 {
                        L::from(line.spans[..3].to_vec())
                    } else {
                        "    ".into()
                    };
                    rows.push(Entry::new(&k, l![prefix, l]));
                }
                if !r.note.is_empty() {
                    for (j, l) in wrap(paint(DIM, r.note.clone()).into(), inner - 2, false, false)
                        .into_iter()
                        .enumerate()
                    {
                        rows.push(Entry::new(format!("{k}:note:{j}"), l!["  ", l]).under(&k));
                    }
                }
            } else {
                rows.push(Entry::new(&k, line));
            }
        }
        let free = h.saturating_sub(BORDER + head.len());
        if self.done && !self.gate_live() && rows.len() > free {
            rows.retain(|r| !r.key.starts_with("connector:"));
        }
        head.extend(self.panes[PIPE].show(rows, free, false));
        frame(
            bold(CYAN, format!("ATM{}", self.mark(PIPE))).into(),
            head,
            w,
            self.border(PIPE),
        )
    }

    fn finding_rows(&self, w: usize) -> (L, Vec<Entry>) {
        let mut out = vec![];
        let mut counts = [0, 0];
        for (i, (severity, name, body)) in self.findings.iter().enumerate() {
            let k = format!("finding:{i}");
            if i > 0 {
                out.push(Entry::new(&k, L::default()));
            }
            let (c, t, n) = if *severity == "error" {
                (RED, "E", 0)
            } else {
                (YELLOW, "W", 1)
            };
            counts[n] += 1;
            for (j, l) in wrap(name.clone().into(), w - 8, false, false)
                .into_iter()
                .enumerate()
            {
                let prefix = if j == 0 {
                    l!["  ", paint(c, t), " "]
                } else {
                    "    ".into()
                };
                out.push(Entry::new(&k, l![prefix, l]));
            }
            for line in body.split('\n') {
                for l in wrap(
                    line.trim_end().to_owned().into(),
                    (w - 8).max(10),
                    false,
                    false,
                ) {
                    out.push(Entry::new(&k, l!["    ", paint(DIM, l.to_string())]));
                }
            }
        }
        let mut title = L::from(bold(CYAN, "Findings -"));
        for (n, t, c) in [(counts[0], "E", RED), (counts[1], "W", YELLOW)] {
            if n > 0 {
                title = l![title, " ", paint(c, format!("{t} {n}"))];
            }
        }
        title.push_span(self.mark(FINDINGS));
        (title, out)
    }

    fn minimum_right(&self, w: usize) -> usize {
        if self.gate.is_none() && self.agent_visible() {
            return if self.show_log() {
                MIN_BOX * 2
            } else {
                MIN_BOX
            };
        }
        let mut min = 0;
        if !self.findings.is_empty() && (self.gate.is_none() || self.show_findings()) {
            min = self.finding_rows(w).1.len() + BORDER;
        }
        if self.running().is_some() || self.gate.is_some() {
            min += MIN_BOX;
        }
        min
    }

    fn show_log(&self) -> bool {
        !self.output.is_empty() || !self.agent_runs() && self.running().is_some()
    }

    pub(super) fn panel(&mut self, id: usize, w: usize, h: usize) -> Vec<L> {
        let (title, entries) = match id {
            FINDINGS => self.finding_rows(w),
            HISTORY if self.gate.is_some() => (bold(CYAN, "Gate").into(), self.gate_lines(w)),
            HISTORY => {
                let title = format!("Agent{}{}", self.agent_label(""), self.mark(id));
                (
                    take(bold(CYAN, title).into(), w - 6, "…"),
                    self.agent_lines(w),
                )
            }
            _ => (
                bold(CYAN, format!("Log{}", self.mark(id))).into(),
                self.log_lines(w),
            ),
        };
        let pad = id == HISTORY && self.gate.is_none();
        let h = if id == LOG { h.min(entries.len()) } else { h };
        let lines = self.panes[id].show(entries, h, pad);
        let result = frame(title, lines, w, self.border(id));
        self.panes[id].bounds.3 = result.len();
        result
    }

    fn right(&mut self, w: usize, h: usize) -> Vec<L> {
        if self.gate.is_some() && !self.show_findings() {
            return self.panel(HISTORY, w, h.saturating_sub(BORDER));
        }
        if self.gate.is_none() && self.agent_visible() {
            let mut log = vec![];
            if self.show_log() {
                let limit = if self.agent_runs() {
                    (h / 3)
                        .saturating_sub(BORDER)
                        .min(h.saturating_sub(MIN_BOX + BORDER))
                } else {
                    h.saturating_sub(2 * MIN_BOX + BORDER)
                };
                log = self.panel(LOG, w, limit);
            }
            let mut lines = self.panel(HISTORY, w, h.saturating_sub(log.len() + BORDER));
            lines.extend(log);
            return lines;
        }
        let mut lines = vec![];
        if !self.findings.is_empty() {
            let reserve = if self.running().is_some() || self.gate.is_some() {
                MIN_BOX
            } else {
                0
            };
            lines = self.panel(FINDINGS, w, h.saturating_sub(reserve + BORDER));
        }
        if self.gate.is_some() || self.running().is_some() {
            let id = if self.gate.is_some() { HISTORY } else { LOG };
            lines.extend(self.panel(id, w, h.saturating_sub(lines.len().max(1) + BORDER)));
        }
        lines
    }

    fn footer(&self) -> L {
        if let Some(text) = &self.typing {
            let prompt = if self.question().is_some() {
                "answer › "
            } else {
                "fix › "
            };
            let room = (self.size.0 as usize).saturating_sub(prompt.width() + 3);
            let mut text = text.as_str();
            while !text.is_empty() && text.width() > room {
                text = &text[text.chars().next().unwrap().len_utf8()..];
            }
            return l!["  ", prompt, text.to_owned(), "█"];
        }
        if self.stopping && self.stoppable() {
            return l![
                "  ",
                key("x"),
                " ",
                paint(
                    DIM,
                    "again stops the run and kills its agent; any other key cancels"
                )
            ];
        }
        let mut keys = l![
            "  ",
            key("q"),
            " ",
            paint(DIM, if self.done { "close" } else { "detach" })
        ];
        if self.agent_runs() {
            let tools = if self.unfold_tools {
                "hide tool use"
            } else {
                "show tool use"
            };
            let think = if self.unfold_think {
                "hide thinking"
            } else {
                "show thinking"
            };
            keys = l![
                keys,
                "  ",
                key("t"),
                " ",
                paint(DIM, tools),
                "  ",
                key("h"),
                " ",
                paint(DIM, think)
            ];
        }
        if self.stoppable() {
            keys = l![keys, "  ", key("x"), " ", paint(DIM, "stop")];
        }
        if !self.stop_note.is_empty() {
            keys = l![keys, "  ", paint(RED, self.stop_note.clone())];
        }
        for (k, t) in self.gate_keys() {
            keys = l![keys, "  ", key(k), " ", paint(DIM, t)];
        }
        keys
    }

    pub fn view(&mut self) -> Vec<L> {
        let w = (self.size.0 as usize).max(40);
        let gap = self.size.1 >= 10;
        let available = (self.size.1 as usize).saturating_sub(if gap { 3 } else { 2 });
        let sidebar = self.agent_visible()
            || !self.findings.is_empty()
            || self.running().is_some()
            || self.gate.is_some();
        let wide = sidebar && w >= 100;
        let left_w = if wide { (w / 3).clamp(38, 48) } else { w };
        let right_w = if wide { w - left_w - 2 } else { w };
        let (left_h, right_h) = if !wide && sidebar {
            let right = self.minimum_right(w).max(available / 3);
            let left = available.saturating_sub(right).max(5);
            (left, available.saturating_sub(left).max(1))
        } else {
            (available, available)
        };
        for p in &mut self.panes {
            p.bounds = (0, 0, 0, 0);
        }
        let mut left = self.pipeline(left_w, left_h);
        self.panes[PIPE].bounds = (0, 0, left_w, left.len());
        if sidebar {
            let right = self.right(right_w, right_h);
            let x = if wide { left_w + 2 } else { 0 };
            let mut y = if wide { 0 } else { left.len() };
            for id in [FINDINGS, HISTORY, LOG] {
                let p = &mut self.panes[id];
                p.bounds = (x, y, right_w, p.bounds.3);
                y += p.bounds.3;
            }
            if wide {
                left.resize_with(left.len().max(right.len()), L::default);
                for line in &mut left {
                    line.push_span(" ".repeat(left_w.saturating_sub(line.width())));
                }
                for (row, l) in left.iter_mut().zip(right) {
                    row.push_span("  ");
                    row.spans.extend(l.spans);
                }
            } else {
                left.extend(right);
            }
        }
        if gap {
            left.push(L::default());
        }
        left.push(self.footer());
        left
    }
}
