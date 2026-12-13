use super::*;

#[derive(Default)]
pub(super) struct Entry {
    pub key: String,
    pub parent: String,
    pub text: L,
    pub toggle: bool,
}

impl Entry {
    pub fn new(k: impl Into<String>, text: impl Into<L>) -> Self {
        Self {
            key: k.into(),
            text: text.into(),
            ..Self::default()
        }
    }
    pub fn under(mut self, k: &str) -> Self {
        self.parent = k.into();
        self
    }
    pub fn toggle(mut self) -> Self {
        self.toggle = true;
        self
    }
}

#[derive(Default)]
pub(super) struct Pane {
    top: usize,
    last: usize,
    anchor: Option<(String, String, usize)>,
    pub h: usize,
    pub toggles: Vec<String>,
    pub bounds: (usize, usize, usize, usize),
}

impl Pane {
    pub fn contains(&self, x: usize, y: usize) -> bool {
        let (left, top, w, h) = self.bounds;
        x >= left && x < left + w && y >= top && y < top + h
    }

    pub fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.last);
        self.anchor = None;
    }

    pub fn show(&mut self, rows: Vec<Entry>, height: usize, pad: bool) -> Vec<L> {
        let held = self.top < self.last;
        self.h = height.max(1);
        self.last = rows.len().saturating_sub(self.h);
        if held {
            if let Some((key, parent, part)) = &self.anchor {
                let matched = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.key == *key)
                    .map(|(i, _)| i)
                    .take(part + 1);
                self.top = matched
                    .last()
                    .or_else(|| rows.iter().position(|r| r.key == *parent))
                    .unwrap_or(self.top);
            }
            self.top = self.top.min(self.last);
        } else {
            self.top = self.last;
        }
        self.anchor = rows.get(self.top).map(|r| {
            let part = rows[..self.top]
                .iter()
                .rev()
                .take_while(|prev| prev.key == r.key)
                .count();
            (r.key.clone(), r.parent.clone(), part)
        });
        let padding = if pad {
            self.h.saturating_sub(rows.len())
        } else {
            0
        };
        self.toggles = vec![String::new(); padding];
        let mut out = vec![L::default(); padding];
        for entry in rows.into_iter().skip(self.top).take(self.h) {
            self.toggles.push(if entry.toggle {
                entry.key
            } else {
                String::new()
            });
            out.push(entry.text);
        }
        out
    }
}

impl Model {
    fn visible(&self) -> Vec<usize> {
        let mut shown = vec![PIPE];
        if self.agent_visible() || self.gate.is_some() {
            shown.push(HISTORY);
        }
        if self.show_findings()
            || self.gate.is_none() && !self.agent_runs() && !self.findings.is_empty()
        {
            shown.push(FINDINGS);
        }
        if self.gate.is_none()
            && (self.agent_runs() && !self.output.is_empty()
                || !self.agent_runs() && self.running().is_some())
        {
            shown.push(LOG);
        }
        shown
    }

    pub fn focused(&self) -> usize {
        if let Some(focus) = self.focus.filter(|f| self.visible().contains(f)) {
            return focus;
        }
        if self.agent_visible() || self.gate.is_some() {
            HISTORY
        } else {
            PIPE
        }
    }

    pub fn unfolded(&self, k: &str) -> bool {
        if let Some(v) = self.open.get(k) {
            return *v;
        }
        if let Some(part) = k.strip_prefix("report:") {
            return !part.contains(':');
        }
        if let Some((step, check)) = k.strip_prefix("log:").and_then(|v| v.split_once('/')) {
            return self
                .command(step, check)
                .is_some_and(|r| r.state == "running");
        }
        if k.starts_with("tools:") {
            self.unfold_tools
        } else {
            self.unfold_think
        }
    }

    pub fn navigate(&mut self, key: KeyCode) {
        let focus = self.focused();
        let p = &mut self.panes[focus];
        match key {
            KeyCode::Char('t') => {
                self.unfold_tools = !self.unfold_tools;
                self.open.clear();
            }
            KeyCode::Char('h') => {
                self.unfold_think = !self.unfold_think;
                self.open.clear();
            }
            KeyCode::Char('i') => self.unfold_title = !self.unfold_title,
            KeyCode::Tab => {
                let panes = self.visible();
                self.focus = Some(
                    panes[(panes.iter().position(|&k| k == focus).unwrap_or(0) + 1) % panes.len()],
                );
            }
            KeyCode::Up => p.scroll(-1),
            KeyCode::Down => p.scroll(1),
            KeyCode::PageUp => p.scroll(-(p.h.saturating_sub(1).max(1) as isize)),
            KeyCode::PageDown => p.scroll(p.h.saturating_sub(1).max(1) as isize),
            KeyCode::Home => p.scroll(isize::MIN),
            KeyCode::End => p.scroll(isize::MAX),
            _ => (),
        }
    }

    pub fn mouse(&mut self, ev: event::MouseEvent) {
        use event::{MouseButton, MouseEventKind::*};
        let (x, y) = (ev.column as usize, ev.row as usize);
        let Some(i) = self.panes.iter().position(|p| p.contains(x, y)) else {
            return;
        };
        let p = &mut self.panes[i];
        match ev.kind {
            ScrollUp => p.scroll(-3),
            ScrollDown => p.scroll(3),
            Down(MouseButton::Left) => {
                if i == PIPE && self.title_arrow && (x, y) == (2, 1) {
                    self.unfold_title = !self.unfold_title;
                }
                if let Some(k) = y
                    .checked_sub(p.bounds.1 + 1)
                    .and_then(|n| p.toggles.get(n))
                    .cloned()
                    .filter(|s| !s.is_empty())
                {
                    self.open.insert(k.clone(), !self.unfolded(&k));
                }
            }
            _ => (),
        }
    }
}
