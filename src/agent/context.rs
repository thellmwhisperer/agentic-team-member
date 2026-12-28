//! Token counts come from events. The window is supplied by the harness.
use super::*;
use std::io::{BufRead, BufReader, Read};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread;

fn num(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
fn sum(v: &Value, keys: &[&str]) -> u64 {
    keys.iter().map(|&k| num(&v[k])).sum()
}
fn read(data: &[u8]) -> Value {
    serde_json::from_slice(data).unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Codex {
    file: Option<BufReader<fs::File>>,
    pending: Vec<u8>,
}
fn find_session(path: &Path, depth: u8, suffix: &str) -> Option<fs::File> {
    let mut entries = fs::read_dir(path).ok()?.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|d| d.file_name());
    for entry in entries {
        if depth > 0 {
            if let Some(file) = find_session(&entry.path(), depth - 1, suffix) {
                return Some(file);
            }
        } else {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("rollout-") && name.ends_with(suffix) {
                return fs::File::open(entry.path()).ok();
            }
        }
    }
    None
}
impl Codex {
    pub fn read(
        &mut self,
        call: &Call,
        session: &str,
        last: &mut Value,
        live: &mut dyn FnMut(Value),
    ) {
        if session.is_empty() {
            return;
        }
        if self.file.is_none() {
            let mut home = call.variable("CODEX_HOME");
            if home.is_empty() {
                home = format!("{}/.codex", call.variable("HOME"))
            }
            self.file = find_session(
                &Path::new(&home).join("sessions"),
                3,
                &format!("-{session}.jsonl"),
            )
            .map(BufReader::new);
        }
        let Some(file) = self.file.as_mut() else {
            return;
        };
        while let Ok(n) = file.read_until(b'\n', &mut self.pending) {
            if n == 0 || !self.pending.ends_with(b"\n") {
                break;
            }
            let e = read(&self.pending);
            self.pending.clear();
            let info = &e["payload"]["info"];
            let used = num(&info["last_token_usage"]["total_tokens"]);
            if e["type"] == "event_msg" && e["payload"]["type"] == "token_count" && used > 0 {
                *last = json!({"used":used,"window":num(&info["model_context_window"])});
                live(json!({"context":last}))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Context {
    model: String,
    extensions: Vec<String>,
}
type Windows = BTreeMap<String, Arc<OnceLock<u64>>>;
static WINDOWS: LazyLock<Mutex<Windows>> = LazyLock::new(Default::default);
fn cached(key: String) -> Arc<OnceLock<u64>> {
    WINDOWS.lock().unwrap().entry(key).or_default().clone()
}
fn probe(mut cmd: Command, hello: bool) -> Vec<u8> {
    let Ok(mut child) = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return vec![];
    };
    let mut input = child.stdin.take().unwrap();
    if hello {
        let _ = input.write_all(HELLO.as_bytes());
    }
    drop(input);
    let mut output = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = output.read_to_end(&mut bytes);
        bytes
    });
    let start = Instant::now();
    while let Ok(None) = child.try_wait() {
        if start.elapsed().as_secs() >= if hello { 120 } else { 20 } {
            let _ = child.kill();
            let _ = child.wait();
            return vec![];
        }
        thread::sleep(Duration::from_millis(5));
    }
    reader.join().unwrap_or_default()
}
fn claude(call: &Call, model: &str, background: bool) -> u64 {
    if model.is_empty() {
        return 0;
    }
    let mut cmd = crate::launch::command("claude");
    cmd.args([
        "-p",
        "--output-format",
        "json",
        "--setting-sources",
        "project",
        "--strict-mcp-config",
        "--tools",
        "",
        "--no-session-persistence",
        "--model",
        model,
    ])
    .env_remove("CLAUDE_CODE_CHILD_SESSION")
    .envs(&call.env);
    // Runs with different environments can get different windows.
    let vars = cmd.get_envs().collect::<Vec<_>>();
    let cache = cached(format!("claude\0{model}\0{vars:?}"));
    let model = model.to_string();
    let ask = move || {
        let Ok(dir) = tempdir("window") else { return 0 };
        cmd.current_dir(&dir);
        let n = num(&read(&probe(cmd, true))["modelUsage"][&model]["contextWindow"]);
        let _ = fs::remove_dir_all(dir);
        n
    };
    if background {
        thread::spawn(move || {
            cache.get_or_init(ask);
        });
        0
    } else {
        *cache.get_or_init(ask)
    }
}

impl Context {
    pub fn new(args: &[String], call: &Call) -> Self {
        let mut model = s(&call.cfg["model"]).to_string();
        let mut extensions = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            if let Some(v) = arg
                .strip_prefix("-m=")
                .or_else(|| arg.strip_prefix("--model="))
            {
                model = v.to_owned();
            } else if let Some(v) = args.get(i + 1) {
                if matches!(arg.as_str(), "-m" | "--model") {
                    model = v.clone()
                }
                if matches!(arg.as_str(), "-e" | "--extension") {
                    extensions.extend(["-e".into(), v.clone()])
                }
            }
        }
        model.truncate(model.find('#').unwrap_or(model.len()));
        Self { model, extensions }
    }
    fn pi(&self, call: &Call, provider: &str, model: &str) -> u64 {
        if provider.is_empty() || model.is_empty() {
            return 0;
        }
        let mut dir = call.variable("PI_CODING_AGENT_DIR");
        if dir.is_empty() {
            dir = format!("{}/.pi/agent", call.variable("HOME"))
        }
        let cfg = read(&fs::read(Path::new(&dir).join("models.json")).unwrap_or_default());
        for m in arr(&cfg["providers"][provider]["models"]) {
            if m["id"] == model && num(&m["contextWindow"]) > 0 {
                return num(&m["contextWindow"]);
            }
        }
        let key = format!(
            "pi\0{dir}\0{}\0{provider}\0{model}\0{:?}",
            call.clone.display(),
            self.extensions
        );
        *cached(key).get_or_init(|| {
            let mut cmd = crate::launch::command("pi");
            cmd.args(["--offline", "--no-extensions"])
                .args(&self.extensions)
                .args(["--list-models", model])
                .current_dir(call.clone)
                .env_remove("CLAUDE_CODE_CHILD_SESSION")
                .envs(&call.env);
            for line in String::from_utf8_lossy(&probe(cmd, false)).lines() {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                if fields.len() > 2 && fields[0] == provider && fields[1] == model {
                    let n = fields[2];
                    let (n, mul) = if let Some(v) = n.strip_suffix('K') {
                        (v, 1e3)
                    } else if let Some(v) = n.strip_suffix('M') {
                        (v, 1e6)
                    } else {
                        (n, 1.)
                    };
                    return (n.parse::<f64>().unwrap_or(0.) * mul).round() as u64;
                }
            }
            0
        })
    }
    fn opencode(&self, call: &Call) -> u64 {
        let key = format!("opencode\0{}\0{}", call.clone.display(), self.model);
        *cached(key).get_or_init(|| {
            let mut cmd = crate::launch::command("opencode");
            let default = self.model.is_empty();
            cmd.args([
                "api",
                "--standalone",
                if default {
                    "model.default"
                } else {
                    "model.list"
                },
            ])
            .current_dir(call.clone)
            .env_remove("CLAUDE_CODE_CHILD_SESSION")
            .envs(&call.env);
            let response = read(&probe(cmd, false));
            let data = &response["data"];
            if default {
                return num(&data["limit"]["context"]);
            }
            for m in arr(data) {
                if self.model
                    == format!(
                        "{}/{}",
                        first(&[s(&m["providerID"]), s(&m["providerId"])]),
                        s(&m["id"])
                    )
                {
                    return num(&m["limit"]["context"]);
                }
            }
            0
        })
    }
    pub fn used(&self, call: &Call, e: &Value, observed: &str) -> Option<Value> {
        let m = &e["message"];
        let u = &m["usage"];
        let acp = &e["params"]["update"];
        let (used, window) = match (call.harness, s(&e["type"])) {
            ("hermes", _)
                if e["method"] == "session/update" && acp["sessionUpdate"] == "usage_update" =>
            {
                (num(&acp["used"]), num(&acp["size"]))
            }
            ("opencode", "step_finish") => {
                let t = &e["part"]["tokens"];
                let n = sum(t, &["input", "output", "reasoning"])
                    + sum(&t["cache"], &["read", "write"]);
                if n == 0 {
                    return None;
                }
                (n, self.opencode(call))
            }
            ("pi", "message_start" | "message_end") if m["role"] == "assistant" => {
                let n = sum(u, &["input", "output", "cacheRead", "cacheWrite"]);
                if n == 0 {
                    return None;
                }
                (n, self.pi(call, s(&m["provider"]), s(&m["model"])))
            }
            ("claude", "system") if e["subtype"] == "init" => {
                claude(call, s(&e["model"]), true);
                return None;
            }
            ("claude", "assistant") if m["role"] == "assistant" => {
                let n = sum(
                    u,
                    &[
                        "input_tokens",
                        "output_tokens",
                        "cache_creation_input_tokens",
                        "cache_read_input_tokens",
                    ],
                );
                if n == 0 {
                    return None;
                }
                (n, claude(call, first(&[s(&m["model"]), observed]), false))
            }
            _ => return None,
        };
        (used > 0).then(|| json!({"used":used,"window":window}))
    }
}
