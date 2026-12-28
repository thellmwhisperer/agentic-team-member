//! Configuration is read from the private executable's installation, the machine
//! and the selected Git tree. Exercise it in a subprocess to isolate HOME and stderr.
use super::*;
use crate::git;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const COMPLETE: &str = r#"install: npm ci
test: npm test
typecheck: ""
lint:
test_file: npx vitest run {file}
test_patterns: ["**/*.test.ts"]
docs_patterns: []
delivery: ""
"#;

fn write(path: impl AsRef<Path>, data: &str) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap()
}

fn isolated(want_stderr: &str, check: impl FnOnce(&Path, &Path)) {
    if let Some(dir) = env::var_os("ATM_CONFIG_TEST_DIR") {
        let dir = PathBuf::from(dir);
        assert_eq!(
            env::current_exe().unwrap().parent().unwrap(),
            dir.join("bin")
        );
        check(&dir.join("root"), &dir.join("home/.config/atm/config.yaml"));
        return;
    }
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let name = std::thread::current();
    let name = name.name().unwrap();
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = base.join(".scratch").join(format!(
        "config-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    for d in ["bin", "root", "home", "share/atm"] {
        fs::create_dir_all(dir.join(d)).unwrap()
    }
    let copy = dir.join("bin/tests");
    fs::hard_link(env::current_exe().unwrap(), &copy)
        .or_else(|_| fs::copy(env::current_exe().unwrap(), &copy).map(|_| ()))
        .unwrap();
    for file in ["defaults.yaml", "harness-defaults.yaml"] {
        let path = Path::new("share/atm").join(file);
        fs::copy(base.join(&path), dir.join(&path)).unwrap();
    }
    let result = Command::new(&copy)
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env("ATM_CONFIG_TEST_DIR", &dir)
        .env("HOME", dir.join("home"))
        .env("TMPDIR", &dir)
        .env("GIT_CEILING_DIRECTORIES", &dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_AUTHOR_NAME", "atm")
        .env("GIT_AUTHOR_EMAIL", "atm@example.com")
        .env("GIT_COMMITTER_NAME", "atm")
        .env("GIT_COMMITTER_EMAIL", "atm@example.com")
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{result:?}"
    );
    assert_eq!(String::from_utf8(result.stderr).unwrap(), want_stderr)
}

fn local(root: &Path, flags: Value) -> Result<Value, String> {
    let path = root.join(".atm.yaml");
    parse(
        root,
        path.to_str().unwrap(),
        optional(&path)?.as_deref(),
        &flags,
    )
}
fn complete(root: &Path, flags: Value) -> Result<Value, String> {
    write(root.join(".atm.yaml"), COMPLETE);
    local(root, flags)
}
fn expected(h: &str, m: &str, e: &str) -> Value {
    let tools = "Read,Edit,Write,Bash,Glob,Grep,Skill";
    let mut c = builtin();
    c["sandbox"]["from"] = json!(share_dir().unwrap().join("defaults.yaml"));
    c["harnesses"] = json!({
        "claude":{"args":["--setting-sources","project","--strict-mcp-config","--permission-mode","acceptEdits","--tools",tools,"--allowedTools",tools,"--thinking-display","summarized"],"env":["CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1"]},
        "codex":{"args":["--sandbox","workspace-write"],"env":[]},
        "opencode":{"args":["--standalone","--auto"],"env":[]},
        "cursor":{"args":["--trust","--force"],"env":[]},
        "antigravity":{"args":["--dangerously-skip-permissions"],"env":[]},
        "pi":{"args":["--no-extensions","--no-skills","--no-prompt-templates","--no-context-files"],"env":[]},
        "hermes":{"args":["--ignore-rules"],"env":[]},
        "acp_permissions":"by_path"
    });
    for (key, value) in [
        ("harness", h),
        ("model", m),
        ("effort", e),
        ("install", "npm ci"),
        ("test", "npm test"),
        ("test_file", "npx vitest run {file}"),
        ("compile", ""),
        ("e2e", ""),
        ("typecheck", ""),
        ("lint", ""),
    ] {
        c[key] = json!(value)
    }
    c["agent_timeout"] = Value::Null;
    c["check_timeout"] = Value::Null;
    c["test_patterns"] = json!(["**/*.test.ts"]);
    c["docs_patterns"] = json!([]);
    c["ponytail_enabled"] = json!(true);
    c
}

#[test]
fn test_main() {
    isolated("", |_, _| {
        for name in ["defaults.yaml", "harness-defaults.yaml"] {
            assert_eq!(
                share(name).unwrap(),
                fs::read_to_string(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("share/atm")
                        .join(name)
                )
                .unwrap()
            )
        }
    });
}

#[test]
fn test_load_layers_each_override_the_one_before() {
    isolated("", |root, machine| {
        write(machine, "harness: codex\nmodel: gpt-6\neffort: high\n");
        write(
            root.join(".atm.yaml"),
            &format!("{COMPLETE}model: gpt-6-mini\n"),
        );
        let mut want = expected("codex", "gpt-6-mini", "low");
        want["base_ref"] = json!("");
        assert_eq!(local(root, json!({"effort":"low"})).unwrap(), want);
    });
}
#[test]
fn test_load_defaults_without_global_file() {
    isolated("", |root, _| {
        let c = complete(root, Value::Null).unwrap();
        assert_eq!(
            (&c["harness"], &c["model"], &c["effort"]),
            (&json!("claude"), &json!(""), &json!(""))
        );
    });
}
#[test]
fn test_load_missing_key_is_config_incomplete() {
    isolated("", |root, _| {
        write(root.join(".atm.yaml"), &COMPLETE.replace("lint:\n", ""));
        let msg = local(root, Value::Null).unwrap_err();
        assert!(
            msg.contains("config incomplete") && msg.contains("lint"),
            "{msg}"
        );
    });
}
#[test]
fn test_load_without_project_file_is_config_incomplete() {
    isolated("", |root, _| {
        assert!(
            local(root, Value::Null)
                .unwrap_err()
                .contains("config incomplete")
        )
    });
}
#[test]
fn test_load_rejects_unknown_keys_and_project_keys_in_global_file() {
    isolated("", |root, machine| {
        write(
            root.join(".atm.yaml"),
            &format!("{COMPLETE}runner: pytest\n"),
        );
        assert!(local(root, Value::Null).unwrap_err().contains("runner"));
        write(machine, "test: pytest\n");
        assert!(complete(root, Value::Null).unwrap_err().contains("test"));
    });
}
#[test]
fn test_config_ignores_an_unknown_machine_key_naming_it_once() {
    isolated("config: ignored key retired_key\n", |root, machine| {
        write(machine, "harness: codex\nretired_key: ATM\n");
        assert_eq!(complete(root, Value::Null).unwrap()["harness"], "codex");
    });
}
#[test]
fn test_load_test_file_is_retired() {
    isolated("", |root, _| {
        for text in [
            COMPLETE.replace("{file}", ""),
            COMPLETE.replace("test_file: npx vitest run {file}\n", ""),
        ] {
            write(root.join(".atm.yaml"), &text);
            local(root, Value::Null).unwrap();
        }
    });
}
#[test]
fn test_load_rejects_effort_for_cursor() {
    isolated("", |root, _| {
        complete(root, json!({"harness":"cursor","model":"m"})).unwrap();
        assert_eq!(
            local(root, json!({"harness":"cursor","effort":"high"})).unwrap_err(),
            "cursor has no effort flag: put it in the model, as '<model>[effort=high]'"
        );
    });
}
#[test]
fn test_load_rejects_open_code_effort_without_model() {
    isolated("", |root, _| {
        complete(
            root,
            json!({"harness":"opencode","model":"p/m","effort":"high"}),
        )
        .unwrap();
        assert_eq!(
            local(root, json!({"harness":"opencode","effort":"high"})).unwrap_err(),
            "opencode sets effort through the model: use '<provider/model>#high'"
        );
    });
}
#[test]
fn test_load_rejects_unknown_harness() {
    isolated("", |root, _| {
        assert!(
            complete(root, json!({"harness":"aider"}))
                .unwrap_err()
                .contains("aider")
        )
    });
}
#[test]
fn test_load_without_shipped_harness_defaults_names_the_file_and_install_sh() {
    isolated("", |root, _| {
        let dir = share_dir().unwrap();
        let missing = dir.join("harness-defaults.yaml");
        fs::remove_file(&missing).unwrap();
        write(
            dir.join("defaults.yaml"),
            "sandbox:\n  write_allowed: any\n",
        );
        let msg = complete(root, Value::Null).unwrap_err();
        assert!(
            msg.contains(missing.to_str().unwrap()) && msg.contains("install.sh"),
            "{msg}"
        );
    });
}
#[test]
fn test_screen_is_a_machine_choice() {
    isolated("", |_, machine| {
        for mode in ["", "close", "keep", "other", "''", "null"] {
            if !mode.is_empty() {
                write(machine, &format!("screen: {mode}\n"))
            }
            let got = keep_screen();
            if matches!(mode, "other" | "''" | "null") {
                let msg = got.unwrap_err();
                assert!(
                    msg.contains("screen") && msg.contains("close or keep"),
                    "{mode}: {msg}"
                );
            } else {
                assert_eq!(got.unwrap(), mode == "keep", "{mode}")
            }
        }
        fs::remove_file(machine).unwrap();
        assert!(
            parse(
                Path::new("."),
                ".atm.yaml",
                format!("{COMPLETE}screen: keep\n").as_bytes().into(),
                &Value::Null
            )
            .unwrap_err()
            .contains("screen")
        );
    });
}

const MACHINE_PROJECT: &str = r#"harness: codex
model: repository-model
effort: high
install: install-command
test: test-command
e2e: e2e-command
compile: compile-command
typecheck: typecheck-command
lint: lint-command
test_file: test-command {file}
test_patterns: ["**/*_test.go"]
docs_patterns: ["**/*.md", "docs/**"]
delivery: delivery-command
agent_timeout: retired-agent
check_timeout: retired-check
"#;
#[test]
fn test_machine_repo_config() {
    isolated("", |dir, machine| {
        for (i, origin) in [
            "https://example.com/client/project.git",
            "git@example.com:client/project.git",
            "ssh://git@example.com:2222/client/project.git/",
        ]
        .iter()
        .enumerate()
        {
            let root = dir.join(i.to_string());
            fs::create_dir(&root).unwrap();
            let git = |args: &[&str]| git(&root, args).unwrap();
            git(&["init", "-q", "-b", "main"]);
            git(&["remote", "add", "origin", origin]);
            git(&["commit", "-q", "--allow-empty", "-m", "base without config"]);
            write(
                machine,
                &format!(
                    "harness: claude\nmodel: machine-model\neffort: low\nrepository_overrides:\n  client/another:\n    test: wrong-repository\n  client/project:\n    {}\n",
                    MACHINE_PROJECT.trim().replace('\n', "\n    ")
                ),
            );
            let mut want = expected("codex", "repository-model", "medium");
            for key in ["install", "test", "e2e", "compile", "typecheck", "lint"] {
                want[key] = json!(format!("{key}-command"))
            }
            want["test_patterns"] = json!(["**/*_test.go"]);
            want["docs_patterns"] = json!(["**/*.md", "docs/**"]);
            want["test_file"] = json!("test-command {file}");
            want["delivery"]["command"] = json!("delivery-command");
            want["agent_timeout"] = json!("retired-agent");
            want["check_timeout"] = json!("retired-check");
            let flags = json!({"effort":"medium"});
            let at = |branch: &str| {
                let text = crate::preflight::base(&root, branch).unwrap();
                parse(
                    &root,
                    ".atm.yaml",
                    text.as_deref().map(str::as_bytes),
                    &flags,
                )
            };
            assert_eq!(at("main").unwrap(), want, "{origin}");
            assert_eq!(local(&root, flags.clone()).unwrap(), want, "{origin}");
            let path = root.join(".atm.yaml");
            write(&path, "invalid: working-tree-only\n");
            assert_eq!(at("main").unwrap(), want, "{origin}");
            let committed = MACHINE_PROJECT
                .replace("test: test-command\n", "test: committed-test\n")
                .replace(
                    "harness: codex\nmodel: repository-model\neffort: high\n",
                    "",
                );
            write(&path, &committed);
            git(&["add", ".atm.yaml"]);
            git(&["commit", "-q", "-m", "committed config wins"]);
            want["test"] = json!("committed-test");
            want["harness"] = json!("claude");
            want["model"] = json!("machine-model");
            want["base_ref"] = json!("");
            assert_eq!(at("main").unwrap(), want, "{origin}");
            write(&path, &committed.replace("lint: lint-command\n", ""));
            git(&["add", ".atm.yaml"]);
            git(&["commit", "-q", "-m", "incomplete config"]);
            assert!(at("main").unwrap_err().contains("lacks lint"));
            git(&[
                "remote",
                "set-url",
                "origin",
                "https://example.com/client/another.git",
            ]);
            assert!(at("HEAD~2").unwrap_err().contains("config incomplete"));
        }
    });
}

#[test]
fn test_checks_fail_when_a_test_file_loses_tests() {
    isolated("", |root, _| {
        let two = "package a\n\nfunc TestA(t *testing.T) {\n\tt.Run(\"one\", func(t *testing.T) {})\n\tt.Run(\"two\", func(t *testing.T) {})\n}\n";
        let one =
            "package a\n\nfunc TestA(t *testing.T) {\n\tt.Run(\"one\", func(t *testing.T) {})\n}\n";
        let adapted = two.replace(
            r#""two", func(t *testing.T) {}"#,
            r#""two", func(t *testing.T) { t.Log("adapted") }"#,
        );
        for (name, work, issue, want) in [
            (
                "deleted",
                one,
                "",
                Err("the test file a_test.go loses tests: 3 before, 2 after".to_owned()),
            ),
            (
                "deleted and named",
                one,
                "Remove the subtest `two`.",
                Ok(()),
            ),
            ("adapted", adapted.as_str(), "", Ok(())),
        ] {
            let clone = root.join(name);
            let test = clone.join("a_test.go");
            write(&test, two);
            for args in [
                &["init", "-q"][..],
                &["add", "-A"],
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "commit",
                    "-qm",
                    "base",
                ],
            ] {
                git(&clone, args).unwrap();
            }
            let sha = git(&clone, &["rev-parse", "HEAD"]).unwrap();
            write(&test, work);
            let mut config = builtin();
            config["test_patterns"] = json!(["**/*_test.go"]);
            assert_eq!(
                check_changes(&clone, &sha, Some(issue), false, &config, &[]),
                want,
                "{name}"
            );
        }
    });
}

#[test]
fn test_global_test_timeout_is_thirty_minutes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let make = fs::read_to_string(root.join("Makefile")).unwrap();
    assert!(
        make.split("test:\n")
            .nth(1)
            .unwrap()
            .split("\n\n")
            .next()
            .unwrap()
            .contains("scripts/test.sh")
    );
    let script = fs::read_to_string(root.join("scripts/test.sh")).unwrap();
    let re = regex::Regex::new(r"(?m)^\s*exec timeout (\S+) cargo test --locked").unwrap();
    assert_eq!(
        duration(&re.captures(&script).unwrap()[1]),
        Some(30 * 60 * 1_000_000_000)
    );
    assert!(script.contains("alarm 30 * 60"));
}
