//! ATM's layered configuration. The merged value uses YAML key names, with
//! durations in nanoseconds and the source of the write policy alongside it.
use regex::Regex;
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

mod changes;
pub use changes::check_changes;

const REQUIRED: [&str; 7] = [
    "install",
    "test",
    "typecheck",
    "lint",
    "test_patterns",
    "docs_patterns",
    "delivery",
];
const HARNESSES: [&str; 7] = [
    "claude",
    "codex",
    "opencode",
    "pi",
    "cursor",
    "antigravity",
    "hermes",
];
const DURATIONS: [&str; 10] = [
    "hang",
    "helper_timeout",
    "checks_timeout",
    "delivery_timeout",
    "agent_timeout",
    "scratch_retention",
    "server_idle",
    "hello_limit",
    "plan_remind",
    "plan_poll",
];

pub fn home() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "$HOME is not defined".to_string())
}
pub fn share_dir() -> Result<PathBuf, String> {
    let arg = PathBuf::from(env::args_os().next().unwrap_or_default());
    let exe = env::current_exe().map_err(|e| io_error("cannot find", &arg, e))?;
    let path = exe
        .canonicalize()
        .map_err(|e| io_error("cannot read", &exe, e))?;
    Ok(path
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new("/"))
        .join("share/atm"))
}
pub fn io_error(action: &str, path: &Path, err: io::Error) -> String {
    let msg = err.to_string();
    let message = msg.split(" (os error ").next().unwrap().to_lowercase();
    let action = if action == "open" && err.kind() == io::ErrorKind::IsADirectory {
        "read"
    } else {
        action
    };
    format!("{action} {}: {message}", path.display())
}
pub fn share(name: &str) -> Result<String, String> {
    let path = share_dir()?.join(name);
    fs::read_to_string(&path).map_err(|e| {
        let extra = if e.kind() == io::ErrorKind::NotFound {
            ": install atm with install.sh, which installs its texts beside it"
        } else {
            ""
        };
        io_error("open", &path, e) + extra
    })
}
fn optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error("open", path, e)),
    }
}
fn origin(root: &Path, pattern: &str) -> String {
    crate::launch::command("git")
        .current_dir(root)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            Regex::new(pattern)
                .unwrap()
                .captures(String::from_utf8_lossy(&o.stdout).trim())
                .map(|m| m[1].to_owned())
        })
        .unwrap_or_default()
}
pub fn github_repo() -> String {
    origin(
        Path::new("."),
        r"^(?:[a-z][a-z0-9+.-]*://)?(?:[^/@]+@)?github\.com[:/]([^/]+/[^/]+?)(\.git)?/?$",
    )
}

pub(crate) fn builtin() -> Value {
    static BUILTIN: LazyLock<Value> = LazyLock::new(|| {
        // These are also the built-ins for installations with an older defaults file.
        let mut c: Value =
            serde_yaml::from_str(include_str!("../share/atm/defaults.yaml")).unwrap();
        c["delivery"]["command"] = json!("");
        c["sandbox"]["from"] = json!("");
        c["harnesses"] = json!({"acp_permissions":""});
        for h in HARNESSES {
            c["harnesses"][h] = json!({"args":[],"env":[]});
        }
        c["checks"] = json!({
            "order":["test","e2e","typecheck","lint"],"stop_on_first_red":true,"extra":{},
            "require_change":true,"guard_test_count":true,"test_count_languages":["go"],
            "removal_phrases":["remove","remove the","remove test","remove the test","remove subtest","remove the subtest",
                               "delete","delete the","delete test","delete the test","delete subtest","delete the subtest"],
            "require_test_file":true,"failure_tail_lines":60,"agent_tail_lines":20,
            "restore_ignored_files":true,"coverage_env":"e2e",
            "preflight":["base_green","worker_files","delivery","compile"],"base_green_workflows":[]
        });
        for k in DURATIONS {
            c["limits"][k] = json!(duration(c["limits"][k].as_str().unwrap()).unwrap());
        }
        c["decisions"]["answer_timeout"] = json!(0);
        c
    });
    BUILTIN.clone()
}

pub(crate) fn duration(text: &str) -> Option<i64> {
    let neg = text.starts_with('-');
    let mut rest = text.strip_prefix(['-', '+']).unwrap_or(text);
    if rest == "0" {
        return Some(0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut total = 0i128;
    while !rest.is_empty() {
        let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let n = rest[..rest.len() - digits.len()].parse::<i128>().ok();
        rest = digits;
        let mut frac = 0f64;
        if let Some(f) = rest.strip_prefix('.') {
            rest = f.trim_start_matches(|c: char| c.is_ascii_digit());
            let len = f.len() - rest.len();
            if len == 0 && n.is_none() {
                return None;
            }
            frac = format!("0.{}", &f[..len]).parse().ok()?;
        } else if n.is_none() {
            return None;
        }
        let (unit, scale) = [
            ("ns", 1i128),
            ("us", 1_000),
            ("µs", 1_000),
            ("μs", 1_000),
            ("ms", 1_000_000),
            ("s", 1_000_000_000),
            ("m", 60_000_000_000),
            ("h", 3_600_000_000_000),
        ]
        .into_iter()
        .find(|(unit, _)| rest.starts_with(unit))?;
        rest = &rest[unit.len()..];
        total = total
            .checked_add(n.unwrap_or(0).checked_mul(scale)?)?
            .checked_add((frac * scale as f64) as i128)?;
    }
    i64::try_from(if neg { -total } else { total }).ok()
}

struct Layer<'a> {
    path: &'a str,
    text: &'a str,
    data: Value,
}
impl<'a> Layer<'a> {
    fn new(path: &'a str, b: &'a [u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(b)
            .map_err(|_| format!("{path}: yaml: invalid leading UTF-8 octet"))?;
        let mut y: serde_yaml::Value = serde_yaml::from_slice(b).map_err(|e| {
            let s = e.to_string();
            if let Some((_, key)) = s.split_once("duplicate entry with key \"") {
                let key = key.split('"').next().unwrap_or_default();
                let mut lines = text.lines().enumerate()
                    .filter(|(_, line)| line.trim_start().starts_with(&format!("{key}:")))
                    .map(|(i, _)| i+1);
                let first = lines.next().unwrap_or(1);
                let line = lines.next().unwrap_or(first);
                return format!("{path}: yaml: unmarshal errors:\n  line {line}: mapping key {key:?} already defined at line {first}");
            }
            let line = e.location().map(|l| l.line()).unwrap_or(1).min(text.lines().count().max(1));
            let reason = if s.contains("did not find expected node content") {
                "did not find expected node content"
            } else {
                s.split(" at line ").next().unwrap_or(&s)
            };
            format!("{path}: yaml: line {line}: {reason}")
        })?;
        y.apply_merge().map_err(|e| format!("{path}: yaml: {e}"))?;
        let data = if y.is_null() {
            json!({})
        } else {
            serde_json::to_value(y).map_err(|e| format!("{path}: {e}"))?
        };
        Ok(Self { path, text, data })
    }
    fn line(&self, key: &str) -> usize {
        self.text
            .lines()
            .position(|l| l.contains(&format!("{key}:")))
            .unwrap_or(0)
            + 1
    }
    fn yaml_error(&self, key: &str, msg: &str) -> String {
        format!(
            "{}: yaml: unmarshal errors:\n  line {}: {msg}",
            self.path,
            self.line(key)
        )
    }
    fn type_error(&self, key: &str, v: &Value, want: &str) -> String {
        let q = char::from(96);
        let kind = match v {
            Value::String(s) => format!("!!str {q}{s}{q}"),
            Value::Bool(n) => format!("!!bool {q}{n}{q}"),
            Value::Number(n) => format!("!!int {q}{n}{q}"),
            Value::Array(_) => "!!seq".to_owned(),
            _ => "!!map".to_owned(),
        };
        self.yaml_error(key, &format!("cannot unmarshal {kind} into {want}"))
    }
    fn merge(&self, c: &mut Value, kind: &str) -> Result<(), String> {
        self.fields(c, &self.data, kind, "")?;
        if !self.data["sandbox"]["write_allowed"].is_null() {
            c["sandbox"]["from"] = json!(self.path)
        }
        Ok(())
    }
    fn fields(&self, c: &mut Value, obj: &Value, kind: &str, parent: &str) -> Result<(), String> {
        let path = self.path;
        let entries = obj
            .as_object()
            .ok_or_else(|| self.type_error(parent, obj, &format!("config.{kind}")))?;
        for (k, v) in entries {
            let key = k.as_str();
            if kind == "machine" && matches!(key, "repository_overrides" | "screen") {
                continue;
            }
            if (c.get(key).is_none() && kind != "extra")
                || key == "ponytail_enabled"
                || (kind == "Sandbox" && key == "from")
                || (kind == "machine" && key == "limits")
            {
                if kind == "machine" {
                    continue;
                }
                if kind == "PonytailRules" {
                    return Err(format!(
                        "{path}: line {}: ponytail has no key {key}",
                        self.line(key)
                    ));
                }
                if kind == "Delivery" {
                    // Delivery is decoded as a separate document in the Go implementation.
                    let line = entries.keys().position(|k| k == key).unwrap_or(0) + 1;
                    return Err(format!(
                        "{path}: yaml: unmarshal errors:\n  line {line}: field {key} not found in type config.rules"
                    ));
                }
                let typename = if kind == "Sandbox" {
                    r#"struct { RestrictWrites config.writeScope "yaml:\"write_allowed\""; From string "yaml:\"-\"" }"#.to_string()
                } else {
                    format!("config.{kind}")
                };
                return Err(
                    self.yaml_error(key, &format!("field {key} not found in type {typename}"))
                );
            }
            if v.is_null() {
                continue;
            }
            if (kind == "Limits" && DURATIONS.contains(&key))
                || (kind == "Decisions" && key == "answer_timeout")
            {
                c[key] = json!(
                    v.as_str()
                        .and_then(duration)
                        .ok_or_else(|| self.type_error(key, v, "time.Duration"))?
                );
                continue;
            }
            match (kind, key) {
                ("Sandbox", "write_allowed") => {
                    if v != "any"
                        && v != &json!(["clone", "scratch"])
                        && v != &json!(["scratch", "clone"])
                    {
                        return Err(format!(
                            "{path}: sandbox.write_allowed: want any or [clone, scratch]"
                        ));
                    }
                    c[key] = v.clone();
                }
                ("Delivery", "commit_hooks") if v != "skip" && v != "run" => {
                    return Err(format!("{path}: delivery.commit_hooks: want skip or run"));
                }
                (_, "delivery") if !v.is_object() && kind != "extra" => {
                    c[key]["command"] = json!(self.scalar(key, v)?)
                }
                (_, "ponytail") if !v.is_object() && kind != "extra" => {
                    let on = self.boolean(key, v)?;
                    if kind == "projectConfig" || kind == "Config" {
                        c["ponytail_enabled"] = json!(on)
                    }
                }
                ("extra", _) => c[key] = json!(self.scalar(key, v)?),
                _ if c[key].is_object() => {
                    let child = match key {
                        "limits" => "Limits",
                        "decisions" => "Decisions",
                        "delivery" => "Delivery",
                        "checks" => "Checks",
                        "ponytail" => "PonytailRules",
                        "harnesses" => "HarnessPolicy",
                        "sandbox" => "Sandbox",
                        "extra" => "extra",
                        _ => "HarnessOptions",
                    };
                    self.fields(&mut c[key], v, child, key)?;
                }
                _ if c[key].is_array() => {
                    let values = v
                        .as_array()
                        .ok_or_else(|| self.type_error(key, v, "[]string"))?;
                    c[key] = json!(
                        values
                            .iter()
                            .filter(|x| !x.is_null())
                            .map(|x| self.scalar(key, x))
                            .collect::<Result<Vec<_>, _>>()?
                    );
                }
                _ if c[key].is_string() => c[key] = json!(self.scalar(key, v)?),
                _ if c[key].is_boolean() => c[key] = json!(self.boolean(key, v)?),
                _ if c[key].is_number() => {
                    let unsigned = key == "max_rechecks";
                    if !v.is_i64() || unsigned && !v.is_u64() {
                        return Err(self.type_error(key, v, if unsigned { "uint" } else { "int" }));
                    }
                    c[key] = v.clone();
                }
                _ => c[key] = v.clone(),
            }
        }
        Ok(())
    }
    fn boolean(&self, key: &str, v: &Value) -> Result<bool, String> {
        match v.as_str() {
            Some("y" | "Y" | "yes" | "Yes" | "YES" | "on" | "ON" | "On") => Ok(true),
            Some("n" | "N" | "no" | "No" | "NO" | "off" | "Off" | "OFF") => Ok(false),
            _ => v.as_bool().ok_or_else(|| self.type_error(key, v, "bool")),
        }
    }
    fn scalar(&self, key: &str, v: &Value) -> Result<String, String> {
        match v {
            Value::String(s) => Ok(s.clone()),
            Value::Number(_) | Value::Bool(_) => Ok(v.to_string()),
            _ => Err(self.type_error(key, v, "string")),
        }
    }
}

fn command_error(c: &Value, path: &str) -> Result<(), String> {
    if c["delivery"]["command"] != "" {
        Err(format!(
            "{path}: delivery.command is a project key: put it in .atm.yaml"
        ))
    } else {
        Ok(())
    }
}
fn installed(c: &mut Value) -> Result<(String, Value), String> {
    let path = share_dir()?.join("defaults.yaml");
    let bytes = optional(&path)?.unwrap_or_default();
    let label = path.display().to_string();
    let layer = Layer::new(&label, &bytes)?;
    layer.merge(c, "installedPolicy")?;
    Ok((label.clone(), layer.data))
}
pub fn installed_limits() -> Result<Value, String> {
    let mut c = builtin();
    installed(&mut c)?;
    Ok(c["limits"].take())
}
pub fn read_limits(root: &Path) -> Result<Value, String> {
    let mut c = json!({"limits":installed_limits()?});
    let path = root.join(".atm.yaml");
    let label = path.display().to_string();
    let bytes = optional(&path)?.unwrap_or_default();
    let mut layer = Layer::new(&label, &bytes)?;
    layer.data = json!({"limits":layer.data["limits"]});
    layer.merge(&mut c, "projectConfig")?;
    validate_limits(&label, &c["limits"])?;
    Ok(c["limits"].take())
}

fn machine(c: &mut Value) -> Result<(String, Value), String> {
    let path = home()?.join(".config/atm/config.yaml");
    let bytes = optional(&path)?.unwrap_or_default();
    let label = path.display().to_string();
    c["harness"] = json!("claude");
    c["model"] = json!("");
    c["effort"] = json!("");
    let layer = Layer::new(&label, &bytes)?;
    layer.merge(c, "machine")?;
    if let Some(screen) = layer.data.get("screen")
        && screen != "keep"
        && screen != "close"
    {
        return Err(format!(
            "{label}: screen {:?}: want close or keep",
            screen.as_str().unwrap_or_default()
        ));
    }
    let mut unknown: Vec<_> = layer
        .data
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .filter(|k| {
            (!matches!(*k, "screen" | "repository_overrides") && c.get(*k).is_none())
                || *k == "limits"
        })
        .collect();
    unknown.sort_unstable();
    for k in unknown {
        if REQUIRED.contains(&k) || matches!(k, "agent_timeout" | "check_timeout") {
            return Err(format!(
                "{label}: {k} is a project key: put it in .atm.yaml"
            ));
        }
        eprintln!("config: ignored key {k}");
    }
    command_error(c, &label)?;
    Ok((label.clone(), layer.data))
}
pub fn keep_screen() -> Result<bool, String> {
    Ok(machine(&mut builtin())?.1["screen"] == "keep")
}

pub fn base_ref(project: &str, source: &[u8]) -> Result<String, String> {
    let layer = Layer::new(project, source)?;
    let v = &layer.data["base_ref"];
    if v.is_null() {
        Ok(String::new())
    } else {
        layer.scalar("base_ref", v)
    }
}
pub fn parse(
    root: &Path,
    project: &str,
    source: Option<&[u8]>,
    flags: &Value,
) -> Result<Value, String> {
    let mut c = builtin();
    load_into(&mut c, root, project, source, flags)?;
    Ok(c)
}
pub fn doctor_config(root: &Path) -> (Value, Result<(), String>) {
    let mut c = builtin();
    let path = root.join(".atm.yaml");
    let result = optional(&path).and_then(|bytes| {
        load_into(
            &mut c,
            root,
            &path.display().to_string(),
            bytes.as_deref(),
            &Value::Null,
        )
    });
    (c, result)
}
// The two defaults files beside the binary, and the `--set` that names their keys.
struct Defaults {
    path: String,
    installed: Value,
    shipped: Value,
}
impl Defaults {
    fn merge(c: &mut Value) -> Result<Self, String> {
        let label = share_dir()?
            .join("harness-defaults.yaml")
            .display()
            .to_string();
        let bytes = share("harness-defaults.yaml")?;
        let shipped = Layer::new(&label, bytes.as_bytes())?;
        shipped.merge(c, "Policy")?;
        let (path, installed) = installed(c)?;
        command_error(c, &path)?;
        Ok(Self {
            path,
            installed,
            shipped: shipped.data,
        })
    }
    fn overrides(&self, c: &mut Value, flags: &Value) -> Result<(), String> {
        for setting in flags["set"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let (key, value) = setting.split_once('=').unwrap_or((setting, ""));
            let find = |v| key.split('.').try_fold(v, |a: &Value, k| a.get(k));
            if find(&self.installed).is_none() && find(&self.shipped).is_none() {
                return Err(format!("--set {key}: {} has no key {key}", self.path));
            }
            let name = format!("--set {setting}");
            // The value is a document of its own, so it cannot add keys beside the one named.
            let mut layer = Layer::new(&name, value.as_bytes())?;
            if find(c).is_some_and(Value::is_object)
                && layer.data.as_object().is_none_or(|v| v.is_empty())
            {
                return Err(format!(
                    "--set {key}: {key} is an area of {}: set one of its keys",
                    self.path
                ));
            }
            layer.data = key.rsplit('.').fold(layer.data, |v, k| json!({(k): v}));
            if layer.data["delivery"].get("command").is_some() {
                return Err(format!(
                    "--set {key}: delivery.command is a project key: put it in .atm.yaml"
                ));
            }
            layer.merge(c, "installedPolicy")?;
        }
        Ok(())
    }
}
/// The `limits.helper_timeout` of the commands that run before the project's
/// configuration is known: the installed one, or the launch's `--set`.
pub fn launch_timeout(flags: &Value) -> Result<u64, String> {
    let mut c = builtin();
    let base = Defaults::merge(&mut c)?;
    base.overrides(&mut c, flags)?;
    c["limits"]["helper_timeout"]
        .as_u64()
        .ok_or_else(|| format!("{}: limits.helper_timeout must be nonnegative", base.path))
}
fn load_into(
    c: &mut Value,
    root: &Path,
    project: &str,
    source: Option<&[u8]>,
    flags: &Value,
) -> Result<(), String> {
    let base = Defaults::merge(c)?;
    let (machine_file, m) = machine(c).inspect_err(|_| c["harness"] = json!(""))?;
    for k in ["install", "test", "e2e", "compile", "typecheck", "lint"] {
        c[k] = json!("")
    }
    for k in ["test_patterns", "docs_patterns"] {
        c[k] = json!([])
    }
    for k in ["agent_timeout", "check_timeout", "test_file"] {
        c[k] = Value::Null
    }
    c["ponytail_enabled"] = json!(true);
    let fallback;
    let yaml;
    let (path, b, kind) = if let Some(b) = source {
        c["base_ref"] = json!("");
        (project, b, "projectConfig")
    } else {
        let key = origin(root, r"[:/]([^/:]+/[^/]+?)(?:\.git)?/?$");
        if key.is_empty() {
            return Err(format!(
                "config incomplete: no .atm.yaml, and origin names no owner/name to look up in {machine_file} repository_overrides"
            ));
        }
        let Some(v) = m["repository_overrides"].get(&key) else {
            return Err(format!(
                "config incomplete: no .atm.yaml, and {machine_file} has no repository_overrides entry for {key}"
            ));
        };
        fallback = format!("{machine_file} repository_overrides.{key}");
        yaml = serde_yaml::to_string(v).map_err(|e| e.to_string())?;
        (fallback.as_str(), yaml.as_bytes(), "Config")
    };
    let layer = Layer::new(path, b)?;
    layer.merge(c, kind)?;
    base.overrides(c, flags)?;
    validate_limits(path, &c["limits"])?;
    validate_decisions(path, &c["decisions"])?;
    let missing: Vec<_> = REQUIRED
        .into_iter()
        .filter(|k| layer.data.get(*k).is_none())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "config incomplete: {path} lacks {}",
            missing.join(", ")
        ));
    }
    validate_checks(&c["checks"])?;
    apply_flags(c, flags)
}
fn validate_limits(path: &str, c: &Value) -> Result<(), String> {
    for k in &DURATIONS[..9] {
        if c[*k].as_i64().unwrap_or(0) < 0 {
            return Err(format!("{path}: limits.{k} must be nonnegative"));
        }
    }
    for k in ["history_runs", "plan_poll"] {
        if c[k].as_i64().unwrap_or(0) <= 0 {
            return Err(format!("{path}: limits.{k} must be positive"));
        }
    }
    if c["plan_depends_heading"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Err(format!(
            "{path}: limits.plan_depends_heading must name a heading"
        ));
    }
    Ok(())
}
fn validate_decisions(path: &str, c: &Value) -> Result<(), String> {
    for k in [
        "report_retries",
        "flaky_reruns",
        "max_fix_rounds",
        "answer_timeout",
    ] {
        if c[k].as_i64().unwrap_or(0) < 0 {
            return Err(format!("{path}: decisions.{k} must be nonnegative"));
        }
    }
    for (k, ok) in [
        ("auto_fix_rows", "install test e2e typecheck lint"),
        ("answers", "approve fix stop"),
        ("askable_steps", "agent checks ponytail delivery"),
        ("resumable_steps", "agent checks ponytail delivery"),
        ("skippable_steps", "checks ponytail delivery"),
    ] {
        for v in c[k].as_array().unwrap() {
            if !ok.split_whitespace().any(|x| v == x) {
                return Err(format!("{path}: decisions.{k}: unknown value {v}"));
            }
        }
    }
    Ok(())
}
fn validate_checks(c: &Value) -> Result<(), String> {
    let mut extras: Vec<_> = c["extra"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    extras.sort_unstable();
    let mut rows = vec!["test", "e2e", "typecheck", "lint"];
    rows.extend_from_slice(&extras);
    for (k, ok) in [
        ("order", rows),
        ("test_count_languages", vec!["go"]),
        ("coverage_env", vec!["e2e", "always", "never"]),
        (
            "preflight",
            vec!["base_green", "worker_files", "delivery", "compile"],
        ),
    ] {
        let values = c[k]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(&c[k]));
        for v in values {
            if !ok.contains(&v.as_str().unwrap_or_default()) {
                return Err(format!("checks.{k}: {v}: want one of [{}]", ok.join(", ")));
            }
        }
    }
    for k in extras {
        if matches!(k, "install" | "test" | "e2e" | "typecheck" | "lint") {
            return Err(format!(
                "checks.extra: {k} is a command of .atm.yaml: give it another name"
            ));
        }
    }
    if c["failure_tail_lines"].as_i64().unwrap() < 0 || c["agent_tail_lines"].as_i64().unwrap() < 0
    {
        return Err("checks: failure_tail_lines and agent_tail_lines want 0 or more".into());
    }
    Ok(())
}
fn apply_flags(c: &mut Value, flags: &Value) -> Result<(), String> {
    if flags["harness"] == "hermes" {
        c["model"] = json!("");
        c["effort"] = json!("")
    }
    for k in ["harness", "model", "effort"] {
        if let Some(v) = flags[k].as_str().filter(|s| !s.is_empty()) {
            c[k] = json!(v)
        }
    }
    let perms = c["harnesses"]["acp_permissions"]
        .as_str()
        .unwrap_or_default();
    if !matches!(
        perms,
        "" | "by_path" | "allow_once" | "allow_always" | "reject_once" | "reject_always"
    ) {
        return Err(format!(
            "harnesses.acp_permissions {perms:?}: want by_path, allow_once, allow_always, reject_once or reject_always"
        ));
    }
    let h = c["harness"].as_str().unwrap_or_default();
    let effort = c["effort"].as_str().unwrap_or_default();
    match h {
        h if !HARNESSES.contains(&h) => Err(format!(
            "harness {h:?} unknown, want claude, codex, opencode, pi, cursor, antigravity or hermes"
        )),
        "hermes"
            if !flags["model"].is_null()
                || !flags["effort"].is_null()
                || !effort.is_empty()
                || c["model"] != "" =>
        {
            Err("hermes takes model and effort from its own config; unset them in .atm.yaml".into())
        }
        "cursor" if !effort.is_empty() => Err(format!(
            "cursor has no effort flag: put it in the model, as '<model>[effort={effort}]'"
        )),
        "opencode" if !effort.is_empty() && c["model"] == "" => Err(format!(
            "opencode sets effort through the model: use '<provider/model>#{effort}'"
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compound_duration() {
        assert_eq!(duration("1h4m50.003s"), Some(3_890_003_000_000));
        assert_eq!(duration("-1µs"), Some(-1_000));
        assert_eq!(duration("01"), None);
        assert_eq!(duration("1m1h3"), None);
    }
}

#[cfg(test)]
mod twins;
