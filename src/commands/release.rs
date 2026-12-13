//! Fetch and verify a release before replacing the binary and its installed texts.
use crate::{VERSION, config::io_error};
use flate2::read::GzDecoder;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

type Texts = BTreeMap<PathBuf, Vec<u8>>;

fn get(url: &str) -> Result<Vec<u8>, String> {
    // curl is available on both supported systems. Disable the personal curlrc.
    let out = Command::new("curl")
        .args([
            "-q",
            "--proto",
            "=http,https",
            "-sSL",
            "-w",
            "%{http_code}",
            "--",
            url,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "Get {url:?}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut b = out.stdout;
    let code = String::from_utf8_lossy(&b.split_off(b.len().saturating_sub(3))).into_owned();
    if code != "200" {
        let status = match code.as_str() {
            "201" => "Created",
            "202" => "Accepted",
            "203" => "Non-Authoritative Information",
            "204" => "No Content",
            "205" => "Reset Content",
            "206" => "Partial Content",
            "207" => "Multi-Status",
            "208" => "Already Reported",
            "226" => "IM Used",
            "300" => "Multiple Choices",
            "301" => "Moved Permanently",
            "302" => "Found",
            "303" => "See Other",
            "304" => "Not Modified",
            "305" => "Use Proxy",
            "307" => "Temporary Redirect",
            "308" => "Permanent Redirect",
            "400" => "Bad Request",
            "401" => "Unauthorized",
            "402" => "Payment Required",
            "403" => "Forbidden",
            "404" => "Not Found",
            "405" => "Method Not Allowed",
            "406" => "Not Acceptable",
            "407" => "Proxy Authentication Required",
            "408" => "Request Timeout",
            "409" => "Conflict",
            "410" => "Gone",
            "411" => "Length Required",
            "412" => "Precondition Failed",
            "413" => "Request Entity Too Large",
            "414" => "Request-URI Too Long",
            "415" => "Unsupported Media Type",
            "416" => "Requested Range Not Satisfiable",
            "417" => "Expectation Failed",
            "418" => "I'm a Teapot",
            "421" => "Misdirected Request",
            "422" => "Unprocessable Entity",
            "423" => "Locked",
            "424" => "Failed Dependency",
            "425" => "Too Early",
            "426" => "Upgrade Required",
            "428" => "Precondition Required",
            "429" => "Too Many Requests",
            "431" => "Request Header Fields Too Large",
            "451" => "Unavailable For Legal Reasons",
            "500" => "Internal Server Error",
            "501" => "Not Implemented",
            "502" => "Bad Gateway",
            "503" => "Service Unavailable",
            "504" => "Gateway Timeout",
            "505" => "HTTP Version Not Supported",
            "506" => "Variant Also Negotiates",
            "507" => "Insufficient Storage",
            "508" => "Loop Detected",
            "510" => "Not Extended",
            "511" => "Network Authentication Required",
            _ => "",
        };
        return Err(format!("{url}: {code} {status}").trim_end().into());
    }
    Ok(b)
}
fn asset(release: &Value, name: &str) -> Result<Vec<u8>, String> {
    for a in crate::arr(&release["assets"]) {
        if a["name"] == name {
            return get(crate::s(&a["browser_download_url"]));
        }
    }
    Err(format!(
        "release {} publishes no {name}",
        crate::s(&release["tag_name"])
    ))
}
pub(crate) fn contents(release: &Value) -> Result<(Vec<u8>, Texts), String> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        v => v,
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        v => v,
    };
    let name = format!("atm-{}-{os}-{arch}.tar.gz", crate::s(&release["tag_name"]));
    let archive = asset(release, &name)?;
    let sums = asset(release, "checksums.txt")?;
    let expected = format!("{:x}  {name}", Sha256::digest(&archive));
    if !String::from_utf8_lossy(&sums)
        .split('\n')
        .any(|s| s == expected)
    {
        return Err(format!(
            "the checksum of {name} does not match checksums.txt: nothing was touched"
        ));
    }
    let mut tar = tar::Archive::new(GzDecoder::new(archive.as_slice()));
    let mut bin = None;
    let mut texts = Texts::new();
    let error = |e: io::Error| format!("{name}: {e}");
    for entry in tar.entries().map_err(error)? {
        let mut entry = entry.map_err(error)?;
        let path = entry.path().map_err(error)?.into_owned();
        if path == Path::new("atm") {
            let mut data = vec![];
            entry.read_to_end(&mut data).map_err(error)?;
            bin = Some(data);
        } else if let Ok(text) = path.strip_prefix("share/atm") {
            if !entry.header().entry_type().is_file() {
                continue;
            }
            if text.as_os_str().is_empty()
                || text
                    .components()
                    .any(|p| !matches!(p, Component::Normal(_)))
            {
                return Err(format!(
                    "{name} carries {}, outside share/atm",
                    path.display()
                ));
            }
            let mut data = vec![];
            entry.read_to_end(&mut data).map_err(error)?;
            texts.insert(text.to_owned(), data);
        }
    }
    Ok((bin.ok_or_else(|| format!("{name} carries no atm"))?, texts))
}

fn backup(path: &Path) -> PathBuf {
    let mut old = path.as_os_str().to_owned();
    old.push(".previous");
    old.into()
}
fn remove(path: &Path) {
    if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        remove(&self.0)
    }
}
struct Installed {
    target: PathBuf,
    had_backup: bool,
}
impl Installed {
    fn put(stage: Stage, target: &Path) -> Result<Self, String> {
        let old = backup(target);
        let had_backup = match fs::rename(target, &old) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(io_error("rename", target, e)),
        };
        let installed = Self {
            target: target.to_owned(),
            had_backup,
        };
        if let Err(e) = fs::rename(&stage.0, target) {
            installed.undo()?;
            return Err(io_error("rename", target, e));
        }
        Ok(installed)
    }
    fn undo(self) -> Result<(), String> {
        remove(&self.target);
        if self.had_backup {
            fs::rename(backup(&self.target), &self.target)
                .map_err(|e| io_error("rename", &self.target, e))?;
        }
        Ok(())
    }
    fn finish(self) {
        if self.had_backup {
            remove(&backup(&self.target));
        }
    }
}
fn stage_dir(dir: &Path, mut texts: Texts) -> Result<Stage, String> {
    let path = dir.join("defaults.yaml");
    match fs::read(&path) {
        Ok(bytes) => {
            texts.insert("defaults.yaml".into(), bytes);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(io_error("open", &path, e)),
    }
    super::mkdir(dir.parent().unwrap())?;
    let path = stage_path(dir);
    fs::create_dir(&path).map_err(|e| io_error("mkdir", &path, e))?;
    let stage = Stage(path);
    for (p, b) in texts {
        super::write(&stage.0.join(p), &b, false)?
    }
    Ok(stage)
}
fn stage_path(target: &Path) -> PathBuf {
    target.with_file_name(format!(
        ".atm-update-{}-{}",
        std::process::id(),
        time::OffsetDateTime::now_utc().unix_timestamp_nanos()
    ))
}
fn probe(target: &Path, tag: &str) -> Result<(), String> {
    let mut child = Command::new(target)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("(\"\", {})", io_error("fork/exec", target, e)))?;
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(io::read_to_string(&mut out).unwrap_or_default());
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("(\"\", signal: killed)".into());
        }
        thread::sleep(Duration::from_millis(5));
    };
    let out = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    if status.success() && out.starts_with(&format!("atm {tag} ")) {
        return Ok(());
    }
    let cause = if status.success() {
        "<nil>".to_owned()
    } else {
        format!("exit status {}", status.code().unwrap_or(-1))
    };
    Err(format!("({out:?}, {cause})"))
}
fn swap(target: &Path, bin: &[u8], texts: Texts, tag: &str) -> Result<(), String> {
    let dir = target
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new("/"))
        .join("share/atm");
    for old in [backup(target), backup(&dir)] {
        match old.symlink_metadata() {
            Ok(_) => return Err(format!("refusing update: {} already exists", old.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(io_error("lstat", &old, e)),
        }
    }
    let path = stage_path(target);
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| io_error("open", &path, e))?;
    let stage = Stage(path);
    f.write_all(bin)
        .map_err(|e| io_error("write", &stage.0, e))?;
    f.set_permissions(fs::Permissions::from_mode(0o755))
        .map_err(|e| io_error("chmod", &stage.0, e))?;
    drop(f);
    let installed_texts = if texts.is_empty() {
        None
    } else {
        Some(Installed::put(stage_dir(&dir, texts)?, &dir)?)
    };
    let binary = match Installed::put(stage, target) {
        Ok(binary) => binary,
        Err(e) => {
            if let Some(t) = installed_texts {
                t.undo()?
            }
            return Err(e);
        }
    };
    if let Err(reason) = probe(target, tag) {
        let restore = binary.undo();
        let restore_texts = installed_texts.map(Installed::undo).transpose();
        if let Err(e) = restore.and(restore_texts) {
            return Err(format!(
                "atm {tag} does not answer --version, and the previous atm, kept at {}, could not come back: {e}",
                backup(target).display()
            ));
        }
        return Err(format!(
            "atm {tag} does not answer --version {reason}: the previous atm is back"
        ));
    }
    binary.finish();
    if let Some(t) = installed_texts {
        t.finish()
    }
    Ok(())
}
pub(super) fn update() -> Result<(), String> {
    let target = env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(crate::err)?;
    let api = env::var("ATM_GITHUB_API")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_owned());
    let current = VERSION.split_whitespace().next().unwrap_or("dev");
    let result = update_target(current, &target, &api, super::top().ok().as_deref())?;
    println!("{result}");
    Ok(())
}

pub(crate) fn release(api: &str, which: &str) -> Result<Value, String> {
    serde_json::from_slice(&get(&format!(
        "{api}/repos/thellmwhisperer/agentic-team-member/releases/{which}"
    ))?)
    .map_err(crate::err)
}

fn update_target(
    current: &str,
    target: &Path,
    api: &str,
    root: Option<&Path>,
) -> Result<String, String> {
    if let Some(root) = root {
        let runs = crate::server::runs(root)?;
        let going = runs
            .iter()
            .filter(|o| o["outcome"] == "running")
            .map(|o| crate::s(&o["run"]))
            .collect::<Vec<_>>();
        if !going.is_empty() {
            return Err(format!(
                "runs going here: {}; update once they end",
                going.join(", ")
            ));
        }
    }
    let latest = release(api, "latest")?;
    let tag = crate::s(&latest["tag_name"]);
    if tag == current {
        return Ok(format!("atm {current} is the latest release"));
    }
    if !Regex::new(r"^v\d+\.\d+\.\d+$").unwrap().is_match(current) {
        return Err(format!(
            "this atm is {current}, a build and not a release, and the latest release is {tag}: install it with install.sh"
        ));
    }
    let (bin, texts) = contents(&latest)?;
    swap(target, &bin, texts, tag)?;
    Ok(format!("atm {current} -> {tag}"))
}

#[cfg(test)]
mod twins;
