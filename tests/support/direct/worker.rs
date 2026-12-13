//! Exercise agent::run in a child with a private PATH and installation.
use super::*;
pub fn launch() -> Res {
    let args = env::args().skip(2).collect::<Vec<_>>();
    if args[0] == "monotonic" || args[0] == "history" || args[0] == "nosocket" {
        return server::recorded::run(&args);
    }
    let mut cfg: V = serde_json::from_str(&args[0]).map_err(err)?;
    brief::texts(&mut cfg, &V::Null, &V::Null)?;
    let clone = root()?;
    let dir = Path::new(&args[1]);
    fs::create_dir_all(dir).map_err(err)?;
    if args[2] == "units" {
        return units(cfg, clone, dir);
    }
    let out = agent::run(
        &cfg,
        &clone,
        dir,
        &args[2],
        &args[3],
        "",
        &mut |e| println!("{}", line(&e)),
        &agent::Control::default(),
    );
    println!("{}", line(&out.ev));
    if out.error.is_empty() {
        Ok(())
    } else {
        Err(out.error)
    }
}

fn units(cfg: V, clone: PathBuf, dir: &Path) -> Res {
    let (server, job) = server::empty(clone.clone());
    let nodes = engine::STEPS
        .iter()
        .map(|name| json!({"name":name}))
        .collect::<Vec<_>>();
    let mut run = engine::Run {
        root: clone.clone(),
        dir: dir.into(),
        clone,
        cfg,
        issue: json!({}),
        base: "base".into(),
        head: String::new(),
        report: json!({"nodes":nodes,"units":[]}),
        worker: V::Null,
        ..fixture(&server, job, 3)
    };
    for model in ["first-unit", "second-unit", "", "slop-model"] {
        let review = model == "slop-model";
        let mut stream = String::new();
        if !model.is_empty() {
            stream +=
                &format!("{{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"{model}\"}}\n");
            if !review {
                stream += "{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"later\"}\n"
            }
        }
        run.cfg["env"] = json!([format!("FAKE_AGENT_STREAM={stream}")]);
        run.node(if review { 5 } else { 3 }, |r, ev| {
            let out = if review {
                r.invoke("ponytail", "Use `ponytail-review`.", "")
            } else {
                r.invoke("worker", "Task type: fix.", "")
            };
            if !out.error.is_empty() {
                return Err(out.error);
            }
            r.worker = out.report;
            *ev = out.ev;
            Ok(())
        })?;
        if !review {
            let unit = run.unit("passed", "", 0);
            append(&mut run.report["units"], unit);
        }
    }
    run.write()
}
