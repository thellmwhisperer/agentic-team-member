use serde_json::{Value as V, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
mod agent;
mod brief;
mod checks;
mod cli;
mod commands;
mod config;
mod delivery;
mod engine;
mod ponytail;
mod preflight;
mod text;
mod tui;

pub const VERSION: &str = match option_env!("ATM_BUILD_VERSION") {
    Some(v) => v,
    None => "dev (unknown) unknown",
};
type Res<T = ()> = Result<T, String>;
type Exit = Result<(), (i32, String)>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn invalid(e: String) -> (i32, String) {
    (2, e)
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn strings(v: &V) -> Vec<&str> {
    arr(v).iter().filter_map(V::as_str).collect()
}
fn append(v: &mut V, item: V) {
    if let Some(a) = v.as_array_mut() {
        a.push(item)
    } else {
        *v = json!([item])
    }
}
fn sort(v: &mut V) {
    if let Some(m) = v.as_object_mut() {
        m.sort_keys()
    }
}
fn escape_json(b: String) -> String {
    b.replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}
fn line(v: &V) -> String {
    escape_json(v.to_string())
}
fn write_json(path: &Path, v: &V) -> Res {
    fs::write(
        path,
        escape_json(serde_json::to_string_pretty(v).map_err(err)?) + "\n",
    )
    .map_err(err)
}
fn read_json(path: &Path) -> V {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn now() -> String {
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap()
}
fn millis() -> String {
    OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
        ))
        .unwrap()
}
fn ioerr(e: std::io::Error) -> String {
    e.to_string()
        .split(" (os error")
        .next()
        .unwrap()
        .to_lowercase()
}
fn open(path: &Path) -> Res<String> {
    fs::read_to_string(path).map_err(|e| format!("open {}: {}", path.display(), ioerr(e)))
}
fn run_cmd(dir: &Path, name: &str, args: &[&str]) -> Res<String> {
    let p = Command::new(name)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(err)?;
    if !p.status.success() {
        return Err(format!(
            "{name} {}: exit status {}: {}",
            args.join(" "),
            p.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&p.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&p.stdout).into_owned())
}
fn git(dir: &Path, args: &[&str]) -> Res<String> {
    Ok(run_cmd(dir, "git", args)?.trim().into())
}
fn root() -> Res<PathBuf> {
    let p = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(err)?;
    if !p.status.success() {
        return Err(format!(
            "not in a git repository: exit status {}",
            p.status.code().unwrap_or(1)
        ));
    }
    Ok(String::from_utf8_lossy(&p.stdout).trim().into())
}
pub fn human(d: Duration) -> String {
    let n = d.as_secs();
    match n {
        0..60 => format!("{}.{} s", n, d.subsec_millis() / 100),
        60..3600 => format!("{} min {:02} s", n / 60, n % 60),
        _ => format!("{} h {:02} min", n / 3600, n % 3600 / 60),
    }
}
