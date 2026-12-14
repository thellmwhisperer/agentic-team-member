//! One private installation and git environment per case. No inherited
//! credentials, helpers or providers. Even a missed remote can only use file:.
#![allow(dead_code)]
pub mod pty;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const ATM_YAML: &str = r#"install: ""
test: sh a_test.sh
typecheck: ""
lint: ""
test_file: sh {file}
test_patterns: ["**/*_test.sh"]
docs_patterns: ["**/*.md"]
delivery: ""
"#;
pub const ISSUE: &str = "# Retry on timeout\nType: fix\nRetry once.\n";
pub const FIX_TEST: &str = "; echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh";
pub const FIX_WORK: &str =
    "echo fixed > a.txt; echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh";
const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const ATM: &str = env!("CARGO_BIN_EXE_atm");
static ID: AtomicUsize = AtomicUsize::new(0);
fn next_id() -> usize {
    ID.fetch_add(1, Ordering::Relaxed)
}
pub fn scratch() -> PathBuf {
    let mut root = Path::new(ROOT).join(".scratch");
    // The tests reach the background process at `<scratch>/repo/.atm/atm.sock`,
    // and a Unix socket path must stay under 104 bytes (macOS). Inside an ATM
    // clone the checkout path is too long, so the repositories live in a short
    // directory instead.
    if root.as_os_str().len() > 40 {
        root = PathBuf::from("/tmp/atm-scratch");
    }
    fs::create_dir_all(&root).unwrap();
    // Resolve symlinks (`/tmp` is one on macOS) so the paths the tests compare
    // with the ones the binary reports are the same.
    let root = root.canonicalize().unwrap();
    loop {
        let p = root.join(format!("t-{}-{}", std::process::id(), next_id()));
        match fs::create_dir(&p) {
            Ok(()) => return p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("{}: {e}", p.display()),
        }
    }
}
#[track_caller]
pub fn write(p: impl AsRef<Path>, data: impl AsRef<[u8]>) {
    let p = p.as_ref();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
}
#[track_caller]
pub fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.as_ref().display()))
}
pub fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
pub fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}
#[track_caller]
pub fn events(o: &Output) -> Vec<Value> {
    serde_json::Deserializer::from_slice(&o.stdout)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{e}: {}", stdout(o)))
}
pub fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for child in fs::read_dir(src).unwrap().map(Result::unwrap) {
        let p = dst.join(child.file_name());
        if child.file_type().unwrap().is_dir() {
            copy_tree(&child.path(), &p)
        } else {
            fs::copy(child.path(), p).unwrap();
        }
    }
}
fn real_git() -> &'static str {
    static GIT: OnceLock<String> = OnceLock::new();
    GIT.get_or_init(|| {
        let out = Command::new("git").arg("--exec-path").output().unwrap();
        let git = Path::new(stdout(&out).trim()).join("git");
        if git.is_file() {
            git.display().to_string()
        } else {
            "/usr/bin/git".into()
        }
    })
}

pub struct Repo {
    pub top: PathBuf,
    pub home: PathBuf,
    pub tmp: PathBuf,
    pub tools: PathBuf,
    pub bin: PathBuf,
    pub env: BTreeMap<String, String>,
}
impl Repo {
    pub fn atm() -> Self {
        let r = Self::new("https://example.com/owner/repo.git", ATM_YAML);
        fs::create_dir_all(r.top.join(".atm")).unwrap();
        r
    }
    pub fn new(origin: &str, yaml: &str) -> Self {
        Self::dated(origin, yaml, None)
    }
    pub fn dated(origin: &str, yaml: &str, date: Option<&str>) -> Self {
        let tmp = scratch();
        let mut r = Self {
            top: tmp.join("repo"),
            home: tmp.join("home"),
            tools: tmp.join("tools"),
            bin: tmp.join("prefix/bin/atm"),
            tmp,
            env: BTreeMap::new(),
        };
        for p in [&r.top, &r.home, &r.tools] {
            fs::create_dir_all(p).unwrap();
        }
        let config = r.home.join(".gitconfig");
        let none = r.home.join("none");
        write(
            &config,
            format!(
                "[core]\n\texcludesFile = {0}\n\tattributesFile = {0}\n",
                none.display()
            ),
        );
        for (k, v) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_ALLOW_PROTOCOL", "file"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("TERM", "dumb"),
            ("GIT_AUTHOR_NAME", "atm"),
            ("GIT_COMMITTER_NAME", "atm"),
            ("GIT_AUTHOR_EMAIL", "atm@example.com"),
            ("GIT_COMMITTER_EMAIL", "atm@example.com"),
        ] {
            r.set(k, v);
        }
        r.set("GIT_CONFIG_GLOBAL", config);
        r.set("ATM_FAKE_OWNER_PID", std::process::id().to_string());
        r.set("HOME", r.home.clone());
        r.set("USERPROFILE", r.home.clone());
        r.set("TMPDIR", r.tmp.clone());
        r.set(
            "PATH",
            format!(
                "{}:{}:/usr/bin:/bin:/usr/sbin:/sbin",
                r.tools.display(),
                Path::new(real_git()).parent().unwrap().display()
            ),
        );
        if let Some(d) = date {
            r.set("GIT_AUTHOR_DATE", d);
            r.set("GIT_COMMITTER_DATE", d);
        }
        for name in [
            "claude",
            "codex",
            "opencode",
            "pi",
            "cursor-agent",
            "agy",
            "hermes",
        ] {
            symlink(env!("CARGO_BIN_EXE_atm-fakeagent"), r.tools.join(name)).unwrap();
        }
        r.script("no-mistakes", "exit 1\n");
        r.script(
            "gh",
            r#"test "${FAKE_GH_OUT+x}" = x || exit 1
if test -n "$FAKE_GH_ARGS"; then printf '%s' "$*" > "$FAKE_GH_ARGS"; fi
printf '%s' "$FAKE_GH_OUT"
test -z "$FAKE_GH_FAIL"
"#,
        );
        // A single immutable template for this process. Keep its bytes in
        // memory so no directory outlives the last test.
        static TEMPLATE: OnceLock<Vec<(PathBuf, Vec<u8>, u32)>> = OnceLock::new();
        let template = TEMPLATE.get_or_init(|| {
            let dir = r.tmp.join("template");
            r.init_repo(&dir);
            fn collect(base: &Path, p: &Path, files: &mut Vec<(PathBuf, Vec<u8>, u32)>) {
                for entry in fs::read_dir(p).unwrap().map(Result::unwrap) {
                    let path = entry.path();
                    if path.is_dir() {
                        collect(base, &path, files)
                    } else {
                        files.push((
                            path.strip_prefix(base).unwrap().to_owned(),
                            fs::read(&path).unwrap(),
                            entry.metadata().unwrap().permissions().mode(),
                        ));
                    }
                }
            }
            let mut files = vec![];
            collect(&dir, &dir, &mut files);
            files
        });
        for (name, bytes, mode) in template {
            let p = r.top.join(name);
            write(&p, bytes);
            fs::set_permissions(p, fs::Permissions::from_mode(*mode)).unwrap();
        }
        for name in [".git/refs/tags", ".git/objects/pack", ".git/objects/info"] {
            fs::create_dir_all(r.top.join(name)).unwrap();
        }
        r.git(&["remote", "add", "origin", origin]);
        r.git(&["config", "atm.test-origin", origin]);
        r.git(&["config", "atm.test-fetch", r.top.to_str().unwrap()]);
        if !yaml.is_empty() {
            write(r.top.join(".atm.yaml"), yaml);
            fs::set_permissions(r.top.join(".atm.yaml"), fs::Permissions::from_mode(0o600))
                .unwrap();
            r.git(&["add", ".atm.yaml"]);
            r.git(&["commit", "-q", "--amend", "--no-edit"]);
        }
        r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
        r.script(
            "git",
            &format!(
                r#"real='{}'
if [ "$3" = origin ] && {{ [ "$1:$2" = fetch:-q ] || [ "$1:$2" = ls-remote:-- ]; }}; then
    origin=$("$real" config --get remote.origin.url)
    mapped=$("$real" config --get atm.test-origin)
    if [ "$origin" = "$mapped" ]; then
        source=$("$real" config --get atm.test-fetch)
        op=$1 option=$2
        shift 3
        exec "$real" "$op" "$option" "$source" "$@"
    fi
fi
exec "$real" "$@"
"#,
                real_git().replace('\'', "'\"'\"'")
            ),
        );
        if let Some(bin) = std::env::var_os("ATM_E2E_BIN") {
            let dir = PathBuf::from(std::env::var_os("GOCOVERDIR").unwrap());
            r.set("LLVM_PROFILE_FILE", dir.join("atm-%m.profraw"));
            install_at(Path::new(&bin), &r.bin);
        } else {
            install_at(Path::new(ATM), &r.bin);
        }
        r
    }
    pub fn init_repo(&self, p: &Path) {
        for (name, data) in [("a.txt", "broken\n"), ("a_test.sh", "test -f a.txt\n")] {
            write(p.join(name), data);
            fs::set_permissions(p.join(name), fs::Permissions::from_mode(0o600)).unwrap();
        }
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "."],
            &["commit", "-q", "-m", "init"],
        ] {
            let o = self
                .command(real_git())
                .current_dir(p)
                .args(["-c", "maintenance.auto=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success(), "{args:?}: {}", stderr(&o));
        }
    }
    pub fn install(&self, version: &str) -> PathBuf {
        self.build_version(version, false).0
    }
    pub fn build_version(&self, version: &str, reference: bool) -> (PathBuf, Option<PathBuf>) {
        let dst = self.tmp.join(format!("other{}/bin/atm", next_id()));
        let build = Path::new(ROOT).join(".scratch/test-stamps");
        fs::create_dir_all(&build).unwrap();
        let lock = File::create(build.join("build.lock")).unwrap();
        lock.lock().unwrap();
        let mut cargo = Command::new(env!("CARGO"));
        let coverage = self.env.get("GOCOVERDIR").is_some_and(|s| !s.is_empty());
        cargo.arg(if coverage { "rustc" } else { "build" }).args([
            "--offline",
            "--locked",
            "--bin",
            "atm",
        ]);
        if coverage {
            cargo.args(["--", "-C", "instrument-coverage"]);
        }
        // Model the old launcher in its own source tree. Its server and the
        // wire format are unchanged. Only the client version probe is absent.
        let mut manifest = PathBuf::from(ROOT);
        if version == "A (A) test-date" {
            manifest = self.tmp.join("legacy");
            for part in ["src", "share"] {
                copy_tree(Path::new(ROOT).join(part).as_path(), &manifest.join(part));
            }
            for part in ["Cargo.toml", "Cargo.lock"] {
                fs::copy(Path::new(ROOT).join(part), manifest.join(part)).unwrap();
            }
            let path = manifest.join("src/server.rs");
            let mut src = read(&path);
            let begin = src.find("let pid = peer_pid(&conn);").unwrap();
            let end = begin
                + src[begin..]
                    .find("if writeln!(conn, \"{}\", line(&request))")
                    .unwrap();
            src.replace_range(begin..end, "");
            assert!(!src.contains("is older than atm"));
            write(path, src);
        }
        let result = cargo
            .current_dir(&manifest)
            .env("CARGO_TARGET_DIR", &build)
            .env("ATM_BUILD_VERSION", version)
            .env("TMPDIR", &self.tmp)
            .output()
            .unwrap();
        assert!(result.status.success(), "{}", stderr(&result));
        install_at(&build.join("debug/atm"), &dst);
        // Keep the lock between the builds. A concurrent test can otherwise
        // switch the version string and invalidate incremental object files.
        let plain = reference.then(|| {
            let out = Command::new(env!("CARGO"))
                .args(["build", "--offline", "--locked", "--bin", "atm"])
                .current_dir(ROOT)
                .env("CARGO_TARGET_DIR", &build)
                .env("ATM_BUILD_VERSION", version)
                .env("TMPDIR", &self.tmp)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", stderr(&out));
            let reference = self.tmp.join("reference");
            copy_executable(&build.join("debug/atm"), &reference);
            reference
        });
        (dst, plain)
    }
    pub fn set(&mut self, key: &str, v: impl AsRef<OsStr>) {
        self.env
            .insert(key.into(), v.as_ref().to_str().unwrap().into());
    }
    pub fn issue(&self, text: &str) -> String {
        let p = self.tmp.join(format!("i{}/issue.md", next_id()));
        write(&p, text);
        p.display().to_string()
    }
    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let p = self.tools.join(name);
        let _ = fs::remove_file(&p);
        write(
            &p,
            if body.starts_with("#!") {
                body.to_owned()
            } else {
                format!("#!/bin/sh\n{body}\n")
            },
        );
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut c = Command::new(program);
        c.env_clear().envs(&self.env).current_dir(&self.top);
        c
    }
    pub fn direct_cmd(&self, label: &str, args: &[&str]) -> Command {
        let exe = self.bin.with_file_name("atm-direct");
        if !exe.exists() {
            copy_executable(Path::new(env!("CARGO_BIN_EXE_atm-direct")), &exe);
        }
        let mut c = self.command(exe);
        c.arg(label).args(args);
        c
    }
    #[track_caller]
    pub fn direct(&self, label: &str, args: &[&str], ok: bool) -> Vec<Value> {
        let o = self.direct_cmd(label, args).output().unwrap();
        assert_eq!(
            o.status.success(),
            ok,
            "{args:?} {:?} {} {}",
            o.status,
            stdout(&o),
            stderr(&o)
        );
        events(&o)
    }
    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut c = self.command(&self.bin);
        c.args(args);
        c
    }
    #[track_caller]
    pub fn run(&self, args: &[&str], code: i32) -> Output {
        let o = self.cmd(args).output().unwrap();
        assert_eq!(
            o.status.code(),
            Some(code),
            "{args:?}\n{}\n{}\n{}",
            stdout(&o),
            stderr(&o),
            fs::read_to_string(self.top.join(".atm/serve.log")).unwrap_or_default()
        );
        o
    }
    #[track_caller]
    pub fn follow(&self, args: &[&str], code: i32) -> Vec<Value> {
        events(&self.run(&[&["run", "--follow"][..], args].concat(), code))
    }
    #[track_caller]
    pub fn git(&self, args: &[&str]) -> String {
        let o = self.command("git").args(args).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", stderr(&o));
        stdout(&o).trim().to_string()
    }
    pub fn dir(&self, label: &str) -> PathBuf {
        self.top.join(".atm/runs").join(label)
    }
    pub fn report(&self, label: &str) -> Value {
        serde_json::from_str(&read(self.dir(label).join("report.json"))).unwrap()
    }
    pub fn runs(&self) -> Vec<Value> {
        fs::read_to_string(self.top.join(".atm/runs.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
    pub fn last(&self) -> Value {
        self.runs().pop().expect("missing run")
    }
    pub fn serve(&self) -> Child {
        let p = self.top.join(".atm/serve.log");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&p)
            .unwrap();
        let mut child = self
            .cmd(&["serve"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !self.top.join(".atm/atm.sock").exists()
            || !read(&p).contains(&format!("atm serve pid: {}\n", child.id()))
        {
            assert!(
                start.elapsed() < Duration::from_secs(45) && child.try_wait().unwrap().is_none(),
                "{}",
                read(&p)
            );
            thread::sleep(Duration::from_millis(10));
        }
        child
    }
}
fn copy_executable(src: &Path, dst: &Path) {
    // On Linux a concurrent fork can inherit a writable descriptor until exec.
    // Keep the writer in its own process so the next launch cannot hit ETXTBSY.
    #[cfg(target_os = "linux")]
    {
        let status = Command::new("cp")
            .arg("-p")
            .arg(src)
            .arg(dst)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "copy {} to {}: {status}",
            src.display(),
            dst.display()
        );
    }
    #[cfg(not(target_os = "linux"))]
    fs::copy(src, dst).unwrap();
}
pub fn install_at(src: &Path, dst: &Path) {
    fs::create_dir_all(dst.parent().unwrap()).unwrap();
    copy_executable(src, dst);
    copy_tree(
        &Path::new(ROOT).join("share/atm"),
        &dst.parent().unwrap().parent().unwrap().join("share/atm"),
    );
}
impl Drop for Repo {
    fn drop(&mut self) {
        if let Some(path) = self.env.get("FAKE_AGENT_BARRIER_RELEASE")
            && Path::new(path).starts_with(&self.tmp)
        {
            let _ = fs::write(path, "");
        }
        let sock = self.top.join(".atm/atm.sock");
        if sock.exists() {
            let _ = fs::remove_file(&sock);
            if let Ok(lock) = File::open(self.top.join(".atm/atm.lock")) {
                for _ in 0..50 {
                    if lock.try_lock().is_ok() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(6));
                }
            }
        }
        let _ = fs::remove_dir_all(&self.tmp);
    }
}

pub fn dependent(files: &[&str]) -> String {
    let found=files.iter().enumerate().map(|(i,f)|{
        let sentence=if i==0{"Retry once."}else{""};
        format!(r#"{{"file": "{f}", "family": "speculative_feature", "finding": "cut {f}", "issue_sentence": "{sentence}"}}"#)
    }).collect::<Vec<_>>();
    format!(r#"{{"findings": [{}], "summary": "s"}}"#, found.join(", "))
}

pub fn background_run(r: &Repo) -> Child {
    r.cmd(&["run", "--follow", &r.issue(ISSUE)])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

pub fn answer(r: &Repo, label: &str, choice: &str, code: i32) {
    r.run(&["answer", label, choice, "--by", "operator"], 0);
    r.run(&["attach", label], code);
}

pub const REPORT_WORK: &str = r#"mkdir -p .atm
n=0
[ -f .atm/calls ] && n=$(cat .atm/calls)
n=$((n+1))
echo "$n" > .atm/calls
report=$FAKE_REPORT_1
[ "$n" != 1 ] && report=$FAKE_REPORT_2
printf '%s' "$report" > .atm/fake-report.json
echo fixed > a.txt
printf '%s\n' 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh
"#;

// An empty command only skips delivery if the run reached that step.
pub fn clones_without_delivery(r: &Repo, passed: bool) {
    let mut expected = Vec::new();
    if passed {
        let report = r.report("t");
        let clone = Path::new(report["nodes"][1]["clone"].as_str().unwrap());
        expected.push(clone.to_path_buf());
        expected.push(clone.with_extension("lock"));
    }
    let mut left = fs::read_dir(r.top.join(".atm/clones"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    left.sort();
    assert_eq!(left, expected);
}
