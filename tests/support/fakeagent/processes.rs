use super::*;
use std::os::unix::{fs::FileExt, process::CommandExt};

pub fn watch_owner() {
    let owner = var("ATM_FAKE_OWNER_PID").parse::<i32>().unwrap_or_default();
    let wd = env::current_dir();
    thread::spawn(move || {
        loop {
            pause(250);
            if !wd.as_ref().is_ok_and(|p| p.exists())
                || (owner > 0
                    && unsafe { libc::kill(owner, 0) } != 0
                    && io::Error::last_os_error().raw_os_error() != Some(libc::EPERM))
            {
                process::exit(0)
            }
        }
    });
}

fn child(mode: &str, detach: bool) -> Command {
    let mut c = Command::new(env::args_os().next().unwrap());
    c.env("FAKE_AGENT", mode)
        .env_remove("FAKE_AGENT_KILL_PARENT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if detach {
        unsafe {
            c.pre_exec(|| {
                if libc::setsid() < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    c
}

pub fn setup(mode: &str) -> bool {
    if mode == "grandchild" {
        let _ = save(var("FAKE_AGENT_PID"), &process::id().to_string());
    }
    let _ = save(var("FAKE_AGENT_READY"), "");
    if !var("FAKE_AGENT_KILL_PARENT").is_empty() && !var("ATM_RUN_MARK").is_empty() {
        unsafe {
            let pid = libc::getppid();
            if pid > 1 {
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
    match mode {
        "orphan-parent" => {
            let _ = child("grandchild", true).spawn();
            true
        }
        "grandchild" => loop {
            thread::park()
        },
        _ => false,
    }
}

pub fn play(mode: &str) -> Option<i32> {
    match mode {
        "fail" => {
            eprintln!("boom");
            return Some(3);
        }
        "empty-fail" => return Some(3),
        "silent" => {
            let _ = save(var("FAKE_AGENT_PID"), &process::id().to_string());
        }
        "killed" => unsafe {
            libc::raise(libc::SIGKILL);
        },
        "hang" | "hang-session" => {
            let _ = child("grandchild", mode == "hang-session")
                .stdout(Stdio::inherit())
                .status();
            return Some(0);
        }
        "hang-orphan" => {
            let _ = child("orphan-parent", false).status();
        }
        "orphan" => {
            // The grandchild keeps the clone lock on fd 3 across exec.
            let mut c = child("grandchild", false);
            unsafe {
                c.pre_exec(|| {
                    libc::fcntl(3, libc::F_SETFD, 0);
                    Ok(())
                });
            }
            return c.spawn().err().map(|_| 1);
        }
        _ => return None,
    }
    pause(3_600_000);
    Some(0)
}

pub fn quiet_work(mode: &str, receipt: &str) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if mode == "private" {
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        save(format!("{receipt}.pid"), &process::id().to_string())?;
    }
    let file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(format!("{receipt}.data"))?;
    let mut block = vec![0; 1024 * 1024];
    let mut samples = Vec::new();
    let start = Instant::now();
    let mut n = 0;
    for _ in 0..25 {
        if matches!(mode, "cpu" | "private") {
            let end = Instant::now() + Duration::from_millis(5);
            while Instant::now() < end {
                std::hint::spin_loop()
            }
        } else {
            n += file.write_at(&block, 0)?;
            file.sync_all()?;
            n += file.read_at(&mut block, 0)?;
        }
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let ns =
            |t: libc::timeval| i128::from(t.tv_sec) * 1_000_000_000 + i128::from(t.tv_usec) * 1000;
        samples.push(
            json!({"pid":process::id(),"cpu_ns":ns(usage.ru_utime)+ns(usage.ru_stime),"bytes":n}),
        );
        pause(200);
    }
    save(
        receipt,
        &encoded(json!({"elapsed_ns":start.elapsed().as_nanos(),"samples":samples})),
    )
}
