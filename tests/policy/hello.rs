use super::*;
const HELLO: &str = r###"#!/bin/sh
{ pwd; echo "$@"; } > "$FAKE_HELLO_CALL"
case "$FAKE_HELLO" in
no-auth)
	ATM_FAKE_HELLO_HANG=1 ATM_FAKE_HELLO_TICKS=6 "$ATM_FAKE_TEST_BINARY" --exact hello::test_fake_hello_claude_hang >/dev/null
	echo 'no auth' >&2; exit 2 ;;
hang) ATM_FAKE_HELLO_HANG=1 exec "$ATM_FAKE_TEST_BINARY" --exact hello::test_fake_hello_claude_hang ;;
esac
if (exec </dev/tty) 2>/dev/null; then echo 'has a terminal'; exit 3; fi
grep -q 'Reply with the single word OK and nothing else.' || exit 4
echo '{"type": "result", "result": "OK"}'
"###;
const CODEX: &str = r###"#!/bin/sh
if [ "$(git rev-parse --is-inside-work-tree 2>/dev/null)" != true ]; then
	 echo 'not a git repository' >&2
	 exit 2
fi
printf '%s\n' "$PWD" > "$FAKE_HELLO_CALL"
final=
while [ "$#" -gt 0 ]; do
	if [ "$1" = "-o" ]; then
		shift
		final=$1
	fi
	shift
done
printf 'OK\n' > "$final"
echo '{"type":"thread.started"}'
"###;
const OTHER: &str = r###"#!/bin/sh
if [ "$(git rev-parse --is-inside-work-tree 2>/dev/null)" != true ]; then
	echo 'not a git repository' >&2
	exit 2
fi
printf '%s\n' "$PWD" > "$FAKE_HELLO_CALL"
case "${0##*/}" in
claude) echo '{"type":"result","result":"OK"}' ;;
opencode) echo '{"type":"text","part":{"text":"OK"}}' ;;
pi) echo '{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"OK"}]}}' ;;
esac
"###;

fn hello(h: &str, mode: &str, script: &str) -> (Repo, PathBuf) {
    let mut r = Repo::new(ORIGIN, "");
    let file = r.tmp.join("call");
    r.script(h, script);
    r.set("FAKE_HELLO", mode);
    r.set("FAKE_HELLO_CALL", &file);
    r.set("ATM_FAKE_TEST_BINARY", std::env::current_exe().unwrap());
    write(
        r.top.join(".atm.yaml"),
        format!(
            "harness: {h}\nmodel: m1\ninstall: ''\ntest: ''\ntypecheck: ''\nlint: ''\ntest_file: ''\ntest_patterns: []\ndocs_patterns: []\ndelivery: ''\n"
        ),
    );
    write(r.top.join(".git/info/exclude"), ".atm/\n");
    (r, file)
}
fn last(out: &Output) -> String {
    stdout(out).trim().lines().last().unwrap().to_owned()
}
fn success(r: &Repo, h: &str) {
    let out = r.run(&["doctor", "--agent"], 0);
    assert!(
        last(&out).starts_with(&format!("ok agent: {h} m1 answered in ")),
        "{out:?}"
    );
}
#[test]
fn test_fake_hello_claude_hang() {
    if std::env::var_os("ATM_FAKE_HELLO_HANG").is_none() {
        let r = Repo::atm();
        let start = Instant::now();
        output(
            r.command(std::env::current_exe().unwrap())
                .args(["--exact", "hello::test_fake_hello_claude_hang"])
                .env("ATM_FAKE_HELLO_HANG", "1")
                .env("ATM_FAKE_HELLO_TICKS", "2"),
            0,
        );
        assert!(start.elapsed() >= Duration::from_millis(500));
        return;
    }
    let owner = std::env::var("ATM_FAKE_OWNER_PID")
        .unwrap()
        .parse()
        .unwrap();
    let ticks = std::env::var("ATM_FAKE_HELLO_TICKS")
        .unwrap_or_default()
        .parse::<u64>()
        .unwrap_or_default();
    let dir = std::env::current_dir();
    for tick in 1.. {
        sleep(Duration::from_millis(250));
        if tick == ticks || !alive(owner) || !dir.as_ref().is_ok_and(|p| p.exists()) {
            return;
        }
    }
}
#[test]
fn test_doctor_without_agent_makes_no_call_and_says_how() {
    let (r, file) = hello("claude", "ok", HELLO);
    assert_eq!(
        last(&r.run(&["doctor"], 0)),
        "run atm doctor --agent to say hello to claude"
    );
    assert!(!file.exists());
}
#[test]
fn test_doctor_agent_reports_unknown_harness_without_starting_it() {
    let (r, file) = hello("claude", "ok", HELLO);
    write(
        r.top.join(".atm.yaml"),
        "harness: unknown\ninstall: ''\ntest: ''\ntypecheck: ''\nlint: ''\ntest_file: ''\ntest_patterns: []\ndocs_patterns: []\ndelivery: ''\n",
    );
    assert!(
        last(&r.run(&["doctor", "--agent"], 2))
            .starts_with("FAIL agent: unknown: harness \"unknown\" unknown")
    );
    assert!(!file.exists());
}
#[test]
fn test_doctor_agent_codex_uses_temporary_git_repository() {
    let (r, file) = hello("codex", "ok", CODEX);
    success(&r, "codex");
    assert!(!Path::new(read(file).trim()).exists());
}
#[test]
fn test_doctor_agent_other_harnesses_use_temporary_git_repository() {
    for h in ["claude", "opencode", "pi"] {
        let (r, file) = hello(h, "ok", OTHER);
        success(&r, h);
        assert!(!Path::new(read(file).trim()).exists(), "{h}");
    }
}
#[test]
fn test_doctor_agent_says_hello_the_way_a_run_does() {
    for (mode, want) in [
        ("ok", "ok agent: claude m1 answered in "),
        ("no-auth", "FAIL agent: claude: exit code 2"),
        ("hang", "FAIL agent: claude: timed out"),
    ] {
        let (r, file) = hello("claude", mode, HELLO);
        let config = r.top.join(".atm.yaml");
        let base = read(&config);
        for limit in [1, 2, 4, 8, 16, 32, 64] {
            if mode == "hang" {
                write(&config, format!("{base}limits:\n  hello_limit: {limit}s\n"))
            }
            let got = last(&r.run(&["doctor", "--agent"], if mode == "ok" { 0 } else { 2 }));
            assert!(got.starts_with(want), "{mode} {got}");
            if mode == "no-auth" {
                assert!(got.contains("no auth"))
            }
            let b = fs::read_to_string(&file).unwrap_or_default();
            if mode != "hang" || (b.matches('\n').count() >= 2 && b.ends_with('\n')) {
                break;
            }
        }
        let call = read(file);
        let (cwd, args) = call.split_once('\n').unwrap();
        assert!(
            args.contains("-p --output-format stream-json") && args.contains("--model m1"),
            "{args}"
        );
        assert!(!Path::new(cwd).exists() && !Path::new(cwd).starts_with(&r.top));
        assert_eq!(
            stdout(&output(r.command("git").args(["status", "--porcelain"]), 0)),
            "?? .atm.yaml\n"
        );
    }
}
#[test]
fn test_doctor_agent_gets_no_terminal() {
    let (r, _) = hello("claude", "ok", HELLO);
    let mut p = pty::Pty::spawn(r.cmd(&["doctor", "--agent"]), 120, 40);
    p.until("ok agent: claude m1 answered in ");
    p.exit(0);
}
#[test]
fn test_doctor_agent_says_hello_with_installed_system_prompt() {
    let (r, file) = hello("claude", "ok", HELLO);
    write(texts(&r.bin).join("SYSTEM.md"), "INSTALLED SYSTEM MARKER\n");
    success(&r, "claude");
    assert!(read(file).contains("--append-system-prompt INSTALLED SYSTEM MARKER"));
}
fn on_hold(kill_owner: bool) {
    let (r, file) = hello("claude", "hang", HELLO);
    let mut owner = r
        .command("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut claude = r
        .command("claude")
        .env("ATM_FAKE_OWNER_PID", owner.id().to_string())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let t = Duration::from_secs(10);
    within(t, "fake claude started", || file.exists());
    let mut wait_for_exit = || {
        within(t, "fake claude exit", || {
            claude.try_wait().unwrap().is_some()
        });
        claude.wait().unwrap()
    };
    if kill_owner {
        owner.kill().unwrap();
        owner.wait().unwrap();
        assert!(wait_for_exit().success() && r.top.exists());
    } else {
        fs::remove_dir_all(&r.top).unwrap();
        wait_for_exit();
        owner.kill().unwrap();
        owner.wait().unwrap();
    }
}
#[test]
fn test_fake_hello_claude_exits_when_directory_removed() {
    on_hold(false)
}
#[test]
fn test_held_fake_hello_claude_exits_when_owner_dies() {
    on_hold(true)
}
