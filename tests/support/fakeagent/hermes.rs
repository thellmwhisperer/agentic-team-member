//! The ACP peer from acp_contract_unix_test.go. Reads until the client closes stdin.
use super::*;

fn next() -> V {
    let mut line = String::new();
    if io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
        process::exit(0)
    }
    serde_json::from_str(&line).unwrap()
}
pub fn run(args: &[String]) -> i32 {
    let mode = var("FAKE_ACP");
    eprintln!("hermes stderr");
    if mode == "die" {
        eprintln!("boom");
        return 3;
    }
    if mode != "silent" {
        conversation(args)
    }
    let _ = io::copy(&mut io::stdin(), &mut io::sink());
    0
}

fn conversation(args: &[String]) {
    let tty = fs::File::open("/dev/tty").is_ok();
    let vars = env::vars()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>();
    let mut call = json!({"args":args,"env":vars,"tty":tty});
    let mut dest = var("FAKE_ACP_CALL");
    let fail = var("FAKE_ACP_FAIL");
    let (fail, message) = fail.split_once(':').unwrap_or((&fail, ""));
    for result in [
        json!({"protocolVersion":1,"agentCapabilities":{}}),
        json!({"sessionId":"s1"}),
        json!({"stopReason":fallback(var("FAKE_ACP_STOP"),"end_turn")}),
    ] {
        let q = next();
        let method = q["method"].as_str().unwrap();
        if method == "session/prompt" {
            let prompt = q["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap_or_default();
            let (work, mut report) = if prompt.contains("`ponytail-review`") {
                dest.push_str(".ponytail");
                (
                    var("FAKE_PONYTAIL_WORK"),
                    r#"{"findings": [], "summary": "Lean already.""#,
                )
            } else {
                (
                    fallback(var("FAKE_AGENT_WORK"), WORK),
                    r#"{"test_file": "a_test.sh", "changed_files": ["a.txt"], "summary": "s", "commands_run": [], "follow_ups": []"#,
                )
            };
            if !Command::new("sh")
                .args(["-c", &work])
                .output()
                .is_ok_and(|o| o.status.success())
            {
                report = "no work"
            }
            raw(&var("FAKE_ACP_STREAM").replace("<clone>", &cwd()));
            let req = var("FAKE_ACP_REQUEST");
            if !req.is_empty() {
                println!("{}", req.replace("<clone>", &cwd()));
                call["reply"] = next();
            }
            emit(
                json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","messageId":"report","content":{"type":"text","text":format!("Done.\n{report}}}")}}}}),
            );
        }
        call[method] = q["params"].clone();
        if method == fail || method == "session/prompt" {
            let _ = save(&dest, &encoded(call.clone()));
        }
        if method == fail {
            emit(json!({"jsonrpc":"2.0","id":q["id"],"error":{"code":-32000,"message":message}}));
            return;
        }
        emit(json!({"jsonrpc":"2.0","id":q["id"],"result":result}));
    }
}
