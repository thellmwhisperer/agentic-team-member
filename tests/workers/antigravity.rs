use super::*;
const REPORT: &str =
    r#"{"changed_files":["a.txt"],"commands_run":[],"summary":"s","test_file":"a_test.sh"}"#;
fn agy(extra: &str) -> Repo {
    let mut r = Repo::new("local", &format!("{ATM_YAML}harness: antigravity\n{extra}"));
    record(&mut r);
    r
}
#[test]
fn test_antigravity_runs_agy_in_print_mode() {
    let mut r = agy(&format!("model: gemini-4-pro\n{RESTRICT}"));
    r.set("FAKE_AGENT_STREAM", read(fixture("antigravity.jsonl")));
    r.set("FAKE_WORKER_TMPDIR", "1");
    let (a, b) = REPORT.split_at(REPORT.len() / 2);
    let mut stream = String::new();
    for (delta, state) in [("Hecho.\n", "ACTIVE"), (a, "ACTIVE"), (b, "DONE")] {
        stream += &ordered_line(
            json!({"event":"step_update","step_update":{"step_index":10,"state":state,"step_type":"agent_response","text_delta":delta}}),
        )
    }
    stream += &ordered_line(
        json!({"event":"step_update","step_update":{"step_index":11,"state":"DONE","step_type":"checkpoint"}}),
    );
    r.set("FAKE_AGENT_FINAL_STREAM", stream);
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "{FIX_WORK}; mkdir -p .atm; printf '%s\n' 'Hecho.\n{REPORT}' > .atm/fake-report.json"
        ),
    );
    let evs = r.follow(&["--effort", "xhigh", &r.issue(ISSUE)], 0);
    let c = call(&r, "");
    let brief = read(r.dir("issue-1").join("brief.md"));
    let want = json!([
        format!("--print={brief}"),
        "--output-format",
        "stream-json",
        "--dangerously-skip-permissions",
        "--model",
        "gemini-4-pro",
        "--effort",
        "xhigh"
    ]);
    assert_eq!(c["args"], want);
    assert_eq!(c["stdin"], "");
    let review = call(&r, ".ponytail");
    let args = list(&review["args"]);
    assert_eq!(args[1..], list(&want)[1..]);
    assert_eq!(review["stdin"], "");
    let skill = read(installed(&r, "skills/ponytail-review/SKILL.md"));
    assert!(
        args[0].starts_with("--print=")
            && args[0].ends_with(&format!("## SKILL `ponytail-review`\n{skill}"))
    );
    for ev in [
        json!({"step":"agent","says":"Reading the issue."}),
        json!({"step":"agent","says":"Hecho."}),
        json!({"step":"agent","tool":"run_command","detail":"sh a_test.sh","result":"running"}),
        json!({"step":"agent","id":"2","result":"passed","summary":"ok"}),
        json!({"step":"agent","id":"3","tool":"view_file","detail":"/outside/missing","result":"failed","summary":"missing file"}),
        json!({"step":"agent","id":"7","tool":"write_file","detail":"a.txt","result":"passed"}),
        json!({"step":"agent","id":"8","tool":"edit_file","detail":"a.txt","result":"passed"}),
        json!({"step":"agent","id":"9","tool":"read_file","detail":"/outside/read","result":"running"}),
        json!({"step":"agent","id":"9","tool":"read_file","detail":"/outside/read","result":"passed","summary":"read content"}),
        json!({"step":"agent","state":"passed","agent_model":"gemini-4-pro"}),
    ] {
        assert!(has(&evs, ev.clone()), "missing {ev}")
    }
    assert!(
        !evs.iter()
            .any(|e| e["says"].as_str().is_some_and(|s| s.contains("test_file")))
    );
}
#[test]
fn test_antigravity_returns_rejected_report_in_print_mode() {
    let mut r = agy("ponytail: false\n");
    reports(&mut r, "not json", VALID);
    let prompt = "Return JSON only.\nKeep '$HOME', \"quotes\", and --flags literal.\n";
    let file = r.tmp.join("rejection.md");
    write(&file, prompt);
    r.follow(&["--rejection-message", path(&file), &r.issue(ISSUE)], 0);
    let retry = call(&r, "");
    assert_eq!(
        retry["args"],
        json!([
            format!("--print=not json\n{prompt}"),
            "--output-format",
            "stream-json",
            "--dangerously-skip-permissions"
        ])
    );
    assert_eq!(retry["stdin"], "");
    assert_eq!(workers(&r), 2)
}
#[test]
fn test_antigravity_rejects_missing_print_prompt() {
    let r = agy("harnesses: {antigravity: {args: [--print=]}}\n");
    contains(
        &doctor(&r, false),
        "FAIL agent: antigravity: exit code 2: agy requires --print=<prompt>",
    );
}
#[test]
fn test_antigravity_write_outside_its_clone_fails_the_agent_step() {
    for tool in [
        "run_command",
        "write_file",
        "edit_file",
        "write_to_file",
        "replace_file_content",
        "multi_replace_file_content",
    ] {
        for state in ["ACTIVE", "DONE"] {
            let mut r = agy(&format!("ponytail: false\n{RESTRICT}"));
            let file = r.tmp.join("worker-output");
            let cmd = format!("printf outside > {file:?}");
            r.set("FAKE_AGENT_WORK", format!("{cmd} && {FIX_WORK}"));
            let params = match tool {
                "run_command" => json!({"CommandLine":cmd}),
                "write_file" => json!({"Path":file,"Content":"outside","Overwrite":true}),
                "edit_file" => json!({"Path":file,"Target":"before","Replacement":"outside"}),
                "replace_file_content" => {
                    json!({"TargetFile":file,"TargetContent":"before","ReplacementContent":"outside","StartLine":1,"EndLine":1})
                }
                "multi_replace_file_content" => {
                    json!({"TargetFile":file,"ReplacementChunks":[{"TargetContent":"before","ReplacementContent":"outside","StartLine":1,"EndLine":1}]})
                }
                _ => json!({"TargetFile":file,"CodeContent":"outside","Overwrite":true}),
            };
            r.set("FAKE_AGENT_STREAM",ordered_line(json!({"event":"step_update","step_update":{"step_index":2,"step_type":"tool","state":state,"tool_name":tool,"tool_info":{"name":tool,"parameters":params}}})));
            let rep = policy::sandbox_run(&r, true);
            contains(s(&rep["reason"]), &format!("{OUTSIDE}: {tool} "));
            assert_eq!(read(file), "outside");
        }
    }
}
#[test]
fn test_antigravity_rejects_failed_results() {
    let mut r = agy("ponytail: false\n");
    let event = ordered_line(
        json!({"event":"result","result":{"status":"ERROR","response":format!("OK\n{REPORT}"),"error":"quota exhausted"}}),
    );
    r.set(
        "REJECTION_SCRIPT",
        r.script(
            "failed.sh",
            &format!("cat > /dev/null\ncat <<'EVENTS'\n{event}EVENTS\n"),
        ),
    );
    contains(
        &doctor(&r, false),
        "FAIL agent: antigravity: quota exhausted",
    );
    r.follow(&[&r.issue(ISSUE)], 1);
    let rep = r.report("issue-1");
    assert_eq!(rep["failed_node"], "agent");
    contains(s(&rep["reason"]), "antigravity: quota exhausted");
}
#[test]
fn test_doctor_says_hello_to_antigravity() {
    let mut r = agy("model: m1\n");
    r.set("FAKE_AGENT_WORK", HELLO_WORK);
    let output = doctor(&r, true);
    assert!(output.lines().any(|l| l.starts_with("ok agy: ")));
    assert!(
        output
            .lines()
            .last()
            .unwrap()
            .starts_with("ok agent: antigravity m1 answered in ")
    );
    let c = call(&r, "");
    assert_eq!(
        c["args"],
        json!([
            "--print=Reply with the single word OK and nothing else.",
            "--output-format",
            "stream-json",
            "--dangerously-skip-permissions",
            "--model",
            "m1"
        ])
    );
    assert_eq!(c["stdin"], "");
}
#[test]
fn test_doctor_names_antigravity_among_the_harnesses() {
    let r = Repo::new("local", &format!("{ATM_YAML}harness: gemini\n"));
    assert!(doctor(&r,false).lines().any(|l|l==r#"FAIL agent: gemini: harness "gemini" unknown, want claude, codex, opencode, pi, cursor, antigravity or hermes"#))
}
