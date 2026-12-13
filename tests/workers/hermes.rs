use super::*;
pub(super) fn permission(kind: &str, locations: V, raw: V) -> String {
    json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"p1","kind":kind,"title":"write","locations":locations,"rawInput":raw},"options":[
        {"optionId":"aa","name":"Always","kind":"allow_always"},{"optionId":"ao","name":"Once","kind":"allow_once"},
        {"optionId":"ra","name":"Never","kind":"reject_always"},{"optionId":"ro","name":"No","kind":"reject_once"}]}}).to_string()
}
pub(super) fn reply(option: &str) -> V {
    json!({"jsonrpc":"2.0","id":7,"result":{"outcome":{"outcome":"selected","optionId":option}}})
}
fn hermes(key: &str, value: &str, ok: bool) -> (Repo, Vec<V>) {
    let mut r = Repo::new(ORIGIN, &format!("{ATM_YAML}{RESTRICT}"));
    r.set("FAKE_ACP_CALL", r.tmp.join("call.json"));
    r.set(key, value);
    let evs = run(&r, &["--harness", "hermes"], ok);
    (r, evs)
}
#[test]
fn test_hermes_speaks_acp_itself_without_a_terminal() {
    let (r, evs) = hermes("FAKE_ACP_STREAM", include_str!("hermes.jsonl"), true);
    assert_eq!(agent(&r, &evs)["state"], "passed");
    let lines = evs
        .iter()
        .filter(|e| e["step"] == "agent")
        .filter_map(|e| {
            if let Some(v) = e["thinking"].as_str() {
                Some(format!("∴ {v}"))
            } else if let Some(v) = e["says"].as_str() {
                Some(format!("✎ {v}"))
            } else {
                e["id"].as_str().map(|id| {
                    format!(
                        "tool {id} {} {} {}",
                        s(&e["tool"]),
                        s(&e["detail"]),
                        s(&e["result"])
                    )
                })
            }
        })
        .collect::<Vec<_>>();
    assert!(
        lines.starts_with(
            &[
                "∴ **Executing shell command to create file**",
                "tool tc-1 execute terminal: cat nope.txt + 1 command running",
                "tool tc-1   passed",
                "∴ **Verifying file reading function**",
                "tool tc-2 read read_file: hola.txt running",
                "✎ DONE",
                "✎ Done."
            ]
            .map(String::from)
        ),
        "{lines:?}"
    );
    let c = call(&r, "");
    assert_eq!(c["args"], json!(["--ignore-rules", "acp"]));
    assert_eq!(c["tty"], false);
    let init = &c["initialize"];
    assert_eq!(init["protocolVersion"], 1);
    let caps = &init["clientCapabilities"];
    assert!(caps.is_object() && caps["fs"].is_null() && caps["terminal"].is_null());
    let sess = &c["session/new"];
    assert_eq!(sess["cwd"], evs[3]["clone"]);
    assert_eq!(sess["mcpServers"], json!([]));
    let p = &c["session/prompt"];
    assert_eq!(p["sessionId"], "s1");
    assert_eq!(a(&p["prompt"]).len(), 1);
    assert_eq!(p["prompt"][0]["type"], "text");
    let text = s(&p["prompt"][0]["text"]);
    contains(text, &read(r.dir("t").join("brief.md")));
    assert!(!text.contains("name: ponytail\n"));
}
#[test]
fn test_hermes_permission_is_once_and_only_inside_the_clone() {
    for (locations, raw, opt) in [
        (
            json!([{"path":"<clone>/a.txt"}]),
            json!({"path":"<clone>/a.txt"}),
            "ao",
        ),
        (json!([{"path":"/etc/hosts"}]), json!({}), "ro"),
        (json!([]), json!({"file_path":"/etc/hosts"}), "ro"),
    ] {
        let (r, evs) = hermes(
            "FAKE_ACP_REQUEST",
            &permission("edit", locations, raw),
            true,
        );
        assert_eq!(call(&r, "")["reply"], reply(opt));
        let log = s(&agent(&r, &evs)["log"]);
        log_lines(log);
        contains(&read(log), &format!(r#""optionId":"{opt}""#));
    }
}
#[test]
fn test_hermes_step_ends_with_its_prompts_reply() {
    for (key, value, why) in [
        ("FAKE_ACP_STOP", "max_tokens", "max_tokens"),
        ("FAKE_ACP_STOP", "refusal", "refusal"),
        ("FAKE_ACP_STOP", "cancelled", "cancelled"),
        ("FAKE_ACP_FAIL", "initialize:bad protocol", "bad protocol"),
        (
            "FAKE_ACP_FAIL",
            "session/new:no sessions here",
            "no sessions here",
        ),
        (
            "FAKE_ACP_FAIL",
            "session/prompt:rate limited",
            "rate limited",
        ),
    ] {
        let (r, evs) = hermes(key, value, false);
        assert_failure(&r, &evs, why)
    }
}
#[test]
fn test_hermes_gets_method_not_found_for_what_atm_did_not_offer() {
    let (r, _) = hermes(
        "FAKE_ACP_REQUEST",
        r#"{"jsonrpc":"2.0","id":"r1","method":"fs/read_text_file","params":{"sessionId":"s1","path":"<clone>/a.txt"}}"#,
        true,
    );
    let reply = &call(&r, "")["reply"];
    assert_eq!(reply["id"], "r1");
    assert_eq!(reply["error"]["code"], -32601);
    assert_eq!(reply["error"]["message"], "method not found");
}
#[test]
fn test_hermes_ignores_inherited_model_and_effort() {
    let machine = "model: machine-model\neffort: high\n";
    let project = "model: project-model\neffort: low\n";
    for (m, p) in [(machine, ""), ("", project), (machine, project)] {
        let mut r = Repo::new(
            "local",
            &format!("{ATM_YAML}harness: codex\nponytail: false\n{p}"),
        );
        write(
            r.home.join(".config/atm/config.yaml"),
            format!("harness: claude\n{m}"),
        );
        r.set("FAKE_ACP_CALL", r.tmp.join("call.json"));
        r.follow(&["--harness", "hermes", &r.issue(ISSUE)], 0);
        let agent = &r.report("issue-1")["agent"];
        assert_eq!(agent["harness"], "hermes");
        assert_eq!(agent["model"], "");
        assert_eq!(agent["effort"], "");
        assert_eq!(call(&r, "")["args"], json!(["--ignore-rules", "acp"]));
    }
}
#[test]
fn test_hermes_takes_no_model_or_effort() {
    for (flag, val) in [
        ("--effort", "high"),
        ("--model", "m"),
        ("--effort", ""),
        ("--model", ""),
    ] {
        let r = Repo::new(
            "local",
            &format!("{ATM_YAML}model: project-model\neffort: low\n"),
        );
        let out = r.run(
            &[
                "run",
                "--follow",
                "--harness",
                "hermes",
                flag,
                val,
                &r.issue(ISSUE),
            ],
            2,
        );
        contains(&stderr(&out), "atm: preflight: config: ");
        contains(
            &stderr(&out),
            "hermes takes model and effort from its own config; unset them in .atm.yaml",
        );
        assert!(!r.top.join(".atm").exists());
        assert!(!stdout(&out).contains(r#""step":"clone""#));
        no_clones(&r)
    }
}
#[test]
fn test_hermes_write_in_raw_input_reaches_outside() {
    let event = parse(s(&parse(
        include_str!("cursor.jsonl").lines().nth(1).unwrap(),
    )["stream"]));
    let cmd = s(&event["tool_call"]["shellToolCall"]["args"]["command"])
        .lines()
        .last()
        .unwrap();
    let stream = line(
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"kind":"execute","title":"terminal","toolCallId":"f1","rawInput":{"command":cmd},"sessionUpdate":"tool_call"}}}),
    );
    let (r, evs) = hermes("FAKE_ACP_STREAM", &stream, false);
    assert_failure(&r, &evs, "the agent reached outside its clone: execute");
}
#[test]
fn test_hermes_death_keeps_its_cause_and_touches_no_other_run() {
    let owner = Repo::atm();
    let mut other = owner
        .command("hermes")
        .env("FAKE_ACP", "silent")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (r, evs) = hermes("FAKE_ACP", "die", false);
    let end = agent(&r, &evs);
    let log = s(&end["log"]);
    assert_eq!(end["error"], format!("exit code 3; log: {log}"));
    let rep = r.report("t");
    let n = node(&rep, "agent");
    assert_eq!(n["exit"], "exit code 3");
    contains(s(&n["tail"]), "boom");
    contains(&read(log.replace(".jsonl", ".stderr.txt")), "hermes stderr");
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
}
