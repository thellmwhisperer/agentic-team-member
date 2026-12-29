use super::*;
use engine::{Run, result};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::Instant,
};
pub fn slug(text: &str) -> String {
    let normalized = regex::Regex::new("[^a-z0-9]+")
        .unwrap()
        .replace_all(&text.to_lowercase(), "-")
        .to_string();
    let name = normalized.trim_matches('-');
    if name.is_empty() {
        "run".into()
    } else {
        name.into()
    }
}
fn copy_cache(src: &Path, dest: &Path) -> Res {
    if !src.exists() {
        return Ok(());
    }
    let info = fs::symlink_metadata(src).map_err(err)?;
    if info.is_dir() {
        fs::create_dir_all(dest).map_err(err)?;
        for child in fs::read_dir(src).map_err(err)? {
            let child = child.map_err(err)?;
            copy_cache(&child.path(), &dest.join(child.file_name()))?
        }
        fs::set_permissions(dest, info.permissions()).map_err(err)
    } else if info.is_file() {
        fs::copy(src, dest).map_err(err)?;
        Ok(())
    } else {
        Err(format!("{}: invalid argument", src.display()))
    }
}
fn side(dir: &Path, name: &str) -> PathBuf {
    dir.with_file_name(format!(
        "{}.{}",
        dir.file_name().unwrap().to_string_lossy(),
        name
    ))
}
fn claim(parent: &Path, stamp: &str) -> Res<PathBuf> {
    let mut n = 0;
    loop {
        n += 1;
        let name = if n == 1 {
            format!("atm-run-{stamp}")
        } else {
            format!("atm-run-{stamp}-{n}")
        };
        let dir = parent.join(name);
        let lock = side(&dir, "lock");
        if let Err(e) = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&lock)
        {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(err(e));
        }
        if let Err(e) = fs::create_dir(&dir) {
            let _ = fs::remove_file(lock);
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(err(e));
        }
        return Ok(dir);
    }
}
pub fn clone(r: &mut Run, ev: &mut V) -> Res {
    sweep(r);
    let parent = r.root.join(".atm/clones");
    fs::create_dir_all(&parent).map_err(err)?;
    let stamp = OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year][month][day]-[hour][minute][second]"
        ))
        .unwrap();
    r.clone = claim(&parent, &stamp)?;
    *ev = json!({"clone":r.clone,"sha":r.base,"commands":null});
    r.report["nodes"][1]["clone"] = json!(r.clone);
    let dir = r.clone.to_str().unwrap();
    let root = r.root.to_str().unwrap();
    git(
        &r.root,
        &["clone", "-q", "--local", "--no-checkout", root, dir],
    )?;
    // The clone took the repository's local branches as origin's: replace them with
    // the remote's, which the repository has fetched.
    let refs = "+refs/remotes/origin/*:refs/remotes/origin/*";
    git(&r.root, &["-C", dir, "fetch", "-q", "--prune", root, refs])?;
    git(&r.root, &["-C", dir, "fetch", "-q", root, &r.base])?;
    git(&r.root, &["-C", dir, "checkout", "-q", "--detach", &r.base])?;
    copy_cache(
        &r.root.join(".tmp/slopslint"),
        &r.clone.join(".tmp/slopslint"),
    )
    .map_err(|e| format!("copy slopslint cache: {e}"))?;
    let mut exclude = OpenOptions::new()
        .create(true)
        .append(true)
        .open(r.clone.join(".git/info/exclude"))
        .map_err(err)?;
    writeln!(exclude, "\n/.atm/").map_err(err)?;
    r.command(ev, "install", s(&r.cfg["install"]), &[])
}
fn identity(root: &Path, rules: &V) -> Res<Vec<(String, String)>> {
    let mut ids = vec![];
    for role in ["author", "committer"] {
        let var = format!("GIT_{}_IDENT", role.to_uppercase());
        let id = git(root, &["-c", "user.useConfigOnly=true", "var", &var])
            .map_err(|e| format!("no git {role} identity in {}: {e}", root.display()))?;
        let (name, rest) = id
            .split_once(" <")
            .ok_or_else(|| format!("no git {role} identity in {}", root.display()))?;
        let email = rest.split('>').next().unwrap();
        if rules["refuse_localhost_identity"] == true && email.ends_with("@localhost") {
            return Err(format!(
                "the git {role} identity of {} is {email}, at localhost",
                root.display()
            ));
        }
        ids.push((name.to_string(), email.to_string()))
    }
    Ok(ids)
}
pub fn commit(r: &Run, message: &str) -> Res<String> {
    let mut flags = vec![];
    for (role, (name, email)) in ["author", "committer"]
        .into_iter()
        .zip(identity(&r.root, &r.cfg["delivery"])?)
    {
        flags.extend([
            "-c".to_owned(),
            format!("{role}.name={name}"),
            "-c".to_owned(),
            format!("{role}.email={email}"),
        ])
    }
    let hooks = r.cfg["delivery"]["commit_hooks"] == "run";
    if hooks {
        let path = git(
            &r.root,
            &["rev-parse", "--path-format=absolute", "--git-path", "hooks"],
        )?;
        flags.extend(["-c".into(), format!("core.hooksPath={path}")])
    }
    let mut args = flags.iter().map(String::as_str).collect::<Vec<_>>();
    args.extend([
        "commit",
        "-q",
        if hooks { "--verify" } else { "--no-verify" },
        "--cleanup=verbatim",
    ]);
    if r.step == 5 {
        args.push("--allow-empty")
    }
    args.extend(["-m", message]);
    git(&r.clone, &args)?;
    git(&r.clone, &["rev-parse", "HEAD"])
}
pub fn foreign(root: &Path, clone: &Path, range: &str, rules: &V) -> Res {
    let log = git(clone, &["log", "--format=%h %an <%ae>%x00%cn <%ce>", range])?;
    if !log.is_empty() {
        let ids = identity(root, rules)?
            .iter()
            .map(|(n, e)| format!("{n} <{e}>"))
            .collect::<Vec<_>>();
        let mut allowed = strings(&rules["allowed_authors"]);
        if allowed.contains(&"repository") {
            allowed.extend(ids.iter().map(String::as_str))
        }
        for l in log.lines() {
            let (sha, who) = l.split_once(' ').unwrap_or_default();
            let (a, b) = who.split_once('\0').unwrap_or_default();
            if !allowed.contains(&a) || !allowed.contains(&b) {
                return Err(format!(
                    "commit {sha} is by {a}, {b}, not the repository's identity {}, {} or another of delivery.allowed_authors",
                    ids[0], ids[1]
                ));
            }
        }
    }
    Ok(())
}
fn prepare(r: &mut Run, branch: &str) -> Res<(String, String)> {
    let origin = git(&r.root, &["remote", "get-url", "origin"])
        .map_err(|e| format!("no origin to deliver to: {e}"))?;
    let rules = &r.cfg["delivery"];
    let pony = &r.cfg["ponytail"];
    let pattern = s(&pony["commit_message"])
        .split("{n}")
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join("[0-9][0-9]*");
    let grep = format!("--grep=^{pattern}$");
    let range = format!("{}..HEAD", r.base);
    let cuts = git(
        &r.clone,
        &["log", "--reverse", "-E", "--format=%b", &grep, &range],
    )?
    .replace("\n\n", "\n");
    let tombs = git(
        &r.clone,
        &[
            "log",
            "--reverse",
            "-E",
            "--name-only",
            "--format=",
            "--diff-filter=A",
            &grep,
            &range,
            "--",
            s(&pony["tombstones_dir"]),
        ],
    )?;
    git(&r.clone, &["checkout", "-q", "-B", branch])?;
    if !git(&r.clone, &["status", "--porcelain"])?.is_empty() {
        git(&r.clone, &["add", "-A"])?;
        commit(
            r,
            &s(&rules["commit_message"]).replace("{title}", s(&r.issue["Title"])),
        )?;
    }
    git(&r.clone, &["remote", "set-url", "origin", &origin])?;
    foreign(&r.root, &r.clone, &range, rules)?;
    r.report["head_sha"] = json!(git(&r.clone, &["rev-parse", "HEAD"])?);
    let mut intent = s(&r.issue["Text"]).to_owned();
    if !tombs.is_empty() {
        intent = format!(
            "{}\n\n## Files ATM adds\n\n`{}`: ATM's slop detector records each cut it kept here, as slopslint tombstones. They are not part of the issue's scope surface and never a split trigger.",
            intent.trim_end_matches('\n'),
            tombs.split_whitespace().collect::<Vec<_>>().join("`, `")
        )
    }
    Ok((cuts, intent))
}
fn row<T>(r: &mut Run, name: &str, task: impl FnOnce(&mut Run) -> Res<T>) -> Res<T> {
    let rows = &mut r.report["nodes"][6]["rows"];
    let index = arr(rows).len();
    append(
        rows,
        json!({"name":name,"result":"running","started_at":millis(),"duration_ms":0}),
    );
    r.write()?;
    r.live(json!({"check":name,"state":"started"}));
    let start = Instant::now();
    let res = task(r);
    let ms = start.elapsed().as_millis();
    let state = result(res.is_ok());
    let item = &mut r.report["nodes"][6]["rows"][index];
    item["duration_ms"] = json!(ms);
    item["result"] = json!(state);
    r.write()?;
    r.live(json!({"check":name,"state":state,"duration_ms":ms}));
    res
}
pub fn run(r: &mut Run, ev: &mut V) -> Res {
    let stamp = r
        .clone
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("atm-run-");
    let slug = slug(s(&r.issue["Title"]));
    let branch = s(&r.cfg["delivery"]["branch"])
        .replace("{slug40}", slug[..slug.len().min(40)].trim_end_matches('-'))
        .replace("{time}", stamp);
    ev["branch"] = json!(branch);
    let (cuts, intent) = row(r, "commit", |r| prepare(r, &branch))?;
    let env = [
        ("ATM_TITLE", s(&r.issue["Title"]).into()),
        (
            "ATM_ISSUE",
            if r.issue["Number"] == 0 {
                String::new()
            } else {
                r.issue["Number"].to_string()
            },
        ),
        ("ATM_ISSUE_TEXT", s(&r.issue["Text"]).into()),
        ("ATM_INTENT", intent),
        ("ATM_BRANCH", branch.clone()),
        ("ATM_CLONE", r.clone.display().to_string()),
        (
            "ATM_REPORT",
            r.dir.join("report.json").display().to_string(),
        ),
        ("ATM_PONYTAIL", cuts),
    ]
    .map(|(k, v)| (k.to_string(), v));
    let res = row(r, "command", |r| {
        let cmd = s(&r.cfg["delivery"]["command"]);
        let mut tail = String::new();
        let start = millis();
        let t = Instant::now();
        let res = r.shell("delivery", cmd, &env, &mut tail);
        ev["commands"] = json!([{"name":"delivery","command":cmd,"result":result(res.is_ok()),"tail":tail,"started_at":start,"duration_ms":t.elapsed().as_millis()}]);
        res.map_err(|e| format!("delivery: {e}"))
    });
    fs::write(
        side(&r.clone, "delivered"),
        format!("{branch} {}\n", r.branch),
    )
    .map_err(err)?;
    res
}
fn same(file: &File, path: &Path) -> bool {
    file.metadata().is_ok_and(|a| {
        path.symlink_metadata()
            .is_ok_and(|b| a.ino() == b.ino() && a.dev() == b.dev())
    })
}
pub fn release(dir: &Path, repo: &str) -> Res {
    if !dir.exists() {
        return Ok(());
    }
    for p in dir.ancestors() {
        if p.is_symlink() {
            return Err(format!(
                "{} is not a plain directory",
                p.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    let _parent = File::open(dir.parent().unwrap()).map_err(err)?;
    let held = File::open(dir).map_err(err)?;
    let lockpath = side(dir, "lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lockpath)
        .map_err(err)?;
    if !same(&lock, &lockpath) || lock.try_lock().is_err() {
        return Ok(());
    }
    if let Ok(b) = fs::read_to_string(side(dir, "delivered")) {
        let (branch, base) = b.trim().split_once(' ').unwrap_or_default();
        let mut merged = false;
        if dir.join(".git").is_dir() && git(dir, &["fetch", "-q", "origin", base]).is_ok() {
            // A fetch can outlive the selected path. Never query its replacement.
            if !same(&held, dir) {
                return Ok(());
            }
            merged = git(dir, &["branch", "--merged", "FETCH_HEAD", "--list", branch])
                .is_ok_and(|x| !x.is_empty())
        }
        if !merged
            && (repo.is_empty()
                || run_cmd(
                    dir,
                    "gh",
                    &[
                        "pr", "view", branch, "--repo", repo, "--json", "state", "--jq", ".state",
                    ],
                )
                .map_or(true, |x| x.trim() == "OPEN"))
        {
            return Ok(());
        }
    }
    if !same(&lock, &lockpath) {
        return Ok(());
    }
    remove_selected(dir, &held)
}
fn remove_selected(dir: &Path, held: &File) -> Res {
    let replaced = format!(
        "{} was replaced since it was selected: kept",
        dir.file_name().unwrap().to_string_lossy()
    );
    if !same(held, dir) {
        return Err(replaced);
    }
    for child in fs::read_dir(dir).map_err(err)? {
        if !same(held, dir) {
            return Err(replaced);
        }
        checks::remove(&child.map_err(err)?.path())?
    }
    if !same(held, dir) {
        return Err(replaced);
    }
    fs::remove_dir(dir).map_err(err)?;
    for ext in ["pid", "delivered", "lock"] {
        checks::remove(&side(dir, ext))?
    }
    Ok(())
}
pub fn sweep(r: &mut Run) {
    let dirs = r.root.join(".atm/clones");
    let clones = match fs::read_dir(&dirs) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            append(
                &mut r.report["clone_cleanup"],
                json!({"error":format!("open {}: {}",dirs.display(),ioerr(e)),"path":dirs}),
            );
            return;
        }
    };
    let mut paths = clones
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_dir())
                && e.file_name().to_string_lossy().starts_with("atm-run-")
        })
        .map(|e| e.path())
        .filter(|p| *p != r.clone && side(p, "delivered").exists())
        .collect::<Vec<_>>();
    paths.sort();
    let mut protect = HashSet::new();
    let mut all = false;
    let runs = r.root.join(".atm/runs");
    let entries = match fs::read_dir(&runs) {
        Ok(v) => v,
        Err(e) => {
            append(
                &mut r.report["clone_cleanup"],
                json!({"error":format!("open {}: {}",runs.display(),ioerr(e)),"path":r.root}),
            );
            return;
        }
    };
    for d in entries.flatten() {
        let path = d.path().join("report.json");
        if !path.exists() {
            continue;
        }
        let v = read_json(&path);
        if !v.is_object() {
            let msg = fs::read_to_string(&path)
                .ok()
                .and_then(|b| serde_json::from_str::<V>(&b).err())
                .map(err)
                .unwrap_or_default();
            append(
                &mut r.report["clone_cleanup"],
                json!({"path":r.root,"error":format!("{}: {msg}",path.display())}),
            );
            return;
        }
        let clone = arr(&v["nodes"])
            .iter()
            .find(|n| n["name"] == "clone")
            .map(|n| s(&n["clone"]))
            .unwrap_or("");
        let pending =
            v["resumable"] == true || arr(&v["decisions"]).iter().any(|a| a["answer"] == "");
        if pending && clone.is_empty() {
            all = true
        }
        if pending
            || !s(&v["failed_node"]).is_empty()
            || arr(&v["nodes"]).iter().any(|n| n["result"] == "running")
        {
            protect.insert(PathBuf::from(clone));
        }
    }
    for path in paths {
        let mut decision = json!({"path":path,"result":"kept"});
        if !all
            && !protect.contains(&path)
            && let Err(e) = release(&path, &config::github_repo())
        {
            decision["error"] = json!(e)
        }
        if !path.exists() {
            decision["result"] = json!("removed")
        }
        sort(&mut decision);
        append(&mut r.report["clone_cleanup"], decision)
    }
}

#[cfg(test)]
mod twins;
