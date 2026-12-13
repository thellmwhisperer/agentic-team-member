//! The prose a screen receives before and after the final report.
use super::*;

fn call(harness: &str) -> Call<'_> {
    Call {
        cfg: &Value::Null,
        harness,
        clone: Path::new(""),
        scratch: PathBuf::new(),
        name: "",
        log: PathBuf::new(),
        final_path: PathBuf::new(),
        prompt: String::new(),
        skill: String::new(),
        env: BTreeMap::new(),
        rule: None,
    }
}
fn says(h: &str, text: &str) -> Value {
    match h {
        "claude" => {
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":text}]}})
        }
        "codex" => {
            json!({"type":"item.completed","item":{"id":"m","type":"agent_message","text":text}})
        }
        "opencode" => json!({"type":"text","part":{"text":text}}),
        "pi" => {
            json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":text}]}})
        }
        _ => unreachable!(),
    }
}
fn use_tool(h: &str) -> Value {
    match h {
        "claude" => {
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"go test ./..."}}]}})
        }
        "codex" => {
            json!({"type":"item.completed","item":{"id":"t1","type":"command_execution","command":"go test ./...","exit_code":0}})
        }
        "opencode" => {
            json!({"type":"tool_use","part":{"callID":"t1","tool":"bash","state":{"status":"completed","input":{"command":"go test ./..."}}}})
        }
        "pi" => {
            json!({"type":"tool_execution_start","toolCallId":"t1","toolName":"bash","args":{"command":"go test ./..."}})
        }
        _ => unreachable!(),
    }
}
fn collect(got: &mut Vec<String>) -> impl FnMut(Value) + '_ {
    |ev| {
        if let Some(s) = ev["says"].as_str() {
            got.push(s.to_owned())
        }
    }
}
#[test]
fn test_only_the_agent_message_is_shown_in_a_combined_stream() {
    let report = r#"{"test_file":"a_test.go","summary":"done"}"#;
    for h in ["claude", "codex", "opencode", "pi"] {
        let first = if h == "pi" { "message_end" } else { "user" };
        let mut events = vec![
            json!({"type":first,"message":{"role":"user","content":[{"type":"text","text":"Base directory for this skill: /x"}]}}),
            says(h, "I'll run the tests."),
        ];
        if h == "codex" {
            events.push(json!({"type":"item.started","item":{"id":"t1","type":"command_execution","command":"go test ./...","status":"in_progress"}}));
        }
        events.push(use_tool(h));
        if h == "claude" {
            events.push(json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}));
        }
        if h == "pi" {
            events.push(json!({"type":"tool_execution_end","toolCallId":"t1","toolName":"bash","result":{"isError":false}}));
            events.push(json!({"type":"message_end","message":{"role":"toolResult","content":[{"type":"text","text":"ok"}]}}));
        }
        events.push(says(h, report));
        if h == "claude" {
            events.push(json!({"type":"result","result":report}));
        }
        let call = call(h);
        let mut stream = Stream::default();
        let mut said = vec![];
        for e in events {
            stream.observe(&call, &e, &mut collect(&mut said));
        }
        if h == "codex" {
            stream.final_text = report.into();
        }
        stream.finish(&call, &mut collect(&mut said));
        assert_eq!(said, ["I'll run the tests."], "{h}");
    }
}
#[test]
fn test_intermediate_json_messages_remain_whole_for_every_harness() {
    let message = r#"Config is {"name":"x"}; next I'll test it"#;
    for h in ["claude", "codex", "opencode", "pi"] {
        let c = call(h);
        let mut stream = Stream::default();
        let mut said = vec![];
        for e in [says(h, message), use_tool(h)] {
            stream.observe(&c, &e, &mut collect(&mut said));
        }
        assert_eq!(said, [message], "{h}");
    }
}
#[test]
fn test_claude_final_report_split_across_text_blocks() {
    let c = call("claude");
    let mut stream = Stream::default();
    let mut said = vec![];
    let report = r#"{"test_file":"a_test.go"}"#;
    let message = json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"All green."},{"type":"text","text":report}]}});
    let parsed = serde_json::from_str(&message.to_string()).unwrap();
    stream.observe(&c, &parsed, &mut collect(&mut said));
    assert_eq!(said, ["All green."]);
    stream.observe(
        &c,
        &json!({"type":"result","result":format!("All green.\n{report}")}),
        &mut collect(&mut said),
    );
    stream.finish(&c, &mut collect(&mut said));
    assert_eq!(said, ["All green."]);
}
#[test]
fn test_run_relativizes_native_and_slash_clone_paths() {
    let root = Path::new("repo").join(".atm/clones/run");
    let clone = root.to_str().unwrap();
    for (root, sep) in [
        (clone.to_owned(), std::path::MAIN_SEPARATOR),
        (clone.replace('\\', "/"), '/'),
    ] {
        assert_eq!(
            relative(&format!("{root}{sep}a{sep}b.go"), clone),
            format!("a{sep}b.go")
        );
        let outside = format!("{root}-backup");
        assert_eq!(relative(&outside, clone), outside);
    }
}
