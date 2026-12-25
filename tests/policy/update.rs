use super::archive::{Archive, fake};
use super::install::install;
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::unix::fs::{PermissionsExt, symlink},
    thread,
};
const TAG: &str = "v0.2.0";
const EDITED: &str = "sandbox:\n  write_allowed: [clone, scratch]\n";
fn fixture(wrong: bool, texts: bool) -> Archive {
    Archive::new(TAG, fake(TAG).as_bytes(), wrong, texts)
}
fn version(r: &Repo, p: &Path) {
    let out = output(r.command(p).arg("--version"), 0);
    assert_eq!(
        stdout(&out).split_whitespace().take(2).collect::<Vec<_>>(),
        ["atm", TAG]
    );
}
fn install_v2(r: &Repo, api: &Archive, prefix: &Path) {
    let out = install(r, api, prefix);
    assert!(out.status.success(), "{out:?}");
    version(r, &prefix.join("atm"));
}
fn release_texts(share: &Path, defaults: &str) {
    assert_eq!(read(share.join("SYSTEM.md")), "SYSTEM.md of v0.2.0\n");
    let text = read(share.join("defaults.yaml"));
    if !defaults.is_empty() {
        assert_eq!(text, defaults);
    }
    assert_eq!(fs::read_dir(share).unwrap().count(), 2);
    assert_eq!(fs::read_dir(share.parent().unwrap()).unwrap().count(), 1);
}
#[test]
fn test_update_refuses_while_a_run_goes() {
    let (mut r, _, release) = background::barrier();
    let api = fixture(false, true);
    r.set("ATM_GITHUB_API", &api.url);
    let target = r.install("v0.1.0 (abc1234) 2026-10-13T00:00:00Z");
    let original = fs::read(&target).unwrap();
    assert_eq!(stdout(&r.run(&["run", "retry.md"], 0)), "retry-1\n");
    let out = r.command(&target).arg("update").output().unwrap();
    assert!(!out.status.success());
    contains(&stderr(&out), "retry-1");
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    let inside = r.top.join("inside/bin/atm");
    install_at(&target, &inside);
    assert!(inside.starts_with(&r.top));
    output(
        r.command(&inside)
            .arg("update")
            .env("TMPDIR", &r.top)
            .env("GIT_CEILING_DIRECTORIES", &r.top)
            .current_dir(inside.parent().unwrap()),
        0,
    );
    version(&r, &inside);
    write(release, "");
    within(Duration::from_secs(10), "retry-1 waiting", || {
        let rows =
            serde_json::from_slice::<V>(&r.run(&["axi", "runs", "--json"], 0).stdout).unwrap();
        arr(&rows["runs"]).len() == 1 && rows["runs"][0]["outcome"] == "waiting"
    });
}
#[test]
fn test_update_works_without_curl() {
    let mut r = Repo::atm();
    let api = fixture(false, true);
    r.set("ATM_GITHUB_API", &api.url);
    let target = r.install("v0.1.0 (abc1234) 2026-10-13T00:00:00Z");
    let empty = r.tmp.join("no-curl");
    fs::create_dir_all(&empty).unwrap();
    let out = output(r.command(&target).arg("update").env("PATH", &empty), 0);
    assert_eq!(stdout(&out), "atm v0.1.0 -> v0.2.0\n");
    version(&r, &target);
    release_texts(&target.parent().unwrap().with_file_name("share/atm"), "");
    // The atm under test, a build and not a release, also reads the release without curl.
    let original = fs::read(&r.bin).unwrap();
    let out = r
        .command(&r.bin)
        .arg("update")
        .env("PATH", &empty)
        .output()
        .unwrap();
    assert!(!out.status.success());
    contains(
        &stderr(&out),
        "and the latest release is v0.2.0: install it with install.sh",
    );
    assert_eq!(fs::read(&r.bin).unwrap(), original);
}
/// Updates to a release whose atm is `script`: the old atm and its texts come back.
fn update_rolls_back(script: &str, reason: &str) {
    let mut r = Repo::atm();
    let api = Archive::new(TAG, script.as_bytes(), false, true);
    r.set("ATM_GITHUB_API", &api.url);
    let target = r.install("v0.1.0 (abc1234) 2026-10-13T00:00:00Z");
    let target = target.canonicalize().unwrap();
    let share = target.parent().unwrap().with_file_name("share/atm");
    let original = fs::read(&target).unwrap();
    let system = read(share.join("SYSTEM.md"));
    let out = output(r.command(&target).arg("update"), 2);
    assert_eq!(stdout(&out), "");
    assert_eq!(
        stderr(&out),
        format!(
            "atm: atm v0.2.0 does not answer --version ({}): the previous atm is back\n",
            reason.replace("ATM", path(&target))
        )
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(read(share.join("SYSTEM.md")), system);
    for dir in [target.parent().unwrap(), share.parent().unwrap()] {
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }
}
#[test]
fn test_update_rolls_back_a_release_it_cannot_run() {
    update_rolls_back(
        "#!/no/such/program\n",
        "cannot run ATM: no such file or directory",
    );
}
#[test]
fn test_update_rolls_back_a_release_that_hangs() {
    update_rolls_back(
        "#!/bin/sh\nexec sleep 60\n",
        "ATM gave no answer in 20 seconds",
    );
}
#[test]
fn test_update_rolls_back_a_release_with_another_version() {
    update_rolls_back(
        "#!/bin/sh\necho 'atm v0.1.9'\n",
        r#"ATM answered "atm v0.1.9\n", exit status: 0"#,
    );
}
#[test]
fn test_update_rolls_back_a_release_that_fails() {
    update_rolls_back("#!/bin/sh\nexit 3\n", r#"ATM answered "", exit status: 3"#);
}
#[test]
fn test_update_reports_a_backup_path_it_cannot_read() {
    let mut r = Repo::atm();
    let api = fixture(false, true);
    r.set("ATM_GITHUB_API", &api.url);
    let target = r.install("v0.1.0 (abc1234) 2026-10-13T00:00:00Z");
    let dir = target.parent().unwrap().canonicalize().unwrap();
    // Its backup name, with .previous, passes the 255 characters a file name can have.
    let long = dir.join("a".repeat(250));
    fs::rename(&target, &long).unwrap();
    let original = fs::read(&long).unwrap();
    let out = output(r.command(&long).arg("update"), 2);
    assert_eq!(stdout(&out), "");
    assert_eq!(
        stderr(&out),
        format!(
            "atm: cannot read {}.previous: file name too long\n",
            path(&long)
        )
    );
    assert_eq!(fs::read(&long).unwrap(), original);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}
fn update_cannot_get(api: &str) {
    let mut r = Repo::atm();
    r.set("ATM_GITHUB_API", api);
    let target = r.install("v0.1.0 (abc1234) 2026-10-13T00:00:00Z");
    let original = fs::read(&target).unwrap();
    let out = r.command(&target).arg("update").output().unwrap();
    assert!(!out.status.success());
    contains(
        &stderr(&out),
        &format!("Get \"{api}/repos/thellmwhisperer/agentic-team-member/releases/latest\": "),
    );
    assert_eq!(fs::read(&target).unwrap(), original);
}
#[test]
fn test_update_reports_a_server_it_cannot_reach() {
    let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let api = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    update_cannot_get(&api);
}
#[test]
fn test_update_reports_a_body_cut_short() {
    let srv = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let api = format!("http://{}", srv.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let mut conn = srv.accept().unwrap().0;
        for line in BufReader::new(&conn).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{")
            .unwrap();
    });
    update_cannot_get(&api);
    worker.join().unwrap();
}
#[test]
fn test_install_sh_installs_the_latest_release() {
    let r = Repo::atm();
    let api = fixture(false, true);
    let prefix = r.tmp.join("local/bin");
    let share = r.tmp.join("local/share/atm");
    write(
        share.join("brief.md.tmpl"),
        "a text the previous install left\n",
    );
    install_v2(&r, &api, &prefix);
    release_texts(&share, "");
    // Validate field names with ATM's own installed-policy decoder.
    let installed = read(share.join("defaults.yaml"));
    write(texts(&r.bin).join("defaults.yaml"), &installed);
    contains(&stdout(&r.run(&["doctor"], 0)), "ok .atm.yaml");
    let v: V = serde_yaml::from_str(&installed).unwrap();
    assert_eq!(v["sandbox"]["write_allowed"], "any");
    assert_eq!(
        v["checks"],
        json!({"order":["test","e2e","typecheck","lint"],"stop_on_first_red":true,"extra":{},"require_change":true,"guard_test_count":true,"test_count_languages":["go"],"removal_phrases":["remove","remove the","remove test","remove the test","remove subtest","remove the subtest","delete","delete the","delete test","delete the test","delete subtest","delete the subtest"],"require_test_file":true,"failure_tail_lines":60,"agent_tail_lines":20,"restore_ignored_files":true,"coverage_env":"e2e","preflight":["base_green","worker_files","delivery","compile"],"base_green_workflows":[]})
    );
    write(share.join("defaults.yaml"), EDITED);
    install_v2(&r, &api, &prefix);
    release_texts(&share, EDITED);
}
#[test]
fn test_install_sh_puts_the_texts_beside_a_symlinked_prefix() {
    let r = Repo::atm();
    let dot = r.tmp.join("dotfiles/bin");
    let prefix = r.tmp.join("local/bin");
    fs::create_dir_all(&dot).unwrap();
    fs::create_dir_all(prefix.parent().unwrap()).unwrap();
    symlink(dot, &prefix).unwrap();
    install_v2(&r, &fixture(false, true), &prefix);
    assert_eq!(
        read(r.tmp.join("dotfiles/share/atm/SYSTEM.md")),
        "SYSTEM.md of v0.2.0\n"
    );
    assert!(!r.tmp.join("local/share").exists());
}
#[test]
fn test_install_sh_installs_a_release_without_texts() {
    let r = Repo::atm();
    let prefix = r.tmp.join("local/bin");
    install_v2(&r, &fixture(false, false), &prefix);
    let files = fs::read_dir(r.tmp.join("local/share/atm"))
        .unwrap()
        .map(|f| f.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(files, ["defaults.yaml"]);
}
#[test]
fn test_install_sh_refuses_a_wrong_checksum_writing_nothing() {
    let r = Repo::atm();
    let prefix = r.tmp.join("local/bin");
    fs::create_dir_all(&prefix).unwrap();
    let out = install(&r, &fixture(true, true), &prefix);
    assert!(!out.status.success());
    contains(&stderr(&out), "sha256");
    assert_eq!(fs::read_dir(prefix).unwrap().count(), 0);
}
#[test]
fn test_install_sh_leaves_a_foreign_atm_alone() {
    let r = Repo::atm();
    let prefix = r.tmp.join("local/bin");
    let foreign = "#!/bin/sh\necho 'automated teller machine'\n";
    let bin = prefix.join("atm");
    write(&bin, foreign);
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let out = install(&r, &fixture(false, true), &prefix);
    assert!(!out.status.success());
    contains(&stderr(&out), "not atm");
    assert_eq!(read(bin), foreign);
}

#[test]
fn test_published_release_answers_its_version() {
    // Instead of an optional live download, publish the actual Rust binary on loopback.
    let r = Repo::atm();
    let tag = concat!("v", env!("CARGO_PKG_VERSION"));
    let bin = if stdout(&r.run(&["--version"], 0)).starts_with(&format!("atm {tag} ")) {
        r.bin.clone()
    } else {
        r.install(&format!("{tag} (fb02040) 2026-12-12"))
    };
    let api = Archive::new(tag, &fs::read(bin).unwrap(), false, true);
    let target = r.tmp.join("atm");
    let files = r.direct("@published", &[&api.url, tag, path(&target)], true);
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    let answer = output(r.command(target).arg("--version"), 0);
    assert_eq!(
        stdout(&answer)
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>(),
        ["atm", tag]
    );
    assert!(arr(&files[0]["texts"]).contains(&json!("brief.md.tmpl")));
}
