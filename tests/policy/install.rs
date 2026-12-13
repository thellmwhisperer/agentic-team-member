use super::{Repo, archive::Archive};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};
pub fn install(r: &Repo, api: &Archive, prefix: &Path) -> Output {
    let installer = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
    assert!(api.url.starts_with("http://127.0.0.1:"));
    r.command("sh")
        .arg(installer)
        .env("ATM_PREFIX", prefix)
        .env("ATM_GITHUB_API", &api.url)
        .output()
        .unwrap()
}
pub fn sandbox(r: &mut Repo) -> PathBuf {
    let api = Archive::new("v1.0.0", &fs::read(&r.bin).unwrap(), false, true);
    let prefix = r.tmp.join("installed/bin");
    let out = install(r, &api, &prefix);
    assert!(out.status.success(), "{out:?}");
    r.bin = prefix.join("atm");
    r.tmp
        .join("installed/share/atm/defaults.yaml")
        .canonicalize()
        .unwrap()
}
