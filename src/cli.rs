use super::*;
use std::io::{IsTerminal, Write};
use std::os::fd::AsFd;
use text::lookup;
const NAMES: &[&str] = &[
    "answer",
    "attach",
    "axi",
    "completion",
    "doctor",
    "help",
    "init",
    "run",
    "runs",
    "skill",
    "status",
    "steer",
    "stop",
    "update",
];
fn unknown(a: &str) -> String {
    let mut txt = format!("unknown command {a:?} for \"atm\"");
    let mut choices = vec![];
    for &k in NAMES {
        let mut row: Vec<_> = (0..=k.len()).collect();
        for (i, b) in a.to_lowercase().bytes().enumerate() {
            let mut prev = i;
            row[0] = i + 1;
            for (j, c) in k.bytes().enumerate() {
                let x = row[j + 1];
                row[j + 1] = (prev + usize::from(b != c)).min(x.min(row[j]) + 1);
                prev = x
            }
        }
        if row[k.len()] <= 2 || k.starts_with(&a.to_lowercase()) {
            choices.push(k)
        }
    }
    if !choices.is_empty() {
        txt += &format!("\n\nDid you mean this?\n\t{}\n", choices.join("\n\t"))
    }
    txt
}
fn usage() -> String {
    lookup("axi run").unwrap().lines().next().unwrap().into()
}
pub fn run_flags(args: &[String], axi: bool) -> Res<(V, Vec<String>)> {
    let mut flags = json!({"skip":[],"harness-arg":[],"env":[],"set":[]});
    let mut positional = vec![];
    // AXI owns the standalone --json switch, except in a harness argument.
    let mut harness_arg = false;
    let mut json = false;
    let mut it = args.iter().filter(|arg| {
        if harness_arg {
            harness_arg = false;
            return true;
        }
        if axi && arg.as_str() == "--json" {
            json = true;
            return false;
        }
        harness_arg = arg.as_str() == "--harness-arg";
        true
    });
    while let Some(a) = it.next() {
        if !a.starts_with('-') || a == "-" {
            positional.push(a.clone());
            continue;
        }
        if a == "--" {
            if let Some(arg) = it.next() {
                positional.push(arg.clone())
            }
            continue;
        }
        let raw = a.strip_prefix("--").unwrap_or(&a[1..]);
        let (k, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        if k == "follow" {
            flags[k] = json!(match inline.unwrap_or("true") {
                "1" | "t" | "T" | "true" | "True" | "TRUE" => true,
                "0" | "f" | "F" | "false" | "False" | "FALSE" => false,
                _ =>
                    return Err(format!(
                        "invalid boolean value {:?} for -{k}: parse error",
                        inline.unwrap()
                    )),
            });
            continue;
        }
        if k == "help" || k == "h" {
            return Err("flag: help requested".into());
        }
        if !matches!(
            k,
            "harness"
                | "model"
                | "effort"
                | "base-ref"
                | "system-prompt"
                | "harness-arg"
                | "set"
                | "env"
                | "skip"
                | "resume"
        ) && !brief::NAMES.contains(&k)
        {
            return Err(format!("flag provided but not defined: -{k}"));
        }
        let v = inline
            .or_else(|| it.next().map(String::as_str))
            .ok_or_else(|| format!("flag needs an argument: -{k}"))?;
        if k == "base-ref" && v.is_empty() {
            return Err("invalid value \"\" for flag -base-ref: want a branch name".into());
        }
        if k == "env" && !v.contains('=') {
            return Err(format!(
                "invalid value {v:?} for flag -env: want KEY=VALUE, got {v:?}"
            ));
        }
        if flags[k].is_array() {
            append(&mut flags[k], json!(v))
        } else {
            flags[k] = json!(v)
        }
    }
    if positional.len() > 1 || positional.is_empty() && s(&flags["resume"]).is_empty() {
        return Err(usage());
    }
    if json {
        flags["json"] = json!(true)
    }
    Ok((flags, positional))
}
// Complete from the same command and flag descriptions as --help. Cobra's
// generated shell scripts call these two hidden commands at every tab press.
fn complete(args: &[String], descriptions: bool) -> Exit {
    let (part, mut words) = args
        .split_last()
        .ok_or_else(|| invalid("requires at least 1 arg(s), only received 0".into()))?;
    let emit = |key: &str, help: &str| {
        if key.starts_with(part) {
            if descriptions && !help.is_empty() {
                println!("{key}\t{help}")
            } else {
                println!("{key}")
            }
        }
    };
    let mut name = String::new();
    let topic = words.first().is_some_and(|x| x == "help") && !part.starts_with('-');
    if topic {
        words = &words[1..]
    }
    let mut known = true;
    while let Some((key, rest)) = words.split_first() {
        if key.starts_with('-') {
            break;
        }
        let path = if name.is_empty() {
            key.clone()
        } else {
            format!("{name} {key}")
        };
        if lookup(&path).is_none() && path != "run" {
            if name.is_empty() {
                eprintln!(
                    "[Debug] [Error] unable to find a command for arguments: [{}]",
                    words.join(" ")
                );
                known = false;
            }
            break;
        }
        name = path;
        words = rest;
    }
    let run = matches!(name.as_str(), "run" | "axi run");
    let usage = if run {
        lookup(&format!("{name} help"))
    } else {
        lookup(&name)
    }
    .unwrap_or("");
    let mut no_files = false;
    if known && part.starts_with('-') && !words.iter().any(|x| x == "--") && !part.contains('=') {
        no_files = true;
        if let Some((_, flags)) = usage.split_once("\nFlags:\n") {
            for flag in flags.lines().take_while(|x| x.starts_with(' ')) {
                let Some((key, help)) = flag.trim().split_once("  ") else {
                    continue;
                };
                let (short, long) = key
                    .split_once(", ")
                    .map_or((None, key), |(a, b)| (Some(a), b));
                let long = long.split_whitespace().next().unwrap_or("");
                if run && long == "--help" {
                    continue;
                }
                if !run
                    && words.iter().any(|w| {
                        w == long || Some(w.as_str()) == short || w.starts_with(&format!("{long}="))
                    })
                {
                    continue;
                }
                emit(long, help.trim());
                if let Some(k) = short {
                    emit(k, help.trim())
                }
            }
        }
    } else if known
        && words.is_empty()
        && let Some((_, children)) = usage.split_once("\nAvailable Commands:\n")
    {
        no_files = true;
        for child in children.lines().take_while(|x| x.starts_with(' ')) {
            if let Some((key, desc)) = child.trim().split_once(' ') {
                emit(key, desc.trim())
            }
        }
    } else if known
        && !run
        && let Some(arg) = words.first()
        && arg.starts_with("--")
    {
        if matches!(arg.as_str(), "--help" | "--version") {
            no_files = true
        } else if !usage.contains(arg) {
            eprintln!(
                "[Debug] [Error] Error while parsing flags from args [{}]: unknown flag: {arg}",
                words.join(" ")
            )
        }
    }
    println!(":{}", if no_files { 4 } else { 0 });
    eprintln!(
        "Completion ended with directive: ShellCompDirective{}",
        if no_files { "NoFileComp" } else { "Default" }
    );
    Ok(())
}

fn help_topic(args: &[String]) {
    let mut topic = String::new();
    for key in args {
        let next = if topic.is_empty() {
            key.clone()
        } else {
            format!("{topic} {key}")
        };
        if next != "run" && lookup(&next).is_none() {
            if topic.is_empty() {
                let root = lookup("").unwrap();
                let usage = &root[root.find("Usage:").unwrap()..root.find("Flags:").unwrap()];
                let foot = &root[root.find("Use \"atm").unwrap()..];
                eprint!("Unknown help topic [`{}`]\n{usage}{foot}", args.join("` `"));
                return;
            }
            break;
        }
        topic = next;
    }
    if matches!(topic.as_str(), "run" | "axi run") {
        topic += " help"
    }
    if let Some(text) = lookup(&topic) {
        print!("{text}")
    }
}

pub fn failure_code(o: &V) -> i32 {
    match s(&o["failed_node"]) {
        "agent" | "checks" => 1,
        "delivery" => 4,
        _ => 2,
    }
}
pub fn execute(mut args: Vec<String>) -> Exit {
    if let Some(name) = args.first()
        && matches!(name.as_str(), "__complete" | "__completeNoDesc")
    {
        return complete(&args[1..], name == "__complete");
    }
    let mut name = String::new();
    if args.first().is_some_and(|x| !x.starts_with('-')) {
        name = args.remove(0);
        if !NAMES.contains(&name.as_str()) && name != "serve" {
            return Err(invalid(unknown(&name)));
        }
        if matches!(name.as_str(), "axi" | "skill" | "completion")
            && args
                .first()
                .is_some_and(|x| lookup(&format!("{name} {x}")).is_some())
        {
            name.push(' ');
            name += &args.remove(0)
        }
    }
    let n = name.as_str();
    if n == "run" || n == "axi run" {
        let root = root().map_err(invalid)?;
        let axi = n == "axi run";
        let (flags, pos) = run_flags(&args, axi).map_err(|e| {
            if e != usage() {
                for _ in 0..if axi { 1 } else { 2 } {
                    if !e.starts_with("flag: help") {
                        eprintln!("{e}")
                    }
                    eprint!("{}", lookup("axi run").unwrap())
                }
            }
            invalid(e)
        })?;
        let follow = flags["follow"] == true;
        let as_json = flags["json"] == true;
        if follow && !axi {
            let watch = agent::interrupt();
            std::thread::spawn(move || {
                loop {
                    if watch.received() {
                        eprintln!("atm: context canceled");
                        std::process::exit(1)
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
        }
        let req = preflight::prepare(&root, flags, pos).map_err(invalid)?;
        let mut o = V::Null;
        server::call(&root, req, |r| o = r["run"].clone()).map_err(invalid)?;
        let label = s(&o["run"]).to_string();
        if !axi && !follow {
            if terminal(&std::io::stdout()) {
                return tui::attach(&root, &label);
            }
            println!("{label}");
            return Ok(());
        }
        // The standard stdout wrapper treats EBADF as a successful write.
        // Follow must report the failure while the server keeps working.
        let mut stream = std::io::stdout()
            .as_fd()
            .try_clone_to_owned()
            .map(fs::File::from)
            .map_err(|e| invalid(format!("write /dev/stdout: {}", ioerr(e))))?;
        server::call(&root, json!({"cmd":"attach","run":label}), |r| {
            if !r["run"].is_null() {
                o = r["run"].clone()
            }
            if !axi
                && !r["event"].is_null()
                && let Err(e) = writeln!(stream, "{}", line(&r["event"]))
            {
                eprintln!("atm: write /dev/stdout: {}", ioerr(e));
                std::process::exit(2)
            }
        })
        .map_err(invalid)?;
        if axi {
            print!("{}", outcome(&o, as_json));
        }
        return if o["outcome"] == "passed" {
            Ok(())
        } else {
            Err((failure_code(&o), s(&o["reason"]).into()))
        };
    }
    let mut flags = json!({});
    let mut rest = vec![];
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg == "--" {
            rest.extend(it);
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            rest.push(arg);
            continue;
        }
        let (key, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(a, b)| (a, Some(b.to_string())));
        let k = if let Some(long) = key.strip_prefix("--") {
            if matches!(long, "h" | "v") {
                return Err(invalid(format!("unknown flag: {key}")));
            }
            long
        } else {
            let chars = &arg[1..];
            for (idx, ch) in chars.char_indices() {
                if ch == '=' {
                    break;
                }
                let field = match ch {
                    'h' => "help",
                    'v' if n.is_empty() => "version",
                    _ => {
                        return Err(invalid(format!(
                            "unknown shorthand flag: '{ch}' in -{}",
                            &chars[idx..]
                        )));
                    }
                };
                flags[field] = json!(true);
            }
            if key.ends_with('h') {
                "help"
            } else {
                "version"
            }
        };
        match (n, k) {
            ("", "version")
            | (_, "help")
            | ("doctor", "agent")
            | ("skill install", "force")
            | ("runs" | "status" | "axi status" | "axi runs" | "axi plan", "json")
            | ("axi plan", "follow")
            | (_, "no-descriptions")
                if k != "no-descriptions" || n.starts_with("completion ") =>
            {
                flags[k] = json!(match value.as_deref().unwrap_or("true") {
                    "1" | "t" | "T" | "true" | "True" | "TRUE" => true,
                    "0" | "f" | "F" | "false" | "False" | "FALSE" => false,
                    _ =>
                        return Err(invalid(format!(
                            "invalid argument {:?} for \"{}--{k}\" flag: strconv.ParseBool: parsing {:?}: invalid syntax",
                            value.as_deref().unwrap(),
                            match k {
                                "help" => "-h, ",
                                "version" => "-v, ",
                                _ => "",
                            },
                            value.as_deref().unwrap()
                        ))),
                })
            }
            ("answer", "by") | ("skill install", "dir") => {
                flags[k] = json!(
                    value
                        .or_else(|| it.next())
                        .ok_or_else(|| invalid(format!("flag needs an argument: --{k}")))?
                )
            }
            _ => {
                return Err(invalid(if key.starts_with("--") {
                    format!("unknown flag: {key}")
                } else {
                    format!(
                        "unknown shorthand flag: '{}' in {arg}",
                        k.chars().next().unwrap_or('-')
                    )
                }));
            }
        }
    }
    if n == "help" && flags["help"] != true {
        help_topic(&rest);
        return Ok(());
    }
    if flags["version"] == true && flags["help"] != true {
        println!("atm {VERSION}");
        return Ok(());
    }
    if flags["h"] == true
        || flags["help"] == true
        || matches!(n, "" | "axi" | "completion" | "help")
    {
        print!("{}", lookup(n).unwrap());
        return Ok(());
    }
    validate_args(n, &rest)?;
    if n.starts_with("completion ") {
        print!(
            "{}",
            lookup(&format!(
                "{n} {}",
                if flags["no-descriptions"] == true {
                    "raw"
                } else {
                    "script"
                }
            ))
            .unwrap()
        );
        return Ok(());
    }
    if matches!(
        n,
        "init" | "doctor" | "skill" | "skill install" | "update" | "axi plan"
    ) {
        return commands::dispatch(n, &rest, &flags);
    }
    let root = root().map_err(invalid)?;
    match n {
        "serve" => server::serve(&root).map_err(invalid),
        "attach" => tui::attach(&root, rest.first().map(String::as_str).unwrap_or("")),
        "answer" | "steer" | "stop" => {
            let label = &rest[0];
            let mut req = json!({"cmd":n,"run":label});
            if n == "answer" {
                req["answer"] = json!(rest[1]);
                req["by"] = json!(s(&flags["by"]))
            }
            if n == "steer" {
                req["message"] = json!(rest[1])
            }
            server::call(&root, req, |_| {}).map_err(invalid)?;
            if n == "stop" {
                println!("stopped {label}")
            } else if n == "steer" {
                println!("the agent of {label} took the message")
            }
            Ok(())
        }
        _ => {
            print!(
                "{}",
                listing(
                    n,
                    flags["json"] == true,
                    server::runs(&root).map_err(invalid)?,
                )
            );
            Ok(())
        }
    }
}
fn toon(v: &str) -> String {
    if v.is_empty()
        || v.trim() != v
        || matches!(v, "true" | "false" | "null")
        || v.starts_with('-')
        || v.contains([':', '"', '\\', '[', ']', '{', '}', ',', '\n', '\r', '\t'])
        || regex::Regex::new(r"^-?\d+(\.\d+)?([eE][+-]?\d+)?$")
            .unwrap()
            .is_match(v)
    {
        json!(v).to_string()
    } else {
        v.into()
    }
}
pub(crate) fn outcome(o: &V, as_json: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut result = json!({});
    for key in [
        "outcome",
        "run",
        "failed_node",
        "reason",
        "report",
        "next_step",
    ] {
        result[key] = json!(s(&o[key]));
        if !as_json {
            writeln!(out, "{key}: {}", toon(s(&o[key]))).unwrap()
        }
    }
    if as_json {
        writeln!(out, "{}", line(&result)).unwrap()
    }
    out
}
pub(crate) fn validate_args(n: &str, rest: &[String]) -> Exit {
    let count = rest.len();
    match n {
        "attach" => {
            if count > 1 {
                return Err(invalid(format!(
                    "accepts at most 1 arg(s), received {count}"
                )));
            }
        }
        "steer" | "answer" | "stop" | "axi plan" => {
            let k = if n == "stop" || n == "axi plan" { 1 } else { 2 };
            if count != k {
                return Err(invalid(format!("accepts {k} arg(s), received {count}")));
            }
        }
        _ if count > 0 => {
            return Err(invalid(format!(
                "unknown command {:?} for \"atm {n}\"",
                rest[0]
            )));
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn terminal(target: &impl IsTerminal) -> bool {
    target.is_terminal()
}
pub(crate) fn listing(name: &str, as_json: bool, runs: Vec<V>) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let going = name.ends_with("status");
    let keys = if going {
        "run,issue,step,duration,agent"
    } else {
        "run,issue,outcome,failed_node,duration,report,agent,serve"
    };
    let mut rows = vec![];
    let mut table = vec![];
    for o in runs {
        if going && !matches!(s(&o["outcome"]), "running" | "waiting") {
            continue;
        }
        let ts = |k: &str| {
            OffsetDateTime::parse(s(&o[k]), &Rfc3339)
                .ok()
                .filter(|x| x.year() > 1)
                .unwrap_or_else(OffsetDateTime::now_utc)
        };
        let d = human((ts("ended") - ts("started")).unsigned_abs());
        let a = &o["agent"];
        let label = if a.is_null() {
            "-".to_owned()
        } else {
            format!(
                "{} {}",
                s(&a["harness"]),
                a["model"]
                    .as_str()
                    .filter(|x| !x.is_empty())
                    .unwrap_or("default")
            )
        };
        let serve = o["serve"].as_str().filter(|x| !x.is_empty()).unwrap_or("-");
        let step = if o["outcome"] == "waiting" {
            format!("waiting: {}", s(&o["reason"]).lines().next().unwrap_or(""))
        } else {
            s(&o["step"]).into()
        };
        let mut obj = json!({});
        for k in keys.split(',') {
            obj[k] = match k {
                "step" => json!(step),
                "duration" => json!(d),
                "agent" => json!(label),
                "serve" => json!(serve),
                _ => json!(s(&o[k])),
            }
        }
        if going && as_json {
            for k in ["check_rounds", "step_started", "last_activity"] {
                obj[k] = o[k].clone()
            }
        }
        rows.push(obj);
        let how = if going {
            step
        } else if !s(&o["failed_node"]).is_empty() {
            format!("{} at {}", s(&o["outcome"]), s(&o["failed_node"]))
        } else {
            s(&o["outcome"]).into()
        };
        let mut row = vec![
            s(&o["run"]).to_string(),
            how,
            d,
            label,
            s(&o["issue"]).into(),
        ];
        if !going {
            if !s(&o["report"]).is_empty() {
                row.extend([s(&o["next_step"]).to_string(), s(&o["report"]).into()])
            }
            row.push(serve.into())
        }
        table.push(row)
    }
    if as_json {
        writeln!(out, "{}", line(&json!({"runs":rows}))).unwrap()
    } else if name.starts_with("axi ") {
        writeln!(out, "runs[{}]{{{keys}}}:", rows.len()).unwrap();
        for r in rows {
            writeln!(
                out,
                "  {}",
                keys.split(',')
                    .map(|k| toon(s(&r[k])))
                    .collect::<Vec<_>>()
                    .join(",")
            )
            .unwrap()
        }
    } else if table.is_empty() {
        writeln!(out, "{}", if going { "nothing runs" } else { "no run yet" }).unwrap()
    } else {
        for (i, row) in table.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                if j + 1 == row.len() {
                    writeln!(out, "{v}").unwrap()
                } else {
                    let w = table[..i]
                        .iter()
                        .rev()
                        .chain(std::iter::empty())
                        .take_while(|r| r.len() > j + 1)
                        .chain(table[i..].iter().take_while(|r| r.len() > j + 1))
                        .map(|r| r[j].chars().count())
                        .max()
                        .unwrap()
                        + 2;
                    write!(out, "{v:w$}").unwrap()
                }
            }
        }
    }
    out
}
