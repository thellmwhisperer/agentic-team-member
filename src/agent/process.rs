use super::stream::Stream;
use super::*;
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{ExitStatus, Stdio};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, Sender},
};
use std::thread;

// SIGINT and SIGTERM cancel every command running at that instant. Leave
// normal signal handling intact while serve has no commands in progress.
static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);
static HANDLERS: Mutex<(usize, Vec<(i32, libc::sigaction)>)> = Mutex::new((0, Vec::new()));
pub struct Interrupt(usize);
extern "C" fn on_signal(_: i32) {
    INTERRUPTS.fetch_add(1, Ordering::Relaxed);
}
pub fn interrupt() -> Interrupt {
    let mut handlers = HANDLERS.lock().unwrap();
    let watch = Interrupt(INTERRUPTS.load(Ordering::Relaxed));
    if handlers.0 == 0 {
        for sig in [libc::SIGINT, libc::SIGTERM] {
            // Install a handler that only performs a lock-free atomic operation.
            // Keep both the mask and flags of the old disposition for Drop.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_signal as *const () as libc::sighandler_t;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                let mut old = std::mem::MaybeUninit::uninit();
                if libc::sigaction(sig, &action, old.as_mut_ptr()) == 0 {
                    handlers.1.push((sig, old.assume_init()));
                }
            }
        }
    }
    handlers.0 += 1;
    watch
}
impl Interrupt {
    pub fn received(&self) -> bool {
        self.0 != INTERRUPTS.load(Ordering::Relaxed)
    }
}
impl Drop for Interrupt {
    fn drop(&mut self) {
        let mut handlers = HANDLERS.lock().unwrap();
        handlers.0 -= 1;
        if handlers.0 == 0 {
            for (sig, old) in handlers.1.drain(..) {
                // The previous action came from sigaction for this same signal.
                unsafe {
                    libc::sigaction(sig, &old, std::ptr::null_mut());
                }
            }
        }
    }
}

pub(super) fn marker() -> String {
    use std::hash::{BuildHasher, RandomState};
    let rand = RandomState::new();
    format!("{:016x}{:016x}", rand.hash_one(0), rand.hash_one(1))
}
pub fn own_group(cmd: &mut Command) -> String {
    let id = marker();
    cmd.env("ATM_RUN_MARK", &id);
    // The only operation in the child before exec is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    id
}
fn processes() -> Option<Vec<(i32, i32)>> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut a = l.split_whitespace();
                Some((a.next()?.parse().ok()?, a.next()?.parse().ok()?))
            })
            .collect(),
    )
}
fn marked(id: &str) -> BTreeSet<i32> {
    let key = format!("ATM_RUN_MARK={id}");
    #[cfg(target_os = "linux")]
    return fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            let data = fs::read(entry.path().join("environ")).ok()?;
            data.split(|b| *b == 0)
                .any(|e| e == key.as_bytes())
                .then_some(pid)
        })
        .collect();
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(out) = Command::new("ps")
            .args(["-A", "-E", "-ww", "-o", "pid=,command="])
            .output()
        else {
            return BTreeSet::new();
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.contains(&key))
            .filter_map(|l| l.split_whitespace().next()?.parse().ok())
            .collect()
    }
}
pub fn kill_tree(pid: u32, mark: &str) {
    if pid <= 1 || mark.is_empty() {
        return;
    }
    let pid = pid as i32;
    let mut tree = BTreeSet::from([pid]);
    unsafe {
        libc::kill(-pid, libc::SIGSTOP);
    }
    while let Some(ps) = processes() {
        let n = tree.len();
        let detached = marked(mark);
        for (child, parent) in ps {
            if child > 1
                && (tree.contains(&parent) || detached.contains(&child))
                && tree.insert(child)
            {
                unsafe {
                    libc::kill(child, libc::SIGSTOP);
                }
            }
        }
        if tree.len() == n {
            break;
        }
    }
    for child in tree {
        if child != pid {
            unsafe {
                libc::kill(child, libc::SIGKILL);
            }
        }
    }
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
}

#[cfg(target_os = "macos")]
fn usage(pid: i32) -> io::Result<String> {
    let mut v = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // RUSAGE_INFO_V2 identifies the size and layout of the output structure.
    if unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, v.as_mut_ptr().cast()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let u = unsafe { v.assume_init() };
    Ok(format!(
        "{},{},{},{}",
        u.ri_user_time, u.ri_system_time, u.ri_diskio_bytesread, u.ri_diskio_byteswritten
    ))
}
#[cfg(not(target_os = "macos"))]
fn usage(pid: i32) -> io::Result<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let mut parts = stat
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .skip(11)
        .take(2)
        .collect::<String>();
    for line in fs::read_to_string(format!("/proc/{pid}/io"))?.lines() {
        if matches!(
            line.split(':').next(),
            Some("rchar" | "wchar" | "read_bytes" | "write_bytes")
        ) {
            parts.push_str(line)
        }
    }
    Ok(parts)
}
fn activity(pid: u32) -> Option<BTreeMap<i32, String>> {
    let list = processes()?;
    let mut pids = BTreeSet::from([pid as i32]);
    let mut result = BTreeMap::new();
    loop {
        let n = pids.len();
        for &(child, parent) in &list {
            if pids.contains(&parent) && pids.insert(child) {
                match usage(child) {
                    Ok(v) => {
                        result.insert(child, v);
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::NotFound
                            || e.raw_os_error() == Some(libc::ESRCH) => {}
                    Err(_) => return None,
                }
            }
        }
        if n == pids.len() {
            break;
        }
    }
    Some(result)
}
fn signal(sig: i32) -> String {
    match sig {
        libc::SIGKILL => "killed".into(),
        libc::SIGTERM => "terminated".into(),
        libc::SIGINT => "interrupt".into(),
        libc::SIGSEGV => "segmentation fault".into(),
        libc::SIGPIPE => "broken pipe".into(),
        libc::SIGABRT => "abort trap".into(),
        libc::SIGHUP => "hangup".into(),
        _ => sig.to_string(),
    }
}
fn go_duration(d: Duration) -> String {
    let n = d.as_nanos();
    if n < 1_000 {
        return format!("{n}ns");
    }
    if n < 1_000_000 {
        return format!("{}µs", n as f64 / 1_000.);
    }
    if n < 1_000_000_000 {
        return format!("{}ms", n as f64 / 1_000_000.);
    }
    let mut out = String::new();
    if d.as_secs() >= 3600 {
        out.push_str(&format!("{}h", d.as_secs() / 3600))
    }
    if d.as_secs() >= 60 {
        out.push_str(&format!("{}m", d.as_secs() / 60 % 60))
    }
    out + &format!("{}s", (n % 60_000_000_000) as f64 / 1e9)
}

#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    /// When the run last wrote an event or a line of output, shown or not.
    pub last_activity: Mutex<Option<String>>,
    active: Mutex<Option<(String, Sender<Event>)>>,
}
pub(super) struct Steer {
    pub id: String,
    pub message: String,
    pub done: Sender<Result<(), String>>,
}
impl Control {
    pub fn touch(&self) {
        *self.last_activity.lock().unwrap() = Some(crate::now())
    }
    pub fn steer(&self, label: &str, message: &str) -> Result<(), String> {
        let (done, rx) = mpsc::channel();
        {
            let active = self.active.lock().unwrap();
            let Some((h, tx)) = active.as_ref() else {
                return Err(format!(
                    "run {label} has no agent working now; the message was not sent"
                ));
            };
            if h != "pi" {
                return Err(format!("{h} cannot take a message mid-run"));
            }
            tx.send(Event::Steer(Steer {
                id: String::new(),
                message: message.into(),
                done,
            }))
            .map_err(|_| format!("run {label}: no agent working now; the message was not sent"))?;
        }
        rx.recv()
            .unwrap_or_else(|_| Err("pi ended before the message reached it".into()))
            .map_err(|e| format!("run {label}: {e}"))
    }
}
enum Event {
    Bytes(usize, Vec<u8>),
    Steer(Steer),
    End(usize),
    Exited(io::Result<ExitStatus>),
}
// Watch both file descriptors in the same poll. This retains write order within
// each stream and gives stdout priority when the two wake us together.
fn pump(
    mut stdout: std::process::ChildStdout,
    mut stderr: std::process::ChildStderr,
    tx: Sender<Event>,
) {
    use std::os::fd::AsRawFd;
    thread::spawn(move || {
        let mut fds = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let mut buf = [0u8; 8192];
        while fds.iter().any(|fd| fd.fd >= 0) {
            // Both descriptors are owned by this thread until the loop exits.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) } < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            for (side, fd) in fds.iter_mut().enumerate() {
                if fd.fd < 0 || fd.revents == 0 {
                    continue;
                }
                let read = if side == 0 {
                    stdout.read(&mut buf)
                } else {
                    stderr.read(&mut buf)
                };
                match read {
                    Ok(n) if n > 0 => {
                        if tx.send(Event::Bytes(side, buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    _ => {
                        fd.fd = -1;
                        let _ = tx.send(Event::End(side));
                    }
                }
            }
        }
        for (side, fd) in fds.iter().enumerate() {
            if fd.fd >= 0 {
                let _ = tx.send(Event::End(side));
            }
        }
    });
}
struct Output {
    log: fs::File,
    stderr: fs::File,
    input: Option<Sender<String>>,
    partial: [Vec<u8>; 2],
    tail_count: usize,
    rpc: bool,
}
impl Output {
    fn reply(&mut self, value: Value) -> io::Result<()> {
        let line = encoded(value) + "\n";
        self.log.write_all(line.as_bytes())?;
        if let Some(tx) = &self.input {
            let _ = tx.send(line);
        }
        Ok(())
    }
    fn line(
        &mut self,
        side: usize,
        stream: &mut Stream,
        call: &Call,
        live: &mut dyn FnMut(Value),
    ) -> io::Result<()> {
        let line = String::from_utf8_lossy(&self.partial[side]);
        let line = line.trim();
        stream.tail.push(line.to_owned());
        if stream.tail.len() > self.tail_count {
            stream.tail.remove(0);
        }
        let event = serde_json::from_str::<Value>(line).ok();
        if let Some(ev) = event.as_ref() {
            stream.observe(call, ev, live);
            writeln!(self.log, "{line}")?;
        } else {
            writeln!(self.log, "{}", encoded(json!(line)))?
        }
        self.partial[side].clear();
        if self.rpc && side == 0 && self.input.is_some() {
            if let Some(reply) = event.and_then(|ev| stream.reply(call, &ev, live)) {
                self.reply(reply)?
            }
            if !stream.stop.is_empty() || stream.settled {
                self.input.take();
            }
        }
        Ok(())
    }
    fn chunk(
        &mut self,
        side: usize,
        bytes: &[u8],
        stream: &mut Stream,
        call: &Call,
        live: &mut dyn FnMut(Value),
    ) -> io::Result<()> {
        if side == 1 {
            self.stderr.write_all(bytes)?
        }
        for part in bytes.split_inclusive(|&b| b == b'\n') {
            self.partial[side].extend_from_slice(part);
            if part.last() == Some(&b'\n') {
                self.line(side, stream, call, live)?
            }
        }
        Ok(())
    }
}

pub(super) fn execute(
    call: &mut Call,
    brief: &str,
    session: &str,
    append: bool,
    live: &mut dyn FnMut(Value),
    control: &Control,
) -> Result<Stream, String> {
    let hello = call.name == "hello";
    let (args, stdin) = call.argv(brief, session);
    let open = |path: &Path| {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!append)
            .append(append)
            .open(path)
            .map_err(|e| open_error(path, e))
    };
    let mut output = Output {
        log: open(&call.log)?,
        stderr: open(&call.log.with_extension("stderr.txt"))?,
        input: None,
        partial: Default::default(),
        tail_count: if hello {
            5
        } else {
            call.cfg["checks"]["agent_tail_lines"]
                .as_u64()
                .unwrap_or(20) as usize
        },
        rpc: !hello && matches!(call.harness, "pi" | "hermes"),
    };
    if !append {
        call.system_environment()?
    }
    let mut stream = Stream::new(&args, call, &stdin);
    let mut cmd = crate::launch::command(&args[0]);
    cmd.args(&args[1..])
        .current_dir(call.clone)
        .env_remove("CLAUDE_CODE_CHILD_SESSION")
        .envs(&call.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let interrupts = interrupt();
    let mark = own_group(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = if e.kind() == io::ErrorKind::NotFound {
                format!("exec: {:?}: executable file not found in $PATH", args[0])
            } else {
                e.to_string()
            };
            stream.cause = if hello { msg } else { format!("agent: {msg}") };
            return Ok(stream);
        }
    };
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    *control.active.lock().unwrap() = Some((call.harness.to_owned(), tx.clone()));
    let mut input = child.stdin.take().unwrap();
    let (send, recv) = mpsc::channel::<String>();
    output.input = Some(send);
    thread::spawn(move || {
        for data in recv {
            if input.write_all(data.as_bytes()).is_err() {
                break;
            }
        }
    });
    pump(
        child.stdout.take().unwrap(),
        child.stderr.take().unwrap(),
        tx.clone(),
    );
    thread::spawn(move || {
        let _ = tx.send(Event::Exited(child.wait()));
    });
    let timeout_key = if hello {
        "hello_limit"
    } else {
        "agent_timeout"
    };
    let timeout = Duration::from_nanos(call.cfg["limits"][timeout_key].as_u64().unwrap_or(0));
    let hang = Duration::from_nanos(if hello {
        0
    } else {
        call.cfg["limits"]["hang"].as_u64().unwrap_or(0)
    });
    let tick = (hang / 10).max(Duration::from_millis(1));
    let start = Instant::now();
    let mut quiet = start;
    let mut next_sample = start + tick;
    let mut next_codex = start + Duration::from_millis(250);
    let mut last = None;
    let mut status = None;
    let mut exited = None;
    let mut eof = 0;
    let mut killed = false;
    let read = || -> io::Result<()> {
        if output.rpc {
            if call.harness == "pi" {
                output.reply(json!({"type":"prompt","message":stdin}))?
            } else {
                output.reply(json!({"id":1,"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}))?
            }
        } else {
            let _ = output.input.take().unwrap().send(stdin);
        }
        while eof < 2 || status.is_none() {
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(Event::Bytes(side, bytes)) => {
                    quiet = Instant::now();
                    control.touch();
                    output.chunk(side, &bytes, &mut stream, call, live)?;
                }
                Ok(Event::End(side)) => {
                    eof += 1;
                    if !output.partial[side].is_empty() {
                        output.line(side, &mut stream, call, live)?
                    }
                }
                Ok(Event::Exited(code)) => {
                    status = Some(code?);
                    exited = Some(Instant::now());
                }
                Ok(Event::Steer(mut w)) => {
                    if output.input.is_none() {
                        let _ = w
                            .done
                            .send(Err("no agent working now; the message was not sent".into()));
                    } else {
                        stream.steer_n += 1;
                        w.id = format!("atm-steer-{}", stream.steer_n);
                        output.reply(json!({"id":w.id,"type":"steer","message":w.message}))?;
                        stream.steers.push(w)
                    }
                }
                Err(_) => {}
            }
            if call.harness == "codex" && Instant::now() >= next_codex {
                stream
                    .codex
                    .read(call, &stream.session, &mut stream.last, live);
                next_codex = Instant::now() + Duration::from_millis(250);
            }
            if exited.is_some_and(|at| at.elapsed() >= Duration::from_secs(1)) && eof < 2 {
                if !killed {
                    kill_tree(pid, &mark);
                    killed = true
                }
                break;
            }
            if status.is_some() || killed {
                continue;
            }
            if interrupts.received() || control.stop.load(Ordering::Acquire) {
                stream.cause = "interrupted".into();
            } else if !timeout.is_zero() && start.elapsed() >= timeout {
                stream.cause = format!(
                    "timed out after {} (limits.{timeout_key})",
                    crate::human(timeout)
                )
            } else if !hang.is_zero() && Instant::now() >= next_sample {
                next_sample = Instant::now() + tick;
                let sample = activity(pid);
                if sample.is_none() || sample != last {
                    quiet = Instant::now();
                    last = sample
                } else if quiet.elapsed() >= hang {
                    stream.cause = format!(
                        "hung: no output and no child process working for {} (limits.hang)",
                        go_duration(hang)
                    )
                }
            }
            if !stream.cause.is_empty() || !stream.stop.is_empty() {
                kill_tree(pid, &mark);
                killed = true;
            }
        }
        Ok(())
    };
    let result = read();
    *control.active.lock().unwrap() = None;
    output.input.take();
    for w in stream.steers.drain(..) {
        let _ = w
            .done
            .send(Err("pi ended before the message reached it".into()));
    }
    if !killed && (result.is_err() || status.is_some_and(|st| !st.success())) {
        kill_tree(pid, &mark)
    }
    result.map_err(|e| e.to_string())?;
    if call.harness == "codex" {
        stream
            .codex
            .read(call, &stream.session, &mut stream.last, live);
        stream.final_text = fs::read_to_string(&call.final_path).unwrap_or_default();
    }
    stream.finish(call, live);
    if !stream.stop.is_empty() {
        stream.exit = stream.stop.clone();
        if stream.stop != "end_turn" {
            stream.cause = stream.stop.clone()
        }
    } else if !stream.cause.is_empty() {
        stream.exit = stream.cause.clone();
    } else if let Some(code) = status {
        stream.exit = if let Some(n) = code.code() {
            format!("exit code {n}")
        } else {
            format!("signal {}", signal(code.signal().unwrap_or_default()))
        };
        if !code.success() {
            stream.cause = stream.exit.clone()
        } else if output.rpc && call.harness == "hermes" {
            stream.cause = format!("{}; the agent never replied to its prompt", stream.exit)
        }
    }
    Ok(stream)
}
