use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::SeqCst},
    mpsc::{self, Receiver},
};

pub struct Rpc {
    pub message: String,
    steers: Receiver<String>,
    closed: Receiver<()>,
    compacted: Receiver<()>,
    compacting: Arc<AtomicBool>,
}

const END: &str = "{\"type\":\"agent_end\",\"messages\":[]}\n";

impl Rpc {
    pub fn prompt(line: &mut String) -> Self {
        let _ = io::stdin().read_line(line);
        let prompt: V = serde_json::from_str(line).unwrap_or_default();
        let message = prompt["message"].as_str().unwrap_or_default().to_owned();
        if var("FAKE_AGENT") == "pi-prompt-fail" {
            emit(
                json!({"type":"response","command":"prompt","success":false,"error":"No API key for fake"}),
            )
        } else {
            emit(json!({"type":"response","command":"prompt","success":true}))
        }
        let (send, steers) = mpsc::sync_channel(16);
        let (done, closed) = mpsc::channel();
        let (notify, compacted) = mpsc::sync_channel(1);
        let compacting = Arc::new(AtomicBool::new(false));
        let flag = compacting.clone();
        thread::spawn(move || {
            for line in io::stdin().lines().map_while(Result::ok) {
                let c: V = serde_json::from_str(&line).unwrap_or_default();
                let id = c["id"].as_str().unwrap_or_default();
                let msg = c["message"].as_str().unwrap_or_default();
                match c["type"].as_str() {
                    Some("steer") if msg == var("FAKE_PI_REFUSE") => emit(
                        json!({"id":id,"type":"response","command":"steer","success":false,"error":"steering is off"}),
                    ),
                    Some("steer") => {
                        emit(json!({"id":id,"type":"response","command":"steer","success":true}));
                        let _ = send.send(msg.into());
                    }
                    Some("get_state") => {
                        let busy = flag.swap(false, SeqCst);
                        emit(
                            json!({"id":id,"type":"response","command":"get_state","success":true,"data":{"sessionId":"pi-rpc-session","isStreaming":false,"isCompacting":busy}}),
                        );
                        if busy {
                            emit(
                                json!({"type":"auto_compaction_end","aborted":false,"willRetry":var("FAKE_AGENT")=="pi-overflow","result":{"summary":"the conversation so far","firstKeptEntryId":"e1","tokensBefore":200000}}),
                            );
                            let _ = notify.send(());
                        }
                    }
                    _ => (),
                }
            }
            let _ = done.send(());
        });
        Self {
            message,
            steers,
            closed,
            compacted,
            compacting,
        }
    }
    pub fn deliver(&self) {
        let answers: Vec<V> = serde_json::from_str(&var("FAKE_PI_ANSWERS")).unwrap_or_default();
        for i in 0..var("FAKE_PI_STEERS").parse::<usize>().unwrap_or(0) {
            let Ok(msg) = self.steers.recv() else {
                process::exit(0)
            };
            emit(
                json!({"type":"message_end","message":{"role":"user","content":[{"type":"text","text":msg}]}}),
            );
            if let Some(a) = answers.get(i) {
                emit(
                    json!({"type":"message_end","message":{"role":"assistant","stopReason":"toolUse","content":a}}),
                )
            }
        }
    }
    pub fn retry(&self) {
        match var("FAKE_AGENT").as_str() {
            "pi-overflow" => {
                self.compacting.store(true, SeqCst);
                emit(
                    json!({"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"prompt is too long"}}),
                );
                raw(&format!(
                    "{END}{{\"type\":\"auto_compaction_start\",\"reason\":\"overflow\"}}\n"
                ));
                let _ = self.compacted.recv();
                pause(100);
                if self.closed.try_recv().is_ok() {
                    process::exit(0)
                }
            }
            "pi-retry" => {
                emit(
                    json!({"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"The model is currently at capacity"}}),
                );
                raw(&format!(
                    "{END}{{\"type\":\"auto_retry_start\",\"attempt\":1,\"maxAttempts\":3,\"delayMs\":0}}\n"
                ));
            }
            _ => return,
        }
        emit(json!({"type":"agent_start"}))
    }
    pub fn end(self, worker: bool) {
        match var("FAKE_AGENT").as_str() {
            "pi-retry" => raw(&format!(
                "{END}{{\"type\":\"auto_retry_end\",\"success\":true,\"attempt\":1}}\n"
            )),
            "pi-compact" => {
                self.compacting.store(true, SeqCst);
                raw(&format!(
                    "{END}{{\"type\":\"auto_compaction_start\",\"reason\":\"threshold\"}}\n"
                ));
            }
            "pi-prompt-fail" => (),
            _ => raw(END),
        }
        let _ = self.closed.recv();
        let dir = var("FAKE_PI_LINGER");
        if worker && !dir.is_empty() {
            let _ = save(Path::new(&dir).join("ready"), "");
            let _ = fs::read(Path::new(&dir).join("go"));
        }
    }
}
