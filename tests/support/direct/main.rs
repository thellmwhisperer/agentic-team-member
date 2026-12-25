//! Driver for internal run.Run tests. Use the same library as the binary,
//! with a foreground job (there is no operator to answer questions).
use atm::*;
use serde_json::{Value as V, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};
mod server {
    pub mod recorded;
    use super::*;
    pub use atm::server::*;
    use std::{
        sync::{Arc, Mutex, atomic::AtomicUsize},
        time::Instant,
    };
    pub fn empty(root: PathBuf) -> (Server, Arc<Live>) {
        (
            Server {
                root,
                state: Mutex::new(State {
                    jobs: vec![],
                    limits: json!({}),
                    last: Instant::now(),
                }),
                handlers: AtomicUsize::new(0),
            },
            Live::new(json!({"run":"t","outcome":"running"})),
        )
    }
    pub fn foreground(label: &str, req: V) -> Res {
        let root = root()?;
        let dir = root.join(".atm/runs").join(label);
        fs::create_dir_all(&dir).map_err(err)?;
        let job = Live::new(json!({"run":label,"outcome":"running"}));
        let server = Server {
            root,
            state: Mutex::new(State {
                jobs: vec![],
                limits: req["limits"].clone(),
                last: Instant::now(),
            }),
            handlers: AtomicUsize::new(0),
        };
        let res = engine::execute(&server, &job, &dir, req);
        let frames = job.data.lock().unwrap().frames.clone();
        if let Some(p) = env::var_os("ATM_TEST_FRAMES") {
            write_json(Path::new(&p), &json!(frames))?;
        }
        for frame in &frames {
            if let Some(ev) = frame.get("event") {
                println!("{}", line(ev));
            }
        }
        res
    }
}

mod cuts;
mod follow;
mod internals;
mod scripts;
mod worker;
fn launch() -> Res {
    let label = env::args().nth(1).unwrap();
    if label == "@follow" {
        return follow::launch();
    }
    if label == "@published" {
        return scripts::published();
    }
    if label == "@cuts" {
        return cuts::launch();
    }
    if label == "@worker" {
        return worker::launch();
    }
    if label == "@checks" {
        return internals::check();
    }
    if label == "@foreign" {
        let clone = PathBuf::from(env::args().nth(2).unwrap());
        return delivery::foreign(
            &root()?,
            &clone,
            &format!("{}..HEAD", git(&root()?, &["rev-parse", "HEAD"])?),
            &json!({"allowed_authors":["repository"]}),
        );
    }
    if label == "@release" {
        // Only the test repository created by Repo::new may own this clone.
        // Pass the original spelling on so release still checks symlink aliases.
        let root = env::current_dir().map_err(err)?;
        let owner = root.parent().ok_or("missing fixture root")?;
        let clone = PathBuf::from(env::args().nth(2).unwrap());
        if root.file_name() != Some(std::ffi::OsStr::new("repo"))
            || owner.parent()
                != Some(
                    Path::new("/tmp/atm-scratch")
                        .canonicalize()
                        .map_err(err)?
                        .as_path(),
                )
            || !clone.canonicalize().map_err(err)?.starts_with(owner)
            || !clone
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("atm-run-"))
        {
            return Err("expected an isolated test clone".into());
        }
        return delivery::release(&clone, &env::args().nth(3).unwrap());
    }
    let (mut flags, mut args) = cli::run_flags(&env::args().skip(2).collect::<Vec<_>>(), false)?;
    let root = root()?;
    let from = preflight::resume(&root, s(&flags["resume"]))?;
    let branch = from["base_ref"]
        .as_str()
        .or(flags["base-ref"].as_str())
        .unwrap_or("main")
        .to_owned();
    flags["base-ref"] = json!(branch);
    if args.is_empty() {
        args.push(s(&from["issue"]).to_owned());
    }
    let start = from["base"].as_str().unwrap_or(&branch);
    let sha = git(
        &root,
        &["rev-parse", "--verify", &format!("{start}^{{commit}}")],
    )
    .map_err(|e| format!("base ref {start:?}: {e}"))?;
    let raw = preflight::base(&root, &sha)?;
    let mut c = config::parse(
        &root,
        &format!("{start}:.atm.yaml"),
        raw.as_deref().map(str::as_bytes),
        &flags,
    )?;
    brief::texts(&mut c, &flags, &from)?;
    c["env"] = flags["env"].clone();
    c["harness_arg"] = flags["harness-arg"].clone();
    c["current_sha"] = json!(sha);
    c["decisions"]["answers"] = json!([]);
    server::foreground(
        &label,
        json!({"args":args,"flags":flags,"from_run":from,"config":c,"base_sha":sha,"limits":c["limits"]}),
    )
}
fn main() {
    if let Some(code) = scripts::fixture() {
        std::process::exit(code);
    }
    if let Err(e) = launch() {
        eprintln!("{e}");
        let label = env::args().nth(1).unwrap();
        let report = read_json(&Path::new(".atm/runs").join(&label).join("report.json"));
        std::process::exit(if label.starts_with('@') || report.is_null() {
            1
        } else {
            cli::failure_code(&report)
        })
    }
}

fn fixture(
    server: &server::Server,
    job: std::sync::Arc<server::Live>,
    step: usize,
) -> engine::Run<'_> {
    engine::Run {
        root: Default::default(),
        dir: Default::default(),
        clone: Default::default(),
        cfg: V::Null,
        issue: V::Null,
        base: String::new(),
        head: String::new(),
        report: V::Null,
        worker: V::Null,
        job,
        cuts: vec![],
        before: Default::default(),
        flags: json!({}),
        step,
        branch: "main".into(),
        arg: String::new(),
        from: V::Null,
        session: String::new(),
        text: String::new(),
        ask: false,
        last_commands: V::Null,
        server,
    }
}
