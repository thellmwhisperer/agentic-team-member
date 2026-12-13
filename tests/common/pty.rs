//! A real controlling terminal. Keep the raw stream as well as the rows
//! produced by the incremental cursor movements of ATM's renderer.
#![allow(dead_code)]
use regex::Regex;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());
static CURSOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[(\d*)(?:;\d*)?([HJ])|\n").unwrap());
static FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[\d+;\d*H$").unwrap());

pub fn strip(s: &str) -> String {
    ANSI.replace_all(s, "").into_owned()
}

fn dims(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Preserve only rows up to the last cursor movement. The remaining bytes
/// may be a partial line or an incomplete UTF-8 character or escape sequence.
#[derive(Default)]
struct RowCache {
    rows: Vec<String>,
    at: usize,
    offset: usize,
}

pub struct Pty {
    pub child: Child,
    master: File,
    bytes: Vec<u8>,
    cache: [RefCell<RowCache>; 2],
    pub cols: u16,
    pub rows: u16,
    pub from: usize,
    eof: bool,
}

impl Pty {
    pub fn spawn(cmd: Command, cols: u16, rows: u16) -> Self {
        Self::open(cmd, cols, rows, None)
    }

    /// startFollow in Go lets only stdout draw on the terminal.
    pub fn stdout(cmd: Command, cols: u16, rows: u16, errors: File) -> Self {
        Self::open(cmd, cols, rows, Some(errors))
    }

    fn open(mut cmd: Command, cols: u16, rows: u16, errors: Option<File>) -> Self {
        let (mut master, mut slave) = (-1, -1);
        // Darwin takes a mutable pointer, Linux accepts a const pointer.
        let mut size = dims(cols, rows);
        // SAFETY: openpty initializes two distinct owned descriptors on success.
        let result = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        assert_eq!(result, 0, "openpty: {}", io::Error::last_os_error());
        let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
        for f in [&master, &slave] {
            assert_eq!(
                unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
                0
            );
        }
        cmd.stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(errors.unwrap_or(slave));
        // SAFETY: only session and tty syscalls run in the forked child.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Self {
            child: cmd.spawn().unwrap(),
            master,
            bytes: vec![],
            cache: Default::default(),
            cols,
            rows,
            from: 0,
            eof: false,
        }
    }

    pub fn key(&mut self, k: &str) {
        self.master.write_all(k.as_bytes()).unwrap();
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        assert_eq!(
            unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &dims(cols, rows)) },
            0
        );
        self.cols = cols;
        self.rows = rows;
    }
    pub fn raw(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
    pub fn plain(&self) -> String {
        strip(&self.raw())
    }

    pub fn read_for(&mut self, duration: Duration) -> bool {
        if self.eof {
            return false;
        }
        let mut poll = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let n = unsafe {
            libc::poll(
                &mut poll,
                1,
                duration.as_millis().min(i32::MAX as u128) as i32,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return true;
            }
            panic!("poll: {err}")
        }
        if n == 0 {
            return false;
        }
        let mut chunk = [0u8; 65536];
        match self.master.read(&mut chunk) {
            Ok(0) => self.eof = true,
            Ok(n) => {
                self.bytes.extend_from_slice(&chunk[..n]);
                return true;
            }
            Err(e) if e.raw_os_error() == Some(libc::EIO) => self.eof = true,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return true,
            Err(e) => panic!("pty read {e}"),
        }
        false
    }

    fn rows(&self, styled: bool) -> String {
        let mut cache = self.cache[usize::from(styled)].borrow_mut();
        if cache.rows.len() != self.rows as usize {
            *cache = RowCache {
                rows: vec![String::new(); self.rows as usize],
                ..Default::default()
            };
        }
        let raw = String::from_utf8_lossy(&self.bytes[cache.offset..]);
        let mut at = cache.at;
        let rows = &mut cache.rows;
        let mut last = 0;
        let write = |row: &mut String, chunk: &str| {
            let text = chunk.replace('\r', "");
            let plain = strip(&text);
            if !plain.is_empty() || styled && text.contains("\x1b[K") {
                *row = if styled { text } else { plain };
            }
        };
        for m in CURSOR.captures_iter(&raw) {
            let span = m.get(0).unwrap();
            write(&mut rows[at], &raw[last..span.start()]);
            last = span.end();
            match m.get(2).map(|m| m.as_str()) {
                None => at = (at + 1).min(rows.len() - 1),
                Some("H") => {
                    at = m[1]
                        .parse::<usize>()
                        .unwrap_or_default()
                        .saturating_sub(1)
                        .min(rows.len() - 1)
                }
                Some("J") if &m[1] == "2" => rows.fill(String::new()),
                _ => rows[at + 1..].fill(String::new()),
            }
        }
        let mut frame = rows.clone();
        write(&mut frame[at], &raw[last..]);
        cache.at = at;
        cache.offset += last;
        frame.join("\n")
    }

    pub fn screen(&self) -> String {
        self.rows(false)
    }
    pub fn styled(&self) -> String {
        self.rows(true)
    }
    #[track_caller]
    pub fn until(&mut self, pattern: &str) -> String {
        let re = Regex::new(pattern).unwrap();
        let start = Instant::now();
        loop {
            let plain = self.plain();
            let rest = &plain[self.from.min(plain.len())..];
            if let Some(m) = re.find(rest) {
                self.from += m.end();
                return rest[..m.end()].to_owned();
            }
            assert!(
                start.elapsed() < Duration::from_secs(60)
                    && self.read_for(Duration::from_secs(60).saturating_sub(start.elapsed())),
                "terminal ended or timed out before {pattern:?}\n{rest}"
            );
        }
    }

    #[track_caller]
    pub fn drawn(&mut self, ok: impl FnMut(&str) -> bool) -> String {
        self.await_screen(true, ok)
    }
    #[track_caller]
    pub fn sees(&mut self, ok: impl FnMut(&str) -> bool) -> String {
        self.await_screen(false, ok)
    }
    #[track_caller]
    fn await_screen(&mut self, full: bool, mut ok: impl FnMut(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let screen = if full {
                strip(&self.styled())
            } else {
                self.screen()
            };
            if (!full
                || FRAME.is_match(&String::from_utf8_lossy(
                    &self.bytes[self.bytes.len().saturating_sub(32)..],
                )))
                && ok(&screen)
            {
                return screen;
            }
            assert!(
                start.elapsed() < Duration::from_secs(60)
                    && self.read_for(Duration::from_secs(60).saturating_sub(start.elapsed())),
                "terminal ended or timed out waiting for screen\n{screen}"
            );
        }
    }
    pub fn wait(&mut self, d: Duration) -> ExitStatus {
        let deadline = Instant::now() + d;
        while Instant::now() < deadline {
            self.read_for(Duration::from_millis(50));
            if let Some(status) = self.child.try_wait().unwrap() {
                while self.read_for(Duration::ZERO) {}
                return status;
            }
        }
        panic!("terminal stayed open:\n{}", self.screen())
    }
    #[track_caller]
    pub fn exit(&mut self, code: i32) {
        let status = self.wait(Duration::from_secs(60));
        assert_eq!(status.code(), Some(code), "{}", self.plain());
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        while self.read_for(Duration::from_millis(10)) {}
        let _ = self.child.wait();
    }
}
