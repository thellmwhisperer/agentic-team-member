use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
const FLAGS: [&str; 6] = [
    "system-md",
    "brief-template",
    "ponytail-brief-template",
    "ponytail-skill",
    "ponytail-review-skill",
    "rejection-message",
];

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}
fn file(r: &Repo, name: &str, text: &str) -> PathBuf {
    let p = r.tmp.join(name);
    write(&p, text);
    p
}
fn check_system(r: &Repo, label: &str, p: &Path, text: &str) {
    let rep = r.report(label);
    assert_eq!(rep["system_prompt_file"], path(p));
    assert_eq!(rep["system_prompt_sha256"], hash(text))
}
fn stopped(r: &Repo, flags: &[&str], why: &str) {
    let out = r.run(&[&["run"][..], flags, &[&r.issue(ISSUE)]].concat(), 2);
    let err = stdout(&out) + &stderr(&out);
    contains(&err, "atm: preflight: worker files: ");
    contains(&err, why);
    assert!(!r.top.join(".atm").exists())
}
fn launch(r: &Repo, cwd: &Path, args: &[&str], code: i32) -> String {
    let out = r
        .cmd(&[&["run"][..], args].concat())
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let label = stdout(&out).trim().lines().last().unwrap().to_string();
    r.run(&["attach", &label], code);
    assert_eq!(r.last()["run"], label);
    if code == 0 {
        assert_eq!(r.last()["outcome"], "passed")
    }
    label
}
fn stop_check(r: &Repo, label: &str) {
    assert_eq!(r.last()["failed_node"], "checks");
    answer(r, label, "stop", 1);
    assert_eq!(r.last()["outcome"], "failed");
    assert_ne!(r.last()["ended"], "0001-01-01T00:00:00Z")
}
fn system(h: &str) {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}e2e: 'test -f \"$ATM_PROMPT_GREEN\"'\n"),
    );
    let green = r.tmp.join("green");
    r.set("ATM_PROMPT_GREEN", &green);
    record(&mut r);
    r.set(
        "FAKE_AGENT_STREAM",
        line(json!({"type":"session","id":"sess-1","session_id":"sess-1","thread_id":"sess-1"})),
    );
    let sub = r.top.join("launch");
    let text = "\nKeep the whole rule: á, \"quotes\", \\slashes, $(literal).\n\n  Last line.\n";
    let p = sub.join("run system.md");
    write(&p, text);
    let label = launch(
        &r,
        &sub,
        &[
            "--harness",
            h,
            "--system-prompt",
            "run system.md",
            &r.issue(ISSUE),
        ],
        1,
    );
    stop_check(&r, &label);
    let want = read(installed(&r, "SYSTEM.md")) + "\n\n" + text;
    assert_eq!(call(&r, "")["system_prompt"], want);
    check_system(&r, &label, &p, text);
    fs::remove_file(&p).unwrap();
    write(green, "");
    let resumed = launch(&r, &r.top, &["--resume", &label], 0);
    assert_eq!(call(&r, ".ponytail")["system_prompt"], want);
    if h != "opencode" {
        let c = call(&r, "");
        assert_eq!(c["system_prompt"], want);
        contains(&list(&c["args"]).join(" "), "sess-1");
    }
    check_system(&r, &resumed, &p, text)
}
fn bad_path(r: &Repo, kind: &str, p: PathBuf) -> PathBuf {
    match kind {
        "directory" => return r.tmp.clone(),
        "unreadable" => {
            write(&p, "secret");
            fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap()
        }
        _ => (),
    }
    p
}
#[test]
fn test_worker_gets_the_run_system_prompt() {
    for h in ["claude", "codex", "opencode", "pi", "cursor"] {
        system(h)
    }
    for kind in ["missing", "unreadable", "directory"] {
        let r = Repo::new("local", ATM_YAML);
        let p = bad_path(&r, kind, r.tmp.join("system.md"));
        stopped(
            &r,
            &[&format!("--system-prompt={}", p.display())],
            "--system-prompt:",
        )
    }
    for h in ["hermes", "antigravity"] {
        let r = Repo::new("local", ATM_YAML);
        let p = file(&r, "system.md", "Keep this rule.");
        stopped(
            &r,
            &["--harness", h, "--system-prompt", path(&p)],
            &format!("--system-prompt: harness {h} takes no system prompt"),
        );
    }
    for (h, override_harness, saved) in [
        ("hermes", false, false),
        ("claude", true, false),
        ("claude", true, true),
    ] {
        let r = Repo::new("local", ATM_YAML);
        let p = file(&r, "system.md", "Keep this rule.");
        let dir = r.dir("failed-1");
        let mut from = json!({"issue":"7","base_ref":"main","base":r.git(&["rev-parse","main"]),"unit":1,"agent":{"harness":h},"original":{"Title":"Retry on timeout","Text":ISSUE}});
        if saved {
            from["system_prompt"] = json!({"file":"/saved.md","text":"Keep this rule."})
        }
        write(dir.join("resume/resume.json"), from.to_string());
        write(dir.join("report.json"), r#"{"resumable":true}"#);
        let mut args = vec!["run", "--resume", "failed-1"];
        if override_harness {
            args.extend(["--harness", "hermes"])
        }
        if !saved {
            args.extend(["--system-prompt", path(&p)])
        }
        let out = r.run(&args, 2);
        contains(
            &stderr(&out),
            "preflight: worker files: --system-prompt: harness hermes takes no system prompt",
        );
        assert_eq!(fs::read_dir(dir.parent().unwrap()).unwrap().count(), 1);
        assert!(!r.top.join(".atm/clones").exists() && !r.top.join(".atm/serve.log").exists());
    }
    let r = Repo::new("local", ATM_YAML);
    let help = r.cmd(&["run", "--help"]).output().unwrap();
    contains(&(stdout(&help) + &stderr(&help)), "[--system-prompt file]");
    for preserve in [false, true] {
        let mut r = Repo::new("local", ATM_YAML);
        record(&mut r);
        let prior = file(&r, "prior.md", "Prior rule.");
        let mut want = read(installed(&r, "SYSTEM.md")) + "\n\n";
        let cfg = if preserve {
            want = "Prior rule.\n\n".to_owned() + &want;
            json!({"instructions":[prior],"agent":{"local":{"model":"local/model"}}}).to_string()
        } else {
            "null".into()
        };
        r.set("OPENCODE_CONFIG_CONTENT", "invalid inherited config");
        let p = file(&r, "empty.md", "");
        r.follow(
            &[
                "--harness",
                "opencode",
                "--env",
                &format!("OPENCODE_CONFIG_CONTENT={cfg}"),
                "--harness-arg=--agent",
                "--harness-arg=local",
                &format!("--system-prompt={}", p.display()),
                &r.issue(ISSUE),
            ],
            0,
        );
        let c = call(&r, "");
        assert_eq!(c["system_prompt"], want);
        if preserve {
            let inline = list(&c["env"])
                .into_iter()
                .find_map(|v| v.strip_prefix("OPENCODE_CONFIG_CONTENT="))
                .unwrap();
            contains(inline, r#""agent":{"local":{"model":"local/model"}}"#)
        }
    }
    for (h, install, cfg, why) in [
        ("opencode", "", "{", "unexpected end of JSON input"),
        (
            "opencode",
            r#"for run in "$ATM_PROMPT_RUNS"/*; do mkdir "$run/system-prompt.md"; done"#,
            "",
            "is a directory",
        ),
        (
            "cursor",
            "mkdir -p .cursor; touch .cursor/rules",
            "",
            "not a directory",
        ),
        (
            "cursor",
            "mkdir -p .cursor/rules; chmod 500 .cursor/rules",
            "",
            "permission denied",
        ),
    ] {
        let mut r = Repo::new(
            "local",
            &ATM_YAML.replace("install: \"\"", &format!("install: {install:?}")),
        );
        r.set("ATM_PROMPT_RUNS", r.top.join(".atm/runs"));
        r.set("OPENCODE_CONFIG_CONTENT", cfg);
        let p = file(&r, "system.md", "Keep this rule.");
        let out = r.run(
            &[
                "run",
                "--follow",
                "--harness",
                h,
                "--system-prompt",
                path(&p),
                &r.issue(ISSUE),
            ],
            1,
        );
        contains(&(stdout(&out) + &stderr(&out)), why)
    }
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}compile: 'rm \"$ATM_PROMPT_FILE\"'\n"),
    );
    let p = file(&r, "system.md", "Keep this rule.");
    r.set("ATM_PROMPT_FILE", &p);
    let out = r.run(
        &[
            "run",
            "--follow",
            "--system-prompt",
            path(&p),
            &r.issue(ISSUE),
        ],
        2,
    );
    contains(
        &(stdout(&out) + &stderr(&out)),
        &format!("--system-prompt: open {}", p.display()),
    );
}

fn setup(reject: bool, retry: bool) -> Repo {
    let mut r = Repo::new("local", ATM_YAML);
    r.script("claude", include_str!("text-override.sh"));
    r.set("ATM_TEXT_CAPTURE", r.tmp.clone());
    r.set("ATM_TEXT_REJECT", if reject { "yes" } else { "no" });
    r.set("ATM_TEXT_WORKER_CALLS", if retry { "2" } else { "1" });
    r
}
fn capture(r: &Repo, n: usize, suffix: &str) -> String {
    let p = r.tmp.join(format!("{n}.{suffix}"));
    if p.exists() || matches!(suffix, "stdin" | "args") {
        read(p)
    } else {
        String::new()
    }
}
fn appended(r: &Repo, n: usize) -> String {
    let raw = capture(r, n, "args");
    let mut args = raw.split('\0');
    args.find(|v| *v == "--append-system-prompt").unwrap();
    args.next().unwrap().into()
}
fn provenance(r: &Repo, label: &str, files: &[(&str, &Path, &str)]) {
    let overrides = &r.report(label)["agent"]["text_overrides"];
    assert_eq!(
        overrides.as_object().map_or(0, |v| v.len()),
        files.iter().filter(|f| !f.0.is_empty()).count()
    );
    for &(key, p, text) in files {
        if key.is_empty() {
            continue;
        }
        assert_eq!(overrides[key]["file"], path(p));
        assert_eq!(overrides[key]["sha256"], hash(text));
    }
}
#[test]
fn test_fix_brief_template_replaces_the_fix_turns_brief() {
    let finding = "test: exit status 1\nrepair-needed";
    let template = "Repair {{.Title}}\n\n{{.Body}}\n\nFailure:\n{{.Failure}}\n";
    for (case, text) in [
        ("default", ""),
        ("override", template),
        ("invalid", "{{.Missing}}"),
    ] {
        let mut r = setup(false, true);
        r.set("ATM_TEXT_FIX", "yes");
        let issue = r.issue(ISSUE);
        let mut flags = vec!["--harness", "claude", "--skip", "ponytail", &issue];
        let p = r.top.join("fix template.md");
        if case != "default" {
            write(&p, text);
            flags.extend(["--fix-brief-template", "fix template.md"])
        }
        let label = launch(&r, &r.top, &flags, if case == "invalid" { 1 } else { 0 });
        provenance(
            &r,
            &label,
            &[(
                if case == "default" {
                    ""
                } else {
                    "fix-brief-template"
                },
                &p,
                text,
            )],
        );
        if case == "invalid" {
            let end = r.last();
            assert_eq!(end["failed_node"], "agent");
            contains(s(&end["reason"]), "template: brief:");
            assert!(!r.tmp.join("2.stdin").exists());
            continue;
        }
        let initial = capture(&r, 1, "stdin");
        contains(&initial, "# Brief");
        let want = if case == "override" {
            format!("Repair Retry on timeout\n\nType: fix\nRetry once.\n\nFailure:\n{finding}\n")
        } else {
            format!("{initial}\n\nThe launcher chose fix. Fix this failure in one turn:\n{finding}")
        };
        assert_eq!(capture(&r, 2, "stdin"), want);
    }
}

fn overrides(name: &str, text: &str) {
    let reject = name == "rejection-message";
    let retry = reject && !text.is_empty();
    let r = setup(reject, retry);
    let issue = r.issue(ISSUE);
    let mut args = vec!["--harness", "claude", &issue];
    let flag = format!("--{name}");
    let p = r.top.join("replacement file.md");
    if !name.is_empty() {
        write(&p, text);
        args.extend([&flag, "replacement file.md"])
    }
    let label = launch(&r, &r.top, &args, 0);
    let review = if retry { 3 } else { 2 };
    let want = if name == "system-md" {
        text.into()
    } else {
        read(installed(&r, "SYSTEM.md"))
    };
    for n in [1, review] {
        assert_eq!(appended(&r, n), want);
        assert!(capture(&r, n, "ponytail").is_empty());
    }
    for (key, suffix, marker, n) in [
        ("brief-template", "stdin", "# Brief", 1),
        (
            "ponytail-brief-template",
            "stdin",
            "# Ponytail pass",
            review,
        ),
        (
            "ponytail-review-skill",
            "ponytail-review",
            "name: ponytail-review\n",
            review,
        ),
    ] {
        let got = capture(&r, n, suffix);
        if key != name {
            contains(&got, marker)
        } else if text.is_empty() && suffix == "ponytail-review" {
            assert!(!r.tmp.join(format!("{n}.{suffix}")).exists())
        } else {
            assert_eq!(
                got,
                text.replace("{{.Title}}", "Retry on timeout")
                    .replace("{{cmd .Test}}", "`sh a_test.sh`")
            )
        }
    }
    provenance(&r, &label, &[(name, &p, text)]);
    if reject {
        if retry {
            assert_eq!(capture(&r, 2, "stdin"), text)
        }
        assert!(!r.tmp.join(format!("{}.args", review + 1)).exists())
    }
}
fn resumed() {
    let mut r = Repo::new(
        "local",
        &format!("{ATM_YAML}e2e: 'test -f \"$ATM_TEXT_GREEN\"'\n"),
    );
    let green = r.tmp.join("green");
    let received = r.tmp.join("received-skill");
    r.set("ATM_TEXT_GREEN", &green);
    record(&mut r);
    r.set("ATM_TEXT_SKILL", &received);
    r.set(
        "FAKE_AGENT_STREAM",
        "{\"type\":\"system\",\"session_id\":\"text-session\"}\n",
    );
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "if [ -e .claude/skills/ponytail ]; then touch \"$ATM_TEXT_SKILL\"; fi; {FIX_WORK}"
        ),
    );
    let mut args = vec![r.issue(ISSUE)];
    let mut files = vec![];
    for name in FLAGS.into_iter().filter(|&n| n != "ponytail-skill") {
        let p = r.top.join(format!("{name}.md"));
        let text = if name == "ponytail-brief-template" {
            "Saved `ponytail-review` {{.Title}}.\n".into()
        } else {
            format!("Saved {name}.\n")
        };
        write(&p, &text);
        args.extend([format!("--{name}"), path(&p).into()]);
        files.push((name, p, text))
    }
    let label = launch(
        &r,
        &r.top,
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        1,
    );
    stop_check(&r, &label);
    for (_, p, _) in &files {
        fs::remove_file(p).unwrap()
    }
    write(green, "");
    for replace in [false, true] {
        let mut args = vec!["--resume", label.as_str()];
        if replace {
            files[0] = (
                "system-md",
                r.top.join("new-system.md"),
                "A new rule on resume.".into(),
            );
            write(&files[0].1, &files[0].2);
            args.extend(["--system-md", path(&files[0].1)])
        }
        let resumed = launch(&r, &r.top, &args, 0);
        assert!(!received.exists());
        let review = call(&r, ".ponytail");
        assert_eq!(review["system_prompt"], files[0].2);
        assert_eq!(
            review["stdin"],
            "Saved `ponytail-review` Retry on timeout.\n"
        );
        provenance(
            &r,
            &resumed,
            &files
                .iter()
                .map(|(n, p, text)| (*n, p.as_path(), text.as_str()))
                .collect::<Vec<_>>(),
        );
    }
}
fn override_errors() {
    for name in FLAGS {
        for kind in [
            "missing",
            "unreadable",
            "directory",
            "removed after preflight",
        ] {
            let removed = kind == "removed after preflight";
            if removed && name == "ponytail-skill" {
                continue;
            }
            let yaml = if removed {
                format!("{ATM_YAML}compile: 'rm \"$ATM_TEXT_FILE\"'\n")
            } else {
                ATM_YAML.to_owned()
            };
            let mut r = Repo::new("local", &yaml);
            let p = bad_path(&r, kind, r.top.join("override.md"));
            let flag = format!("--{name}");
            if removed {
                write(&p, "replacement");
                r.set("ATM_TEXT_FILE", &p);
                let out = r.run(&["run", "--follow", &flag, path(&p), &r.issue(ISSUE)], 2);
                contains(
                    &(stdout(&out) + &stderr(&out)),
                    &format!("{flag}: open {}", p.display()),
                )
            } else {
                stopped(&r, &["--follow", &flag, path(&p)], &format!("{flag}:"))
            }
        }
    }
    for name in ["brief-template", "ponytail-brief-template"] {
        for text in ["{{", "{{.Missing}}"] {
            let r = Repo::new("local", ATM_YAML);
            let p = r.top.join("template.md");
            write(&p, text);
            let out = r.run(
                &[
                    "run",
                    "--follow",
                    &format!("--{name}"),
                    path(&p),
                    &r.issue(ISSUE),
                ],
                2,
            );
            contains(&(stdout(&out) + &stderr(&out)), "template:");
            if name == "ponytail-brief-template" {
                assert_eq!(r.last()["outcome"], "waiting");
                answer(&r, s(&r.last()["run"]), "stop", 2);
                assert_eq!(r.last()["outcome"], "failed")
            }
        }
    }
    for (h, yaml, flag, why) in [
        (
            "claude",
            "",
            "--ponytail-skill",
            "atm run sends no ponytail skill",
        ),
        (
            "hermes",
            "",
            "--system-md",
            "harness hermes takes no SYSTEM.md",
        ),
        (
            "antigravity",
            "",
            "--system-md",
            "harness antigravity takes no SYSTEM.md",
        ),
        (
            "opencode",
            "",
            "--system-md",
            "harness opencode takes SYSTEM.md only with --system-prompt",
        ),
        (
            "cursor",
            "",
            "--system-md",
            "harness cursor takes SYSTEM.md only with --system-prompt",
        ),
        (
            "claude",
            "ponytail: false\n",
            "--ponytail-brief-template",
            "ponytail: false runs no ponytail step",
        ),
        (
            "claude",
            "ponytail: false\n",
            "--ponytail-review-skill",
            "ponytail: false runs no ponytail step",
        ),
    ] {
        let r = Repo::new("local", &format!("{ATM_YAML}{yaml}"));
        let p = r.top.join("override.md");
        write(&p, "replacement");
        stopped(
            &r,
            &["--follow", "--harness", h, flag, path(&p)],
            &format!("{flag}: {why}"),
        );
    }
}
#[test]
fn test_run_text_overrides() {
    overrides("", "");
    for name in FLAGS.into_iter().filter(|&n| n != "ponytail-skill") {
        let text = if name.ends_with("template") {
            "Replacement {{.Title}}: {{cmd .Test}}\n"
        } else {
            "Replacement á \"quoted\" $(literal).\n\n"
        };
        overrides(name, text);
        overrides(name, "")
    }
    for h in ["codex", "pi", "opencode", "cursor"] {
        for text in ["Only this system instruction.\n", ""] {
            let mut r = Repo::new("local", ATM_YAML);
            record(&mut r);
            let p = file(&r, "system.md", text);
            let extra = r.tmp.join("extra.md");
            let mut args = vec!["--harness", h, "--system-md", path(&p)];
            let mut want = text.to_owned();
            if matches!(h, "opencode" | "cursor") {
                write(&extra, "Appendix.");
                args.extend(["--system-prompt", path(&extra)]);
                want += "\n\nAppendix."
            }
            let issue = r.issue(ISSUE);
            args.push(&issue);
            let label = launch(&r, &r.top, &args, 0);
            for suffix in ["", ".ponytail"] {
                assert_eq!(call(&r, suffix)["system_prompt"], want)
            }
            provenance(&r, &label, &[("system-md", &p, text)]);
        }
    }
    let r = setup(false, false);
    let base = r.top.join("base.md");
    let extra = r.top.join("extra.md");
    write(&base, "Replacement.");
    write(&extra, "Appendix.");
    launch(
        &r,
        &r.top,
        &[
            "--system-md",
            path(&base),
            "--system-prompt",
            path(&extra),
            &r.issue(ISSUE),
        ],
        0,
    );
    assert_eq!(appended(&r, 1), "Replacement.\n\nAppendix.");
    let r = setup(false, false);
    let sub = r.top.join("sub");
    let rules = sub.join("rules.md");
    write(r.top.join("rules.md"), "Root rules.");
    write(&rules, "Sub rules.");
    let label = launch(&r, &sub, &["--system-md", "rules.md", &r.issue(ISSUE)], 0);
    assert_eq!(appended(&r, 1), "Sub rules.");
    provenance(&r, &label, &[("system-md", &rules, "Sub rules.")]);
    let r = setup(true, true);
    launch(&r, &r.top, &[&r.issue(ISSUE)], 0);
    assert_eq!(
        capture(&r, 2, "stdin"),
        format!(
            "Your final message was rejected: {NO_JSON}. Reply with only the JSON object the brief asks for, nothing else."
        )
    );
    resumed();
    override_errors();
    let mut r = Repo::new("local", ATM_YAML);
    r.set("FAKE_ACP_CALL", r.tmp.join("call.json"));
    let p = r.top.join("review.md");
    write(&p, "ACP replacement ponytail-review-skill");
    launch(
        &r,
        &r.top,
        &[
            "--harness",
            "hermes",
            "--ponytail-review-skill",
            path(&p),
            &r.issue(ISSUE),
        ],
        0,
    );
    for suffix in ["", ".ponytail"] {
        let c = call(&r, suffix);
        let text = s(&c["session/prompt"]["prompt"][0]["text"]);
        assert!(
            !text.contains(&read(installed(&r, "SYSTEM.md")))
                && !text.contains("Forces the laziest")
        );
        if suffix == ".ponytail" {
            assert!(text.ends_with("ACP replacement ponytail-review-skill"))
        }
    }
}
