//! Exercise the same blocked subscription and cancellation path as the TUI.
use super::*;
use std::{
    sync::{Arc, mpsc},
    thread,
};

pub fn launch() -> Res {
    let root = root()?;
    let q = json!({"cmd":"attach","run":env::args().nth(2).unwrap()});
    let watch = Arc::new(server::Subscription::default());
    let screen = watch.clone();
    let (first, frames) = mpsc::sync_channel(1);
    let (end, result) = mpsc::channel();
    thread::spawn(move || {
        let status = watch.follow(&root, q, |frame| {
            if frame.get("run").is_none() {
                let _ = first.try_send(());
            }
        });
        let _ = end.send(status);
    });
    frames
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "run did not send its first frame")?;
    screen.leave();
    result
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| "Follow kept following after its screen left")?
        .expect_err("detached Follow returned without an error");
    Ok(())
}
