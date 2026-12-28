//! Native worker calls, including the return trip for a rejected report.
use crate::{arr, s};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

mod context;
mod guard;
mod process;
mod scratch;
mod stream;
pub use process::{Control, Interrupt, interrupt, kill_tree, own_group};
pub use scratch::{remove_scratch, sweep};

fn first<'a>(values: &[&'a str]) -> &'a str {
    values.iter().copied().find(|v| !v.is_empty()).unwrap_or("")
}
fn shown(path: &Path) -> &str {
    path.to_str().unwrap_or_default()
}
fn encoded(mut value: Value) -> String {
    value.sort_all_objects();
    crate::line(&value)
}
fn open_error(path: &Path, e: io::Error) -> String {
    crate::config::io_error("open", path, e)
}

// Codex's -c value includes the quotes. Match strconv.Quote for embedded
// control characters and non-printing Unicode in the supplied prompt.
fn quoted(text: &str) -> String {
    use std::fmt::Write;
    static NONPRINT: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[\p{C}\p{Z}]").unwrap());
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            c if c.is_ascii_control() => write!(out, "\\x{:02x}", c as u32).unwrap(),
            c if c.is_ascii() || !NONPRINT.is_match(c.encode_utf8(&mut [0; 4])) => out.push(c),
            c if (c as u32) < 0x10000 => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => write!(out, "\\U{:08x}", c as u32).unwrap(),
        }
    }
    out.push('"');
    out
}

pub struct ResultData {
    pub ev: Value,
    pub error: String,
    pub ask: bool,
    pub session: String,
    pub report: Value,
}

struct Call<'a> {
    cfg: &'a Value,
    harness: &'a str,
    clone: &'a Path,
    scratch: PathBuf,
    name: &'a str,
    log: PathBuf,
    final_path: PathBuf,
    prompt: String,
    skill: String,
    env: BTreeMap<String, String>,
    rule: Option<PathBuf>,
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.rule.take() {
            let _ = fs::remove_file(path);
        }
    }
}
impl<'a> Call<'a> {
    fn new(cfg: &'a Value, clone: &'a Path, dir: &Path, name: &'a str) -> Self {
        let harness = s(&cfg["harness"]);
        let env = arr(&cfg["harnesses"][harness]["env"])
            .iter()
            .chain(arr(&cfg["env"]))
            .filter_map(|v| s(v).split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        Self {
            cfg,
            harness,
            clone,
            scratch: PathBuf::new(),
            name,
            log: dir.join(format!("{name}.jsonl")),
            final_path: dir.join(if name == "hello" {
                "final.md".into()
            } else {
                format!("{name}.final.md")
            }),
            prompt: s(&cfg["texts"]["system-md"]).to_owned(),
            skill: String::new(),
            env,
            rule: None,
        }
    }
    fn cursor_rule(&self) -> PathBuf {
        self.clone
            .join(".cursor/rules")
            .join(format!("atm-system-prompt-{}.mdc", process::marker()))
    }
    fn prepare(&mut self, brief: &str) -> Result<String, String> {
        let texts = &self.cfg["texts"];
        let dir = self.log.parent().unwrap();
        if self.name != "ponytail" && self.name != "hello" {
            self.scratch = dir.join("worker-scratch");
            if self.cfg["limits"]["scratch_per_call"] != false {
                scratch::clear(&self.scratch).map_err(|e| open_error(&self.scratch, e))?;
            }
            fs::create_dir_all(&self.scratch).map_err(|e| open_error(&self.scratch, e))?;
            self.env
                .insert("TMPDIR".into(), shown(&self.scratch).to_owned());
        }
        let skill = match self.name {
            "hello" => "ponytail",
            "ponytail" if texts["ponytail-review-skill"] != "" => "ponytail-review",
            _ => "",
        };
        let skill_text = s(&texts[format!("{skill}-skill")]);
        if matches!(self.harness, "antigravity" | "hermes") {
            if !skill.is_empty() && self.name != "hello" {
                let suffix = crate::brief::render(
                    s(&texts["acp-skill"]),
                    &json!({"Name":skill,"Text":skill_text}),
                )?;
                return Ok(format!("{brief}{suffix}"));
            }
        } else if matches!(self.name, "hello" | "ponytail") {
            // Go installs the review skill both before the snapshot and at
            // invocation. Each installation appends an exclusion to Git.
            self.skill = place_skill(self.clone, self.harness, skill, skill_text)?;
        }
        if let Some(extra) = texts["system-prompt"].as_str() {
            self.prompt.push_str("\n\n");
            self.prompt.push_str(extra);
        }
        Ok(brief.to_owned())
    }
    fn system_environment(&mut self) -> Result<(), String> {
        if self.cfg["texts"]["system-prompt"].is_string() {
            match self.harness {
                "cursor" => {
                    let path = self.cursor_rule();
                    let parent = path.parent().unwrap();
                    fs::create_dir_all(parent).map_err(|e| {
                        if parent.is_file() {
                            format!("mkdir {}: not a directory", parent.display())
                        } else {
                            crate::config::io_error("mkdir", parent, e)
                        }
                    })?;
                    let mut create = || -> io::Result<()> {
                        let mut f = OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .mode(0o600)
                            .open(&path)?;
                        self.rule = Some(path.clone());
                        write!(f, "---\nalwaysApply: true\n---\n{}", self.prompt)?;
                        exclude(self.clone, "/.cursor/rules/atm-system-prompt-*.mdc")
                    };
                    create().map_err(|e| open_error(&path, e))?;
                }
                "opencode" => {
                    let path = self.log.parent().unwrap().join("system-prompt.md");
                    OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .mode(0o600)
                        .open(&path)
                        .and_then(|mut f| f.write_all(self.prompt.as_bytes()))
                        .map_err(|e| open_error(&path, e))?;
                    let key = "OPENCODE_CONFIG_CONTENT";
                    let raw = self.variable(key);
                    let mut cfg: Value =
                        serde_json::from_str(first(&[&raw, "{}"])).map_err(|e| {
                            if e.is_eof() {
                                "unexpected end of JSON input".to_owned()
                            } else {
                                e.to_string()
                            }
                        })?;
                    if cfg.is_null() {
                        cfg = json!({})
                    }
                    if !cfg.is_object() {
                        let kind = match cfg {
                            Value::Array(_) => "array",
                            Value::String(_) => "string",
                            Value::Bool(_) => "bool",
                            _ => "number",
                        };
                        return Err(format!(
                            "json: cannot unmarshal {kind} into Go value of type map[string]interface {{}}"
                        ));
                    }
                    let mut instructions = arr(&cfg["instructions"]).to_vec();
                    instructions.push(json!(path));
                    cfg["instructions"] = json!(instructions);
                    self.env.insert(key.into(), encoded(cfg));
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn variable(&self, key: &str) -> String {
        self.env
            .get(key)
            .cloned()
            .or_else(|| crate::launch::variable(key))
            .unwrap_or_default()
    }
    fn argv(&self, brief: &str, session: &str) -> (Vec<String>, String) {
        let h = self.harness;
        let mut policy = arr(&self.cfg["harnesses"][h]["args"])
            .iter()
            .map(s)
            .collect::<Vec<_>>();
        let mut args = vec![];
        let model = s(&self.cfg["model"]);
        let effort = s(&self.cfg["effort"]);
        let print = format!("--print={brief}");
        match h {
            "claude" => args.extend([
                "claude",
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
            ]),
            "codex" => args.extend(["codex", "exec", "--json", "-C", shown(self.clone)]),
            "opencode" => {
                if let Some(i) = policy.iter().position(|v| *v == "--standalone") {
                    args.extend(["opencode", "--standalone", "run"]);
                    policy.remove(i);
                } else {
                    args.extend(["opencode", "run"])
                }
            }
            "cursor" => args.extend(["cursor-agent", "-p", "--output-format", "stream-json"]),
            "antigravity" => args.extend(["agy", &print, "--output-format", "stream-json"]),
            "pi" => args.extend(["pi", "--mode", "rpc"]),
            _ => args.push("hermes"),
        }
        args.extend(policy);
        let mut args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        let mut pair = |flag: &str, value: &str, always: bool| {
            if always || !value.is_empty() {
                args.extend([flag.to_owned(), value.to_owned()]);
            }
        };
        match h {
            "claude" | "pi" => {
                if h == "pi" {
                    pair("--skill", &self.skill, false)
                }
                pair("--append-system-prompt", &self.prompt, true);
                pair("--model", model, false);
                pair(
                    if h == "pi" { "--thinking" } else { "--effort" },
                    effort,
                    false,
                );
            }
            "codex" => {
                pair("-o", shown(&self.final_path), true);
                for (key, v) in [
                    ("developer_instructions", self.prompt.as_str()),
                    ("model", model),
                    ("model_reasoning_effort", effort),
                ] {
                    if !v.is_empty() || key == "developer_instructions" {
                        pair("-c", &format!("{key}={}", quoted(v)), true)
                    }
                }
            }
            "opencode" => {
                pair("--format", "json", true);
                let variant = if effort.is_empty() {
                    model.to_owned()
                } else {
                    format!("{}#{effort}", model.split('#').next().unwrap())
                };
                pair("-m", &variant, false);
            }
            "cursor" => {
                pair("--workspace", shown(self.clone), true);
                pair("--model", model, false);
            }
            "antigravity" => {
                pair("--model", model, false);
                pair("--effort", effort, false);
            }
            _ => args.push("acp".into()),
        }
        args.extend(
            arr(&self.cfg["harness_arg"])
                .iter()
                .map(|v| s(v).to_owned()),
        );
        if !session.is_empty() {
            match h {
                "pi" => args.extend(["--session".to_owned(), session.into()]),
                "claude" | "cursor" => args.extend(["--resume".to_owned(), session.into()]),
                "codex" => {
                    let mut old = args.split_off(2).into_iter();
                    args.push("resume".into());
                    while let Some(arg) = old.next() {
                        let (flag, inline) = arg
                            .split_once('=')
                            .map_or((arg.as_str(), None), |(a, b)| (a, Some(b.to_owned())));
                        if matches!(flag, "-C" | "--cd" | "-s" | "--sandbox") {
                            let val = inline.or_else(|| old.next()).unwrap_or_default();
                            if matches!(flag, "-s" | "--sandbox") {
                                args.extend([
                                    "-c".into(),
                                    format!("sandbox_mode={}", quoted(&val)),
                                ]);
                            }
                        } else {
                            args.push(arg)
                        }
                    }
                    args.push(session.to_owned());
                }
                _ => {}
            }
        }
        if h == "codex" {
            args.push("-".into())
        }
        (
            args,
            if h == "antigravity" {
                String::new()
            } else {
                brief.to_owned()
            },
        )
    }
}

fn exclude(clone: &Path, rule: &str) -> io::Result<()> {
    let path = clone.join(".git/info/exclude");
    fs::create_dir_all(path.parent().unwrap())?;
    writeln!(
        OpenOptions::new().append(true).create(true).open(path)?,
        "\n{rule}"
    )
}

fn skill_base(harness: &str) -> Option<&'static str> {
    Some(match harness {
        "claude" => ".claude/skills",
        "codex" => ".agents/skills",
        "opencode" => ".opencode/skills",
        "pi" => ".atm/skills",
        "cursor" => ".cursor/skills",
        _ => return None,
    })
}
pub fn place_skill(clone: &Path, harness: &str, skill: &str, text: &str) -> Result<String, String> {
    let Some(base) = skill_base(harness) else {
        return Ok(String::new());
    };
    if skill.is_empty() {
        for name in ["ponytail", "ponytail-review"] {
            let rel = format!("{base}/{name}");
            let files = crate::launch::command("git")
                .args(["ls-files", "--", &rel])
                .current_dir(clone)
                .output()
                .map_err(|e| e.to_string())?;
            if !files.status.success() {
                return Err(String::from_utf8_lossy(&files.stderr).trim().into());
            }
            if files.stdout.is_empty() {
                let path = clone.join(&rel);
                if let Ok(md) = path.symlink_metadata() {
                    if md.is_dir() {
                        fs::remove_dir_all(&path)
                    } else {
                        fs::remove_file(&path)
                    }
                    .map_err(|e| open_error(&path, e))?;
                }
            }
        }
        Ok(String::new())
    } else {
        let rel = format!("{base}/{skill}");
        let dir = clone.join(&rel);
        fs::create_dir_all(&dir)
            .and_then(|_| fs::write(dir.join("SKILL.md"), text))
            .and_then(|_| exclude(clone, &format!("/{rel}/")))
            .map_err(|e| open_error(&dir, e))?;
        Ok(shown(&dir).into())
    }
}

fn last_object(text: &str) -> Option<(usize, Value)> {
    let mut last = None;
    let mut offset = 0;
    while let Some(i) = text[offset..].find('{') {
        offset += i;
        let mut dec = serde_json::Deserializer::from_str(&text[offset..]).into_iter::<Value>();
        if let Some(Ok(mut obj)) = dec.next() {
            obj.sort_all_objects();
            last = Some((offset, obj));
            offset += dec.byte_offset();
        } else {
            offset += 1
        }
    }
    last
}

fn validate(call: &Call, report: &Value) -> Result<(), String> {
    if report.is_null() {
        return Err("agent left no report: no JSON object in its final message".into());
    }
    if call.name != "ponytail" {
        return if call.cfg["checks"]["require_test_file"] != false
            && !report["test_file"].is_string()
        {
            Err("agent report has no test_file".into())
        } else {
            Ok(())
        };
    }
    let invalid = |msg: &str| format!("invalid ponytail report: {msg}");
    let strict = |v: &Value, fields: &[&str]| {
        if let Some(k) = v.as_object().and_then(|m| {
            m.keys()
                .find(|k| !fields.iter().any(|f| k.eq_ignore_ascii_case(f)))
        }) {
            return Err(invalid(&format!("json: unknown field {k:?}")));
        }
        Ok(())
    };
    strict(report, &["findings", "summary"])?;
    if !report["findings"].is_array() || !report["summary"].is_string() {
        return Err(invalid("want findings and summary"));
    }
    for f in arr(&report["findings"]) {
        strict(f, &["file", "family", "finding", "issue_sentence"])?;
        let (path, family, desc) = (s(&f["file"]), s(&f["family"]), s(&f["finding"]));
        if !arr(&call.cfg["diff_files"]).iter().any(|v| v == path) {
            return Err(invalid(&format!("{path:?} is not a file of the diff")));
        }
        if !arr(&call.cfg["ponytail"]["families"])
            .iter()
            .any(|v| v == family)
        {
            return Err(invalid(&format!("{family:?} is not a slop family")));
        }
        if desc.is_empty() || desc.contains(['\r', '\n']) {
            return Err(invalid(&format!("finding {desc:?} is not one line")));
        }
    }
    Ok(())
}

impl ResultData {
    fn report_call(&mut self, call: &Call, stream: &stream::Stream) -> Option<String> {
        let h = call.harness;
        let log = shown(&call.log);
        let exit = &stream.exit;
        self.ev["agent_model"] = json!(stream.model);
        if !stream.session.is_empty() {
            self.ev["session_id"] = json!(stream.session)
        }
        if call.name != "ponytail" {
            let prev = self.ev["context"]["compactions"].as_u64().unwrap_or(0);
            if !stream.last.is_null() {
                self.ev["context"] = stream.last.clone()
            }
            if h == "pi" && !self.ev["context"].is_null() {
                self.ev["context"]["compactions"] = json!(prev + stream.compactions);
            }
        }
        let mut invalid = None;
        let mut error = if !stream.reach.is_empty() {
            self.ask = true;
            format!(
                "{exit}; the agent reached outside its clone: {}; log: {log}",
                stream.reach
            )
        } else if !stream.cause.is_empty() {
            self.ask = stream.cause.starts_with("exit code ") || stream.cause.starts_with("hung: ");
            format!("{}; log: {log}", stream.cause)
        } else if !stream.failure.is_empty() {
            format!("{exit}; log: {log}")
        } else {
            let report = last_object(&stream.final_text).map_or(Value::Null, |(_, o)| o);
            invalid = validate(call, &report).err();
            self.ev["report"] = report;
            let Some(why) = invalid.as_ref() else {
                self.ev.as_object_mut().unwrap().remove("exit");
                self.ev.as_object_mut().unwrap().remove("tail");
                self.error.clear();
                return None;
            };
            format!("{exit}; {why}; log: {log}")
        };
        if !stream.failure.is_empty() && stream.reach.is_empty() {
            error = if h == "pi" {
                format!("{exit}; pi: {}; log: {log}", stream.failure)
            } else {
                format!("{error}; {h}: {}", stream.failure)
            };
        }
        if !exit.is_empty() {
            self.ev["exit"] = json!(exit);
            self.ev["tail"] = json!(stream.tail.join("\n"));
        }
        self.error = error;
        invalid
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    cfg: &Value,
    clone: &Path,
    dir: &Path,
    name: &str,
    brief: &str,
    resume_session: &str,
    live: &mut dyn FnMut(Value),
    control: &Control,
) -> ResultData {
    let mut call = Call::new(cfg, clone, dir, name);
    let mut out = ResultData {
        ev: if name.starts_with("agent-after-") {
            json!({})
        } else {
            json!({"log":call.log})
        },
        error: String::new(),
        ask: false,
        session: String::new(),
        report: Value::Null,
    };
    let mut invoke = || -> Result<(), String> {
        let mut text = call.prepare(brief)?;
        let mut session = resume_session.to_owned();
        let retries = if matches!(name, "worker" | "ponytail") && session.is_empty() {
            cfg["decisions"]["report_retries"].as_u64().unwrap_or(1)
        } else {
            0
        };
        for attempt in 0..=retries {
            let stream = process::execute(&mut call, &text, &session, attempt > 0, live, control)?;
            let Some(why) = out.report_call(&call, &stream) else {
                return Ok(());
            };
            if attempt == 0 && matches!(name, "worker" | "ponytail") {
                out.ev["rejected"] = json!(why)
            }
            if attempt == retries {
                break;
            }
            let rejection = encoded(json!({"error":why,"type":"report_rejected"}));
            OpenOptions::new()
                .append(true)
                .open(&call.log)
                .and_then(|mut f| writeln!(f, "{rejection}"))
                .map_err(|e| open_error(&call.log, e))?;
            text=cfg["texts"]["rejection-message"].as_str().map(str::to_owned).unwrap_or_else(
                ||format!("Your final message was rejected: {why}. Reply with only the JSON object the brief asks for, nothing else."));
            if text.is_empty() {
                break;
            }
            session = s(&out.ev["session_id"]).into();
            if session.is_empty() || !matches!(call.harness, "pi" | "claude" | "cursor" | "codex") {
                text = format!("{}\n{text}", stream.final_text);
            }
        }
        if name != "ponytail" {
            out.error.clear();
            out.ev["report"] = json!("missing");
            out.ev.as_object_mut().unwrap().remove("exit");
            out.ev.as_object_mut().unwrap().remove("tail");
        }
        Ok(())
    };
    if let Err(e) = invoke() {
        out.error = e
    }
    out.session = s(&out.ev["session_id"]).into();
    if out.ev["report"].is_object() {
        out.report = out.ev["report"].clone()
    }
    out
}

const HELLO: &str = "Reply with the single word OK and nothing else.";
fn tempdir(name: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let path = std::env::temp_dir().join(format!("atm-{name}-{}", process::marker()));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}
pub fn hello(cfg: &Value) -> Result<String, String> {
    let dir = tempdir("hello").map_err(|e| e.to_string())?;
    let check = || -> Result<String, String> {
        let init = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .output()
            .map_err(|e| e.to_string())?;
        if !init.status.success() {
            return Err(String::from_utf8_lossy(&init.stderr).trim().into());
        }
        let mut cfg = cfg.clone();
        crate::brief::texts(&mut cfg, &Value::Null, &Value::Null)?;
        let mut call = Call::new(&cfg, &dir, &dir, "hello");
        call.prepare(HELLO)?;
        let start = Instant::now();
        let stream = process::execute(
            &mut call,
            HELLO,
            "",
            false,
            &mut |_| {},
            &Control::default(),
        )?;
        let took = start.elapsed();
        let tail = stream
            .tail
            .iter()
            .map(|line| serde_json::from_str::<String>(line).unwrap_or_else(|_| line.clone()))
            .collect::<Vec<_>>()
            .join(" | ");
        let err = if !stream.cause.is_empty() {
            stream.cause.replacen("signal ", "signal: ", 1)
        } else if matches!(call.harness, "cursor" | "antigravity") && !stream.failure.is_empty() {
            stream.failure
        } else if stream.tail.is_empty() {
            "silent".into()
        } else if !stream.final_text.contains("OK") {
            "no OK in its final message".into()
        } else {
            return Ok(crate::human(took));
        };
        Err(format!("{err}: {tail}"))
    };
    let result = check();
    let _ = fs::remove_dir_all(dir);
    result
}

#[cfg(test)]
mod twins;
