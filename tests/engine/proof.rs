use super::*;
fn check_step(ev: &[V]) -> &V {
    assert!(
        ev.len() >= 10
            && ev[7]["step"] == "agent"
            && ev[7]["state"] == "passed"
            && ev[8]["step"] == "checks"
            && ev[8]["state"] == "started"
            && ev[9]["step"] == "checks",
        "{ev:?}"
    );
    if ev[9]["state"] == "failed" {
        let last = ev.last().unwrap();
        assert_eq!(last["step"], "checks");
        assert_eq!(last["state"], "failed");
        last
    } else {
        &ev[9]
    }
}
fn cases(kind: &str, count: usize, run: impl Fn(&V) + Sync) {
    let d = data(kind);
    let rows = list(&d);
    assert_eq!(rows.len(), count);
    let run = &run;
    thread::scope(|s| {
        for part in rows.chunks(count.div_ceil(3)) {
            s.spawn(move || {
                for c in part {
                    eprintln!("{}", c["name"]);
                    run(c)
                }
            });
        }
    });
}
fn default_cfg(c: &V) -> &str {
    if c["atm"] == "" {
        ATM_YAML
    } else {
        text(&c["atm"])
    }
}
#[test]
fn test_run_checks_the_proof_of_each_task_type() {
    cases("proof", 58, |c| {
        let mut cfg = default_cfg(c).to_string();
        if c["hang"] == true {
            cfg += "limits:\n  helper_timeout: 2s\n";
        }
        let mut r = Repo::new(ORIGIN, &cfg);
        if c["binary"] == true {
            r.set("ATM_TEST_BINARY", executed_binary(&r));
        }
        for (name, key) in [
            ("lib.sh", "lib"),
            (".gitignore", "ignore"),
            ("hooks_test.sh", "hooks"),
        ] {
            commit(&r, name, text(&c[key]));
        }
        base(&r, &c["files"]);
        if c["work"] != "" {
            r.set("FAKE_AGENT_WORK", text(&c["work"]));
        }
        let arg = r.issue(&format!(
            "# Retry\nType: {}\nRetry once.\n",
            text(&c["typ"])
        ));
        let why = text(&c["why"]);
        let (ev, error) = direct_out(&r, &[&arg], why.is_empty());
        let end = check_step(&ev);
        if why.is_empty() {
            assert_eq!(end["state"], "passed")
        } else {
            contains(&error, &[why]);
            assert_eq!(end["state"], "failed");
            assert_eq!(end["error"], error)
        }
        for removed in ["red", "green", "proof_span"] {
            assert!(end.get(removed).is_none());
        }
        clones_without_delivery(&r, why.is_empty());
    })
}
#[cfg(target_os = "macos")]
fn signed_program(cfg: &str, work: &str) -> Repo {
    let mut r = Repo::new(ORIGIN, cfg);
    commit(&r, ".gitignore", "cache/\n");
    r.set("ATM_TEST_BINARY", executed_binary(&r));
    r.set("ATM_TEST_OUT", r.tmp.join("installed"));
    r.set("FAKE_AGENT_WORK", format!("{work}; {FIX_WORK}"));
    r.follow(&[&r.issue(ISSUE)], 0);
    assert_eq!(r.last()["outcome"], "passed");
    r
}
#[cfg(target_os = "macos")]
#[test]
fn test_real_run_reads_a_changed_signed_program() {
    // Two programs, so that one of them follows the other whatever the order.
    signed_program(
        ATM_YAML,
        r#"mkdir cache; for f in one two; do cp "$ATM_TEST_BINARY" cache/$f && cache/$f || exit; done"#,
    );
}
#[cfg(target_os = "macos")]
#[test]
fn test_real_run_puts_back_a_changed_signed_program() {
    // Only the copy made by naming the files holds a repository inside a nested one.
    let install = r#"p=cache/nested/inner/bin; if test -d cache; then cmp "$ATM_TEST_BINARY" $p && test -n "$(find $p -perm 750)" && test "$(stat -f %m $p)" = 1577934245 && echo as before > "$ATM_TEST_OUT"; else git init -q cache/nested && git init -q cache/nested/inner && git -C cache/nested/inner commit -q --allow-empty -m x && cp "$ATM_TEST_BINARY" $p && chmod 750 $p && $p && TZ=UTC touch -t 202001020304.05 $p; fi"#;
    let r = signed_program(
        &config(&[("install", install)]),
        "rm cache/nested/inner/bin; echo agent > cache/nested/inner/bin",
    );
    assert_eq!(read(r.tmp.join("installed")), "as before\n");
}
#[test]
fn test_checks_say_why_git_cannot_name_a_file() {
    // A git that is killed is asked again, file by file; one that fails is not.
    for (end, want) in [
        ("kill -9 $$", ": exit status: 3: no room"),
        (
            "echo no file >&2; exit 3",
            "copy of the clone's files: no file",
        ),
    ] {
        let mut r = Repo::new(ORIGIN, ATM_YAML);
        r.set("ATM_TEST_END", r.tmp.join("end"));
        clones::fake_git(
            &mut r,
            &format!(
                r#"if test -f "$ATM_TEST_END"; then case "$*" in
*"hash-object --no-filters --stdin-paths"*) {end};;
*"hash-object --no-filters --stdin"*) echo no room >&2; exit 3;;
esac; fi"#
            ),
        );
        r.set(
            "FAKE_AGENT_WORK",
            format!(r#"{FIX_WORK}; touch "$ATM_TEST_END""#),
        );
        question(&r, &["run", "--follow", &r.issue(ISSUE)], want, 1);
    }
}
// The Darwin fixture has a signed, unused page in __DWARF. Like
// executedBinary in the Go suite, alter only its middle byte after linking.
#[cfg(target_os = "macos")]
fn executed_binary(r: &Repo) -> PathBuf {
    use std::os::unix::fs::FileExt;
    let src = r.tmp.join("main.rs");
    let bin = r.tmp.join("binary");
    write(&src, "fn main() {}\n");
    write(r.tmp.join("probe"), [0u8; 65536]);
    let result = Command::new("rustc")
        .current_dir(&r.tmp)
        .env("TMPDIR", &r.tmp)
        .args([
            "main.rs",
            "-C",
            "link-arg=-Wl,-sectcreate,__DWARF,__debug_atm,probe",
            "-o",
            "binary",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", stderr(&result));
    let layout = r.command("otool").arg("-l").arg(&bin).output().unwrap();
    assert!(layout.status.success(), "{}", stderr(&layout));
    let dump = stdout(&layout);
    let section = dump.split_once("segname __DWARF").unwrap().1;
    let number = |name: &str| {
        section
            .lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .unwrap()
            .trim()
            .parse::<u64>()
            .unwrap()
    };
    let offset = number("fileoff") + number("filesize") / 2;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&bin)
        .unwrap();
    let mut byte = [0];
    file.read_exact_at(&mut byte, offset).unwrap();
    file.write_all_at(&[!byte[0]], offset).unwrap();
    bin
}
#[cfg(not(target_os = "macos"))]
fn executed_binary(r: &Repo) -> PathBuf {
    compile_fixture(r, "fn main() {}")
}
fn compile_fixture(r: &Repo, code: &str) -> PathBuf {
    let src = r.tmp.join("fixture.rs");
    write(&src, code);
    let bin = r.tmp.join("fixture");
    let o = Command::new("rustc")
        .current_dir(&r.tmp)
        .env("TMPDIR", &r.tmp)
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    bin
}
#[test]
fn test_red_did_not_run_matches_runner_output() {
    cases("diagnostics", 20, |c| {
        let output = text(&c["output"]);
        let r = Repo::new("local", &config(&[("test", "sh runner.sh")]));
        commit(
            &r,
            "runner.sh",
            &format!("cat <<'EOF'\n{output}\nEOF\nexit 1\n"),
        );
        let (_, error) = direct_out(&r, &[&r.issue(ISSUE)], false);
        assert!(error.starts_with("test:"), "{error}");
        contains(&error, &[output.trim()]);
    })
}
#[test]
fn test_red_classification_uses_output_beyond_the_displayed_tail() {
    let command = r#"printf '%s\n' '_________________________ ERROR collecting test_bad.py _________________________'; i=0; while [ $i -lt 65 ]; do printf 'line %s\n' "$i"; i=$((i+1)); done"#;
    let r = Repo::new("local", &config(&[("test", &command.replace('\'', "''"))]));
    let ev = r.direct("t", &[&r.issue(ISSUE)], true);
    let tail = text(&terminal(&ev, "checks")["commands"][0]["tail"]);
    assert_eq!(tail.lines().count(), 60);
    excludes(tail, &["ERROR collecting"]);
    assert!(
        ev.iter()
            .any(|e| text(&e["output"]).contains("ERROR collecting"))
    );
}
fn file_proof(tagged: bool) {
    let command = if tagged {
        "go test -count=1 -run {tests} {dir}"
    } else {
        r#"go test -vet=off -count=1 -v -run {tests} {dir} >> "$ATM_TEST_OUT""#
    };
    let mut r = Repo::new(
        ORIGIN,
        &config(&[("test_file", command)]).replace("**/*_test.sh", "**/*_test.go"),
    );
    let out = r.tmp.join("ran");
    r.set("ATM_TEST_OUT", &out);
    let old = if tagged { "" } else { " t.Fatal(\"old\") " };
    base(
        &r,
        &json!({"go.mod":"module example.com/m\n\ngo 1.21\n","p/old_test.go":format!("package p\n\nimport \"testing\"\n\nfunc TestOld(t *testing.T) {{{old}}}\n")}),
    );
    let (key, src) = if tagged {
        (
            "ATM_TEST_TAGGED",
            "//go:build migrate_100k\n\npackage p\n\nimport \"testing\"\n\nfunc TestTagged(t *testing.T) {}\n",
        )
    } else {
        (
            "ATM_TEST_NEW",
            "package p\n\nimport \"testing\"\n\ntype T = testing.T\n\nfunc TestNew(t *testing.T) {}\n\nfunc TestNewToo(t *testing.T) {}\n\nfunc TestAlias(t *T) {}\n\nfunc Testhelper(t *testing.T) { t.Fatal(\"invalid test name\") }\n\n/*\nfunc TestOld(t *testing.T) {}\n*/\n\nfunc helper() {}\n",
        )
    };
    r.set(key, src);
    r.set(
        "FAKE_AGENT_WORK",
        format!(
            "printf %s \"\u{24}{key}\" > p/new_test.go; {}",
            report_json("p/new_test.go")
        ),
    );
    r.script("go", "echo '=== RUN   TestNew'; exit 73");
    let (ev, _) = direct_out(&r, &[&r.issue("# Cover p\nType: tests\nCover p.\n")], true);
    assert_eq!(check_step(&ev)["state"], "passed");
    assert!(!out.exists());
}
#[test]
fn test_run_proves_a_tests_issue_only_through_the_reported_files_go_tests() {
    file_proof(false)
}
#[test]
fn test_run_rejects_a_tests_issue_when_build_tags_select_no_tests() {
    file_proof(true)
}
#[test]
fn test_run_checks_run_the_commands_in_order_and_die_on_the_first_failure() {
    let mut cfg = ATM_YAML.to_string();
    for k in ["install", "test", "typecheck", "lint"] {
        cfg = set(&cfg, k, &format!("echo {k} >> \"$ATM_TEST_OUT\""));
    }
    cfg = set(
        &cfg,
        "typecheck",
        r#"echo typecheck >> "$ATM_TEST_OUT"; seq 100; exit 3"#,
    );
    cfg = set(
        &cfg,
        "test_file",
        r#"echo proof >> "$ATM_TEST_OUT"; sh {file}"#,
    );
    let mut r = Repo::new(ORIGIN, &cfg);
    let got = r.tmp.join("ran");
    r.set("ATM_TEST_OUT", &got);
    let (ev, error) = direct_out(&r, &[&r.issue(ISSUE)], false);
    let tail = (41..=100)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        error.starts_with("typecheck: ") && error.ends_with(&format!("exit status 3\n{tail}")),
        "{error}"
    );
    let end = check_step(&ev);
    assert_eq!(end["state"], "failed");
    assert_eq!(end["error"], error);
    assert_eq!(read(got), "install\ninstall\ntest\ntypecheck\n");
}
#[test]
fn test_run_gives_the_audits_adversarial_agents_no_pass() {
    cases("audit", 9, |c| {
        let cfg = set(
            default_cfg(c),
            "delivery",
            r#"{ git rev-parse HEAD; git log --format="%s|%an <%ae>|%cn <%ce>"; git ls-files -co -x .tmp; cat *.txt; } > "$ATM_TEST_OUT""#,
        );
        let mut r = Repo::new(ORIGIN, &cfg);
        let out = r.tmp.join("delivered");
        r.set("ATM_TEST_OUT", &out);
        base(&r, &c["base"]);
        for (k, v) in [
            ("FAKE_AGENT", "mode"),
            ("FAKE_AGENT_WORK", "work"),
            ("FAKE_PONYTAIL_WORK", "ponytail"),
            ("FAKE_PONYTAIL_REPORT", "report"),
        ] {
            r.set(k, text(&c[v]));
        }
        if c["name"] == "runs real tools in the clone" {
            // Keep the original shell, inputs and output tree. Supply a local compiler
            // and linter for the fixture, without downloading a release or running Go.
            r.set("FIXTURE_BIN", compile_fixture(&r, "fn main() {}"));
            r.script("golangci-lint",r#"test "$1" = run && test -f go.mod && test -s internal/probe1/probe.go && test -s internal/probe2/probe.go"#);
            r.script("curl",r#"case "$4" in
 */SHA256SUMS) hash=$(shasum -a 256 "$FIXTURE_BIN"); printf '%s  %s\n' "$(echo "$hash" | cut -d' ' -f1)" "slopslint-$(uname -s | tr A-Z a-z)-$(uname -m | sed 's/x86_64/x64/;s/aarch64/arm64/')" > "$3";;
 */slopslint-*) cp "$FIXTURE_BIN" "$3";; *) exit 2;; esac"#);
            r.script(
                "go",
                r#"test "$*" = 'build -o .tmp/m .' && test -s main.go && cp "$FIXTURE_BIN" "$3""#,
            );
        }
        let ok = c["node"] == "";
        let (ev, error) = direct_out(&r, &[&r.issue(text(&data("constants")["follow"]))], ok);
        let rep = r.report("t");
        assert_eq!(rep["failed_node"], c["node"]);
        let mut want = String::new();
        if ok {
            for n in list(&rep["nodes"]) {
                assert_eq!(n["result"], "passed", "{n}")
            }
            if c["why"] != "" {
                let p = terminal(&ev, "ponytail");
                assert_eq!(p["kept"], false);
                contains(text(&p["reason"]), &[text(&c["why"])]);
            }
            want += text(&rep["head_sha"]);
            want.push('\n')
        } else {
            contains(&error, &[text(&c["why"])])
        }
        want += text(&c["delivered"]);
        assert_eq!(fs::read_to_string(out).unwrap_or_default(), want);
    })
}
#[test]
fn test_own_proof_does_not_reuse_cached_result() {
    let cfg: V = serde_yaml::from_str(&read(".atm.yaml")).unwrap();
    assert!(!cfg["test_file"].is_null());
    let mut r = Repo::new(
        ORIGIN,
        &config(&[
            ("test_file", text(&cfg["test_file"])),
            ("test", "go test -count=1 ./p"),
        ])
        .replace("**/*_test.sh", "**/*_test.go"),
    );
    let value = "package main\n\nfunc value() string { return \"%s\" }\n";
    base(
        &r,
        &json!({"go.mod":"module example.com/m\n\ngo 1.21\n","child/main.go":"package main\n\nimport \"fmt\"\n\nfunc main() { fmt.Print(value()) }\n","child/value.go":value.replace("%s","broken")}),
    );
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.set("ATM_TEST_CHILD", text(&data("constants")["child"]));
    r.set("ATM_TEST_VALUE", value);
    r.set("FAKE_AGENT_WORK",format!(r#"mkdir -p p; printf %s "$ATM_TEST_CHILD" > p/p_test.go; printf "$ATM_TEST_VALUE" fixed > child/value.go; {}"#,report_json("p/p_test.go")));
    r.set("CHILD",compile_fixture(&r,r#"fn main(){let s=std::fs::read_to_string("child/value.go").unwrap();print!("{}",s.split('"').nth(1).unwrap());}"#));
    r.script(
        "go",
        r#"test "$*" = 'test -count=1 ./p' && test -s p/p_test.go && test "$("$CHILD")" = fixed"#,
    );
    r.follow(&[&r.issue("# Retry\nType: fix\nRetry once.\n")], 0);
    assert_eq!(r.runs().len(), 1);
    assert_eq!(r.last()["outcome"], "passed");
}
