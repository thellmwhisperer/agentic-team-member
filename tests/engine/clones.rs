use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
const OLD: &str = "atm-run-20261001-120000";
fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn side(p: &Path, s: &str) -> PathBuf {
    p.with_extension(s)
}
fn exists(paths: &[&Path]) {
    for p in paths {
        assert!(p.symlink_metadata().is_ok(), "missing {}", p.display());
    }
}
fn snapshot(paths: &[&Path]) -> Vec<(Vec<u8>, u32)> {
    paths
        .iter()
        .map(|p| {
            (
                if p.is_dir() {
                    vec![]
                } else {
                    fs::read(p).unwrap()
                },
                p.symlink_metadata().unwrap().permissions().mode(),
            )
        })
        .collect()
}
fn readonly(p: &Path) -> PathBuf {
    let cache = p.join("cache");
    let d = cache.join("newdir");
    let keep = d.join("keep.txt");
    write(cache.join("old.txt"), "keep");
    write(&keep, "yes");
    chmod(&d, 0o555);
    chmod(cache, 0o555);
    assert!(fs::write(d.join("probe"), "").is_err());
    keep
}
fn release(r: &Repo, p: &Path, repo: &str, ok: bool) {
    let o = r.direct_cmd("@release", &[path(p), repo]).output().unwrap();
    assert_eq!(o.status.success(), ok, "{}", stderr(&o));
    assert!(o.status.code().is_some());
}
pub(super) fn old(r: &Repo, ahead: bool) -> PathBuf {
    let p = r.top.join(".atm/clones").join(OLD);
    r.git(&["clone", "-q", path(&r.top), path(&p)]);
    r.git(&["-C", path(&p), "checkout", "-q", "-b", "atm/fix"]);
    if ahead {
        r.git(&["-C", path(&p), "commit", "-q", "--allow-empty", "-m", "fix"]);
    }
    write(side(&p, "delivered"), "atm/fix main\n");
    p
}
pub(super) fn fake_git(r: &mut Repo, script: &str) {
    let git = r.tools.join("real");
    fs::rename(r.tools.join("git"), &git).unwrap();
    r.set("ATM_TEST_GIT", &git);
    r.script("git", &format!("{script}\nexec \"$ATM_TEST_GIT\" \"$@\""));
}
fn external(read_only: bool) {
    let r = Repo::atm();
    let p = r.tmp.join(OLD);
    let ext = r.tmp.join("external");
    let file = ext.join("outside");
    write(&file, "keep these bytes");
    fs::create_dir(&p).unwrap();
    symlink(&ext, p.join(if read_only { "link" } else { "external" })).unwrap();
    if read_only {
        chmod(&ext, 0o555);
        readonly(&p);
        write(side(&p, "pid"), "1");
    }
    let before = snapshot(&[&ext, &file]);
    release(&r, &p, "", true);
    for path in [&p, &side(&p, "lock"), &side(&p, "pid")] {
        assert!(!path.exists())
    }
    assert_eq!(snapshot(&[&ext, &file]), before);
    chmod(ext, 0o700)
}
#[test]
fn test_release_removes_read_only_clone_content() {
    external(true)
}
#[test]
fn test_release_does_not_follow_clone_symlink() {
    external(false)
}
#[test]
#[cfg(target_os = "macos")]
fn test_release_keeps_sidecars_when_content_cannot_go() {
    let mut r = Repo::atm();
    let p = r.tmp.join(OLD);
    let keep = readonly(&p);
    write(side(&p, "delivered"), "atm/fix main\n");
    write(side(&p, "pid"), "1");
    gh_issue(&mut r, "MERGED", false);
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            let _ = Command::new("/usr/bin/chflags")
                .arg("nouchg")
                .arg(&self.0)
                .status();
        }
    }
    let _unlock = Unlock(keep.clone());
    assert!(
        r.command("chflags")
            .arg("uchg")
            .arg(&keep)
            .status()
            .unwrap()
            .success()
    );
    release(&r, &p, "owner/repo", false);
    exists(&[
        &keep,
        &side(&p, "lock"),
        &side(&p, "delivered"),
        &side(&p, "pid"),
    ]);
}
#[test]
fn test_release_of_a_half_removed_clone_asks_no_enclosing_repository() {
    for pr in ["MERGED", ""] {
        let mut r = Repo::atm();
        let bare = r.tmp.join("bare");
        r.git(&["init", "-q", "--bare", path(&bare)]);
        r.git(&["remote", "set-url", "origin", path(&bare)]);
        r.git(&["push", "-q", "origin", "main"]);
        r.git(&["branch", "atm/fix"]);
        let project = |r: &Repo| {
            r.git(&["for-each-ref"])
                + &fs::read_to_string(r.top.join(".git/FETCH_HEAD")).unwrap_or_default()
        };
        let was = project(&r);
        let p = r.top.join(".atm/clones").join(OLD);
        let keep = readonly(&p);
        write(side(&p, "delivered"), "atm/fix main\n");
        if !pr.is_empty() {
            gh_issue(&mut r, pr, false)
        }
        release(&r, &p, if pr.is_empty() { "" } else { "owner/repo" }, true);
        assert_eq!(project(&r), was);
        if pr.is_empty() {
            exists(&[
                &keep,
                &p.join("cache/old.txt"),
                &side(&p, "delivered"),
                &side(&p, "lock"),
            ]);
            chmod(p.join("cache"), 0o700);
            chmod(p.join("cache/newdir"), 0o700)
        } else {
            no_clones(&r)
        }
    }
}
#[test]
fn test_release_through_tmpdir_alias_changes_nothing() {
    let mut r = Repo::atm();
    let tree = r.tmp.join("tree");
    let p = tree.join(OLD);
    let work = p.join("work");
    let lock = side(&p, "lock");
    let pid = side(&p, "pid");
    for f in [&work, &lock, &pid] {
        write(
            f,
            format!("external {}", f.file_name().unwrap().to_str().unwrap()),
        )
    }
    let alias = r.tmp.join("tmp");
    symlink(tree, &alias).unwrap();
    r.set("TMPDIR", &alias);
    let paths = [&p as &Path, &work, &lock, &pid];
    let before = snapshot(&paths);
    release(&r, &alias.join(OLD), "", false);
    assert_eq!(snapshot(&paths), before)
}
#[test]
fn test_release_decides_on_the_selected_clone() {
    let mut r = Repo::atm();
    let a = old(&r, true);
    let b = r.tmp.join("b");
    r.git(&["clone", "-q", path(&r.top), path(&b)]);
    r.git(&["-C", path(&b), "checkout", "-q", "-b", "atm/fix"]);
    r.git(&["-C", path(&b), "fetch", "-q", "origin", "main"]);
    write(b.join("b"), "b");
    let head = r.git(&["-C", path(&b), "rev-parse", "HEAD"]);
    fake_git(
        &mut r,
        r#"if [ "$1" = fetch ] && [ -e "$ATM_TEST_SWAP" ]; then
 rm "$ATM_TEST_SWAP" && mv "$ATM_TEST_A" "$ATM_TEST_A.moved" && mv "$ATM_TEST_B" "$ATM_TEST_A" || exit 9
fi"#,
    );
    let swap = r.tmp.join("swap");
    write(&swap, "");
    r.set("ATM_TEST_SWAP", &swap);
    r.set("ATM_TEST_A", &a);
    r.set("ATM_TEST_B", &b);
    release(&r, &a, "", true);
    assert!(!swap.exists());
    exists(&[&a.join("b"), &side(&a, "moved"), &side(&a, "delivered")]);
    assert_eq!(r.git(&["-C", path(&a), "rev-parse", "HEAD"]), head)
}
#[test]
fn test_release_removes_a_merged_clone() {
    let r = Repo::atm();
    let a = old(&r, false);
    write(side(&a, "pid"), "1");
    release(&r, &a, "", true);
    no_clones(&r)
}
#[test]
fn test_release_keeps_clone_when_helper_cannot_start() {
    let mut r = Repo::atm();
    let a = old(&r, false);
    gh_issue(&mut r, "CLOSED", false);
    // Rust spawns git and gh directly. Remove both helpers from this child's PATH.
    r.set("PATH", r.tmp.join("empty"));
    release(&r, &a, "owner/repo", true);
    exists(&[&a, &side(&a, "delivered"), &side(&a, "lock")])
}
#[test]
fn test_release_keeps_clone_when_branch_query_fails() {
    let mut r = Repo::atm();
    let a = old(&r, true);
    fake_git(
        &mut r,
        r#"if [ "$1" = branch ]; then
 printf '  atm/fix\n'
 exit 9
fi"#,
    );
    release(&r, &a, "", true);
    exists(&[&a, &side(&a, "delivered"), &side(&a, "lock")]);
}
#[test]
fn test_clone_copies_only_slopslint_cache() {
    for present in [false, true] {
        let mut r = Repo::new(
            "local-origin",
            &config(&[(
                "install",
                r#"if test -d .tmp; then cp -Rp .tmp "$ATM_CACHE"; fi"#,
            )]),
        );
        let result = r.tmp.join("cache");
        r.set("ATM_CACHE", &result);
        write(r.top.join(".git/info/exclude"), "/.tmp/\n");
        let files = [
            (
                "v0.3.0/slopslint-linux-x64",
                &b"\0pinned binary\xff\n"[..],
                0o751,
            ),
            ("v0.3.0/SHA256SUMS", b"checksum\n", 0o640),
            ("other/nested/file", b"other cached file\n", 0o444),
        ];
        write(r.top.join(".tmp/other-cache/ignored"), "do not copy");
        if present {
            for (name, data, mode) in files {
                let p = r.top.join(".tmp/slopslint").join(name);
                write(&p, data);
                chmod(p, mode);
            }
        }
        r.direct("t", &[&r.issue(ISSUE)], true);
        if present {
            for (name, data, mode) in files {
                for p in [
                    r.top.join(".tmp/slopslint").join(name),
                    result.join("slopslint").join(name),
                ] {
                    assert_eq!(fs::read(&p).unwrap(), data);
                    assert_eq!(p.metadata().unwrap().permissions().mode() & 0o777, mode)
                }
            }
            assert!(!result.join("other-cache").exists())
        } else {
            assert!(!result.exists())
        }
    }
}
#[test]
fn test_run_clones_base_detached_and_installs() {
    for branch in ["main", "feature"] {
        let mut r = Repo::new(
            ORIGIN,
            &config(&[(
                "install",
                r#"{ basename "$PWD"; git rev-parse HEAD; git symbolic-ref -q HEAD || echo detached; tail -n 1 .git/info/exclude; } >> "$ATM_TEST_OUT""#,
            )]),
        );
        r.set("ATM_TEST_OUT", r.tmp.join("install"));
        feature(&r);
        let sha = r.git(&["rev-parse", branch]);
        let issue = r.issue(ISSUE);
        let mut args = vec![];
        if branch == "feature" {
            args.extend(["--base-ref", "feature"]);
        }
        args.push(&issue);
        let ev = steps(&r.direct("t", &args, true));
        let end = clone_step(&ev);
        let dir = text(&end["clone"]);
        assert_eq!(end["state"], "passed");
        assert_eq!(end["sha"], sha);
        assert!(dir.starts_with(path(&r.top.join(".atm/clones/atm-run-"))));
        assert_eq!(
            read(r.tmp.join("install")),
            format!(
                "{}\n{sha}\ndetached\n/.atm/\n",
                Path::new(dir).file_name().unwrap().to_str().unwrap()
            )
            .repeat(2)
        );
        clones_without_delivery(&r, true)
    }
}
#[test]
fn test_the_clone_of_a_run_has_the_remote_branches() {
    // `work` was never pushed and blocks the name `work/a`; `A-topic` was,
    // and has a commit more here.
    for current in ["work", "A-topic"] {
        let mut r = Repo::new(
            "local",
            &config(&[(
                "typecheck",
                r#"{ git rev-parse HEAD origin/main; git for-each-ref --format="%(refname) %(objectname)" refs/remotes/origin | grep -v /HEAD; } > "$ATM_TEST_OUT""#,
            )]),
        );
        let seen = r.tmp.join("seen");
        r.set("ATM_TEST_OUT", &seen);
        let remote = r.tmp.join("remote");
        let remote = path(&remote);
        let old = r.git(&["rev-parse", "main"]);
        r.git(&["clone", "-q", path(&r.top), remote]);
        r.git(&["-C", remote, "branch", "A-topic"]);
        r.git(&["-C", remote, "branch", "work/a"]);
        r.git(&["remote", "set-url", "origin", remote]);
        r.git(&["fetch", "-q", "origin"]);
        r.git(&["remote", "set-head", "origin", "main"]);
        for message in ["one", "two"] {
            r.git(&["-C", remote, "commit", "-q", "--allow-empty", "-m", message]);
        }
        let head = r.git(&["-C", remote, "rev-parse", "main"]);
        r.git(&["checkout", "-q", "--no-track", "-b", current]);
        r.git(&["commit", "-q", "--allow-empty", "-m", "unpushed"]);
        r.follow(&[&r.issue(ISSUE)], 0);
        assert_eq!(r.git(&["rev-parse", "main"]), old);
        assert_ne!(head, old);
        assert_eq!(
            read(&seen),
            format!(
                "{head}\n{head}\nrefs/remotes/origin/A-topic {old}\nrefs/remotes/origin/main {head}\nrefs/remotes/origin/work/a {old}\n"
            ),
            "launched from {current}"
        );
    }
}
#[test]
fn test_run_dies_when_clone_fails() {
    for (line, why) in [
        ("", r#"base ref "nope""#),
        ("echo broken >&2; exit 3", "broken"),
        ("while :; do :; done", "timed out"),
    ] {
        let mut cfg = config(&[("install", line)]);
        if why == "timed out" {
            cfg += "limits:\n  helper_timeout: 2s\n";
        }
        let r = Repo::new(ORIGIN, &cfg);
        let issue = r.issue(ISSUE);
        let mut args = vec![];
        if line.is_empty() {
            args.extend(["--base-ref", "nope"]);
        }
        args.push(&issue);
        let (ev, error) = direct_out(&r, &args, false);
        contains(&error, &[why]);
        if line.is_empty() {
            assert!(ev.is_empty())
        } else {
            let end = clone_step(&ev);
            assert_eq!(end["state"], "failed");
            assert_eq!(end["error"], error);
        }
        no_clones(&r)
    }
}
