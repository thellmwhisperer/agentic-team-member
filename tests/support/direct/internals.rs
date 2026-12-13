use super::*;
// Exercise Checks with a real checkout but no worker, just like checksStashClone.
pub fn check() -> Res {
    let a = env::args().skip(2).collect::<Vec<_>>();
    let top = root()?;
    let dir = top.join(".atm/runs/t");
    let clone = top.join(".atm/clones/stash");
    fs::create_dir_all(&dir).map_err(err)?;
    let (server, job) = server::empty(top.clone());
    let flags = json!({"env":[],"skip":[],"set":[],"harness-arg":[]});
    let mut cfg = config::parse(
        &top,
        ".atm.yaml",
        Some(&fs::read(top.join(".atm.yaml")).map_err(err)?),
        &flags,
    )?;
    let sha = git(&clone, &["rev-parse", "HEAD"])?;
    let sh = |line: &str| run_cmd(&clone, "sh", &["-c", line]);
    sh(&a[0])?;
    let mut before = checks::before(&clone)?;
    sh(&a[1])?;
    if a[4] == "recapture" {
        before = checks::before(&clone)?;
    }
    if matches!(a[4].as_str(), "restore" | "recapture") {
        return before.ignored(&clone);
    }
    cfg["install"] = json!(a[2]);
    cfg["checks"]["require_change"] = json!(a[4] == "required");
    let mut run = engine::Run {
        root: top,
        dir,
        clone,
        cfg,
        issue: json!({"Text":""}),
        base: sha.clone(),
        head: sha,
        report: json!({}),
        worker: json!({"test_file":a[3]}),
        before,
        flags,
        ..fixture(&server, job, 4)
    };
    let mut ev = json!({});
    if env::var_os("ATM_TEST_NOTIFY_CHECKS").is_some() {
        fs::write(run.dir.join("enter-checks"), []).map_err(err)?;
    }
    let result = run.checks(&mut ev, false);
    println!("{}", line(&ev));
    result
}
