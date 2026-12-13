use crate::config::{self, io_error};
use serde_json::Value;
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};

mod plan;
pub(crate) mod release;

const SKILL: &str = "skills/atm/SKILL.md";

pub fn dispatch(name: &str, args: &[String], flags: &Value) -> Result<(), (i32, String)> {
    match name {
        "init" => top().and_then(|root| init(&root)),
        "doctor" => doctor(flags["agent"] == true),
        "skill" => config::share(SKILL).map(|text| print!("{text}")),
        "skill install" => install_skill(flags["dir"].as_str(), flags["force"] == true),
        "axi plan" => top().and_then(|root| {
            plan::run(
                &root,
                &args[0],
                flags["json"] == true,
                flags["follow"] == true,
            )
        }),
        "update" => release::update(),
        _ => unreachable!(),
    }
    .map_err(|e| (2, e))
}
fn top() -> Result<PathBuf, String> {
    let out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|_| {
            "not in a git repository: exec: \"git\": executable file not found in $PATH".to_string()
        })?;
    if !out.status.success() {
        return Err(format!(
            "not in a git repository: exit status {}",
            out.status.code().unwrap_or(-1)
        ));
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}
fn mkdir(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    fs::create_dir_all(path).map_err(|e| io_error("mkdir", path, e))
}
fn write(path: &Path, bytes: &[u8], exclusive: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        mkdir(parent)?
    }
    match fs::OpenOptions::new()
        .write(true)
        .mode(0o644)
        .create(true)
        .create_new(exclusive)
        .truncate(true)
        .open(path)
    {
        Err(e) if exclusive && e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(io_error("open", path, e)),
        Ok(mut f) => f.write_all(bytes).map_err(|e| io_error("write", path, e)),
    }
}
fn init(root: &Path) -> Result<(), String> {
    write(
        &root.join(".atm.yaml"),
        include_bytes!("commands/init.yaml"),
        true,
    )?;
    write(
        &root.join("scripts/deliver.sh"),
        include_bytes!("commands/deliver.sh"),
        true,
    )?;
    let path = root.join(".gitignore");
    let mut text = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(io_error("open", &path, e)),
    };
    if text
        .split(|b| *b == b'\n')
        .any(|l| l == b"/.atm/" || l == b"/.atm/\r")
    {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with(b"\n") {
        text.push(b'\n')
    }
    text.extend_from_slice(b"/.atm/\n");
    write(&path, &text, false)
}

fn default_skill_dir() -> Result<PathBuf, String> {
    Ok(config::home()?.join(".claude/skills"))
}
fn install_skill(dir: Option<&str>, force: bool) -> Result<(), String> {
    let text = config::share(SKILL)?;
    let path = match dir {
        Some(p) => PathBuf::from(p),
        None => default_skill_dir()?,
    }
    .join("atm/SKILL.md");
    match fs::read(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io_error("open", &path, e)),
        Ok(b) if b == text.as_bytes() => return Ok(()),
        Ok(_) if !force => {
            return Err(format!(
                "skill at {} differs from this atm; use --force",
                path.display()
            ));
        }
        _ => {}
    }
    write(&path, text.as_bytes(), false)
}
fn skill_status() -> String {
    let Ok(dir) = default_skill_dir() else {
        return "missing".into();
    };
    let text = match config::share(SKILL) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match fs::read(dir.join("atm/SKILL.md")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => "missing",
        Ok(b) if b == text.as_bytes() => "ok",
        _ => "outdated (run atm skill install --force)",
    }
    .to_string()
}
fn find(name: &str) -> Result<String, String> {
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        let path = dir.join(name);
        if path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            if path.is_relative() {
                return Err(format!(
                    "exec: {name:?}: cannot run executable found relative to current directory"
                ));
            }
            return Ok(path.display().to_string());
        }
    }
    Err(format!(
        "exec: {name:?}: executable file not found in $PATH"
    ))
}
fn line(text: &str) {
    println!("{}", text.split_whitespace().collect::<Vec<_>>().join(" "));
}
fn doctor(hello: bool) -> Result<(), String> {
    let mut failed = 0;
    let mut check = |name: &str, res: Result<String, String>| match res {
        Ok(detail) => line(&format!("ok {name}: {detail}")),
        Err(e) => {
            failed += 1;
            line(&format!("fail {name}: {e}"))
        }
    };
    let root = top();
    check(
        "git",
        root.as_ref()
            .map(|p| p.display().to_string())
            .map_err(Clone::clone),
    );
    let (cfg, result) = config::doctor_config(root.as_deref().unwrap_or(Path::new(".")));
    let configured = cfg["harness"].as_str().filter(|s| !s.is_empty());
    let h = configured.unwrap_or("claude");
    let bin = match h {
        "cursor" => "cursor-agent",
        "antigravity" => "agy",
        _ => h,
    };
    check(bin, find(bin));
    if root.is_ok() && !config::github_repo().is_empty() {
        check("gh", find("gh"))
    }
    check(
        ".atm.yaml",
        result.clone().map(|_| "every key declared".into()),
    );
    let last = if hello {
        match result.and_then(|_| crate::agent::hello(&cfg)) {
            Ok(elapsed) => format!(
                "ok agent: {h} {} answered in {elapsed}",
                cfg["model"].as_str().unwrap_or_default()
            ),
            Err(e) => {
                failed += 1;
                format!("FAIL agent: {}: {e}", configured.unwrap_or("(none)"))
            }
        }
    } else {
        format!("run atm doctor --agent to say hello to {h}")
    };
    println!("skill: {}", skill_status());
    line(&last);
    if failed > 0 {
        Err(format!("doctor: {failed} of the checks failed"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod twins;
