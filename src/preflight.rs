use super::*;
pub fn resume(root: &Path, label: &str) -> Res<V> {
    if label.is_empty() {
        return Ok(V::Null);
    }
    let dir = root.join(".atm/runs").join(label);
    if label.contains('/') || !dir.exists() {
        return Err(format!("no run {label}"));
    }
    let r = read_json(&dir.join("report.json"));
    let mut p = read_json(&dir.join("resume/resume.json"));
    if r["resumable"] != true || p.is_null() {
        return Err(format!(
            "run {label} is not resumable: it has no available saved work"
        ));
    }
    if s(&p["original"]["Text"]).trim().is_empty() {
        return Err(format!(
            "cannot resume run {label}: saved original issue text is missing"
        ));
    }
    let base = s(&p["base"]);
    if git(
        root,
        &["rev-parse", "--verify", "-q", &format!("{base}^{{commit}}")],
    )
    .is_err()
    {
        return Err(format!(
            "cannot resume run {label}: the repository no longer has its base commit {base}"
        ));
    }
    p["failed_node"] = r["failed_node"].clone();
    p["finding"] = r["reason"].clone();
    p["run"] = json!(label);
    Ok(p)
}
pub fn base(root: &Path, refname: &str) -> Res<Option<String>> {
    match run_cmd(root, "git", &["show", &format!("{refname}:.atm.yaml")]) {
        Ok(b) => Ok(Some(b)),
        Err(e) => {
            if git(
                root,
                &["ls-tree", "--name-only", refname, "--", ".atm.yaml"],
            )
            .is_ok_and(|s| s.is_empty())
            {
                Ok(None)
            } else {
                Err(e)
            }
        }
    }
}
fn load(root: &Path, flags: &mut V, from: &V) -> Res<(String, V)> {
    // These commands ask the remote, which can fail to answer.
    let limit = helper_timeout(&json!({"limits": config::installed_limits()?}));
    let remote = |args: &[&str]| checks::helper(root, "git", args, limit);
    let mut branch = s(&flags["base-ref"]).to_string();
    if !from.is_null() {
        branch = s(&from["base_ref"]).into()
    }
    if branch.is_empty() && from.is_null() {
        let heads = remote(&["ls-remote", "--", "origin", "HEAD"])?;
        if let Some(id) = heads.lines().find_map(|l| l.strip_suffix("\tHEAD")) {
            remote(&["fetch", "-q", "origin", "--no-write-fetch-head", id])?;
            branch = config::base_ref(
                "origin/HEAD:.atm.yaml",
                base(root, id)?.unwrap_or_default().as_bytes(),
            )?;
        }
        if branch.is_empty() {
            branch = "main".into()
        }
    }
    flags["base-ref"] = json!(branch);
    remote(&[
        "fetch",
        "-q",
        "origin",
        &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
    ])?;
    let sha = git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("refs/remotes/origin/{branch}^{{commit}}"),
        ],
    )?;
    let raw = base(root, &sha).map_err(|e| format!("base ref {sha:?}: {e}"))?;
    let mut c = config::parse(
        root,
        &format!("{sha}:.atm.yaml"),
        raw.as_deref().map(str::as_bytes),
        flags,
    )
    .map_err(|e| {
        if raw.is_none() {
            format!("base ref {sha:?}: {e}")
        } else {
            e
        }
    })?;
    c["harness_arg"] = flags["harness-arg"].clone();
    c["env"] = flags["env"].clone();
    c["current_sha"] = json!(sha);
    if from["unit"].as_u64().unwrap_or(0) > 1 && c["decisions"]["resume_any_unit"] != true {
        return Err(format!(
            "cannot resume run {}: it stopped at unit {}, a follow-up unit; follow-ups were retired, so launch the issue again",
            s(&from["run"]),
            from["unit"]
        ));
    }
    let allowed = strings(&c["decisions"]["skippable_steps"]);
    for step in strings(&flags["skip"]) {
        if !allowed.contains(&step) {
            return Err(format!(
                "--skip: unknown step {step:?}; it accepts: {}",
                allowed.join(", ")
            ));
        }
    }
    if fs::read_to_string(root.join(".atm.yaml")).unwrap_or_default() != raw.unwrap_or_default() {
        eprintln!(
            "preflight: config: warning: the working tree's .atm.yaml differs from {branch}'s, which the run uses"
        )
    }
    Ok((sha, c))
}
fn temp(kind: &str) -> Res<PathBuf> {
    let dir = env::temp_dir().join(format!(
        "atm-{kind}-{}-{}",
        std::process::id(),
        OffsetDateTime::now_utc().unix_timestamp_nanos()
    ));
    fs::create_dir(&dir).map_err(err)?;
    Ok(dir)
}
/// Puts the saved work on `head`, in a scratch clone, when the base branch has
/// moved since. The result stays in the repository, and `from` names it.
fn replay(root: &Path, from: &mut V, branch: &str, head: &str, limit: u64) -> Res {
    if from.is_null() || from["base"] == head {
        return Ok(());
    }
    let dir = temp("resume")?;
    let r = pick(root, &dir, from, branch, head, limit);
    let _ = fs::remove_dir_all(dir);
    r
}
fn pick(root: &Path, dir: &Path, from: &mut V, branch: &str, head: &str, limit: u64) -> Res {
    let run = s(&from["run"]).to_owned();
    let bundle = root.join(".atm/runs").join(&run).join("resume/work.bundle");
    let (top, clone) = (root.to_str().unwrap(), dir.to_str().unwrap());
    let call = |program: &str, args: &[&str]| {
        checks::helper(dir, program, args, limit).map(|out| out.trim().to_owned())
    };
    call(
        "git",
        &["clone", "-q", "--shared", "--no-checkout", top, clone],
    )?;
    call("git", &["checkout", "-q", "--detach", head])?;
    call(
        "git",
        &["fetch", "-q", bundle.to_str().unwrap(), "refs/atm/resume"],
    )?;
    let range = format!("{}..FETCH_HEAD", s(&from["base"]));
    let commits = call(
        "git",
        &[
            "rev-list",
            "--reverse",
            "--first-parent",
            &range,
            "--not",
            head,
        ],
    )?;
    for old in commits.lines() {
        let parents = call("git", &["show", "-s", "--format=%P", old])?;
        let parents = parents.split_whitespace().collect::<Vec<_>>();
        let merge = parents.len() > 1;
        if merge {
            let files = call(
                "git",
                &[
                    "diff-tree",
                    "-m",
                    "--no-commit-id",
                    "--name-only",
                    "-r",
                    "-z",
                    old,
                ],
            )?;
            let resolved = call(
                "git",
                &[
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--name-only",
                    "-z",
                    old,
                ],
            )?;
            if parents.len() != 2
                || !resolved.is_empty()
                || (!files.is_empty()
                    && call("git", &["merge-base", "--is-ancestor", parents[1], head]).is_err())
            {
                return Err(format!(
                    "cannot replay merge {old} of run {run} without losing work in {}",
                    format!("{files}{resolved}")
                        .trim_end_matches('\0')
                        .replace('\0', ", ")
                ));
            }
        }
        // Delivery checks who made each commit, so its committer stays.
        let who = call(
            "git",
            &[
                "log",
                "-1",
                "--format=GIT_COMMITTER_NAME=%cn%nGIT_COMMITTER_EMAIL=%ce%nGIT_COMMITTER_DATE=%cI",
                old,
            ],
        )?;
        let mut args = who.lines().collect::<Vec<_>>();
        if merge {
            args.extend(["git", "commit", "--allow-empty", "-C"]);
        } else {
            args.extend(["git", "cherry-pick", "--keep-redundant-commits"]);
        }
        args.push(old);
        if let Err(e) = call("env", &args) {
            let files = call("git", &["diff", "--name-only", "--diff-filter=U", "-z"])?;
            if files.is_empty() {
                return Err(e);
            }
            return Err(format!(
                "the work of run {run} conflicts with {head}, the head of {branch}, in {}",
                files.trim_end_matches('\0').replace('\0', ", ")
            ));
        }
        let new = call("git", &["rev-parse", "HEAD"])?;
        for cut in from["cuts"].as_array_mut().into_iter().flatten() {
            if cut == old {
                *cut = json!(new)
            }
        }
        from["work"] = json!(new);
    }
    let fetch = ["fetch", "-q", "--no-write-fetch-head", clone, "HEAD"];
    git(root, &fetch).map(|_| ())
}
fn green(root: &Path, c: &V) -> Res {
    let repo = config::github_repo();
    if repo.is_empty() {
        eprintln!("preflight: base green: skipped, origin is not on GitHub");
        return Ok(());
    }
    let sha = s(&c["current_sha"]);
    let raw = checks::helper(
        root,
        "gh",
        &[
            "run",
            "list",
            "--repo",
            &repo,
            "--commit",
            sha,
            "--status",
            "completed",
            "--json",
            "workflowName,conclusion",
        ],
        helper_timeout(c),
    )?;
    let runs: V = serde_json::from_str(&raw).map_err(err)?;
    let workflows = strings(&c["checks"]["base_green_workflows"]);
    let mut seen = vec![];
    for r in arr(&runs) {
        let name = s(&r["workflowName"]);
        if !workflows.is_empty() && !workflows.contains(&name) || seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let result = s(&r["conclusion"]);
        if !matches!(result, "success" | "skipped") {
            return Err(format!("{name} on {sha}: {result}"));
        }
    }
    if seen.is_empty() {
        return Err(format!("no completed CI run on {sha}"));
    }
    for name in workflows {
        if !seen.contains(&name) {
            return Err(format!("no completed CI run for {name} on {sha}"));
        }
    }
    Ok(())
}
fn files(root: &Path, sha: &str, f: &V, from: &V, c: &V) -> Res {
    let mut args = strings(&f["harness-arg"]);
    args.extend(strings(&from["harness_args"]));
    for (i, a) in args.iter().enumerate() {
        let (k, v) = a
            .split_once('=')
            .unwrap_or((a, args.get(i + 1).copied().unwrap_or("")));
        if !matches!(k, "--settings" | "--skill") || k == "--settings" && v.starts_with('{') {
            continue;
        }
        if Path::new(v).is_absolute() {
            fs::File::open(v).map_err(|e| format!("{k}: open {v}: {}", ioerr(e)))?;
        } else {
            git(
                root,
                &[
                    "cat-file",
                    "-e",
                    &format!("{sha}:{}", clean(Path::new(v)).display()),
                ],
            )
            .map_err(|e| format!("{k}: {e}"))?;
        }
    }
    let has = |k: &str| !f[k].is_null() || !from["text_overrides"][k].is_null();
    if has("ponytail-skill") {
        return Err("--ponytail-skill: atm run sends no ponytail skill".into());
    }
    for k in ["ponytail-brief-template", "ponytail-review-skill"] {
        if has(k) && c["ponytail_enabled"] == false {
            return Err(format!("--{k}: ponytail: false runs no ponytail step"));
        }
    }
    let saved = &from["agent"];
    for h in [
        saved["Harness"]
            .as_str()
            .unwrap_or_else(|| s(&saved["harness"])),
        s(&c["harness"]),
    ] {
        let appended = !s(&f["system-prompt"]).is_empty() || !from["system_prompt"].is_null();
        if matches!(h, "hermes" | "antigravity") {
            if appended {
                return Err(format!(
                    "--system-prompt: harness {h} takes no system prompt"
                ));
            }
            if has("system-md") {
                return Err(format!("--system-md: harness {h} takes no SYSTEM.md"));
            }
        }
        if has("system-md") && !appended && matches!(h, "opencode" | "cursor") {
            return Err(format!(
                "--system-md: harness {h} takes SYSTEM.md only with --system-prompt"
            ));
        }
    }
    Ok(())
}
fn helper_timeout(c: &V) -> u64 {
    c["limits"]["helper_timeout"].as_u64().unwrap_or(0)
}
fn delivery(root: &Path, c: &V) -> Res {
    let cmd = s(&c["delivery"]["command"]);
    let mut quote = None;
    let mut word = String::new();
    for ch in cmd.trim().chars() {
        if let Some(q) = quote {
            if q == ch { quote = None } else { word.push(ch) }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch)
        } else if ch.is_whitespace() || ";&|<>()".contains(ch) {
            break;
        } else {
            word.push(ch)
        }
    }
    if cmd.trim().is_empty() {
        word = "true".into()
    }
    checks::helper(
        root,
        "sh",
        &["-c", "command -v \"$1\"", "sh", &word],
        helper_timeout(c),
    )
    .map_err(|e| format!("{word:?} is not on PATH nor a word of sh: {e}"))?;
    Ok(())
}
fn compile(root: &Path, sha: &str, c: &V) -> Res {
    let line = s(&c["compile"]);
    if line.trim().is_empty() {
        return Ok(());
    }
    let dir = temp("compile")?;
    let limit = helper_timeout(c);
    let r = checks::helper(
        root,
        "sh",
        &[
            "-c",
            "git archive \"$1\" | tar -x -C \"$2\"",
            "sh",
            sha,
            dir.to_str().unwrap(),
        ],
        limit,
    )
    .and_then(|_| checks::helper(&dir, "sh", &["-c", "eval \"$1\" >&2", "sh", line], limit));
    let _ = fs::remove_dir_all(dir);
    r.map(|_| ())
}
pub fn prepare(root: &Path, mut flags: V, mut pos: Vec<String>) -> Res<V> {
    let mut from = resume(root, s(&flags["resume"]))?;
    if !from.is_null() {
        if !pos.is_empty() {
            return Err(text::lookup("run").unwrap().lines().next().unwrap().into());
        }
        pos.push(s(&from["issue"]).to_string())
    }
    let (pin, mut c) =
        load(root, &mut flags, &from).map_err(|e| format!("preflight: config: {e}"))?;
    let branch = s(&flags["base-ref"]);
    replay(root, &mut from, branch, &pin, helper_timeout(&c))
        .map_err(|e| format!("preflight: saved work: {e}"))?;
    for k in strings(&c["checks"]["preflight"]) {
        match k {
            "base_green" => green(root, &c),
            "worker_files" => files(root, &pin, &flags, &from, &c),
            "delivery" if !strings(&flags["skip"]).contains(&"delivery") => delivery(root, &c),
            "compile" => compile(root, &pin, &c),
            _ => Ok(()),
        }
        .map_err(|e| format!("preflight: {}: {e}", k.replace('_', " ")))?
    }
    brief::texts(&mut c, &flags, &from).map_err(|e| format!("preflight: worker files: {e}"))?;
    if pos[0].parse::<i64>().is_err() {
        pos[0] = absolute(&pos[0])?.display().to_string()
    }
    Ok(
        json!({"cmd":"run","args":pos,"flags":flags,"from_run":from,"base_sha":pin,"limits":c["limits"],"config":c,"launch_env":launch::request()}),
    )
}

// Match filepath.Abs: remove . and .. without resolving symbolic links.
pub fn absolute(path: &str) -> Res<PathBuf> {
    if path.is_empty() {
        return env::current_dir().map_err(err);
    }
    Ok(clean(&std::path::absolute(path).map_err(err)?))
}
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            std::path::Component::ParentDir if out.has_root() => {}
            std::path::Component::CurDir => {}
            _ => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".")
    }
    out
}
