use super::*;
use hermes::{permission, reply};

pub(super) fn sandbox_run(r: &Repo, restricted: bool) -> V {
    if restricted {
        let label = question(r, &[], OUTSIDE);
        let rep = r.report(&label);
        assert_eq!(rep["failed_node"], "agent");
        assert_eq!(node(&rep, "agent")["result"], "failed");
        answer(r, &label, "stop", 1);
        rep
    } else {
        r.follow(&[&r.issue(ISSUE)], 0);
        assert_eq!(r.last()["outcome"], "passed");
        let rep = r.report(s(&r.last()["run"]));
        assert_eq!(node(&rep, "agent")["result"], "passed");
        rep
    }
}

fn installer() -> (Repo, PathBuf) {
    let mut r = Repo::new("local", ATM_YAML);
    let defaults = install::sandbox(&mut r);
    (r, defaults)
}
#[test]
fn test_worker_writes_outside_the_clone_as_configured() {
    let (installed, defaults) = installer();
    for (config, policy, from, restricted) in [
        ("", "sandbox.write_allowed: any", path(&defaults), false),
        (
            RESTRICT,
            "sandbox.write_allowed: [clone, scratch]",
            ":.atm.yaml",
            true,
        ),
    ] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}ponytail: false\n{config}"));
        r.bin = installed.bin.clone();
        let file = r.tmp.join("worker-output");
        let cmd = format!("printf outside > {file:?}");
        r.set("FAKE_AGENT_WORK", format!("{cmd} && {FIX_WORK}"));
        r.set("FAKE_AGENT_STREAM", bash("claude", &cmd, ""));
        let rep = sandbox_run(&r, restricted);
        let reason = s(&node(&rep, "agent")["reason"]);
        assert!(
            reason.starts_with(&format!("{policy}, from ")) && reason.ends_with(from),
            "{reason}"
        );
        assert_eq!(read(file), "outside");
    }
    assert_eq!(
        read(defaults),
        include_str!("../../share/atm/defaults.yaml")
    );
}
#[test]
fn test_installed_worker_write_policy() {
    let (installed, defaults) = installer();
    write(&defaults, RESTRICT);
    for (config, kind, option, restricted) in [
        ("", "execute", "ro", true),
        (ALLOW, "edit", "ao", false),
        (ALLOW, "execute", "ao", false),
    ] {
        let mut r = Repo::new(
            "local",
            &format!("{ATM_YAML}ponytail: false\nharness: hermes\n{config}"),
        );
        r.bin = installed.bin.clone();
        let file = r.tmp.join("outside.txt");
        let cmd = format!("printf outside > {file:?}");
        r.set("FAKE_ACP_CALL", r.tmp.join("call.json"));
        r.set("FAKE_AGENT_WORK", format!("{cmd} && {FIX_WORK}"));
        let loc = json!([{"path":file}]);
        let req = if kind == "execute" {
            permission(kind, json!([]), json!({"command":cmd}))
        } else {
            permission(kind, loc.clone(), json!({}))
        };
        r.set("FAKE_ACP_REQUEST", req);
        r.set("FAKE_ACP_STREAM",line(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"kind":"edit","locations":loc,"sessionUpdate":"tool_call"}}})));
        sandbox_run(&r, restricted);
        assert_eq!(call(&r, "")["reply"], reply(option));
    }
    write(defaults, "sandbox: {write_allowed: anywhere}\n");
    let out = installed.run(&["run", "--follow", &installed.issue(ISSUE)], 2);
    contains(
        &stderr(&out),
        "defaults.yaml: sandbox.write_allowed: want any or [clone, scratch]",
    );
}
#[test]
fn test_machine_config_sets_the_policy() {
    let (installed, _) = installer();
    for (policy, restricted) in [("", true), (ALLOW, false)] {
        let mut r = Repo::new("local", &format!("{ATM_YAML}ponytail: false\n{policy}"));
        r.bin = installed.bin.clone();
        let machine = r.home.join(".config/atm/config.yaml");
        write(&machine, RESTRICT);
        let file = r.tmp.join("worker-output");
        let cmd = format!("touch {file:?}");
        r.set("FAKE_AGENT_WORK", format!("{cmd} && {FIX_WORK}"));
        r.set("FAKE_AGENT_STREAM", bash("claude", &cmd, ""));
        let rep = sandbox_run(&r, restricted);
        if restricted {
            assert_eq!(
                node(&rep, "agent")["reason"],
                format!(
                    "sandbox.write_allowed: [clone, scratch], from {}",
                    machine.display()
                )
            )
        }
        assert!(file.exists());
    }
}
fn config(h: &str, policy: &str) -> Repo {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}ponytail: false\nharness: {h}\n{policy}"),
    );
    record(&mut r);
    if h == "hermes" {
        let p = r.tmp.join("call.json");
        r.set("FAKE_ACP_CALL", &p);
        r.set(
            "FAKE_ACP_REQUEST",
            permission("edit", json!([{"path":p}]), json!({})),
        );
    }
    r
}
fn invoke(r: &Repo, flags: &[&str]) -> V {
    r.follow(&[flags, &[&r.issue(ISSUE)]].concat(), 0);
    call(r, "")
}
#[test]
fn test_harness_args_come_from_config() {
    for (h, policy, yes, no) in [
        (
            "pi",
            "args: [--no-extensions]",
            vec!["--mode", "rpc", "--no-extensions"],
            vec!["--no-context-files", "--no-skills", "--no-prompt-templates"],
        ),
        (
            "claude",
            "args: [--tools, Read, --allowedTools, Read], env: [ATM_HARNESS_ENV=policy]",
            vec!["stream-json", "--tools", "Read", "--allowedTools"],
            vec![
                "--strict-mcp-config",
                "Read,Edit,Write,Bash,Glob,Grep,Skill",
            ],
        ),
        (
            "codex",
            "args: [--sandbox, read-only]",
            vec!["--json", "--sandbox", "read-only"],
            vec!["workspace-write"],
        ),
        (
            "opencode",
            "args: [--agent, local]",
            vec!["run", "--format", "json", "--agent", "local"],
            vec!["--standalone", "--auto"],
        ),
        (
            "cursor",
            "args: [--force]",
            vec!["stream-json", "--force", "--workspace"],
            vec!["--trust"],
        ),
        (
            "antigravity",
            "args: [--sandbox]",
            vec!["--output-format", "stream-json", "--sandbox"],
            vec!["-p", "--dangerously-skip-permissions"],
        ),
        (
            "hermes",
            "args: [--verbose], env: [ATM_HARNESS_ENV=policy]",
            vec!["--verbose", "acp"],
            vec!["--ignore-rules"],
        ),
    ] {
        let mut yaml = format!("harnesses:\n  {h}: {{{policy}}}\n");
        if h == "hermes" {
            yaml += "  acp_permissions: allow_always\n";
            yaml += RESTRICT
        }
        let r = config(h, &yaml);
        let c = invoke(&r, &[]);
        args_have(&list(&c["args"]), &yes, &no);
        if h == "hermes" {
            assert_eq!(c["reply"], reply("aa"))
        }
        if h == "hermes" || h == "claude" {
            args_have(
                &list(&c["env"]),
                &["ATM_HARNESS_ENV=policy"],
                &["CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1"],
            )
        }
    }
    let mut r = config(
        "claude",
        "harnesses: {claude: {env: [ATM_HARNESS_ENV=policy]}}\n",
    );
    let defaults = install::sandbox(&mut r);
    write(
        &defaults,
        format!("{ALLOW}harnesses: {{claude: {{args: [--tools, Read]}}}}\n"),
    );
    let c = invoke(
        &r,
        &["--harness-arg", "--extra", "--env", "ATM_HARNESS_ENV=run"],
    );
    let args = list(&c["args"]);
    contains(&args.join(" "), "--tools Read ");
    args_have(&args, &["--extra"], &["--strict-mcp-config"]);
    args_have(
        &list(&c["env"]),
        &["ATM_HARNESS_ENV=run"],
        &[
            "ATM_HARNESS_ENV=policy",
            "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1",
        ],
    );
    r.set("FAKE_AGENT_WORK", HELLO_WORK);
    doctor(&r, true);
    let c = call(&r, "");
    contains(&list(&c["args"]).join(" "), "--tools Read ");
    assert!(list(&c["env"]).contains(&"ATM_HARNESS_ENV=policy"));
    write(
        defaults.with_file_name("harness-defaults.yaml"),
        "harnesses: {pi: {args: invalid}}\n",
    );
    contains(
        &stderr(&r.run(&["run", "--follow", &r.issue(ISSUE)], 2)),
        "harness-defaults.yaml",
    );
    let r = config("pi", "harnesses: {pi: {args: [--no-skills]}}\n");
    args_have(
        &list(&invoke(&r, &["--set", "harnesses.pi.args=[]"])["args"]),
        &[],
        &["--no-skills", "--no-context-files"],
    );
    let r = Repo::new(
        "local",
        &format!("{ATM_YAML}harnesses: {{acp_permissions: sometimes}}\n"),
    );
    contains(
        &stderr(&r.run(&["run", "--follow", &r.issue(ISSUE)], 2)),
        r#"harnesses.acp_permissions "sometimes""#,
    );
    let mut r = config("codex", "harnesses: {codex: {args: [-s=read-only]}}\n");
    reports(&mut r, "not json", VALID);
    r.set(
        "FAKE_AGENT_STREAM",
        "{\"type\":\"thread.started\",\"thread_id\":\"sess-1\"}\n",
    );
    args_have(
        &list(&invoke(&r, &[])["args"]),
        &["resume", r#"sandbox_mode="read-only""#],
        &["-s=read-only", r#"sandbox_mode="workspace-write""#],
    )
}
#[test]
fn test_run_open_code2_compatibility() {
    let model = "local/qwen3.8-27b";
    let low = "local/qwen3.8-27b#low";
    let none = "local/qwen3.8-27b#none";
    for (m, e, selected) in [
        ("", "", ""),
        (model, "", model),
        (model, "none", none),
        (low, "", low),
        (low, "none", none),
    ] {
        let mut r = Repo::new(
            "local",
            &ATM_YAML.replace("delivery: \"\"", "delivery: 'true'"),
        );
        r.script("opencode", include_str!("opencode2.sh"));
        let calls = r.tmp.join("calls");
        r.set("ATM_OC2_ROOT", r.top.clone());
        r.set("ATM_OC2_MODEL", selected);
        r.set("ATM_OC2_CALLS", &calls);
        let evs = r.follow(
            &[
                "--harness",
                "opencode",
                "--model",
                m,
                "--effort",
                e,
                "--harness-arg",
                "--agent",
                "--harness-arg",
                "local",
                &r.issue(ISSUE),
            ],
            0,
        );
        assert!(has(
            &evs,
            json!({"step":"agent","thinking":"Checking the clone."})
        ));
        assert!(has(
            &evs,
            json!({"step":"agent","tool":"bash","result":"passed","detail":"sh a_test.sh"})
        ));
        let ev = evs
            .iter()
            .find(|v| v["step"] == "agent" && v["state"] == "passed" && v["check"].is_null())
            .unwrap();
        assert_eq!(ev["report"]["test_file"], "a_test.sh");
        assert_eq!(ev["report"]["summary"], "OpenCode 2 worker finished.");
        assert_eq!(r.last()["outcome"], "passed");
        let rep = r.report(s(&r.last()["run"]));
        let clone = s(&node(&rep, "clone")["clone"]);
        for step in ["agent", "checks", "ponytail", "delivery"] {
            assert_eq!(node(&rep, step)["result"], "passed")
        }
        assert_eq!(read(calls), format!("{clone}\n{clone}\n"));
        let log = log_lines(s(&ev["log"]));
        assert_eq!(log.len(), 5);
        assert_eq!(log[4]["type"], "step_finish");
    }
}
