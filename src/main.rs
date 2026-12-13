include!("app.rs");
mod server;
fn main() {
    if let Err((code, msg)) = cli::execute(env::args().skip(1).collect()) {
        if !msg.is_empty() {
            // Concurrent launchers may share serve.log with the winning server.
            use std::io::Write;
            let _ = std::io::stderr().write_all(format!("atm: {msg}\n").as_bytes());
        }
        std::process::exit(code)
    }
}
#[test]
fn test_human() {
    for (ms, want) in [
        (0, "0.0 s"),
        (900, "0.9 s"),
        (59999, "59.9 s"),
        (60000, "1 min 00 s"),
        (268000, "4 min 28 s"),
        (3779000, "1 h 02 min"),
    ] {
        assert_eq!(human(Duration::from_millis(ms)), want);
    }
}
