//! Read-only scheduling against the local run history and gh issue view.
use crate::config;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn syntax(bytes: &[u8], err: serde_json::Error) -> String {
    if err.is_eof() {
        return "unexpected end of JSON input".into();
    }
    let line = bytes
        .split(|b| *b == b'\n')
        .nth(err.line().saturating_sub(1))
        .unwrap_or_default();
    let i = err.column().saturating_sub(1).min(line.len());
    let ch = line.get(i).copied().unwrap_or(b'?') as char;
    let msg = err.to_string();
    let where_ = if msg.starts_with("key must be a string")
        || (msg.starts_with("trailing comma") && ch == '}')
    {
        "looking for beginning of object key string"
    } else if msg.starts_with("trailing characters") {
        "after top-level value"
    } else if msg.starts_with("expected colon") {
        "after object key"
    } else if msg.starts_with("expected ident") {
        for literal in ["null", "true", "false"] {
            for j in 1..literal.len() {
                if line[..i].ends_with(&literal.as_bytes()[..j]) {
                    let want = literal.as_bytes()[j] as char;
                    return format!(
                        "invalid character {ch:?} in literal {literal} (expecting {want:?})"
                    );
                }
            }
        }
        "looking for beginning of value"
    } else {
        "looking for beginning of value"
    };
    format!("invalid character {ch:?} {where_}")
}

// The Go decoder checks the type of every nested field before checking the
// version or launching gh. It names slice indices in the diagnostic.
fn typed(v: &mut Value, ty: &str, path: &str) -> Result<(), String> {
    if v.is_null() {
        return Ok(());
    }
    if let Some(element) = ty.strip_prefix("[]") {
        if let Some(items) = v.as_array_mut() {
            for (i, item) in items.iter_mut().enumerate() {
                if item.is_null() && element == "int" {
                    *item = json!(0);
                }
                typed(item, element, &format!("{path}.{i}"))?;
            }
            return Ok(());
        }
    } else if ty == "int" && v.is_i64() || ty == "string" && v.is_string() {
        return Ok(());
    } else if ty.starts_with("plan.") && v.is_object() {
        let mut normalized = json!({});
        let Value::Object(fields) = v.take() else {
            unreachable!()
        };
        for (k, mut item) in fields {
            let key = k.to_ascii_lowercase();
            let field = match (ty, key.as_str()) {
                ("plan.Plan", "version" | "max_active") | ("plan.Ticket", "issue") => "int",
                ("plan.Plan", "tickets") => "[]plan.Ticket",
                ("plan.Plan", "excluded") | ("plan.Ticket", "depends_on" | "conflicts_with") => {
                    "[]int"
                }
                ("plan.Issue", "state" | "body") => "string",
                _ => "",
            };
            if !field.is_empty() {
                typed(&mut item, field, &format!("{path}.{key}"))?;
            }
            normalized[key] = item;
        }
        *v = normalized;
        return Ok(());
    }
    let want = if !path.contains('.') {
        "Go value".into()
    } else if path.ends_with(|ch: char| ch.is_ascii_digit()) {
        path.to_owned()
    } else {
        format!("Go struct field {path}")
    };
    let got = if ty == "int" && v.is_number() {
        format!("number {v}")
    } else {
        kind(v).to_owned()
    };
    Err(format!(
        "json: cannot unmarshal {got} into {want} of type {ty}"
    ))
}

fn decode(bytes: &[u8], name: &str) -> Result<Value, String> {
    let mut data = serde_json::from_slice(bytes).map_err(|e| syntax(bytes, e))?;
    typed(&mut data, &format!("plan.{name}"), name)?;
    Ok(data)
}
fn load(path: &str) -> Result<Value, String> {
    let b = fs::read(path)
        .map_err(|e| format!("plan: {}", config::io_error("open", Path::new(path), e)))?;
    let plan = decode(&b, "Plan").map_err(|e| format!("plan: {e}"))?;
    if plan["version"] != 1 {
        return Err("plan: version must be 1".into());
    }
    if plan["max_active"].as_i64().unwrap_or(0) < 1 {
        return Err("plan: max_active must be an integer above 0".into());
    }
    for (i, ticket) in array(&plan["tickets"]).iter().enumerate() {
        if ticket["issue"].is_null() {
            return Err(format!("plan: tickets[{i}] has no issue"));
        }
    }
    Ok(plan)
}
fn kind(v: &Value) -> &str {
    match v {
        Value::Object(_) => "object",
        Value::Array(_) => "array",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Bool(_) => "bool",
        Value::Null => "null",
    }
}
fn history(root: &Path) -> Result<(HashMap<String, String>, i64), String> {
    let path = root.join(".atm/runs.jsonl");
    let data = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(config::io_error("open", &path, e)),
    };
    let mut seen = HashMap::new();
    let mut runs = Vec::new();
    for bytes in data.split(|b| *b == b'\n') {
        if bytes.len() >= 1024 * 1024 {
            return Err("bufio.Scanner: token too long".into());
        }
        let Ok(o) = serde_json::from_slice::<Value>(bytes) else {
            continue;
        };
        let label = o["run"].as_str().unwrap_or_default().to_owned();
        if let Some(&i) = seen.get(&label) {
            runs[i] = o
        } else {
            seen.insert(label, runs.len());
            runs.push(o)
        }
    }
    let mut last = HashMap::new();
    let mut agents = 0;
    for o in runs {
        last.insert(
            o["issue"].as_str().unwrap_or_default().to_owned(),
            o["outcome"].as_str().unwrap_or_default().to_owned(),
        );
        if o["outcome"] == "running" && o["step"] == "agent" {
            agents += 1
        }
    }
    Ok((last, agents))
}

fn fetch(repo: &str, n: i64) -> Result<Value, String> {
    if repo.is_empty() {
        return Err(format!("issue {n}: origin is not a GitHub repository"));
    }
    let mut cmd = Command::new("gh");
    cmd.args([
        "issue",
        "view",
        &n.to_string(),
        "--repo",
        repo,
        "--json",
        "state,body",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let child = cmd.spawn().map_err(|_| {
        format!("gh issue view {n}: exec: \"gh\": executable file not found in $PATH: ")
    })?;
    let mut child = child;
    // Drain both pipes concurrently. A long issue body must not stall the reader.
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let output = thread::spawn(move || io::read_to_string(&mut out).unwrap_or_default());
    let errors = thread::spawn(move || io::read_to_string(&mut err).unwrap_or_default());
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "gh issue view {n}: signal: killed: {}",
                errors.join().unwrap().trim()
            ));
        }
        thread::sleep(Duration::from_millis(2));
    };
    let out = output.join().unwrap();
    let errors = errors.join().unwrap();
    if !status.success() {
        return Err(format!(
            "gh issue view {n}: exit status {}: {}",
            status.code().unwrap_or(-1),
            errors.trim()
        ));
    }
    decode(out.as_bytes(), "Issue")
        .map_err(|detail| format!("gh issue view {n} returned no JSON: {detail}"))
}

type Issue<'a> = &'a mut dyn FnMut(i64) -> Result<Value, String>;

struct Reader<'a> {
    issue: Issue<'a>,
    issues: BTreeMap<i64, Value>,
    last: HashMap<String, String>,
    section: Regex,
    refs: Regex,
}

impl Reader<'_> {
    fn get(&mut self, n: i64) -> Result<&Value, String> {
        if let std::collections::btree_map::Entry::Vacant(e) = self.issues.entry(n) {
            e.insert((self.issue)(n)?);
        }
        Ok(&self.issues[&n])
    }
    fn open(&mut self, n: i64) -> Result<bool, String> {
        Ok(self.get(n)?["state"] != "CLOSED")
    }
    fn going(&mut self, n: i64) -> Result<bool, String> {
        Ok(matches!(
            self.last.get(&n.to_string()).map(String::as_str),
            Some("running" | "waiting" | "passed")
        ) && self.open(n)?)
    }
    fn blocked(&mut self, t: &Value, tickets: &[Value]) -> Result<bool, String> {
        let n = t["issue"].as_i64().unwrap();
        let mut deps: Vec<_> = array(&t["depends_on"])
            .iter()
            .filter_map(Value::as_i64)
            .collect();
        let body = self.issues[&n]["body"].as_str().unwrap_or_default();
        if let Some(m) = self.section.captures(body) {
            deps.extend(
                self.refs
                    .captures_iter(&m[1])
                    .map(|r| r[1].parse::<i64>().unwrap_or(0)),
            );
        }
        for d in deps {
            if self.open(d)? {
                return Ok(true);
            }
        }
        for d in array(&t["conflicts_with"]).iter().filter_map(Value::as_i64) {
            if self.going(d)? {
                return Ok(true);
            }
        }
        for o in tickets {
            if array(&o["conflicts_with"]).contains(&t["issue"])
                && self.going(o["issue"].as_i64().unwrap())?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
fn read(p: &Value, root: &Path, issue: Issue<'_>, heading: &str) -> Result<Value, String> {
    let (last, agents) = history(root)?;
    let free = p["max_active"].as_i64().unwrap() - agents;
    let section = Regex::new(&format!(
        r"(?ms)^##[ \t]+{}[ \t]*\r?$(.*?)(?:^##[ \t]|\z)",
        regex::escape(heading.trim())
    ))
    .map_err(|e| e.to_string())?;
    let mut reader = Reader {
        issue,
        issues: BTreeMap::new(),
        last,
        section,
        refs: Regex::new(r"#(\d+)").unwrap(),
    };
    let (mut open, mut ready, mut holds, mut working) = (vec![], vec![], vec![], vec![]);
    let tickets = array(&p["tickets"]);
    for t in tickets {
        let n = t["issue"].as_i64().unwrap();
        if array(&p["excluded"]).contains(&t["issue"]) || !reader.open(n)? {
            continue;
        }
        open.push(n);
        let held = !t["hold"].is_null() && t["hold"] != false && t["hold"] != "";
        if held {
            holds.push(n)
        }
        let going = reader.going(n)?;
        if going {
            working.push(n)
        }
        if !held && !going && !reader.blocked(t, tickets)? {
            ready.push(n)
        }
    }
    Ok(json!({"open":open,"ready":ready,"holds":holds,"working":working,"free":free}))
}
pub(super) fn run(root: &Path, path: &str, as_json: bool, follow: bool) -> Result<(), String> {
    let plan = load(path)?;
    let limits = config::read_limits(root)?;
    let repo = config::github_repo();
    let mut issue = |n| fetch(&repo, n);
    let heading = limits["plan_depends_heading"].as_str().unwrap_or_default();
    if follow {
        return Watch {
            root,
            path,
            limits: &limits,
            issue: &mut issue,
        }
        .follow(
            plan,
            Instant::now,
            thread::sleep,
            &mut io::stdout(),
            &mut io::stderr(),
        );
    }
    let s = read(&plan, root, &mut issue, heading)?;
    if as_json {
        println!("{s}")
    } else {
        for k in ["open", "ready", "holds", "working"] {
            let values = array(&s[k]);
            let numbers = values
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            println!(
                "{}[{}]:{}{numbers}",
                k,
                values.len(),
                if numbers.is_empty() { "" } else { " " }
            )
        }
        println!("free: {}", s["free"]);
    }
    Ok(())
}

struct Watch<'a> {
    root: &'a Path,
    path: &'a str,
    limits: &'a Value,
    issue: Issue<'a>,
}
impl Watch<'_> {
    fn follow(
        &mut self,
        mut plan: Value,
        now: impl Fn() -> Instant,
        mut sleep: impl FnMut(Duration),
        out: &mut impl Write,
        errors: &mut impl Write,
    ) -> Result<(), String> {
        let limits = self.limits;
        let poll = Duration::from_nanos(limits["plan_poll"].as_u64().unwrap());
        let remind = Duration::from_nanos(limits["plan_remind"].as_u64().unwrap());
        let heading = limits["plan_depends_heading"].as_str().unwrap_or_default();
        let mut last = Value::Null;
        let mut wrote = now();
        loop {
            match read(&plan, self.root, self.issue, heading) {
                Err(e) => writeln!(errors, "atm: {e}").map_err(crate::err)?,
                Ok(s) => {
                    if array(&s["open"]).is_empty() {
                        writeln!(out, "{{\"event\":\"plan_closed\"}}").map_err(crate::err)?;
                        return Ok(());
                    }
                    let urgent = (!array(&s["ready"]).is_empty()
                        && s["free"].as_i64().unwrap() > 0)
                        || !array(&s["holds"]).is_empty();
                    if s != last
                        || (urgent && !remind.is_zero() && now().duration_since(wrote) >= remind)
                    {
                        writeln!(out, "{s}").map_err(crate::err)?;
                        out.flush().map_err(|e| e.to_string())?;
                        last = s;
                        wrote = now();
                    }
                }
            }
            sleep(poll);
            plan = load(self.path)?;
        }
    }
}

#[cfg(test)]
mod twins;
