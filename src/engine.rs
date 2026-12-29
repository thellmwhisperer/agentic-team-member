use super::*;
use server::{Live, Server};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Instant,
};
pub const STEPS: [&str; 7] = [
    "issue", "clone", "contract", "agent", "checks", "ponytail", "delivery",
];
pub struct Run<'a> {
    pub root: PathBuf,
    pub dir: PathBuf,
    pub clone: PathBuf,
    pub cfg: V,
    pub issue: V,
    pub base: String,
    pub head: String,
    pub report: V,
    pub worker: V,
    pub job: Arc<Live>,
    pub cuts: Vec<String>,
    pub before: checks::Tree,
    pub flags: V,
    pub step: usize,
    pub branch: String,
    pub arg: String,
    pub from: V,
    pub session: String,
    pub text: String,
    pub ask: bool,
    pub last_commands: V,
    pub server: &'a Server,
}
fn ordered(v: &V, keys: &[&str]) -> V {
    let mut out = json!({});
    for &k in keys {
        if let Some(x) = v.get(k) {
            out[k] = x.clone()
        }
    }
    out
}
pub fn result(ok: bool) -> &'static str {
    if ok { "passed" } else { "failed" }
}
pub fn execute(server: &Server, job: &Arc<Live>, dir: &Path, req: V) -> Res {
    let root = &server.root;
    let base = s(&req["base_sha"]).to_owned();
    let arg = strings(&req["args"])
        .last()
        .copied()
        .unwrap_or("")
        .to_string();
    let mut flags = req["flags"].clone();
    let mut c = req["config"].clone();
    if c.is_null() {
        let args = strings(&req["args"])
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>();
        flags = cli::run_flags(&args, false)?.0;
        let raw = run_cmd(root, "git", &["show", &format!("{base}:.atm.yaml")]).ok();
        c = config::parse(
            root,
            &format!("{base}:.atm.yaml"),
            raw.as_deref().map(str::as_bytes),
            &flags,
        )?;
        brief::texts(&mut c, &flags, &V::Null)?;
        c["env"] = flags["env"].clone();
        c["harness_arg"] = flags["harness-arg"].clone();
    }
    let mut settings = json!({"harness":c["harness"],"model":c["model"],"effort":c["effort"],"harness_args":c["harness_arg"]});
    if c["metadata"].is_object() {
        settings["text_overrides"] = c["metadata"].clone()
    }
    let limits = ordered(
        &c["limits"],
        &[
            "hang",
            "helper_timeout",
            "checks_timeout",
            "delivery_timeout",
            "agent_timeout",
            "scratch_retention",
            "scratch_per_call",
            "history_runs",
            "server_idle",
            "hello_limit",
            "plan_poll",
            "plan_remind",
            "plan_depends_heading",
        ],
    );
    let mut report = json!({"failed_node":"","reason":"","agent":settings,"limits":limits,"nodes":[],"units":null,"reproofs":null,"commands":null,"serve":VERSION,"resumable":false});
    for step in STEPS {
        let mut node = json!({"name":step,"result":"not run","duration_ms":0});
        if matches!(step, "agent" | "ponytail") {
            node["agent_model"] = json!("")
        }
        if strings(&flags["skip"]).contains(&step) {
            node["result"] = json!("skipped");
            node["reason"] = json!(format!("skipped by flag: --skip {step}"));
            if step == "ponytail" {
                c["ponytail_enabled"] = json!(false)
            }
            if step == "delivery" {
                c["delivery"]["command"] = json!("")
            }
        }
        append(&mut report["nodes"], node);
    }
    let policy = if c["sandbox"]["write_allowed"].is_array() {
        "[clone, scratch]"
    } else {
        "any"
    };
    let source = c["sandbox"]["from"]
        .as_str()
        .filter(|t| !t.is_empty())
        .unwrap_or("the built-in default");
    report["nodes"][3]["reason"] = json!(format!("sandbox.write_allowed: {policy}, from {source}"));
    if c["system_prompt"].is_object() {
        report["system_prompt_file"] = c["system_prompt"]["file"].clone();
        report["system_prompt_sha256"] = c["system_prompt"]["sha256"].clone();
    }
    let mut run = Run {
        root: root.clone(),
        dir: dir.into(),
        clone: PathBuf::new(),
        cfg: c,
        issue: json!({}),
        head: base.clone(),
        base,
        report,
        worker: V::Null,
        job: job.clone(),
        cuts: Vec::new(),
        before: Default::default(),
        branch: s(&flags["base-ref"]).into(),
        flags,
        step: 0,
        arg,
        from: req["from_run"].clone(),
        session: String::new(),
        text: String::new(),
        ask: false,
        last_commands: V::Null,
        server,
    };
    let mut res = run.pipeline();
    if !run.clone.as_os_str().is_empty() {
        // An explicit skip is recorded before the first step. An empty
        // delivery command is marked skipped only when we reach that step.
        if run.report["nodes"][6]["result"] == "skipped" {
            append(
                &mut run.report["clone_cleanup"],
                json!({"path":run.clone,"result":"kept"}),
            );
        } else if (res.is_ok() || run.report["decisions"].is_null())
            && let Err(e) = delivery::release(&run.clone, &config::github_repo())
        {
            res = Err(e)
        }
    }
    delivery::sweep(&mut run);
    run.resumable();
    run.write()?;
    run.summary();
    res
}
impl Run<'_> {
    pub fn write(&self) -> Res {
        let mut v = ordered(
            &self.report,
            &[
                "failed_node",
                "reason",
                "agent",
                "limits",
                "nodes",
                "units",
                "reproofs",
                "commands",
                "decisions",
                "flaky",
                "head_sha",
                "serve",
                "system_prompt_file",
                "system_prompt_sha256",
                "clone_cleanup",
                "resumable",
                "resumable_unit",
            ],
        );
        for n in v["nodes"].as_array_mut().unwrap() {
            *n = ordered(
                n,
                &[
                    "name",
                    "clone",
                    "agent_model",
                    "result",
                    "exit",
                    "tail",
                    "started_at",
                    "duration_ms",
                    "kept",
                    "reason",
                    "net_lines",
                    "findings",
                    "rejected_files",
                    "rows",
                    "report",
                    "context",
                ],
            )
        }
        write_json(&self.dir.join("report.json"), &v)
    }
    fn summary(&self) {
        for n in arr(&self.report["nodes"]) {
            let name = s(&n["name"]);
            let state = s(&n["result"]);
            if name == "ponytail" && state == "skipped" {
                continue;
            }
            let mark = match state {
                "passed" => "✓",
                "failed" => "✗",
                _ => "–",
            };
            let how = if mark == "–" {
                state.into()
            } else {
                human(Duration::from_millis(
                    n["duration_ms"].as_u64().unwrap_or(0),
                ))
            };
            self.job
                .frame(json!({"line":format!("{name:<9} {mark} {how}")}))
        }
        let fail = s(&self.report["failed_node"]);
        let status = if fail.is_empty() {
            "PASS".into()
        } else {
            format!(
                "FAIL at {fail}: {}",
                s(&self.report["reason"]).lines().next().unwrap_or("")
            )
        };
        self.job.frame(json!({"line":format!("RESULT  {status}")}));
        self.job
            .frame(json!({"line":format!("report  {}",self.dir.join("report.json").display())}));
    }
    pub fn stopped(&self) -> bool {
        self.job.control.stop.load(Ordering::SeqCst)
    }
    fn emit(&self, step: &str, mut ev: V) -> Res {
        if step == "issue" && ev["state"] == "started" {
            ev["agent"] = self.report["agent"].clone()
        }
        ev["step"] = json!(step);
        ev["ts"] = json!(now());
        sort(&mut ev);
        self.write()?;
        self.server.event(&self.job, ev);
        Ok(())
    }
    pub fn live(&self, mut ev: V) {
        ev["ts"] = json!(now());
        ev["step"] = json!(STEPS[self.step]);
        sort(&mut ev);
        self.job.frame(json!({"event":ev}))
    }
    fn reset(&mut self) {
        self.report["failed_node"] = json!("");
        self.report["reason"] = json!("");
        self.report["resumable"] = json!(false);
        self.report
            .as_object_mut()
            .unwrap()
            .shift_remove("resumable_unit");
    }
    pub fn node(&mut self, i: usize, f: impl FnOnce(&mut Self, &mut V) -> Res) -> Res {
        let name = STEPS[i];
        self.step = i;
        let n = &mut self.report["nodes"][i];
        n["result"] = json!("running");
        n["started_at"] = json!(millis());
        if i == 3 || i == 5 {
            n["agent_model"] = json!("")
        }
        let start = Instant::now();
        self.emit(name, json!({"state":"started"}))?;
        let mut ev = json!({});
        let res = f(self, &mut ev);
        let ms = start.elapsed().as_millis() as u64;
        let state = result(res.is_ok());
        for cmd in arr(&ev["commands"]) {
            append(&mut self.report["commands"], cmd.clone())
        }
        let n = &mut self.report["nodes"][i];
        n["result"] = json!(state);
        n["duration_ms"] = json!(ms);
        for k in [
            "exit",
            "tail",
            "context",
            "agent_model",
            "kept",
            "reason",
            "net_lines",
            "rejected_files",
        ] {
            if !ev[k].is_null() {
                n[k] = ev[k].clone()
            } else if matches!(k, "exit" | "context") {
                n.as_object_mut().unwrap().shift_remove(k);
            }
        }
        if i == 3 && ev["report"].is_string() {
            n["report"] = ev["report"].clone()
        }
        if i == 4 {
            self.last_commands = ev["commands"].clone();
            for cmd in arr(&self.last_commands) {
                if cmd["name"] == "e2e" {
                    append(
                        &mut n["rows"],
                        ordered(cmd, &["name", "result", "started_at", "duration_ms"]),
                    )
                }
            }
        }
        if i == 5 {
            if ev["kept"].is_boolean() && n.get("reason").is_none() {
                n["reason"] = json!("")
            }
            if ev["report"]["findings"].is_array() {
                n["findings"] = ev["report"]["findings"].clone()
            }
            self.report["reproofs"] = ev["reproofs"].clone()
        }
        ev["state"] = json!(state);
        ev["duration_ms"] = json!(ms);
        if let Err(e) = &res {
            ev["error"] = json!(e);
            self.report["failed_node"] = json!(name);
            self.report["reason"] = json!(e)
        }
        self.emit(name, ev)?;
        res
    }
    fn issue(&mut self, ev: &mut V) -> Res {
        *ev = json!({"title":"","ponytail_skipped":self.cfg["ponytail_enabled"]==false,"delivery_skipped":strings(&self.flags["skip"]).contains(&"delivery")});
        self.issue = if self.from.is_object() {
            self.from["original"].clone()
        } else if let Ok(n) = self.arg.parse::<i64>() {
            let repo = config::github_repo();
            if repo.is_empty() {
                return Err(format!("issue {n}: origin is not a GitHub repository"));
            }
            let output = launch::command("gh")
                .args([
                    "issue",
                    "view",
                    &n.to_string(),
                    "--repo",
                    &repo,
                    "--json",
                    "title,body",
                ])
                .output()
                .map_err(err)?;
            if !output.status.success() {
                return Err(format!(
                    "gh issue view {n}: exit status {}: {}",
                    output.status.code().unwrap_or(1),
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let data: V = serde_json::from_slice(&output.stdout)
                .map_err(|e| format!("gh issue view {n} returned no JSON: {e}"))?;
            let mut i = json!({"Number":n,"Title":data["title"],"Body":data["body"]});
            let tmpl = config::share("issue.md.tmpl").map_err(|e| format!("issue {n}: {e}"))?;
            i["Text"] = json!(brief::render(&tmpl, &i)?);
            i
        } else {
            let text = open(Path::new(&self.arg)).map_err(|e| format!("issue: {e}"))?;
            let (title, body) = text.split_once('\n').unwrap_or((&text, ""));
            json!({"Number":0,"Title":title.trim().trim_start_matches('#'),"Body":body,"Text":text})
        };
        for k in ["Title", "Body"] {
            self.issue[k] = json!(s(&self.issue[k]).trim())
        }
        ev["title"] = self.issue["Title"].clone();
        if self.issue["Number"] != 0 {
            ev["number"] = self.issue["Number"].clone()
        }
        if self.from.is_object() {
            return Ok(());
        }
        if ev["title"] == "" {
            return Err("issue: empty title".into());
        }
        if self.issue["Body"] == "" {
            return Err("issue: empty body".into());
        }
        Ok(())
    }
    fn contract(&mut self, ev: &mut V) -> Res {
        let path = self.dir.join("brief.md");
        ev["brief"] = json!(path);
        self.text = brief::render(
            s(&self.cfg["texts"]["brief-template"]),
            &brief::data(&self.cfg, &self.issue, &self.dir),
        )?;
        fs::write(path, &self.text).map_err(err)
    }
    pub fn invoke(&self, name: &str, text: &str, session: &str) -> agent::ResultData {
        agent::run(
            &self.cfg,
            &self.clone,
            &self.dir,
            name,
            text,
            session,
            &mut |e| self.live(e),
            &self.job.control,
        )
    }
    fn agent(&mut self, ev: &mut V, fix: Option<(usize, String)>) -> Res {
        self.ask = false;
        let mut name = "worker".to_string();
        let mut text = self.text.clone();
        if let Some((n, finding)) = fix {
            name = format!("worker-fix-{n}");
            ev["log"] = json!(self.dir.join(format!("{name}.jsonl")));
            text = if let Some(t) = self.cfg["texts"]["fix-brief-template"].as_str() {
                let mut data = self.issue.clone();
                data["Failure"] = json!(finding);
                brief::render(t, &data).map_err(|e| format!("--fix-brief-template: {e}"))?
            } else {
                format!(
                    "{text}\n\nThe launcher chose fix. Fix this failure in one turn:\n{finding}"
                )
            };
        } else {
            ev["unit"] = json!(1);
            if !self.from.is_object() {
                agent::place_skill(&self.clone, s(&self.cfg["harness"]), "", "")?;
            }
            self.before = checks::before(&self.clone)?;
            if self.from.is_object() {
                return self.resume_worker(ev);
            }
        }
        if name != "worker" {
            agent::place_skill(&self.clone, s(&self.cfg["harness"]), "", "")?;
            self.before = checks::before(&self.clone)?;
        }
        let mut out = self.invoke(&name, &text, &self.session);
        if name == "worker" {
            out.ev["unit"] = json!(1)
        }
        *ev = out.ev;
        self.ask = out.ask;
        self.session = out.session;
        if out.report.is_object() || name == "worker" {
            self.worker = out.report
        }
        if out.error.is_empty() {
            Ok(())
        } else {
            Err(out.error)
        }
    }
    fn resume_worker(&mut self, ev: &mut V) -> Res {
        let p = self.from.clone();
        let bundle = self
            .root
            .join(".atm/runs")
            .join(s(&p["run"]))
            .join("resume/work.bundle");
        // Preflight leaves in the repository the work it put on a new base.
        let (source, work) = match p["work"].as_str() {
            Some(work) => (&self.root, work),
            None => (&bundle, "refs/atm/resume"),
        };
        git(
            &self.clone,
            &["fetch", "-q", source.to_str().unwrap(), work],
        )?;
        git(
            &self.clone,
            &[
                "-c",
                "core.autocrlf=false",
                "reset",
                "-q",
                "--hard",
                "FETCH_HEAD",
            ],
        )?;
        git(&self.clone, &["reset", "-q", "HEAD~1"])?;
        self.head = git(&self.clone, &["rev-parse", "HEAD"])?;
        self.cuts = strings(&p["cuts"]).into_iter().map(String::from).collect();
        self.worker = p["report"].clone();
        self.session = s(&p["session_id"]).into();
        for (k, f) in [
            ("harness", "Harness"),
            ("model", "Model"),
            ("effort", "Effort"),
        ] {
            if !p["agent"][f].is_null() {
                self.cfg[k] = p["agent"][f].clone()
            }
        }
        self.cfg["harness_arg"] = p["harness_args"].clone();
        self.cfg["env"] = p["env"].clone();
        ev["resumed_from"] = p["run"].clone();
        ev["session_id"] = json!(self.session);
        ev["report"] = if self.worker.is_null() {
            json!("missing")
        } else {
            self.worker.clone()
        };
        let h = s(&self.cfg["harness"]).to_owned();
        let failed = p["failed_node"] == "agent";
        let step = if failed { "agent" } else { "e2e" };
        let v = json!({"FailedNode":p["failed_node"],"Finding":p["finding"],"E2EOutput":s(&p["e2e_output"]),"Scratch":self.dir.join("worker-scratch")});
        let mut prompt = brief::render(s(&self.cfg["texts"]["resume-prompt"]), &v)
            .map_err(|e| format!("resume-prompt: {e}"))?;
        if prompt.ends_with('\n') {
            prompt.pop();
        }
        let can = matches!(h.as_str(), "claude" | "codex" | "pi" | "cursor");
        let reason = if failed {
            if !can || self.session.is_empty() {
                prompt = format!("{}\n\n{prompt}", self.text)
            }
            String::new()
        } else if p["failed_row"] != "e2e" {
            format!(
                "failed row is {}",
                p["failed_row"].as_str().unwrap_or("unknown")
            )
        } else if self.session.is_empty() {
            "no saved session id".into()
        } else if !can {
            format!("harness {h} cannot resume")
        } else {
            String::new()
        };
        if !reason.is_empty() {
            let msg = format!("resume: no agent turn ({reason})");
            return self.emit("agent", json!({"message":msg,"output":msg}));
        }
        let turn = format!("agent turn after {step}");
        self.emit(&turn, json!({"state":"started","harness":h,"output":turn}))?;
        let started = millis();
        let start = Instant::now();
        agent::place_skill(&self.clone, &h, "", "")?;
        self.before = checks::before(&self.clone)?;
        let out = self.invoke(&format!("agent-after-{step}"), &prompt, &self.session);
        self.emit(&turn,json!({"state":result(out.error.is_empty()),"harness":h,"started_at":started,"duration_ms":start.elapsed().as_millis()}))?;
        for (k, v) in out.ev.as_object().unwrap() {
            if k != "report" || failed {
                ev[k] = v.clone()
            }
        }
        if failed {
            // An invalid retry discards any report carried by the old turn.
            self.worker = out.report
        }
        if out.error.is_empty() {
            Ok(())
        } else {
            Err(out.error)
        }
    }
    pub fn unit(&self, outcome: &str, start: &str, ms: u64) -> V {
        let mut o = json!({"unit":1,"agent_model":self.report["nodes"][3]["agent_model"],"base":self.base,"test_file":s(&self.worker["test_file"]),"result":outcome});
        if !start.is_empty() {
            o["started_at"] = json!(start)
        }
        o["duration_ms"] = json!(ms);
        if !self.from.is_null() {
            o["resumed_from"] = self.from["run"].clone()
        }
        o
    }
    fn keep(&self) -> Res {
        let dir = self.dir.join("resume");
        if self.report["failed_node"] != "" && !self.can_resume() {
            return Ok(());
        }
        let tree = checks::snapshot(&self.clone)?;
        let hash = git(
            &self.clone,
            &[
                "-c",
                "user.name=atm",
                "-c",
                "user.email=atm@atm.invalid",
                "commit-tree",
                &tree,
                "-p",
                "HEAD",
                "-m",
                "atm unit 1: its work, uncommitted",
            ],
        )?;
        git(&self.clone, &["update-ref", "refs/atm/resume", &hash])?;
        fs::create_dir_all(&dir).map_err(err)?;
        git(
            &self.clone,
            &[
                "bundle",
                "create",
                dir.join("work.bundle").to_str().unwrap(),
                "refs/atm/resume",
                &format!("^{}", self.base),
            ],
        )?;
        let mut point = json!({});
        if !self.cuts.is_empty() {
            point["cuts"] = json!(self.cuts)
        }
        point["issue"] = json!(self.arg);
        point["original"] = self.issue.clone();
        point["base_ref"] = json!(self.branch);
        point["base"] = json!(self.base);
        point["unit"] = json!(1);
        point["report"] = self.worker.clone();
        point["report"].sort_all_objects();
        if !self.session.is_empty() {
            point["session_id"] = json!(self.session)
        }
        point["agent"] = json!({"Harness":self.cfg["harness"],"Model":self.cfg["model"],"Effort":self.cfg["effort"],"Set":if arr(&self.flags["set"]).is_empty(){V::Null}else{self.flags["set"].clone()}});
        for (k, f) in [
            ("harness_arg", "harness_args"),
            ("env", "env"),
            ("system_prompt", "system_prompt"),
            ("text_overrides", "text_overrides"),
        ] {
            if self.cfg[k].is_object() || !arr(&self.cfg[k]).is_empty() {
                point[f] = self.cfg[k].clone()
            }
        }
        write_json(&dir.join("resume.json"), &point)
    }
    fn can_resume(&self) -> bool {
        arr(&self.cfg["decisions"]["resumable_steps"]).contains(&self.report["failed_node"])
    }
    fn resumable(&mut self) {
        let dir = self.dir.join("resume");
        if !self.can_resume() {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let path = dir.join("resume.json");
        let mut saved = read_json(&path);
        if !saved.is_object() {
            return;
        }
        if self.report["failed_node"] == "checks"
            && let Some(cmd) = arr(&self.last_commands)
                .iter()
                .find(|x| x["result"] == "failed")
        {
            saved["failed_row"] = cmd["name"].clone();
            if cmd["name"] == "e2e" {
                saved["e2e_output"] = cmd["tail"].clone()
            }
        }
        let saved = ordered(
            &saved,
            &[
                "cuts",
                "issue",
                "original",
                "base_ref",
                "base",
                "unit",
                "report",
                "failed_row",
                "e2e_output",
                "session_id",
                "agent",
                "harness_args",
                "env",
                "system_prompt",
                "text_overrides",
            ],
        );
        if write_json(&path, &saved).is_ok() {
            self.report["resumable"] = json!(true);
            self.report["resumable_unit"] = json!(1)
        }
    }
    fn decide(&mut self, rounds: u64) -> Res<String> {
        if self.stopped() {
            self.report["reason"] = json!("stopped by operator");
            return Ok("stop".into());
        }
        let node = s(&self.report["failed_node"]).to_owned();
        let finding = s(&self.report["reason"]).to_owned();
        let rules = self.cfg["decisions"].clone();
        if !strings(&rules["askable_steps"]).contains(&node.as_str())
            && !(node == "agent" && (self.ask || finding.starts_with("hung: ")))
        {
            return Ok("stop".into());
        }
        let mut choices = strings(&rules["answers"]);
        let max = rules["max_fix_rounds"].as_u64().unwrap_or(0);
        if max > 0 && rounds >= max {
            choices.retain(|&a| a != "fix")
        }
        if choices.is_empty() {
            return Ok("stop".into());
        }
        self.resumable();
        let run = s(&self.job.out()["run"]).to_owned();
        append(
            &mut self.report["decisions"],
            json!({"node":node,"finding":finding,"answer":"","by":"","at":"0001-01-01T00:00:00Z"}),
        );
        let what = match node.as_str() {
            "agent" => "Agent",
            "checks" => "Check",
            "delivery" => "Delivery",
            _ => "Ponytail",
        };
        self.emit("decision",json!({"state":"waiting","run":run,"finding":finding,"choices":choices.join(", "),"resumable":self.report["resumable"],"message":format!("{what} failed: {finding}\nAnswer: atm answer {run} {} --by <who>",choices.join("|"))}))?;
        let (answer, by) = self.job.wait(rules["answer_timeout"].as_u64().unwrap_or(0));
        let at = now();
        let last = self.report["decisions"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap();
        last["answer"] = json!(answer);
        last["by"] = json!(by);
        last["at"] = json!(at);
        self.emit("decision",json!({"state":"answered","answer":answer,"finding":finding,"by":by,"at":at,"node":node,"message":format!("Answer: {answer}")}))?;
        if answer != "stop" {
            self.reset()
        }
        Ok(answer)
    }
    fn check(&mut self) -> Res {
        self.node(4, |r, e| {
            e["unit"] = json!(1);
            r.checks(e, false)
        })
    }
    fn resolve(&mut self, retried: &mut bool) -> Res {
        let mut res = self.check();
        if *retried || self.stopped() {
            return res;
        }
        let rules = self.cfg["decisions"].clone();
        for _ in 0..rules["flaky_reruns"].as_u64().unwrap_or(0) {
            let Some(e) = res
                .as_ref()
                .err()
                .filter(|e| e.starts_with("test: "))
                .cloned()
            else {
                break;
            };
            *retried = true;
            self.reset();
            res = self.check();
            if arr(&self.last_commands)
                .iter()
                .any(|v| v["name"] == "test" && v["result"] == "passed")
            {
                append(&mut self.report["flaky"], json!(e))
            }
        }
        if let Err(e) = &res
            && strings(&rules["auto_fix_rows"])
                .iter()
                .any(|k| e.starts_with(&format!("{k}: ")))
            && !self.stopped()
        {
            *retried = true;
            self.reset();
            self.node(3, |r, ev| {
                if r.cfg["checks"]["restore_ignored_files"] == true {
                    r.before.ignored(&r.clone)?
                }
                r.agent(ev, Some((0, e.clone())))
            })?;
            let _ = self.keep();
            res = self.check()
        }
        res
    }
    fn pipeline(&mut self) -> Res {
        let init = self
            .node(0, Self::issue)
            .and_then(|_| self.node(1, delivery::clone))
            .and_then(|_| self.node(2, Self::contract));
        if self.cfg["ponytail_enabled"] == false && self.report["nodes"][5]["result"] != "skipped" {
            self.report["nodes"][5]["result"] = json!("skipped");
            self.report["nodes"][5]["reason"] = json!("skipped by configuration: ponytail: false")
        }
        if let Err(e) = init {
            let mut unit = self.unit("failed", "", 0);
            if self.step == 0 {
                unit["base"] = json!("")
            }
            self.report["units"] = json!([unit]);
            return Err(e);
        }
        let mut res = self.node(3, |r, e| r.agent(e, None));
        let mut i = 4;
        let mut rounds = 0;
        let mut retried = false;
        while i <= 6 {
            if i == 4 {
                let _ = self.keep();
            }
            if res.is_ok() {
                res = match i {
                    4 if self.report["nodes"][4]["result"] != "skipped" => {
                        self.resolve(&mut retried)
                    }
                    5 if self.cfg["ponytail_enabled"] != false => self.node(5, ponytail::run),
                    6 if !s(&self.cfg["delivery"]["command"]).is_empty() => {
                        self.node(6, delivery::run)
                    }
                    6 => {
                        self.report["nodes"][6]["result"] = json!("skipped");
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            let failed = s(&self.report["failed_node"]).to_owned();
            if let Err(e) = &res {
                match self.decide(rounds)?.as_str() {
                    "fix" => {
                        rounds += 1;
                        if failed == "delivery" {
                            match git(
                                &self.clone,
                                &["--git-dir=.git", "rev-parse", "--verify", "HEAD^{commit}"],
                            ) {
                                Ok(head) => self.head = head,
                                Err(why) => {
                                    self.report["failed_node"] = json!("delivery");
                                    self.report["reason"] = json!(why);
                                    self.emit("delivery", json!({"state":"failed","error":why}))?;
                                    return Err(why);
                                }
                            }
                        }
                        let attempt = arr(&self.report["decisions"]).len();
                        res = self.node(3, |r, v| r.agent(v, Some((attempt, e.clone()))));
                        i = 4;
                        continue;
                    }
                    "approve" => {
                        res = Ok(());
                        if failed == "agent" {
                            i = 4;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            if i == 4 {
                let n = &self.report["nodes"][4];
                self.report["units"] = json!([self.unit(
                    result(res.is_ok()),
                    s(&n["started_at"]),
                    n["duration_ms"].as_u64().unwrap_or(0)
                )])
            }
            if res.is_err() {
                return Err(s(&self.report["reason"]).into());
            }
            i += 1;
        }
        Ok(())
    }
}
