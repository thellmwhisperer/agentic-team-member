use super::*;
#[path = "../../../tests/policy/archive.rs"]
mod archive;
use archive::{Archive, fake};
use std::sync::atomic::{AtomicUsize, Ordering};
const OLD: &str = "v0.1.0";
const NEW: &str = "v0.2.0";
struct InstalledAt {
    root: PathBuf,
    target: PathBuf,
    share: PathBuf,
    version: String,
}
impl InstalledAt {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".scratch")
            .join(format!(
                "update-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(root.join("bin")).unwrap();
        let target = root.join("bin/atm");
        fs::write(&target, fake(tag)).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let share = root.join("share/atm");
        Self {
            root,
            target,
            share,
            version: tag.to_owned(),
        }
    }
    fn texts(&self) {
        fs::create_dir_all(&self.share).unwrap();
        fs::write(
            self.share.join("brief.md.tmpl"),
            format!("brief of {}\n", self.version),
        )
        .unwrap();
    }
    fn update(&self, archive: &Archive) -> Result<String, String> {
        update_target(&self.version, &self.target, &archive.url, None)
    }
    fn untouched(&self) {
        assert_eq!(
            fs::read_to_string(&self.target).unwrap(),
            fake(&self.version)
        );
        entries(self.target.parent().unwrap(), 1);
    }
}
impl Drop for InstalledAt {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn entries(dir: &Path, want: usize) {
    assert_eq!(
        fs::read_dir(dir).unwrap().count(),
        want,
        "{}",
        dir.display()
    )
}
fn version(target: &Path, tag: &str) {
    let out = Command::new(target).arg("--version").output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let fields = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        fields.split_whitespace().take(2).collect::<Vec<_>>(),
        ["atm", tag]
    );
}
fn archive() -> Archive {
    Archive::new(NEW, fake(NEW).as_bytes(), false, true)
}
#[test]
fn test_update_replaces_the_binary_with_the_latest_release() {
    let i = InstalledAt::new(OLD);
    i.texts();
    let edited = "sandbox:\n  write_allowed: [clone, scratch]\n";
    fs::write(i.share.join("defaults.yaml"), edited).unwrap();
    i.update(&archive()).unwrap();
    version(&i.target, NEW);
    entries(i.target.parent().unwrap(), 1);
    assert_eq!(
        fs::read_to_string(i.share.join("SYSTEM.md")).unwrap(),
        "SYSTEM.md of v0.2.0\n"
    );
    assert_eq!(
        fs::read_to_string(i.share.join("defaults.yaml")).unwrap(),
        edited
    );
    entries(&i.share, 2);
    entries(i.share.parent().unwrap(), 1);
}
#[test]
fn test_update_to_a_release_without_texts_leaves_them_alone() {
    let i = InstalledAt::new(OLD);
    i.texts();
    i.update(&Archive::new(NEW, fake(NEW).as_bytes(), false, false))
        .unwrap();
    version(&i.target, NEW);
    assert_eq!(
        fs::read_to_string(i.share.join("brief.md.tmpl")).unwrap(),
        "brief of v0.1.0\n"
    );
}
#[test]
fn test_update_with_a_wrong_checksum_touches_nothing() {
    let i = InstalledAt::new(OLD);
    assert!(
        i.update(&Archive::new(NEW, fake(NEW).as_bytes(), true, true))
            .unwrap_err()
            .contains("checksum")
    );
    i.untouched();
}
#[test]
fn test_update_rolls_back_a_new_binary_that_does_not_answer() {
    let i = InstalledAt::new(OLD);
    i.texts();
    assert!(
        i.update(&Archive::new(NEW, fake("").as_bytes(), false, true))
            .unwrap_err()
            .contains("previous")
    );
    i.untouched();
    assert_eq!(
        fs::read_to_string(i.share.join("brief.md.tmpl")).unwrap(),
        "brief of v0.1.0\n"
    );
    entries(&i.share, 1);
    entries(i.share.parent().unwrap(), 1);
}
#[test]
fn test_update_refuses_to_overwrite_a_previous_binary() {
    let i = InstalledAt::new(OLD);
    let previous = backup(&i.target);
    let known = "known-good previous atm";
    fs::write(&previous, known).unwrap();
    assert!(
        swap(&i.target, fake(NEW).as_bytes(), Texts::new(), NEW)
            .unwrap_err()
            .contains(previous.to_str().unwrap())
    );
    assert_eq!(fs::read_to_string(&i.target).unwrap(), fake(OLD));
    assert_eq!(fs::read_to_string(previous).unwrap(), known);
}
#[test]
fn test_update_when_already_latest_changes_nothing() {
    let i = InstalledAt::new(NEW);
    assert!(i.update(&archive()).unwrap().contains(NEW));
    i.untouched();
}
#[test]
fn test_update_refuses_a_dev_build() {
    for current in ["dev", "v0.1.0-3-gabc1234"] {
        let i = InstalledAt::new(current);
        let msg = i.update(&archive()).unwrap_err();
        assert!(
            msg.contains(current) && msg.contains(NEW) && msg.contains("install.sh"),
            "{msg}"
        );
        i.untouched();
    }
}
