use super::*;
use markdown::{first, one, text};

impl Model {
    pub fn agent_lines(&self, width: usize) -> Vec<Entry> {
        let mut out = vec![];
        let mut start = 0;
        for (i, a) in self.agent.iter().enumerate() {
            let says = s(a, "says");
            let thinking = s(a, "thinking");
            let steer = s(a, "steer");
            let call = thinking.is_empty()
                && says.is_empty()
                && steer.is_empty()
                && !a["report"].is_object();
            if call && a["result"] != "failed" {
                continue;
            }
            self.group(&mut out, start, i);
            start = i + 1;
            if call {
                out.push(self.call_line(a, i, ""));
                continue;
            }
            let k = format!("activity:{i}");
            let folded = if !steer.is_empty() {
                Some(("✉ steer: ", steer))
            } else if a["answers"] == true {
                Some(if thinking.is_empty() {
                    ("↩ answer ✎ ", says)
                } else {
                    ("↩ answer ∴ ", thinking)
                })
            } else {
                if !says.is_empty() {
                    out.extend(
                        text("✎ ".into(), says, width, None)
                            .into_iter()
                            .map(|(_, l)| Entry::new(k.clone(), l)),
                    );
                }
                if a["report"].is_object() {
                    out.extend(self.report_lines(&a["report"], width, &i.to_string(), false));
                }
                (!thinking.is_empty()).then_some(("∴ ", thinking))
            };
            if let Some((mark, body)) = folded {
                if self.unfolded(&k) {
                    for (j, (_, l)) in text(
                        l![fold(true), " ", mark],
                        body.trim_end_matches('\n'),
                        width.saturating_sub(2),
                        None,
                    )
                    .into_iter()
                    .enumerate()
                    {
                        let row = Entry::new(k.clone(), l);
                        out.push(if j == 0 { row.toggle() } else { row });
                    }
                } else {
                    out.push(Entry::new(k, l![fold(false), " ", mark, first(body)]).toggle());
                }
            }
        }
        self.group(&mut out, start, self.agent.len());
        if out.is_empty() {
            out.push(Entry::new("starting", paint(DIM, "starting")));
        }
        out
    }

    pub fn report_lines(&self, r: &Value, width: usize, id: &str, gate: bool) -> Vec<Entry> {
        let key = format!("report:{id}");
        let open = self.unfolded(&key);
        let mut out = vec![Entry::new(&key, l![fold(open), " Informe"]).toggle()];
        if !open {
            return out;
        }
        for l in markdown::summary(s(r, "summary"), width) {
            out.push(Entry::new(format!("{key}:summary"), l).under(&key));
        }
        let files = array(r, "changed_files");
        let commands = array(r, "commands_run");
        let test = one(s(r, "test_file"));
        let findings = array(r, "findings");
        let items = |v: &[Value]| {
            v.iter()
                .map(|a| L::from(one(a.as_str().unwrap_or_default())))
                .collect::<Vec<_>>()
        };
        let rows = findings
            .iter()
            .map(|v| {
                let sev = s(v, "severity");
                let color = if sev == "error" { RED } else { YELLOW };
                l![
                    paint(color, one(sev)),
                    " ",
                    one(s(v, "file")),
                    " ",
                    paint(DIM, one(s(v, "description")))
                ]
            })
            .collect::<Vec<_>>();
        let file_word = if gate { "revisados" } else { "cambiados" };
        for (i, (title, rows)) in [
            (
                format!("Ficheros {file_word} ({})", files.len()),
                items(files),
            ),
            (
                format!("Comandos ejecutados ({})", commands.len()),
                items(commands),
            ),
            (format!("Test {test}"), vec![test.into()]),
            (format!("Hallazgos ({})", rows.len()), rows),
        ]
        .into_iter()
        .enumerate()
        {
            if gate && (i != 0 || files.is_empty()) {
                break;
            }
            let k = format!("{key}:{i}");
            let show = self.unfolded(&k);
            out.push(
                Entry::new(&k, l!["  ", fold(show), " ", title])
                    .under(&key)
                    .toggle(),
            );
            if show {
                for (n, line) in rows.into_iter().enumerate() {
                    out.push(Entry::new(format!("{k}:{n}"), l!["      ", line]).under(&k));
                }
            }
        }
        out
    }

    fn group(&self, out: &mut Vec<Entry>, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let mut tools: Vec<(&str, usize)> = vec![];
        let mut detail = None;
        for a in &self.agent[start..end] {
            let name = s(a, "tool");
            if let Some((_, n)) = tools.iter_mut().find(|(k, _)| *k == name) {
                *n += 1;
            } else {
                tools.push((name, 1));
            }
            if matches!(s(a, "result"), "" | "running") {
                detail = Some(one(s(a, "detail")));
            }
        }
        let parts = tools
            .into_iter()
            .map(|(k, n)| {
                if n > 1 {
                    format!("{k} ×{n}")
                } else {
                    k.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let n = end - start;
        let mut label = format!("{n} tool{}: {parts}", if n > 1 { "s" } else { "" });
        let key = format!("tools:{start}");
        let show = self.unfolded(&key);
        let line = if let Some(t) = detail {
            if !show && !t.is_empty() {
                label += &format!(" · {t}");
            }
            l![
                fold(show),
                " ",
                icon("running", self.spin),
                " ",
                paint(DIM, label)
            ]
        } else {
            l![fold(show), " ", paint(DIM, format!("· {label}"))]
        };
        out.push(Entry::new(&key, line).toggle());
        if show {
            for i in start..end {
                out.push(self.call_line(&self.agent[i], i, &key));
            }
        }
    }

    fn call_line(&self, a: &Value, i: usize, parent: &str) -> Entry {
        let (st, word) = match s(a, "result") {
            "passed" => ("passed", "ok"),
            "failed" => ("failed", "failed"),
            _ => ("running", "running"),
        };
        let mut label = format!("{} {}", one(s(a, "tool")), one(s(a, "detail")));
        let summary = one(s(a, "summary"));
        if !summary.is_empty() {
            label += &format!(" · {summary}");
        }
        Entry::new(
            format!("activity:{i}"),
            l![
                "    ",
                icon(st, self.spin),
                " ",
                paint(state(st, 0).1, word),
                " ",
                paint(DIM, label)
            ],
        )
        .under(parent)
    }

    pub fn log_lines(&self, width: usize) -> Vec<Entry> {
        let mut out = vec![];
        if self.output.is_empty() {
            if let Some(r) = self.running() {
                let d = r
                    .started
                    .map(|t| (self.now - t).max(0) as u64)
                    .unwrap_or(i64::MAX as u64 / 1_000_000);
                out.push(Entry::new(
                    "starting",
                    paint(DIM, format!("{} · {}", r.label, human(d))),
                ));
            }
            return out;
        }
        let mut i = 0;
        let mut source = self.dropped_lines;
        while i < self.output.len() {
            let o = &self.output[i];
            let (step, check) = (s(o, "step"), s(o, "check"));
            let start = i;
            while i < self.output.len()
                && s(&self.output[i], "step") == step
                && s(&self.output[i], "check") == check
            {
                i += 1;
            }
            let group = &self.output[start..i];
            let lines = group
                .iter()
                .map(|e| s(e, "output"))
                .collect::<Vec<_>>()
                .join("\n");
            let first_source = source;
            source += lines.split('\n').count();
            let texts = text(
                "  ".into(),
                &lines,
                width,
                if start == 0 { self.fence } else { None },
            );
            let key = format!("log:{step}/{check}");
            if let Some(r) = self.command(step, check) {
                let mut header = r.clone();
                header.child = false;
                let show = self.unfolded(&key);
                let mut label = L::from(r.label.clone());
                if !show && let Some((_, l)) = texts.first().filter(|(_, l)| l.width() > 2) {
                    label = l![label, " · ", L::from(l.spans[1..].to_vec())];
                }
                let row = self.row_line(&header, label, width.saturating_sub(6));
                out.push(Entry::new(&key, l![fold(show), " ", row]).toggle());
                if !show {
                    continue;
                }
            }
            for (src, line) in texts {
                out.push(Entry::new(format!("{key}:{}", first_source + src), line).under(&key));
            }
        }
        out
    }
}
