use super::*;
use std::os::unix::fs::symlink;
fn fresh(origin: &str) -> Repo {
    let r = Repo::new(origin, "");
    for name in [".atm.yaml", ".gitignore", "scripts/deliver.sh"] {
        let _ = fs::remove_file(r.top.join(name));
    }
    r
}
fn doctor(r: &Repo, code: i32) -> Vec<String> {
    let out = stdout(&r.run(&["doctor"], code));
    let mut lines = out.trim().lines().map(str::to_owned).collect::<Vec<_>>();
    assert!(
        lines
            .pop()
            .unwrap()
            .starts_with("run atm doctor --agent to say hello to "),
        "{out}"
    );
    for line in &lines {
        assert!(
            matches!(
                line.as_str(),
                "skill: ok" | "skill: missing" | "skill: outdated (run atm skill install --force)"
            ) || line.starts_with("ok ")
                || line.starts_with("fail "),
            "{out}"
        );
    }
    lines
}
#[test]
fn test_doctor_passes_when_every_check_passes() {
    for (origin, want) in [
        (GITHUB, "ok git|ok claude|ok gh|ok .atm.yaml|skill"),
        (ORIGIN, "ok git|ok claude|ok .atm.yaml|skill"),
    ] {
        let r = fresh(origin);
        r.run(&["init"], 0);
        assert_eq!(
            doctor(&r, 0)
                .iter()
                .map(|l| l.split(':').next().unwrap())
                .collect::<Vec<_>>()
                .join("|"),
            want,
            "{origin}"
        );
    }
}
#[test]
fn test_doctor_runs_every_check_and_fails_when_any_fails() {
    let mut r = fresh(ORIGIN);
    r.set("PATH", r.tmp.join("empty"));
    let lines = doctor(&r, 2);
    assert_eq!(lines.len(), 4);
    for (l, k) in lines
        .iter()
        .zip(["fail git", "fail claude", "fail .atm.yaml"])
    {
        assert!(l.starts_with(k), "{l}")
    }
    for (cfg, detail) in [
        ("test: go test ./...\n", "lint"),
        ("install: ''\ninstall: ''\n", ""),
    ] {
        let r = Repo::new(GITHUB, cfg);
        let lines = doctor(&r, 2);
        assert_eq!(lines.len(), 5);
        assert!(
            lines[3].starts_with("fail .atm.yaml") && lines[3].contains(detail),
            "{lines:?}"
        );
    }
}
#[test]
fn test_doctor_checks_cursor_agent_for_cursor() {
    let r = fresh(ORIGIN);
    r.run(&["init"], 0);
    let cfg = r.top.join(".atm.yaml");
    write(&cfg, read(&cfg) + "harness: cursor\n");
    assert!(doctor(&r, 0)[1].starts_with("ok cursor-agent: "));
}
#[test]
fn test_init_writes_complete_config_and_ignores_atm_once() {
    for (name, before, after) in [
        ("no .gitignore", "", "/.atm/\n"),
        (
            "no trailing newline",
            "node_modules",
            "node_modules\n/.atm/\n",
        ),
        ("already ignored", "/.atm/\ndist/\n", "/.atm/\ndist/\n"),
    ] {
        let r = fresh(ORIGIN);
        let ignore = r.top.join(".gitignore");
        let yaml = r.top.join(".atm.yaml");
        if !before.is_empty() {
            write(&ignore, before)
        }
        r.run(&["init"], 0);
        assert_eq!(read(&ignore), after, "{name}");
        let first = read(&yaml);
        assert!(first.contains("# "));
        assert!(doctor(&r, 0).iter().any(|l| l.starts_with("ok .atm.yaml")));
        r.run(&["init"], 0);
        assert_eq!(read(&ignore), after, "second init: {name}");
        assert_eq!(read(&yaml), first, "second init: {name}");
    }
}
#[test]
fn test_init_keeps_an_existing_config() {
    let cfg = "test: go test ./...\n";
    let r = Repo::new(ORIGIN, cfg);
    r.run(&["init"], 0);
    assert_eq!(read(r.top.join(".atm.yaml")), cfg);
}
#[test]
fn test_init_delivery_closes_issue() {
    let r = fresh(ORIGIN);
    r.run(&["init"], 0);
    r.script("no-mistakes", "#!/bin/sh\nprintf '%s\\n' \"$@\"\n");
    for script in [
        r.top.join("scripts/deliver.sh"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/deliver.sh"),
    ] {
        for (issue, extra) in [("733", "--closes\n733\n"), ("", "")] {
            let out = output(
                r.command("sh")
                    .arg(&script)
                    .env("ATM_INTENT", "Deliver the fix")
                    .env("ATM_ISSUE", issue),
                0,
            );
            assert_eq!(
                stdout(&out),
                format!("init\naxi\nrun\n--intent\nDeliver the fix\n--wait\n24h\n{extra}"),
                "{} {issue}",
                script.display()
            );
            assert_eq!(stderr(&out), "");
        }
    }
}
#[test]
fn test_skill_prints_repository_file() {
    let r = fresh(ORIGIN);
    let out = stdout(&r.run(&["skill"], 0));
    assert_eq!(out, include_str!("../../share/atm/skills/atm/SKILL.md"));
    assert!(
        out.replace("\r\n", "\n")
            .starts_with("---\nname: atm\ndescription:")
    );
}
#[test]
fn test_skill_install() {
    let r = fresh(ORIGIN);
    let want = stdout(&r.run(&["skill"], 0));
    let dir = r.tmp.join("skills");
    let file = dir.join("atm/SKILL.md");
    let args = ["skill", "install", "--dir", path(&dir)];
    for _ in 0..2 {
        r.run(&args, 0);
        assert_eq!(read(&file), want);
    }
    write(&file, "local changes\n");
    let out = r.run(&args, 2);
    assert_eq!(
        stderr(&out),
        format!(
            "atm: skill at {} differs from this atm; use --force\n",
            file.display()
        )
    );
    assert_eq!(read(&file), "local changes\n");
    r.run(&["skill", "install", "--dir", path(&dir), "--force"], 0);
    assert_eq!(read(&file), want);
}
#[test]
fn test_skill_default_install_and_doctor() {
    let r = fresh(ORIGIN);
    let file = r.home.join(".claude/skills/atm/SKILL.md");
    let check = |want: &str| {
        let out = stdout(&r.cmd(&["doctor"]).output().unwrap());
        assert_eq!(
            out.lines()
                .filter(|l| l.starts_with("skill:"))
                .collect::<Vec<_>>(),
            vec![want]
        );
    };
    check("skill: missing");
    r.run(&["skill", "install"], 0);
    assert_eq!(read(&file), stdout(&r.run(&["skill"], 0)));
    check("skill: ok");
    write(&file, "old skill");
    check("skill: outdated (run atm skill install --force)");
}
#[test]
fn test_skill_install_follows_directory_symlinks() {
    for name in ["skills", "atm"] {
        let r = fresh(ORIGIN);
        let target = r.tmp.join("target");
        fs::create_dir(&target).unwrap();
        let link = r.tmp.join(name);
        symlink(&target, &link).unwrap();
        let (dir, file) = if name == "skills" {
            (link, target.join("atm/SKILL.md"))
        } else {
            (r.tmp.clone(), target.join("SKILL.md"))
        };
        r.run(&["skill", "install", "--dir", path(&dir)], 0);
        assert_eq!(read(&file), stdout(&r.run(&["skill"], 0)), "{name}");
    }
}
#[test]
fn test_skill_comes_from_installed_file() {
    let r = fresh(ORIGIN);
    let skill = texts(&r.bin).join("skills/atm/SKILL.md");
    let marker = "INSTALLED SKILL MARKER\n";
    write(&skill, marker);
    assert_eq!(stdout(&r.run(&["skill"], 0)), marker);
    r.run(&["skill", "install"], 0);
    assert_eq!(read(r.home.join(".claude/skills/atm/SKILL.md")), marker);
    assert!(stdout(&r.cmd(&["doctor"]).output().unwrap()).contains("\nskill: ok\n"));
    fs::remove_file(&skill).unwrap();
    let out = stderr(&r.run(&["skill", "install", "--dir", path(&r.tmp)], 2));
    assert!(
        out.contains(path(&skill)) && out.contains("install.sh"),
        "{out}"
    );
    assert!(
        stdout(&r.cmd(&["doctor"]).output().unwrap())
            .contains(&format!("\nskill: open {}: ", skill.display()))
    );
}
#[test]
fn test_axi_plan_says_which_tickets_can_launch() {
    let r = fresh(GITHUB);
    let plan = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/cli/plan.json");
    r.script(
        "gh",
        r#"#!/bin/sh
[ "$3" = 1 ] && state=CLOSED || state=OPEN
echo '{"state":"'$state'","body":"Type: feature"}'
"#,
    );
    write(
        r.top.join(".atm/runs.jsonl"),
        "{\"outcome\":\"running\",\"run\":\"7-1\",\"issue\":\"7\",\"step\":\"agent\"}\n",
    );
    assert_eq!(
        stdout(&r.run(&["axi", "plan", "--json", plan], 0)),
        "{\"open\":[2,3,5,6,7,8],\"ready\":[2],\"holds\":[5,6],\"working\":[7],\"free\":2}\n"
    );
    assert_eq!(
        stdout(&r.run(&["axi", "plan", plan], 0)),
        "open[6]: 2,3,5,6,7,8\nready[1]: 2\nholds[2]: 5,6\nworking[1]: 7\nfree: 2\n"
    );
}
#[test]
fn test_version_flag_prints_build_version() {
    let r = Repo::atm();
    for version in ["dev", "v1.2.3"] {
        let bin = r.install(&format!("{version} (unknown) unknown"));
        let out = output(r.command(bin).arg("--version"), 0);
        assert!(stdout(&out).starts_with(&format!("atm {version} ")));
        assert!(stderr(&out).is_empty());
    }
}
#[test]
fn test_cargo_install_puts_only_atm_on_the_machine() {
    let r = Repo::atm();
    // Share the build directory, and its lock, with Repo::build_version.
    let build = script_data(".scratch/test-stamps");
    fs::create_dir_all(&build).unwrap();
    let lock = fs::File::create(build.join("build.lock")).unwrap();
    lock.lock().unwrap();
    let root = r.tmp.join("cargo-root");
    output(
        Command::new(env!("CARGO"))
            .args(["install", "--debug", "--offline", "--locked"])
            .args(["--path", env!("CARGO_MANIFEST_DIR")])
            .args(["--root", path(&root)])
            .env("CARGO_TARGET_DIR", &build)
            .env("ATM_BUILD_VERSION", "v1.2.3 (unknown) unknown"),
        0,
    );
    let mut installed = fs::read_dir(root.join("bin"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    installed.sort();
    assert_eq!(installed, ["atm"]);
    let out = output(r.command(root.join("bin/atm")).arg("--version"), 0);
    assert_eq!(stdout(&out), "atm v1.2.3 (unknown) unknown\n");
}
