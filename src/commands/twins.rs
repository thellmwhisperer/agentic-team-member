use crate::{V, cli, json, text};
use regex::Regex;
use std::{fs, path::Path};

#[test]
fn test_dev_null_is_not_a_terminal() {
    let f = fs::OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .unwrap();
    assert!(!cli::terminal(&f));
}
#[test]
fn test_axi_run_preserves_json_harness_argument() {
    for flag in [false, true] {
        let mut args = vec!["--harness-arg", "--json"];
        if flag {
            args.push("--json")
        }
        args.push("issue.md");
        let (opts, rest) = cli::run_flags(
            &args.into_iter().map(str::to_owned).collect::<Vec<_>>(),
            true,
        )
        .unwrap();
        assert_eq!(opts["json"] == true, flag);
        assert_eq!(opts["harness-arg"], json!(["--json"]));
        assert_eq!(rest, ["issue.md"]);
    }
}
#[test]
fn test_skill_commands_match_cli() {
    let skill = include_str!("../../share/atm/skills/atm/SKILL.md");
    let mut commands = Regex::new(r"`(atm [^`\n]+)`")
        .unwrap()
        .captures_iter(skill)
        .map(|m| m[1].to_owned())
        .collect::<Vec<_>>();
    for block in Regex::new(r"(?s)```[^\n]*\n(.*?)```")
        .unwrap()
        .captures_iter(skill)
    {
        commands.extend(
            block[1]
                .lines()
                .map(str::trim)
                .filter(|line| line.starts_with("atm "))
                .map(str::to_owned),
        );
    }
    assert!(!commands.is_empty());
    for line in commands {
        let mut args = line.split_whitespace().skip(1);
        let name = args.next().unwrap();
        let rest = args.map(str::to_owned).collect::<Vec<_>>();
        if name == "run" {
            let (flags, _) = cli::run_flags(&rest, false).unwrap();
            assert_eq!(flags["follow"], true, "{line}");
        } else {
            let help = text::lookup(name).unwrap_or_else(|| panic!("unknown command {line}"));
            for arg in rest.iter().filter(|s| s.starts_with('-')) {
                assert!(help.contains(arg), "{line}")
            }
            cli::validate_args(name, &rest).unwrap();
        }
    }
}
fn toon(text: &str) -> V {
    let mut lines = text.lines();
    if let Some(head) = lines.next().filter(|s| s.starts_with("runs[")) {
        let keys = head.split_once('{').unwrap().1.trim_end_matches("}:");
        let mut rows = vec![];
        let parts = Regex::new(r#"(?:^|,)("(?:[^"\\]|\\.)*"|[^,]*)"#).unwrap();
        for line in lines {
            let mut row = json!({});
            let vals = parts
                .captures_iter(line.trim_start())
                .map(|m| m[1].to_string())
                .collect::<Vec<_>>();
            assert_eq!(vals.len(), keys.split(',').count());
            for (key, val) in keys.split(',').zip(vals) {
                row[key] = unquote(&val)
            }
            rows.push(row);
        }
        return json!({"runs":rows});
    }
    let mut result = json!({});
    for l in text.lines() {
        let (k, v) = l.split_once(": ").unwrap();
        result[k] = unquote(v);
    }
    result
}
fn unquote(s: &str) -> V {
    if s.starts_with('"') {
        serde_json::from_str(s).unwrap()
    } else {
        json!(s)
    }
}
#[test]
fn test_axi_prints_the_same_outcome_as_toon_and_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/cli");
    let failed = json!({"outcome":"failed","run":"retry-on-timeout-2","failed_node":"checks","reason":"test: exit status 1","report":"/repo/.atm/runs/retry-on-timeout-2/report.json","issue":"7","next_step":"read why checks failed in the report, fix it, then run it again: atm run 7"});
    let passed = json!({"outcome":"passed","run":"7-1","report":"/repo/.atm/runs/7-1/report.json","next_step":"review the branch the delivery command got"});
    let runs = vec![
        json!({"outcome":"passed","run":"7-1","issue":"7","report":"/repo/.atm/runs/7-1/report.json","started":"2026-10-07T04:55:32Z","ended":"2026-10-07T05:00:00Z"}),
        json!({"outcome":"failed","run":"retry-2","issue":"/repo/a, b.md","failed_node":"checks","report":"/repo/.atm/runs/retry-2/report.json","started":"2026-10-07T04:59:59.100Z","ended":"2026-10-07T05:00:00Z"}),
    ];
    for name in ["outcome-failed", "outcome-passed", "runs", "axi-status"] {
        let format = |json| match name {
            "outcome-failed" => cli::outcome(&failed, json),
            "outcome-passed" => cli::outcome(&passed, json),
            "runs" => cli::listing("axi runs", json, runs.clone()),
            _ => cli::listing("axi status", json, vec![]),
        };
        let raw = format(false);
        let encoded = format(true);
        for (extension, actual) in [("toon", &raw), ("json", &encoded)] {
            assert_eq!(
                actual,
                &fs::read_to_string(dir.join(format!("{name}.{extension}")))
                    .unwrap()
                    .replace("\r\n", "\n"),
                "{name}.{extension}"
            );
        }
        assert_eq!(toon(&raw), serde_json::from_str::<V>(&encoded).unwrap());
    }
}
#[test]
fn test_agent_metadata_axi_live_and_finished() {
    for going in [false, true] {
        let mut runs = include_str!("../../tests/policy/metadata.jsonl")
            .lines()
            .map(|l| serde_json::from_str::<V>(l).unwrap())
            .collect::<Vec<_>>();
        if going {
            for run in &mut runs {
                run["outcome"] = json!("running");
                run["step"] = json!("agent")
            }
        }
        for encoded in [false, true] {
            let text = cli::listing(
                if going { "axi status" } else { "axi runs" },
                encoded,
                runs.clone(),
            );
            let obj = if encoded {
                serde_json::from_str::<V>(&text).unwrap()
            } else {
                toon(&text)
            };
            let rows = obj["runs"].as_array().unwrap();
            assert_eq!(rows.len(), 3, "{text}");
            for (label, want) in [
                ("selected", "claude m1"),
                ("defaulted", "pi default"),
                ("legacy", "-"),
            ] {
                assert!(
                    rows.iter().any(|v| v["run"] == label && v["agent"] == want),
                    "{label}: {text}"
                );
            }
        }
    }
}
