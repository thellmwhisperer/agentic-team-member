//! Exercise only the local archive step of the release workflow.
use super::*;
fn job(name: &str) -> V {
    workflow("release")["jobs"][name].clone()
}
fn needs(job: &V) -> Vec<&str> {
    if let Some(v) = job["needs"].as_str() {
        return vec![v];
    }
    arr(&job["needs"]).iter().filter_map(V::as_str).collect()
}
fn has(job: &V, expected: &[&str]) -> bool {
    arr(&job["steps"]).iter().any(|step| {
        let active = s(&step["run"])
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        !active.is_empty() && expected.iter().all(|part| active.contains(part))
    })
}
#[test]
fn test_release_workflow_uses_scoped_concurrency_group() {
    let w = workflow("release");
    assert_eq!(w["concurrency"]["group"], "release-${{ github.ref }}");
    assert_eq!(w["on"]["push"]["branches"], json!(["main"]));
}
#[test]
fn test_release_workflow_runs_release_please_from_its_config() {
    let j = job("release-please");
    assert!(needs(&j).is_empty());
    let mut found = false;
    for step in arr(&j["steps"]) {
        if step["uses"] != "googleapis/release-please-action@v4" {
            continue;
        }
        found = true;
        let with = &step["with"];
        assert_eq!(with["config-file"], "release-please-config.json");
        assert_eq!(with["manifest-file"], ".release-please-manifest.json");
        assert_eq!(with["token"], "${{ secrets.AUTO_MERGE_TOKEN }}");
        assert!(with.get("release-type").is_none());
    }
    assert!(found);
}
#[test]
fn test_release_workflow_build_starts_only_when_release_is_created() {
    let j = job("build-and-upload");
    assert_eq!(
        j["if"],
        "needs.release-please.outputs.release_created == 'true'"
    );
    assert_eq!(needs(&j), ["release-please"]);
    let targets = arr(&j["strategy"]["matrix"]["include"])
        .iter()
        .map(|t| format!("{}/{}", s(&t["platform"]), s(&t["arch"])))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        targets.into_iter().collect::<Vec<_>>(),
        ["darwin/amd64", "darwin/arm64", "linux/amd64", "linux/arm64"]
    );
    assert!(has(
        &j,
        &[
            r#"export ATM_BUILD_VERSION="${TAG} (${COMMIT}) ${DATE}""#,
            r#"cargo build --release --locked --bin atm --target "$TARGET""#,
            r#"cp "target/$TARGET/release/atm" dist/atm"#,
        ]
    ));
    assert!(has(
        &j,
        &[r#"gh release upload "$TAG" "$ARCHIVE" --clobber"#]
    ));
    assert!(
        arr(&j["steps"])
            .iter()
            .any(|v| s(&v["uses"]).starts_with("actions/upload-artifact@"))
    );
}
#[test]
fn test_release_archives_are_named_after_atm_and_the_tag() {
    assert!(has(
        &job("build-and-upload"),
        &[r#"ARCHIVE="dist/atm-${TAG}-${PLATFORM}-${ARCH}.tar.gz""#]
    ));
    let sums = job("checksums");
    assert_eq!(needs(&sums), ["release-please", "build-and-upload"]);
    assert!(has(&sums, &["sha256sum atm-* > ../checksums.txt"]));
    assert!(has(
        &sums,
        &[r#"gh release upload "$TAG" checksums.txt --clobber"#]
    ));
}
#[test]
fn test_release_workflow_publishes_full_release_only_after_assets_complete() {
    let j = job("finalize");
    assert_eq!(
        needs(&j),
        ["release-please", "build-and-upload", "checksums"]
    );
    assert_eq!(
        s(&j["if"]).split_whitespace().collect::<Vec<_>>().join(" "),
        "!cancelled() && needs.release-please.result == 'success' && needs.build-and-upload.result == 'success' && needs.checksums.result == 'success' && needs.release-please.outputs.release_created == 'true'"
    );
    assert!(has(
        &j,
        &[r#"gh release edit "$TAG" --draft=false --prerelease=false"#]
    ));
    assert!(!has(&j, &["--latest=true"]));
}
#[test]
fn test_release_please_config_drafts_and_forces_tags() {
    let cfg: V = serde_json::from_str(include_str!("../../release-please-config.json")).unwrap();
    let pkg = &cfg["packages"]["."];
    assert_eq!(pkg["release-type"], "rust");
    // Tags stay vX.Y.Z, the line the Go releases used and `atm update` recognises.
    assert_eq!(pkg["include-component-in-tag"], false);
    for k in [
        "bump-minor-pre-major",
        "bump-patch-for-minor-pre-major",
        "draft",
        "force-tag-creation",
    ] {
        assert_eq!(pkg[k], true);
    }
    assert_eq!(
        cfg["bootstrap-sha"],
        "0c4d0224dc6e77e996c02bd508b0a8618f6d6072"
    );
    let manifest: V =
        serde_json::from_str(include_str!("../../.release-please-manifest.json")).unwrap();
    assert_eq!(manifest["."], env!("CARGO_PKG_VERSION"));
    assert!(
        regex::Regex::new(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
            .unwrap()
            .is_match(s(&manifest["."]))
    );
}
fn regular(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
    for f in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        if f.file_type().unwrap().is_dir() {
            regular(root, &f.path(), files);
        } else if f.file_type().unwrap().is_file() {
            files.push(f.path().strip_prefix(root).unwrap().to_path_buf())
        }
    }
}
#[test]
fn test_release_archives_carry_the_installed_texts() {
    let j = job("build-and-upload");
    let script = s(&arr(&j["steps"])
        .iter()
        .find(|step| step["name"] == "Build archive")
        .unwrap()["run"]);
    assert!(!script.is_empty());
    let r = Repo::new("local", "");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    copy_tree(&root.join("share"), &r.top.join("share"));
    r.script(
        "cargo",
        r#"
test "$*" = "build --release --locked --bin atm --target $TARGET" || exit 1
case "$ATM_BUILD_VERSION" in "v9.9.9 (abc1234) "*) ;; *) exit 1;; esac
mkdir -p "target/$TARGET/release"
touch "target/$TARGET/release/atm"
"#,
    );
    r.script("git", "echo abc1234");
    let exported = r.tmp.join("github_env");
    output(
        r.command("bash")
            .args(["-c", script])
            .env("PLATFORM", "linux")
            .env("TARGET", "x86_64-unknown-linux-gnu")
            .env("ARCH", "amd64")
            .env("TAG", "v9.9.9")
            .env("GITHUB_ENV", &exported)
            .env("COPYFILE_DISABLE", "1"),
        0,
    );
    let archive = r
        .top
        .join(read(exported).trim().strip_prefix("ARCHIVE=").unwrap());
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(
        fs::File::open(archive).unwrap(),
    ));
    let mut names = vec![];
    let mut files = vec![];
    for entry in tar.entries().unwrap().map(Result::unwrap) {
        let name = entry.path().unwrap().into_owned();
        if entry.header().entry_type().is_file() {
            files.push(name.clone());
        }
        names.push(name);
    }
    assert_eq!(names[0], Path::new("atm"));
    let mut want = vec![PathBuf::from("atm")];
    regular(root, &root.join("share/atm"), &mut want);
    files.sort();
    want.sort();
    assert_eq!(files, want);
}
