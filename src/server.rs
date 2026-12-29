// One socket and one writer of runs.jsonl per repository. A disconnected viewer
// drops its stream, never the thread doing the work.
use super::*;
use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    process::Stdio,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Instant,
};
pub const ZERO: &str = "0001-01-01T00:00:00Z";
fn socket(root: &Path) -> PathBuf {
    let p = root.join(".atm/atm.sock");
    // Unix socket paths have a small, platform-specific length limit.
    if let Ok(cwd) = env::current_dir() {
        if let Ok(q) = p.strip_prefix(&cwd) {
            return q.to_owned();
        }
        if let Ok(suffix) = cwd.strip_prefix(root) {
            let mut q = PathBuf::new();
            for _ in suffix.components() {
                q.push("..");
            }
            q.push(".atm/atm.sock");
            if q.as_os_str().len() < p.as_os_str().len() {
                return q;
            }
        }
    }
    p
}
fn connect(root: &Path) -> Res<UnixStream> {
    let sock = socket(root);
    if let Ok(c) = UnixStream::connect(&sock) {
        return Ok(c);
    }
    let dir = root.join(".atm");
    fs::create_dir_all(&dir).map_err(|e| {
        let message = if e.kind() == std::io::ErrorKind::AlreadyExists {
            "not a directory".to_string()
        } else {
            e.to_string()
                .split(" (os error")
                .next()
                .unwrap_or_default()
                .to_lowercase()
        };
        format!("mkdir {}: {message}", dir.display())
    })?;
    let path = root.join(".atm/serve.log");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(err)?;
    let mut child = Command::new(env::current_exe().map_err(err)?);
    child
        .arg("serve")
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(err)?)
        .stderr(log);
    unsafe {
        child.pre_exec(|| {
            if libc::setsid() == -1 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = child.spawn().map_err(err)?;
    for _ in 0..500 {
        if let Ok(c) = UnixStream::connect(&sock) {
            return Ok(c);
        }
        if child.try_wait().map_err(err)?.is_some() {
            return UnixStream::connect(&sock)
                .map_err(|_| format!("the background process ended: see {}", path.display()));
        }
        thread::sleep(Duration::from_millis(20))
    }
    Err(format!(
        "the background process does not answer: see {}",
        path.display()
    ))
}
fn peer_pid(c: &UnixStream) -> i32 {
    #[cfg(target_os = "macos")]
    let pid = unsafe {
        let mut v = 0i32;
        let mut len = std::mem::size_of_val(&v) as libc::socklen_t;
        libc::getsockopt(
            c.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut v as *mut i32).cast(),
            &mut len,
        );
        v
    };
    #[cfg(target_os = "linux")]
    let pid = unsafe {
        let mut v: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of_val(&v) as libc::socklen_t;
        libc::getsockopt(
            c.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut v as *mut libc::ucred).cast(),
            &mut len,
        );
        v.pid
    };
    pid
}
fn version(pid: i32, root: &Path) -> String {
    let mut active = false;
    let mut version = "unknown";
    let log = fs::read_to_string(root.join(".atm/serve.log")).unwrap_or_default();
    for l in log.lines() {
        if let Some(n) = l.strip_prefix("atm serve pid: ") {
            active = pid > 0 && n == pid.to_string();
            if active {
                version = "unknown"
            }
        } else if active && let Some(v) = l.strip_prefix("atm serve version: ") {
            version = v
        }
    }
    version.into()
}
// Older servers have no retire RPC. They already yield the repository lock
// when their socket disappears while idle. Never send them the new run.
// Go omits the runs field for an empty history and replies with {}.
fn retire_idle(root: &Path, pid: i32, reply: &str) -> bool {
    use std::os::unix::fs::FileTypeExt;
    let Ok(reply) = serde_json::from_str::<V>(reply) else {
        return false;
    };
    if reply != json!({})
        && !reply["runs"].as_array().is_some_and(|jobs| {
            reply.get("error").is_none()
                && jobs.iter().all(|job| {
                    matches!(s(&job["outcome"]), "passed" | "failed")
                        && !s(&job["next_step"]).starts_with("atm answer ")
                        && !matches!(s(&job["ended"]), "" | ZERO)
                })
        })
    {
        return false;
    }
    let path = socket(root);
    let Ok(before) = fs::symlink_metadata(&path) else {
        return false;
    };
    // Recheck the identity over a fresh connection before retiring the
    // listener. A different client may have completed the handoff already.
    let Ok(mut peer) = UnixStream::connect(&path) else {
        return false;
    };
    if pid <= 0 || pid != peer_pid(&peer) || !before.file_type().is_socket() {
        return false;
    }
    // Do not hand off a server that accepted another run since the probe.
    let mut current = String::new();
    if peer.set_read_timeout(Some(Duration::from_secs(2))).is_err()
        || peer.write_all(b"{\"cmd\":\"runs\"}\n").is_err()
        || BufReader::new(&peer).read_line(&mut current).is_err()
        || serde_json::from_str::<V>(&current).ok().as_ref() != Some(&reply)
    {
        return false;
    }
    if !fs::symlink_metadata(&path)
        .is_ok_and(|m| (m.dev(), m.ino()) == (before.dev(), before.ino()))
    {
        return false;
    }
    fs::remove_file(path).is_ok()
}

// An open screen can leave while work continues, even when there are no new
// frames. Shut down only this viewer's socket, waking its blocked reader.
#[derive(Default)]
pub struct Subscription(Mutex<SubscriptionState>);

#[derive(Default)]
enum SubscriptionState {
    #[default]
    Idle,
    Reading(UnixStream),
    Closed,
}

impl Subscription {
    pub fn follow(&self, root: &Path, request: V, reply: impl FnMut(V)) -> Res {
        call_connected(root, request, reply, |conn| {
            let mut state = self.0.lock().unwrap();
            if matches!(*state, SubscriptionState::Closed) {
                return Err("the screen left".into());
            }
            *state = SubscriptionState::Reading(conn.try_clone().map_err(err)?);
            Ok(())
        })
    }

    pub fn leave(&self) {
        let mut state = self.0.lock().unwrap();
        if let SubscriptionState::Reading(conn) =
            std::mem::replace(&mut *state, SubscriptionState::Closed)
        {
            let _ = conn.shutdown(std::net::Shutdown::Both);
        }
    }
}

pub fn call(root: &Path, request: V, reply: impl FnMut(V)) -> Res {
    call_connected(root, request, reply, |_| Ok(()))
}

fn call_connected(
    root: &Path,
    request: V,
    mut reply: impl FnMut(V),
    connected: impl Fn(&UnixStream) -> Res,
) -> Res {
    let mut delay = 200;
    loop {
        let mut conn = connect(root)?;
        // A peer may close after replying to the version probe.
        // Get the peer identity once, while the socket is connected.
        let pid = peer_pid(&conn);
        if request["cmd"] == "run" && version(pid, root) != VERSION {
            conn.set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(err)?;
            let mut b = String::new();
            if writeln!(conn, "{{\"cmd\":\"runs\"}}").is_ok()
                && BufReader::new(&conn).read_line(&mut b).unwrap_or(0) > 0
            {
                let ver = version(pid, root);
                if ver != VERSION
                    && (ver.is_empty() || ver == "unknown" || !retire_idle(root, pid, &b))
                {
                    return Err(format!("serve {ver} is older than atm {VERSION}"));
                }
            }
        } else if writeln!(conn, "{}", line(&request)).is_ok() {
            connected(&conn)?;
            let mut any = false;
            for l in BufReader::new(conn).lines() {
                let Ok(l) = l else { break };
                let msg: V = serde_json::from_str(&l).map_err(err)?;
                if let Some(e) = msg["error"].as_str() {
                    return Err(e.to_string());
                }
                let done = request["cmd"] != "attach" || msg.get("run").is_some();
                reply(msg);
                if done {
                    return Ok(());
                }
                any = true;
            }
            if any {
                return Err("the background process ended before the run did".into());
            }
        }
        thread::sleep(Duration::from_millis(delay));
        delay = (delay * 2).min(2000);
    }
}
pub fn runs(root: &Path) -> Res<Vec<V>> {
    let mut v = vec![];
    call(root, json!({"cmd":"runs"}), |r| {
        v = arr(&r["runs"]).to_vec()
    })?;
    Ok(v)
}
pub struct Data {
    pub published: bool,
    pub out: V,
    pub frames: Vec<V>,
    pub check_rounds: u64,
    step_started: V,
    answer: Option<(String, String)>,
    allowed: Vec<String>,
}
pub struct Live {
    pub data: Mutex<Data>,
    pub changed: Condvar,
    pub control: agent::Control,
}
impl Live {
    pub fn new(out: V) -> Arc<Self> {
        Arc::new(Self {
            data: Mutex::new(Data {
                published: !active(&out),
                out,
                frames: vec![],
                check_rounds: 0,
                step_started: V::Null,
                answer: None,
                allowed: vec![],
            }),
            changed: Condvar::new(),
            control: Default::default(),
        })
    }
    pub fn out(&self) -> V {
        self.data.lock().unwrap().out.clone()
    }
    // What a listing says of the run: its record, and what only memory holds.
    fn status(&self) -> V {
        let d = self.data.lock().unwrap();
        let mut out = d.out.clone();
        out["check_rounds"] = json!(d.check_rounds);
        out["step_started"] = d.step_started.clone();
        out["last_activity"] = json!(*self.control.last_activity.lock().unwrap());
        out
    }
    pub fn frame(&self, f: V) {
        self.control.touch();
        self.data.lock().unwrap().frames.push(f);
        self.changed.notify_all()
    }
    pub fn wait(&self, timeout: u64) -> (String, String) {
        let d = self.data.lock().unwrap();
        let mut d = if timeout > 0 {
            self.changed
                .wait_timeout_while(d, Duration::from_nanos(timeout), |d| d.answer.is_none())
                .unwrap()
                .0
        } else {
            self.changed.wait_while(d, |d| d.answer.is_none()).unwrap()
        };
        d.answer
            .take()
            .unwrap_or_else(|| ("stop".into(), "decisions.answer_timeout".into()))
    }
    fn attach(&self, c: &mut UnixStream, mut i: usize) -> Res {
        i = i.min(self.data.lock().unwrap().frames.len());
        loop {
            let d = self
                .changed
                .wait_while(self.data.lock().unwrap(), |d| {
                    d.frames.len() == i && !d.published
                })
                .unwrap();
            let frames = d.frames[i..].to_vec();
            let out = d.out.clone();
            let published = d.published;
            drop(d);
            for f in frames {
                writeln!(c, "{}", line(&f)).map_err(err)?;
                i += 1
            }
            if published {
                return send(c, json!({"run":out}));
            }
        }
    }
}
pub struct State {
    pub jobs: Vec<Arc<Live>>,
    pub limits: V,
    pub last: Instant,
}
pub struct Server {
    pub root: PathBuf,
    pub state: Mutex<State>,
    pub handlers: AtomicUsize,
}
fn active(o: &V) -> bool {
    matches!(s(&o["outcome"]), "running" | "waiting")
}
pub fn history(root: &Path) -> Res<Vec<Arc<Live>>> {
    let path = root.join(".atm/runs.jsonl");
    let time = fs::metadata(&path)
        .and_then(|v| v.modified())
        .map(|t| OffsetDateTime::from(t).format(&Rfc3339).unwrap())
        .unwrap_or_default();
    let mut out: Vec<V> = vec![];
    let bytes = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("read {}: {}", path.display(), ioerr(e))),
    };
    for l in bytes.lines() {
        let Ok(mut v) = serde_json::from_str::<V>(l) else {
            continue;
        };
        if !v.is_object() {
            continue;
        }
        let again = format!("run it again: atm run {}", s(&v["issue"]));
        if s(&v["next_step"]).starts_with("atm answer ") {
            v["outcome"] = json!("failed");
            v["ended"] = json!(time);
            v["reason"] = json!("the background process ended while the run waited for an answer");
            v["next_step"] = json!(
                s(&v["next_step"])
                    .split_once("; recovery: ")
                    .map(|(_, b)| b)
                    .unwrap_or(&again)
            )
        } else if v["ended"].is_null() || v["ended"] == ZERO {
            v["outcome"] = json!("failed");
            v["failed_node"] = v["step"].clone();
            v["ended"] = json!(time);
            v["reason"] = json!("the background process ended before the run did");
            v["next_step"] = json!(again)
        }
        if let Some(o) = out.iter_mut().find(|o| o["run"] == v["run"]) {
            *o = v
        } else {
            out.push(v)
        }
    }
    Ok(out.into_iter().map(Live::new).collect())
}
fn send(c: &mut UnixStream, v: V) -> Res {
    writeln!(c, "{}", line(&v)).map_err(err)
}
impl Server {
    pub fn save(&self, st: &mut State) {
        let mut remove = st
            .jobs
            .len()
            .saturating_sub(st.limits["history_runs"].as_u64().unwrap_or(200) as usize);
        st.jobs.retain(|r| {
            if remove > 0 && !active(&r.out()) {
                remove -= 1;
                false
            } else {
                true
            }
        });
        let bytes = st
            .jobs
            .iter()
            .map(|x| line(&x.out()) + "\n")
            .collect::<String>();
        let path = self.root.join(".atm/runs.jsonl");
        let tmp = path.with_extension("jsonl.tmp");
        if let Err(e) = fs::write(&tmp, bytes).and_then(|_| fs::rename(tmp, path)) {
            eprintln!("atm serve: {e}")
        }
    }
    pub fn event(&self, job: &Live, ev: V) {
        let mut st = self.state.lock().unwrap();
        let mut d = job.data.lock().unwrap();
        let step = s(&ev["step"]);
        let state = s(&ev["state"]);
        let mut plain = s(&ev["message"]).to_string();
        if step == "decision" {
            if state == "waiting" {
                let choices = s(&ev["choices"]);
                d.allowed = choices.split(", ").map(String::from).collect();
                d.out["outcome"] = json!("waiting");
                d.out["reason"] = ev["finding"].clone();
                let label = s(&d.out["run"]);
                let mut next = format!(
                    "atm answer {label} {} --by <who>",
                    choices.replace(", ", "|")
                );
                if ev["resumable"] == true {
                    next += &format!("; recovery: atm run --resume {label}")
                }
                d.out["next_step"] = json!(next)
            } else {
                d.out["outcome"] = json!("running");
                d.out["next_step"] = json!("");
                d.allowed.clear();
                if ev["answer"] != "stop" {
                    d.out["failed_node"] = json!("");
                    d.out["reason"] = json!("")
                }
            }
        } else if plain.is_empty() {
            d.out["step"] = json!(step);
            // An agent turn after a resume has its own name, inside its step.
            if state == "started" && engine::STEPS.contains(&step) {
                d.step_started = ev["ts"].clone()
            }
            if ev["agent"].is_object() {
                d.out["agent"] = ev["agent"].clone()
            }
            if state == "failed" {
                d.out["failed_node"] = json!(step)
            } else if state == "started" {
                d.out["failed_node"] = json!("")
            }
            plain = format!("{step:<9} {state}");
            if let Some(ms) = ev["duration_ms"].as_u64() {
                plain += &format!(" {}", human(Duration::from_millis(ms)))
            }
            if let Some(from) = ev["resumed_from"].as_str() {
                plain += &format!(", resumed from {from}")
            }
            if let Some(why) = s(&ev["error"]).lines().next() {
                plain += &format!(": {why}")
            }
        }
        job.control.touch();
        d.frames.push(json!({"line":plain,"event":ev}));
        d.published = false;
        drop(d);
        self.save(&mut st);
        job.data.lock().unwrap().published = state == "waiting";
        job.changed.notify_all()
    }
    pub fn start(self: &Arc<Self>, mut req: V) -> Res<V> {
        // Taken out of the request: nothing that gets it can write it down.
        let sent = req
            .as_object_mut()
            .and_then(|r| r.shift_remove("launch_env"));
        let launch = sent.as_ref().map(launch::parse).transpose()?;
        let args = strings(&req["args"]);
        let issue = args.last().copied().unwrap_or("");
        let mut st = self.state.lock().unwrap();
        let root = &self.root;
        let dir = root.join(".atm/runs");
        let mut n = 0;
        let mut count = |v: &str| {
            n = n.max(
                v.split('-')
                    .next_back()
                    .and_then(|x| x.parse::<u64>().ok())
                    .unwrap_or(0),
            )
        };
        let old: Vec<_> = st.jobs.iter().map(|r| r.out()).collect();
        for o in &old {
            if o["issue"] == issue
                && o["outcome"] == "waiting"
                && s(&req["flags"]["resume"]).is_empty()
            {
                return Err(format!(
                    "issue {issue} has run {} waiting for an answer; use {}",
                    s(&o["run"]),
                    s(&o["next_step"]).split(';').next().unwrap()
                ));
            }
            count(s(&o["run"]))
        }
        if let Ok(files) = fs::read_dir(&dir) {
            for f in files.flatten() {
                count(&f.file_name().to_string_lossy())
            }
        }
        let stem = Path::new(issue)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let label = format!("{}-{}", delivery::slug(&stem), n + 1);
        let run_dir = dir.join(&label);
        fs::create_dir_all(&run_dir).map_err(err)?;
        let mut out = json!({"outcome":"running","run":label,"base_sha":req["base_sha"],"failed_node":"","reason":"","report":run_dir.join("report.json"),"next_step":"","issue":issue,"step":"","agent":null,"started":now(),"ended":ZERO,"serve":VERSION});
        if !req["limits"].is_null() {
            st.limits = req["limits"].clone()
        }
        let job = Live::new(out.clone());
        out.as_object_mut().unwrap().shift_remove("agent");
        st.jobs.push(job.clone());
        self.save(&mut st);
        let retention = st.limits["scratch_retention"].as_u64().unwrap_or_default();
        let server = self.clone();
        thread::spawn(move || {
            launch::enter(launch);
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                agent::sweep(&dir, &old, retention);
                engine::execute(&server, &job, &run_dir, req)
            }))
            .unwrap_or(Err("atm crashed".into()));
            if res.is_ok()
                || res
                    .as_ref()
                    .err()
                    .is_some_and(|e| e == "stopped by operator")
            {
                agent::remove_scratch(&run_dir);
            }
            let mut st = server.state.lock().unwrap();
            let mut d = job.data.lock().unwrap();
            let o = &mut d.out;
            o["ended"] = json!(now());
            o["outcome"] = json!(if res.is_ok() { "passed" } else { "failed" });
            if let Err(e) = res {
                o["reason"] = json!(e.lines().next().unwrap_or(""))
            }
            if o["step"] == "" {
                o["report"] = json!("")
            }
            if o["agent"].is_null() {
                o.as_object_mut().unwrap().shift_remove("agent");
            }
            let failed = s(&o["failed_node"]);
            let again = format!(", then run it again: atm run {}", s(&o["issue"]));
            o["next_step"] = json!(if o["outcome"] == "passed" {
                if o["step"] == "delivery" {
                    "review the branch the delivery command got".to_owned()
                } else {
                    "the work stays in the run's clone. See its path in report.json. Set delivery in .atm.yaml to hand it on.".into()
                }
            } else if failed.is_empty() {
                "fix the reason".to_owned() + &again
            } else if read_json(&run_dir.join("report.json"))["resumable"] == true {
                format!(
                    "read why {failed} failed in the report, fix it, then pick up its agent's work: atm run --resume {label}"
                )
            } else {
                format!("read why {failed} failed in the report, fix it{again}")
            });
            drop(d);
            st.last = Instant::now();
            server.save(&mut st);
            job.data.lock().unwrap().published = true;
            job.changed.notify_all()
        });
        Ok(out)
    }
    fn handle(self: &Arc<Self>, c: &mut UnixStream, q: V) -> Res {
        let cmd = s(&q["cmd"]);
        let label = s(&q["run"]);
        if cmd == "run" {
            let o = self.start(q)?;
            return send(c, json!({"run":o}));
        }
        let st = self.state.lock().unwrap();
        if cmd == "runs" {
            let jobs = st.jobs.iter().map(|r| r.status()).collect::<Vec<_>>();
            return send(c, json!({"runs":jobs}));
        }
        let job = st
            .jobs
            .iter()
            .rev()
            .find(|r| {
                if label.is_empty() {
                    active(&r.out())
                } else {
                    r.out()["run"] == label
                }
            })
            .or_else(|| {
                if label.is_empty() {
                    st.jobs.last()
                } else {
                    None
                }
            })
            .cloned();
        drop(st);
        match cmd {
            "attach" => {
                return job
                    .ok_or_else(|| {
                        if label.is_empty() {
                            "no run yet".to_owned()
                        } else {
                            format!("no run {label}")
                        }
                    })?
                    .attach(c, q["from"].as_u64().unwrap_or(0) as usize);
            }
            "answer" => {
                let by = s(&q["by"]).trim();
                if by.is_empty() {
                    return Err("--by is required: name who is answering".into());
                }
                let why = format!("run {label} is not waiting for an answer");
                let job = job.ok_or(why.clone())?;
                let mut d = job.data.lock().unwrap();
                if d.allowed.is_empty() || d.answer.is_some() {
                    return Err(why);
                }
                let a = s(&q["answer"]).to_owned();
                if !d.allowed.contains(&a) {
                    return Err(format!("answer must be one of: {}", d.allowed.join(", ")));
                }
                d.allowed.clear();
                d.answer = Some((a, by.into()));
                job.changed.notify_all();
                drop(
                    job.changed
                        .wait_while(d, |d| d.out["outcome"] == "waiting" && d.allowed.is_empty())
                        .unwrap(),
                )
            }
            "steer" => job
                .ok_or_else(|| format!("no run {label}"))?
                .control
                .steer(label, s(&q["message"]))?,
            "stop" => {
                let job = job.ok_or_else(|| format!("no run {label}"))?;
                // Over in memory, and its end is not in runs.jsonl yet.
                let unrecorded = |d: &mut Data| !active(&d.out) && !d.published;
                let d = job
                    .changed
                    .wait_while(job.data.lock().unwrap(), unrecorded)
                    .unwrap();
                if d.out["outcome"] != "running" || d.out["step"] == "delivery" {
                    return Err(format!(
                        "run {label} is {} at {}: only a run going before its delivery stops",
                        s(&d.out["outcome"]),
                        s(&d.out["step"])
                    ));
                }
                job.control.stop.store(true, Ordering::SeqCst);
                // A run waiting for an answer is published too, and is not over.
                drop(
                    job.changed
                        .wait_while(d, |d| active(&d.out) || !d.published)
                        .unwrap(),
                )
            }
            _ => return Err(format!("unknown request {cmd:?}")),
        }
        send(c, json!({}))
    }
}
pub fn serve(root: &Path) -> Res {
    let limits = config::installed_limits()?;
    let path = root.join(".atm/atm.lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| format!("open {}: {}", path.display(), ioerr(e)))?;
    let sock = socket(root);
    let start = Instant::now();
    while lock.try_lock().is_err() {
        if UnixStream::connect(&sock).is_ok() {
            return Err(format!(
                "a background process already serves {}",
                root.display()
            ));
        }
        if start.elapsed().as_nanos()
            > limits["server_idle"].as_u64().unwrap_or(600000000000) as u128
        {
            return Err("the background process that holds .atm/atm.lock does not answer".into());
        }
        thread::sleep(Duration::from_millis(20))
    }
    let jobs = history(root)?;
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(err)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).map_err(err)?;
    let exe = env::current_exe().map_err(err)?;
    let identity = || {
        fs::metadata(&exe)
            .map(|m| (m.ino(), m.len(), m.modified().ok()))
            .ok()
    };
    let original = identity();
    // A second launcher can lose the lock and write to this same append-only
    // log. Emit the complete identity in one write so readers can match it.
    let identity_line = format!(
        "atm serve pid: {}\natm serve version: {VERSION}\n",
        std::process::id()
    );
    std::io::stderr()
        .write_all(identity_line.as_bytes())
        .map_err(err)?;
    let server = Arc::new(Server {
        root: root.into(),
        state: Mutex::new(State {
            jobs,
            limits,
            last: Instant::now(),
        }),
        handlers: AtomicUsize::new(0),
    });
    loop {
        let mut fd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let wait = {
            let st = server.state.lock().unwrap();
            if st.jobs.iter().any(|r| active(&r.out())) {
                100
            } else {
                (Duration::from_nanos(st.limits["server_idle"].as_u64().unwrap_or(600000000000))
                    .saturating_sub(st.last.elapsed())
                    .as_millis()
                    .min(200) as i32)
                    .max(1)
            }
        };
        let ready = unsafe { libc::poll(&mut fd, 1, wait) } > 0;
        {
            let st = server.state.lock().unwrap();
            if !root.exists()
                || server.handlers.load(Ordering::Acquire) == 0
                    && !st.jobs.iter().any(|r| active(&r.out()))
                    && (!sock.exists()
                        || original != identity()
                        || !ready
                            && st.last.elapsed().as_nanos()
                                >= st.limits["server_idle"].as_u64().unwrap_or(600000000000)
                                    as u128)
            {
                break;
            }
        }
        if !ready {
            continue;
        }
        let mut c = match listener.accept() {
            Ok((c, _)) => c,
            // An error here is about one client or about a shortage of files or
            // memory. The runs go on, and a later accept can succeed.
            Err(e) => {
                eprintln!("atm serve: accept: {e}");
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        let sv = server.clone();
        sv.handlers.fetch_add(1, Ordering::SeqCst);
        thread::spawn(move || {
            let mut b = String::new();
            // macOS refuses the limit when the client has already left. The
            // read cannot block then, and a request it left still counts.
            // Nothing reads after the request, so the limit ends with it.
            let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
            if BufReader::new(&c).read_line(&mut b).is_ok()
                && let Ok(q) = serde_json::from_str(&b)
                && let Err(e) = sv.handle(&mut c, q)
            {
                let _ = send(&mut c, json!({"error":e}));
            }
            sv.handlers.fetch_sub(1, Ordering::SeqCst);
        });
    }
    let _ = fs::remove_file(sock);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    fn set(job: &Live, outcome: &str, published: bool) {
        let mut d = job.data.lock().unwrap();
        d.out["outcome"] = json!(outcome);
        d.published = published;
        drop(d);
        job.changed.notify_all();
    }

    #[test]
    fn test_stop_answers_once_the_end_is_recorded() {
        // The run ends after the stop arrives, or was over in memory before it.
        for (before, reply) in [
            ("running", "{}\n"),
            (
                "failed",
                "{\"error\":\"run issue-1 is failed at checks: only a run going before its delivery stops\"}\n",
            ),
        ] {
            let job = Live::new(json!({"run":"issue-1","outcome":"running","step":"checks"}));
            set(&job, before, false);
            let server = Arc::new(Server {
                root: PathBuf::new(),
                state: Mutex::new(State {
                    jobs: vec![job.clone()],
                    limits: json!({}),
                    last: Instant::now(),
                }),
                handlers: AtomicUsize::new(0),
            });
            let (client, mut conn) = UnixStream::pair().unwrap();
            thread::spawn(move || {
                if let Err(e) = server.handle(&mut conn, json!({"cmd":"stop","run":"issue-1"})) {
                    send(&mut conn, json!({"error":e})).unwrap();
                }
            });
            let mut client = BufReader::new(client);
            let mut silent = || {
                client
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_millis(300)))
                    .unwrap();
                let got = client.read_line(&mut String::new());
                assert!(
                    got.is_err_and(|e| e.kind() == ErrorKind::WouldBlock),
                    "answered too soon"
                );
            };
            if before == "running" {
                let start = Instant::now();
                while !job.control.stop.load(Ordering::SeqCst) {
                    assert!(start.elapsed() < Duration::from_secs(30), "no stop arrived");
                    thread::yield_now();
                }
            }
            silent();
            if before == "running" {
                // A question is published while the run goes on.
                set(&job, "waiting", true);
                silent();
                set(&job, "failed", false);
                silent();
            }
            set(&job, "failed", true);
            client
                .get_ref()
                .set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            let mut got = String::new();
            client.read_line(&mut got).unwrap();
            assert_eq!(got, reply);
        }
    }
}
