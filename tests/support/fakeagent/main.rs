//! Stand-in for the agent CLIs. The test repo links this executable under each CLI name.
mod hermes;
mod pi;
mod processes;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{self, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const REPORT: &str = r#"Done.
{"draft": true}
{"test_file": "a_test.sh", "changed_files": ["a.txt"], "summary": "s", "commands_run": [], "follow_ups": [{"title": "t", "red_test": "b_test.sh"}]}"#;
const WORK: &str =
    "echo fixed > a.txt; echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh";

fn var(k: &str) -> String {
    env::var(k).unwrap_or_default()
}
fn fallback(s: String, other: &str) -> String {
    if s.is_empty() { other.into() } else { s }
}
fn cwd() -> String {
    env::current_dir()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    args.windows(2)
        .find(|p| p[0] == name)
        .map_or("", |p| p[1].as_str())
}
fn save(path: impl AsRef<Path>, s: &str) -> io::Result<()> {
    fs::OpenOptions::new()
        .create(true)
        .mode(0o600)
        .truncate(true)
        .write(true)
        .open(path)?
        .write_all(s.as_bytes())
}
fn encoded(mut v: V) -> String {
    v.sort_all_objects();
    v.to_string()
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}
fn emit(v: V) {
    println!("{}", encoded(v))
}
fn raw(s: &str) {
    let _ = io::stdout().lock().write_all(s.as_bytes());
    let _ = io::stdout().flush();
}
fn pause(ms: u64) {
    thread::sleep(Duration::from_millis(ms))
}
fn main() {
    let argv = env::args().collect::<Vec<_>>();
    if argv.len() == 4 && argv[1] == "--quiet-work" {
        process::exit(processes::quiet_work(&argv[2], &argv[3]).is_err() as i32)
    }
    if !var("FAKE_AGENT_SETSID").is_empty() {
        unsafe {
            libc::setsid();
        }
    }
    let name = Path::new(&argv[0]).file_name().unwrap().to_str().unwrap();
    process::exit(run(name, &argv[1..]))
}

fn run(name: &str, args: &[String]) -> i32 {
    if name == "codex" && var("FAKE_AGENT") == "resume" {
        return resume(args).is_err() as i32;
    }
    if name == "hermes" {
        return hermes::run(args);
    }
    if name == "claude" && args.iter().any(|s| s == "json") {
        let model = after(args, "--model");
        let window = var("FAKE_CLAUDE_WINDOW");
        if window == "fail" {
            return 1;
        }
        let n = fallback(window, "1000000")
            .parse::<i64>()
            .unwrap_or_default();
        emit(json!({"type":"result","result":"OK","modelUsage":{(model):{"contextWindow":n}}}));
        return 0;
    }
    let mode = var("FAKE_AGENT");
    if mode != "grandchild" {
        processes::watch_owner()
    }
    let script = var("REJECTION_SCRIPT");
    if !script.is_empty() {
        return match Command::new("sh").arg(script).status() {
            Ok(s) => s.code().unwrap_or(-1),
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
    }
    if name == "pi" && args.iter().any(|s| s == "--list-models") {
        print!(
            "provider      model              context  max-out  thinking  images\n{}",
            var("FAKE_PI_MODELS")
        );
        if args
            .windows(2)
            .any(|p| p[0] == "-e" && p[1] == var("FAKE_PI_EXTENSION"))
        {
            print!("{}", var("FAKE_PI_EXTENSION_MODELS"))
        }
        return 0;
    }
    if name == "opencode" && args.len() == 3 && args[0] == "api" && args[1] == "--standalone" {
        let wd = cwd();
        if !wd.contains("/.atm/clones/") {
            eprintln!("opencode api: not in the worker's clone: {wd}");
            return 1;
        }
        let path = Path::new(&var("FAKE_OPENCODE_API")).join(format!("{}.json", args[2]));
        return match fs::read_to_string(&path) {
            Ok(s) => {
                print!("{}", s.replace("<clone>", &wd));
                0
            }
            Err(e) => {
                eprintln!("open {}: {e}", path.display());
                1
            }
        };
    }
    if processes::setup(&mode) {
        return 0;
    }
    let mut stdin = String::new();
    let pi = (name == "pi").then(|| pi::Rpc::prompt(&mut stdin));
    let brief = if let Some(p) = &pi {
        p.message.as_str()
    } else {
        let _ = io::stdin().read_to_string(&mut stdin);
        if name == "agy" {
            let b = args
                .iter()
                .rev()
                .find_map(|s| s.strip_prefix("--print="))
                .unwrap_or_default();
            if b.is_empty() {
                eprintln!("agy requires --print=<prompt>");
                return 2;
            }
            b
        } else {
            &stdin
        }
    };
    let Task {
        skill,
        call,
        mut todo,
        mut text,
        kind,
        mode,
    } = task(brief, mode);
    let path = var("FAKE_AGENT_CALL");
    if !path.is_empty() {
        let vars = env::vars()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>();
        let data = encoded(
            json!({"args":args,"stdin":stdin,"env":vars,"system_prompt":system_prompt(name,args)}),
        );
        let _ = save(path + &call, &data);
    }
    if let Ok(mut f) = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(var("FAKE_AGENT_ORDER"))
    {
        let _ = f.write_all(format!("{kind}\n").as_bytes());
    }
    if name == "codex" && args.iter().any(|s| s == "resume") {
        for flag in ["-C", "--sandbox"] {
            if args.iter().any(|s| s == flag) {
                eprintln!("unexpected argument '{flag}'");
                return 2;
            }
        }
    }
    let barrier = var("FAKE_AGENT_BARRIER_READY");
    if !barrier.is_empty() {
        let _ = save(Path::new(&barrier).join(process::id().to_string()), "");
        while !Path::new(&var("FAKE_AGENT_BARRIER_RELEASE")).exists() {
            pause(10)
        }
    }
    if mode != "empty-fail" {
        if name == "agy" {
            emit(json!({"event":"init","init":{"model":after(args,"--model"),"cwd":cwd()}}))
        } else {
            println!(r#"{{"type": "system", "subtype": "init"}}"#)
        }
        raw(&var("FAKE_AGENT_STREAM").replace("<clone>", &cwd()));
        eprintln!("fake stderr");
    }
    if let Ok(s) = fs::read_to_string(var("FAKE_AGENT_PARTIAL")) {
        let mut w: Box<dyn Write> = if s.trim() == "stdout" {
            Box::new(io::stdout())
        } else {
            Box::new(io::stderr())
        };
        for _ in 0..6 {
            let _ = w.write_all(b".");
            let _ = w.flush();
            pause(500)
        }
        let _ = w.write_all(b"\n");
    }
    if let Some(code) = processes::play(&mode) {
        return code;
    }
    if mode == "pi-prompt-fail" {
        pi.unwrap().end(false);
        return 0;
    }
    skill_events(name, args, &skill);
    if skill == "ponytail" && !var("FAKE_WORKER_TMPDIR").is_empty() {
        let log = Path::new(&var("TMPDIR")).join("test.log");
        let cmd = format!("echo log > \"{}\"", log.display());
        println!("{}", bash(name, &cmd));
        todo.push_str(&format!("; {cmd}"));
    }
    if mode == "tail-sequence" {
        return tail();
    }
    if !Command::new("sh")
        .args(["-c", &todo])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return 1;
    }
    if let Some(p) = &pi
        && skill == "ponytail"
    {
        p.deliver();
        p.retry()
    }
    match mode.as_str() {
        "no-report" => text = "Done, nothing to report.".into(),
        "no-test-file" => text = r#"{"summary": "s"}"#.into(),
        _ if call.is_empty() => {
            text = fallback(
                fs::read_to_string(".atm/fake-report.json").unwrap_or_default(),
                &text,
            )
        }
        _ => (),
    }
    if name == "codex" {
        let _ = save(after(args, "-o"), &text);
    }
    if name == "agy" && (!call.is_empty() || var("FAKE_AGENT_FINAL_STREAM").is_empty()) {
        emit(
            json!({"event":"step_update","step_update":{"step_index":100,"step_type":"agent_response","state":"DONE","text_delta":text}}),
        )
    }
    if call.is_empty() {
        raw(&var("FAKE_AGENT_FINAL_STREAM"))
    }
    match name {
        "claude" => emit(json!({"type":"result","result":text})),
        "agy" => emit(json!({"event":"result","result":{"status":"SUCCESS","response":text}})),
        "codex" => {
            emit(json!({"type":"item.completed","item":{"type":"agent_message","text":text}}));
            emit(json!({"type":"turn.completed"}))
        }
        "opencode" => emit(json!({"type":"text","part":{"text":text}})),
        "pi" => {
            emit(
                json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":text}]}}),
            );
            pi.unwrap().end(skill == "ponytail")
        }
        "cursor-agent" => {
            emit(
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":text}]}}),
            );
            emit(json!({"type":"result","result":"not the report"}))
        }
        _ => (),
    }
    0
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Task {
    skill: String,
    call: String,
    todo: String,
    text: String,
    kind: String,
    mode: String,
}
// A returned review replays the previous task. Keep the record outside the clone.
fn task(brief: &str, mode: String) -> Task {
    let path = env::temp_dir().join(format!("atm-fake-{}", cwd().replace(['/', '\\'], "_")));
    if brief.contains("Your final message was rejected:")
        && let Ok(b) = fs::read(&path)
        && let Ok(mut task) = serde_json::from_slice::<Task>(&b)
        && !task.kind.is_empty()
        && task.kind != "worker"
    {
        task.call.push_str(".return");
        return task;
    }
    let t = if brief.contains("`ponytail-review`") {
        Task {
            skill: "ponytail-review".into(),
            call: ".ponytail".into(),
            todo: var("FAKE_PONYTAIL_WORK"),
            text: fallback(
                var("FAKE_PONYTAIL_REPORT"),
                r#"{"findings": [], "summary": "Lean already."}"#,
            ),
            kind: "ponytail".into(),
            mode: var("FAKE_PONYTAIL"),
        }
    } else {
        Task {
            skill: "ponytail".into(),
            call: String::new(),
            todo: fallback(var("FAKE_AGENT_WORK"), WORK),
            text: REPORT.into(),
            kind: "worker".into(),
            mode,
        }
    };
    let _ = save(path, &serde_json::to_string(&t).unwrap());
    t
}

fn system_prompt(name: &str, args: &[String]) -> String {
    match name {
        "claude" | "pi" => after(args, "--append-system-prompt").into(),
        "codex" => args
            .windows(2)
            .find_map(|p| {
                if p[0] == "-c" {
                    p[1].strip_prefix("developer_instructions=")
                        .and_then(|s| serde_json::from_str(s).ok())
                } else {
                    None
                }
            })
            .unwrap_or_default(),
        "opencode" => {
            let cfg: V = serde_json::from_str(&var("OPENCODE_CONFIG_CONTENT")).unwrap_or_default();
            cfg["instructions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(V::as_str)
                .map(|path| fs::read_to_string(path).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        "cursor-agent" => {
            let mut files = fs::read_dir(".cursor/rules")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| {
                    let n = f.file_name();
                    let n = n.to_string_lossy();
                    n.starts_with("atm-system-prompt-") && n.ends_with(".mdc")
                })
                .map(|f| f.path())
                .collect::<Vec<_>>();
            files.sort();
            files
                .iter()
                .filter_map(|p| {
                    fs::read_to_string(p)
                        .ok()?
                        .strip_prefix("---\nalwaysApply: true\n---\n")
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        _ => String::new(),
    }
}

fn tail() -> i32 {
    let path = var("FAKE_AGENT_LOG");
    for i in 1..=22 {
        let line = format!("line-{i:02}");
        if i % 2 == 0 {
            eprintln!("{line}")
        } else {
            println!("{line}")
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        while !fs::read_to_string(&path).is_ok_and(|s| s.contains(&format!("\"{line}\"\n"))) {
            if Instant::now() > deadline {
                eprintln!("ATM never logged {line} to {path:?}");
                return 1;
            }
            pause(5)
        }
    }
    3
}

fn skill_events(name: &str, args: &[String], skill: &str) {
    let path = match name {
        "pi" => format!("{}/SKILL.md", after(args, "--skill")),
        "claude" | "codex" | "opencode" | "cursor-agent" => {
            let dir = match name {
                "codex" => "agents",
                "cursor-agent" => "cursor",
                _ => name,
            };
            format!(".{dir}/skills/{skill}/SKILL.md")
        }
        _ => return,
    };
    let output = format!("name: {skill}\n");
    if !fs::read_to_string(&path).is_ok_and(|s| s.replace("\r\n", "\n").contains(&output))
        || !Command::new("git")
            .args(["check-ignore", "-q", &path])
            .output()
            .is_ok_and(|o| o.status.success())
    {
        return;
    }
    match name {
        "claude" => {
            emit(
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s1","name":"Skill","input":{"skill":skill}}]}}),
            );
            emit(
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","is_error":false}]}}),
            );
        }
        "codex" => emit(
            json!({"type":"item.completed","item":{"id":"s1","type":"command_execution","command":format!("cat {path}"),"exit_code":0,"aggregated_output":output}}),
        ),
        "opencode" => emit(
            json!({"type":"tool_use","part":{"callID":"s1","tool":"skill","state":{"status":"completed","input":{"name":skill}}}}),
        ),
        "pi" => {
            emit(
                json!({"type":"tool_execution_start","toolCallId":"s1","toolName":"read","args":{"path":path}}),
            );
            emit(
                json!({"type":"tool_execution_end","toolCallId":"s1","toolName":"read","isError":false}),
            )
        }
        "cursor-agent" => {
            emit(
                json!({"type":"tool_call","subtype":"started","call_id":"s1","tool_call":{"readToolCall":{"args":{"path":path}}}}),
            );
            emit(
                json!({"type":"tool_call","subtype":"completed","call_id":"s1","tool_call":{"hookAdditionalContexts":[],"readToolCall":{"args":{"path":path},"result":{"success":{}}}}}),
            )
        }
        _ => (),
    }
}

fn bash(name: &str, cmd: &str) -> V {
    match name {
        "agy" => {
            json!({"event":"step_update","step_update":{"step_index":99,"step_type":"tool","state":"DONE","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":cmd},"output":""}}})
        }
        "pi" => {
            json!({"type":"tool_execution_start","toolCallId":"c1","toolName":"bash","args":{"command":cmd}})
        }
        "opencode" => {
            json!({"type":"tool_use","part":{"callID":"c1","tool":"bash","state":{"status":"completed","input":{"command":cmd}}}})
        }
        _ => {
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":cmd}}]}})
        }
    }
}
// Fake Codex in the CLI resume tests. The NUL byte exercises binary diffs.
fn resume(args: &[String]) -> io::Result<()> {
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt)?;
    let (skill, report) = if prompt.contains("`ponytail-review`") {
        (
            "ponytail-review",
            r#"{"findings": [], "summary": "Lean already."}"#,
        )
    } else {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(var("FAKE_AGENT_CALLS"))?;
        writeln!(file, "agent")?;
        save("done.txt", "done\x00\n")?;
        (
            "ponytail",
            r#"{"test_file": "", "changed_files": ["done.txt"], "summary": "s", "follow_ups": []}"#,
        )
    };
    println!(
        r#"{{"type": "item.completed", "item": {{"id": "1", "type": "command_execution", "command": "cat .agents/skills/{skill}/SKILL.md", "status": "completed", "exit_code": 0, "aggregated_output": "---\nname: {skill}\n---\n"}}}}"#
    );
    save(after(args, "-o"), report)
}
