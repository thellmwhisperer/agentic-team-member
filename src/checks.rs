use super::*;
use engine::{Run, result};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Instant, SystemTime},
};

pub fn snapshot(dir: &Path) -> Res<String> {
    git(dir, &["add", "-A"])?;
    let tree = git(dir, &["write-tree"]);
    git(dir, &["reset", "-q"])?;
    tree
}
pub fn read_test(dir: &Path, test: &str) -> Res<Vec<u8>> {
    let path = Path::new(test);
    let mut depth = 0;
    for c in path.components() {
        match c {
            std::path::Component::Normal(_) => depth += 1,
            std::path::Component::ParentDir => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            break;
        }
    }
    if path.is_absolute() || depth < 0 {
        return Err(format!(
            "the report's test_file {test:?} is not a path in the clone"
        ));
    }
    let why =
        format!("the report's test_file {test:?} cannot be opened inside the clone: open {test}: ");
    let file = dir
        .join(path)
        .canonicalize()
        .map_err(|e| why.clone() + &ioerr(e))?;
    if !file.starts_with(dir) {
        return Err(why + "path escapes from parent");
    }
    fs::read(file).map_err(|e| {
        format!(
            "the report's test_file {test:?} cannot be read inside the clone: read {test}: {}",
            ioerr(e)
        )
    })
}
// A git process on the copy on disk, `.git/atm-files`: `hash-object` names the
// content of a file and `cat-file` gives it back, one file at a time.
struct Disk<'a> {
    dir: &'a Path,
    args: &'a [&'a str],
    git: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl<'a> Disk<'a> {
    fn start(dir: &Path, args: &[&str]) -> Res<Child> {
        Command::new("git")
            .arg("--git-dir=.git/atm-files")
            .args(args)
            .current_dir(dir)
            // Each answer has to arrive before the next question.
            .env("GIT_FLUSH", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(err)
    }
    fn open(dir: &'a Path, args: &'a [&'a str]) -> Res<Self> {
        let mut git = Self::start(dir, args)?;
        let input = git.stdin.take().unwrap();
        let output = BufReader::new(git.stdout.take().unwrap());
        Ok(Self {
            dir,
            args,
            git,
            input,
            output,
        })
    }
    fn ask(&mut self, question: &str) -> Res<String> {
        // When git has ended, the empty answer below reports why.
        let _ = writeln!(self.input, "{question}");
        let mut answer = String::new();
        self.output.read_line(&mut answer).map_err(err)?;
        if answer.is_empty() {
            let why = std::io::read_to_string(self.git.stderr.take().unwrap()).map_err(err)?;
            return Err(format!("copy of the clone's files: {}", why.trim()));
        }
        Ok(answer.trim_end().into())
    }
    fn id(&mut self, path: &Path) -> Res<String> {
        // Quoted as git reads it, in octal, for the names with a quote or a line break.
        let bytes = path.as_os_str().as_bytes().iter();
        let name = bytes.map(|b| format!("\\{b:03o}")).collect::<String>();
        let answer = self.ask(&format!("\"{name}\""));
        // macOS kills a git that maps a program whose content no longer matches
        // its signature. Another git reads that one file from a pipe, without
        // mapping it, and a new process answers for the files that follow.
        if answer.is_ok() || self.git.wait().map_err(err)?.code().is_some() {
            return answer;
        }
        let id = self.id_from_pipe(path)?;
        *self = Self::open(self.dir, self.args)?;
        Ok(id)
    }
    fn id_from_pipe(&self, path: &Path) -> Res<String> {
        let mut file = fs::File::open(self.dir.join(path)).map_err(err)?;
        let args = self.args.iter();
        let args = args.map(|a| a.strip_suffix("-paths").unwrap_or(a));
        let mut git = Self::start(self.dir, &args.collect::<Vec<_>>())?;
        let sent = std::io::copy(&mut file, &mut git.stdin.take().unwrap());
        let output = git.wait_with_output().map_err(err)?;
        if !output.status.success() {
            return Err(format!(
                "copy of the clone's files: {}: {}: {}",
                path.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        sent.map_err(err)?;
        Ok(String::from_utf8_lossy(&output.stdout).trim_end().into())
    }
    fn write(&mut self, id: &str, path: &Path) -> Res {
        let head = self.ask(id)?;
        let size = head
            .strip_prefix(&format!("{id} blob "))
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| format!("{}: copy of the file: {head}", path.display()))?;
        let mut file = fs::File::create(path).map_err(err)?;
        std::io::copy(&mut (&mut self.output).take(size), &mut file).map_err(err)?;
        // The line break after the content, missing if the content was cut short.
        self.output.read_exact(&mut [0]).map_err(err)
    }
}
impl Drop for Disk<'_> {
    fn drop(&mut self) {
        let _ = self.git.kill();
        let _ = self.git.wait();
    }
}
// A file is the name git gives its content, never the content itself: the
// clone can hold several GB of ignored files.
#[derive(PartialEq)]
enum Item {
    File(String, u32),
    Link(PathBuf),
    Dir(u32),
}
// The items, and the modification time of each file and directory among them.
#[derive(Default)]
pub struct Tree(BTreeMap<String, Item>, BTreeMap<String, SystemTime>);
fn walk(dir: &Path, rel: &Path, tree: &mut Tree, disk: &mut Disk) -> Res {
    for entry in fs::read_dir(dir.join(rel)).map_err(err)? {
        let entry = entry.map_err(err)?;
        if entry.file_name() == ".git" {
            continue;
        }
        let path = entry.path();
        let rel = rel.join(entry.file_name());
        let meta = fs::symlink_metadata(&path).map_err(err)?;
        let mode = meta.permissions().mode() & 0o7777;
        let item = if meta.is_symlink() {
            Item::Link(fs::read_link(&path).map_err(err)?)
        } else if meta.is_dir() {
            walk(dir, &rel, tree, disk)?;
            Item::Dir(mode)
        } else if meta.is_file() {
            Item::File(disk.id(&rel)?, mode)
        } else {
            continue;
        };
        let rel = rel.display().to_string();
        if !meta.is_symlink() {
            tree.1.insert(rel.clone(), meta.modified().map_err(err)?);
        }
        tree.0.insert(rel, item);
    }
    Ok(())
}
pub fn remove(path: &Path) -> Res {
    let Ok(meta) = path.symlink_metadata() else {
        return Ok(());
    };
    if !meta.is_dir() {
        return fs::remove_file(path).map_err(err);
    }
    if meta.permissions().mode() & 0o700 != 0o700 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(err)?
    }
    for item in fs::read_dir(path).map_err(err)? {
        remove(&item.map_err(err)?.path())?
    }
    fs::remove_dir(path).map_err(err)
}
impl Tree {
    pub fn contains(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }
    // Files can be put back only from a tree captured with `keep`, which adds to
    // the copy on disk the contents it lacks.
    pub fn capture(dir: &Path, keep: bool) -> Res<Self> {
        let mut args = vec!["hash-object", "--no-filters", "--stdin-paths"];
        if keep {
            args.push("-w")
        }
        let mut tree = Self::default();
        walk(dir, Path::new(""), &mut tree, &mut Disk::open(dir, &args)?)?;
        Ok(tree)
    }
    pub fn changed(&self, other: &Self) -> Vec<String> {
        self.0
            .keys()
            .chain(other.0.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|k| {
                self.0.get(*k) != other.0.get(*k)
                    && !matches!(
                        self.0.get(*k).or_else(|| other.0.get(*k)),
                        Some(Item::Dir(_))
                    )
            })
            .cloned()
            .collect()
    }
    pub fn restore(&self, dir: &Path, only: Option<&[String]>) -> Res {
        self.replace(dir, only, &Tree::capture(dir, false)?)
    }
    fn replace(&self, dir: &Path, only: Option<&[String]>, current: &Self) -> Res {
        let mut disk = Disk::open(dir, &["cat-file", "--batch"])?;
        let wanted = |p: &str| {
            only.is_none_or(|list| list.iter().any(|v| v == p || Path::new(p).starts_with(v)))
        };
        let mut modes = vec![];
        for (p, item) in &current.0 {
            if let Item::Dir(mode) = item
                && mode & 0o700 != 0o700
            {
                let path = dir.join(p);
                fs::set_permissions(&path, fs::Permissions::from_mode(*mode | 0o700))
                    .map_err(err)?;
                modes.push((path, *mode))
            }
        }
        for (p, item) in current.0.iter().rev() {
            if wanted(p) && self.0.get(p) != Some(item) {
                if let Item::Dir(_) = item {
                    if !self.0.contains_key(p) {
                        remove(&dir.join(p))?;
                    }
                } else {
                    fs::remove_file(dir.join(p)).map_err(err)?
                }
            }
        }
        for (p, item) in &self.0 {
            if !wanted(p) || current.0.get(p) == Some(item) {
                continue;
            }
            let path = dir.join(p);
            if path
                .ancestors()
                .take_while(|v| *v != dir)
                .any(Path::is_symlink)
            {
                return Err(format!("{}: path escapes from parent", path.display()));
            }
            fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
            match item {
                Item::Dir(mode) => {
                    fs::create_dir_all(&path).map_err(err)?;
                    modes.push((path, *mode))
                }
                Item::Link(dest) => symlink(dest, path).map_err(err)?,
                Item::File(id, mode) => {
                    disk.write(id, &path)?;
                    fs::set_permissions(&path, fs::Permissions::from_mode(*mode)).map_err(err)?
                }
            }
        }
        for (p, mode) in modes.into_iter().rev() {
            if p.is_dir() && !p.is_symlink() {
                fs::set_permissions(p, fs::Permissions::from_mode(mode)).map_err(err)?
            }
        }
        Ok(())
    }
    pub fn ignored(&self, dir: &Path) -> Res {
        let now = Self::capture(dir, false)?;
        // Putting a file back also changes the time of the directories above it.
        let diff = self
            .0
            .keys()
            .chain(now.0.keys())
            .filter(|k| !Path::new(k).starts_with(".atm"))
            .filter(|k| self.0.get(*k) != now.0.get(*k) || self.1.get(*k) != now.1.get(*k))
            .flat_map(|k| Path::new(k).ancestors())
            .filter(|p| !p.as_os_str().is_empty())
            .collect::<BTreeSet<_>>();
        if diff.is_empty() {
            return Ok(());
        }
        let mut cmd = Command::new("git")
            .args(["check-ignore", "-z", "--stdin"])
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(err)?;
        let mut input = cmd.stdin.take().unwrap();
        let buf = diff
            .into_iter()
            .map(|p| format!("{}\0", p.display()))
            .collect::<String>();
        let sender = thread::spawn(move || input.write_all(buf.as_bytes()));
        let output = cmd.wait_with_output().map_err(err)?;
        let _ = sender.join();
        if output.status.code() == Some(1) {
            return Ok(());
        }
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().into());
        }
        let paths = String::from_utf8_lossy(&output.stdout)
            .split_terminator('\0')
            .map(String::from)
            .collect::<Vec<_>>();
        let changed = paths
            .iter()
            .filter(|p| self.0.get(*p) != now.0.get(*p))
            .cloned()
            .collect::<Vec<_>>();
        self.replace(dir, Some(&changed), &now)?;
        // Build tools compare times: a product put back must stay older than
        // the sources the turn changed, also when its content is the same.
        for p in &paths {
            if let Some(time) = self.1.get(p) {
                let file = fs::File::open(dir.join(p)).map_err(err)?;
                file.set_modified(*time).map_err(err)?
            }
        }
        Ok(())
    }
}

pub fn helper(dir: &Path, program: &str, args: &[&str], timeout: u64) -> Res<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped());
    let interrupts = agent::interrupt();
    let group = agent::own_group(&mut command);
    let mut child = command.spawn().map_err(|e| {
        let msg = if e.kind() == std::io::ErrorKind::NotFound {
            format!("exec: {program:?}: executable file not found in $PATH")
        } else {
            ioerr(e)
        };
        format!("{program} {}: {msg}: ", args.join(" "))
    })?;
    let mut stdout = child.stdout.take().unwrap();
    let output = thread::spawn(move || std::io::read_to_string(&mut stdout).unwrap_or_default());
    let mut stderr = child.stderr.take().unwrap();
    let reader = thread::spawn(move || std::io::read_to_string(&mut stderr).unwrap_or_default());
    let res = wait(
        &mut child,
        &group,
        &interrupts,
        timeout,
        "helper_timeout",
        None,
    );
    drop(interrupts);
    let msg = reader.join().unwrap_or_default();
    res.map_err(|e| format!("{program} {}: {e}: {}", args.join(" "), msg.trim()))?;
    Ok(output.join().unwrap_or_default())
}
// Arm the interrupt guard before spawning. The child can announce that it is
// ready before the thread responsible for waiting gets to run.
fn wait(
    child: &mut std::process::Child,
    group: &str,
    interrupts: &agent::Interrupt,
    timeout: u64,
    key: &str,
    job: Option<&Run>,
) -> Res {
    let started = Instant::now();
    loop {
        if let Some(exit) = child.try_wait().map_err(err)? {
            return if exit.success() {
                Ok(())
            } else {
                Err(format!("exit status {}", exit.code().unwrap_or(-1)))
            };
        }
        let stop = interrupts.received() || job.is_some_and(|r| r.stopped());
        if stop || timeout != 0 && started.elapsed().as_nanos() >= timeout as u128 {
            agent::kill_tree(child.id(), group);
            let _ = child.wait();
            return Err(if stop {
                "interrupted".into()
            } else {
                format!(
                    "timed out after {} (limits.{key})",
                    human(Duration::from_nanos(timeout))
                )
            });
        }
        thread::sleep(Duration::from_millis(3))
    }
}
impl Run<'_> {
    pub fn shell(&self, name: &str, cmd: &str, env: &[(String, String)], tail: &mut String) -> Res {
        let key = match self.step {
            1 => "helper_timeout",
            6 => "delivery_timeout",
            _ => "checks_timeout",
        };
        let limit = self.cfg["limits"][key].as_u64().unwrap_or_default();
        let keep = if self.step == 1 || self.step == 6 {
            60
        } else {
            self.cfg["checks"]["failure_tail_lines"]
                .as_u64()
                .unwrap_or(60) as usize
        };
        let (reader, writer) = std::io::pipe().map_err(err)?;
        // A read that finds no output returns, so that the loop below can end
        // while a process still holds the other side.
        (unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == 0)
            .then_some(())
            .ok_or_else(|| err(std::io::Error::last_os_error()))?;
        let mut command = Command::new("sh");
        command
            .current_dir(&self.clone)
            .args(["-c", cmd])
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(err)?)
            .stderr(writer);
        let interrupts = agent::interrupt();
        let group = agent::own_group(&mut command);
        let mut child = command.spawn().map_err(err)?;
        drop(command);
        let mut sink = if self.step == 6 {
            Some(fs::File::create(self.dir.join("delivery-output.txt")).map_err(err)?)
        } else {
            None
        };
        let mut all = String::new();
        let closed = AtomicBool::new(false);
        let cut = AtomicBool::new(false);
        let (res, left) = thread::scope(|scope| {
            let handle = scope.spawn(|| {
                let interrupts = interrupts;
                let res = wait(&mut child, &group, &interrupts, limit, key, Some(self));
                let ended = Instant::now();
                // A child can outlive the command and hold its output open. Only
                // Delivery waits for it: its command may leave work in progress.
                while self.step != 6 && !closed.load(Ordering::Acquire) {
                    let stop = interrupts.received() || self.stopped();
                    if stop || ended.elapsed() >= Duration::from_secs(1) {
                        agent::kill_tree(child.id(), &group);
                        cut.store(true, Ordering::Release);
                        return if stop {
                            (Err("interrupted".into()), false)
                        } else {
                            (res, true)
                        };
                    }
                    thread::sleep(Duration::from_millis(3))
                }
                (res, false)
            });
            let mut input = BufReader::new(reader);
            let mut buf = vec![];
            loop {
                // Read before the output: what the command wrote is there by then.
                let last = cut.load(Ordering::Acquire);
                match input.read_until(b'\n', &mut buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && !last => {
                        thread::sleep(Duration::from_millis(3));
                        continue;
                    }
                    // The end, once a last line with no line break is written.
                    Ok(0) | Err(_) if buf.is_empty() => break,
                    _ => {}
                }
                if let Some(f) = &mut sink {
                    let _ = f.write_all(&buf);
                }
                let text = String::from_utf8_lossy(&buf);
                all += &text;
                let msg = text.trim_end_matches(['\n', '\r']);
                if self.step != 1 {
                    self.live(json!({"output":msg,"check":name}))
                }
                if self.step == 6 {
                    self.job.frame(json!({"line":msg}))
                }
                buf.clear();
            }
            closed.store(true, Ordering::Release);
            handle.join().unwrap()
        });
        let lines = all.trim().split('\n').collect::<Vec<_>>();
        *tail = lines[lines.len().saturating_sub(keep)..].join("\n");
        if left {
            let msg = "atm: a process still held the output 1 s after the command ended; killed the processes found and went on";
            if self.step != 1 {
                self.live(json!({"output":msg,"check":name}))
            }
            if !tail.is_empty() {
                tail.push('\n')
            }
            tail.push_str(msg)
        }
        res.map_err(|mut e| {
            if !tail.is_empty() {
                e.push('\n');
                e.push_str(tail)
            }
            e
        })
    }
    pub fn command(&self, ev: &mut V, name: &str, cmd: &str, env: &[(String, String)]) -> Res {
        if cmd.is_empty() {
            return Ok(());
        }
        self.live(json!({"check":name,"state":"started"}));
        let start = millis();
        let t = Instant::now();
        let mut tail = String::new();
        let res = self.shell(name, cmd, env, &mut tail);
        let ms = t.elapsed().as_millis();
        let state = result(res.is_ok());
        self.live(json!({"check":name,"state":state,"duration_ms":ms}));
        append(
            &mut ev["commands"],
            json!({"name":name,"command":cmd,"result":state,"tail":tail,"started_at":start,"duration_ms":ms}),
        );
        res.map_err(|e| format!("{name}: {e}"))
    }
    pub fn checks(&mut self, ev: &mut V, reproof: bool) -> Res {
        let cfg = &self.cfg;
        let rules = &cfg["checks"];
        let mut cover = vec![];
        if rules["coverage_env"] == "always"
            || rules["coverage_env"] == "e2e" && !s(&cfg["e2e"]).is_empty()
        {
            let path = self.dir.join(format!(
                "coverage-{}",
                time::OffsetDateTime::now_utc().unix_timestamp_nanos()
            ));
            fs::create_dir(&path).map_err(err)?;
            cover.push(("GOCOVERDIR".to_owned(), path.display().to_string()))
        }
        let head = git(&self.clone, &["rev-parse", "HEAD"])?;
        if head != self.head && cfg["delivery"]["agent_may_commit"] != true {
            return Err(format!(
                "the agent made commits: HEAD is {head}, not the base {}",
                self.head
            ));
        }
        self.head = head;
        let hidden = self.clone.join(".atm");
        let stash = self.dir.join("checks-atm");
        let had = hidden.symlink_metadata().is_ok();
        if had {
            if stash.symlink_metadata().is_ok() {
                return Err(format!(
                    "checks artefact path already exists: {}",
                    stash.display()
                ));
            }
            fs::rename(&hidden, &stash).map_err(err)?
        }
        let run = || -> Res {
            if rules["restore_ignored_files"] == true {
                self.before.ignored(&self.clone)?
            }
            config::check_changes(
                &self.clone,
                &self.base,
                if reproof {
                    None
                } else {
                    Some(s(&self.issue["Text"]))
                },
                !reproof,
                cfg,
                &self.cuts,
            )?;
            let test = s(&self.worker["test_file"]);
            if !test.is_empty() && !reproof {
                read_test(&self.clone, test)?;
            }
            self.command(ev, "install", s(&cfg["install"]), &[])?;
            let mut order = strings(&rules["order"]);
            if let Some(extra) = rules["extra"].as_object() {
                for k in extra.keys().collect::<BTreeSet<_>>() {
                    if !order.contains(&k.as_str()) {
                        order.push(k)
                    }
                }
            }
            let mut res = Ok(());
            for name in order {
                let cmd = rules["extra"][name]
                    .as_str()
                    .unwrap_or_else(|| s(&cfg[name]));
                let env = if matches!(name, "test" | "e2e") {
                    cover.as_slice()
                } else {
                    &[]
                };
                if let Err(e) = self.command(ev, name, cmd, env)
                    && res.is_ok()
                {
                    res = Err(e);
                    if rules["stop_on_first_red"] == true {
                        break;
                    }
                }
            }
            res?;
            if ev.get("commands").is_none() {
                ev["commands"] = V::Null
            }
            Ok(())
        };
        let mut run = run;
        let res = run();
        remove(&hidden)?;
        if had {
            fs::rename(stash, hidden).map_err(err)?
        }
        let current = git(&self.clone, &["rev-parse", "HEAD"])?;
        if cfg["delivery"]["checks_may_commit"] == true {
            self.head = current
        } else if current != self.head && res.is_ok() {
            return Err(format!(
                "the commands made commits: HEAD is {current}, not the base {}",
                self.head
            ));
        }
        res
    }
}

// Keep the contents on disk, in a Git snapshot usable by other ATM processes.
// The tree names them for byte-for-byte restoration of ignored files.
pub fn before(dir: &Path) -> Res<Tree> {
    use std::os::unix::fs::OpenOptionsExt;
    let store = |name: &str, data: &str| {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(dir.join(name))
            .and_then(|mut f| f.write_all(data.as_bytes()))
            .map_err(err)
    };
    git(dir, &["init", "-q", "--bare", ".git/atm-files"])?;
    fs::create_dir_all(dir.join(".git/atm-files/info")).map_err(err)?;
    store(".git/atm-files/info/attributes", "* -text\n")?;
    let every = |args: &[&str]| {
        let mut a = vec![
            "-c",
            "core.bigFileThreshold=1",
            "--git-dir=.git/atm-files",
            "--work-tree=.",
        ];
        a.extend_from_slice(args);
        git(dir, &a)
    };
    let ignored = git(
        dir,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ],
    )?;
    let mut excludes = vec![];
    for path in ignored.split_terminator('\0').filter(|p| p.ends_with('/')) {
        if git(
            dir,
            &[
                &format!("--git-dir={path}.git"),
                "rev-parse",
                "--verify",
                "-q",
                "HEAD",
            ],
        )
        .is_err()
        {
            excludes.push(format!(":(exclude,literal){}", path.trim_end_matches('/')))
        }
    }
    let mut args = vec!["add", "-A", "-f", "--", "."];
    args.extend(excludes.iter().map(String::as_str));
    every(&args)?;
    let id = every(&["write-tree"])?;
    every(&["update-ref", "refs/atm-before", &id])?;
    // Nested, ignored repositories use a separate tree since the outer Git
    // index stores only a gitlink, or nothing for an unborn repository.
    if ignored.contains("/\0") || dir.join(".git/atm-nested").exists() {
        git(dir, &["init", "-q", "--bare", ".git/atm-nested"])?;
        fs::create_dir_all(dir.join(".git/atm-nested/info")).map_err(err)?;
        store(".git/atm-nested/info/attributes", "* -text\n")?;
        // The copy finds these contents there instead of adding them again.
        store(
            ".git/atm-files/objects/info/alternates",
            "../../atm-nested/objects\n",
        )?;
        let nested = |sub: &str, args: &[&str]| {
            let root = format!("--work-tree={sub}");
            let mut a = vec![
                "-c",
                "core.bigFileThreshold=1",
                "--git-dir=.git/atm-nested",
                root.as_str(),
            ];
            a.extend_from_slice(args);
            git(dir, &a)
        };
        let mut trees = vec![];
        for sub in ignored.split_terminator('\0').filter(|p| p.ends_with('/')) {
            nested(sub, &["read-tree", "--empty"])?;
            nested(sub, &["add", "-A", "-f", "."])?;
            trees.push((sub, nested(sub, &["write-tree"])?));
        }
        nested(".", &["read-tree", "--empty"])?;
        for (sub, id) in trees {
            nested(".", &["read-tree", &format!("--prefix={sub}"), &id])?;
        }
        let id = nested(".", &["write-tree"])?;
        nested(".", &["update-ref", "refs/atm-before", &id])?;
    }
    // Record in depth-first directory order, including nested .git contents.
    fn list(root: &Path, dir: &Path, paths: &mut Vec<String>) -> Res {
        let mut entries = fs::read_dir(root.join(dir))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        entries.sort_by_key(|f| f.file_name());
        for entry in entries {
            let path = dir.join(entry.file_name());
            if path == Path::new(".git") {
                continue;
            }
            paths.push(path.display().to_string());
            if entry.file_type().map_err(err)?.is_dir() {
                list(root, &path, paths)?
            }
        }
        Ok(())
    }
    let mut paths = vec![String::from(".")];
    list(dir, Path::new(""), &mut paths)?;
    store(".git/atm-before", &paths.join("\0"))?;
    // Last, when the snapshot already holds nearly every content.
    Tree::capture(dir, true)
}
