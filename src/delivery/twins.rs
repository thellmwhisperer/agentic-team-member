use super::*;
#[test]
fn test_claim_suffixes_runs_in_the_same_second() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!(".scratch/claim-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let dirs = [
        "atm-run-20261006-233906",
        "atm-run-20261006-233906-2",
        "atm-run-20261006-233906-3",
    ]
    .map(|want| {
        let dir = claim(&root, "20261006-233906").unwrap();
        assert_eq!(dir, root.join(want));
        dir
    });
    for dir in dirs {
        release(&dir, "").unwrap();
    }
    fs::remove_dir(root).unwrap();
}
#[test]
fn test_remove_keeps_a_directory_that_replaced_the_selected_clone() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(".scratch/swap-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let a = claim(&root, "20261001-120000").unwrap();
    fs::write(a.join("a"), "a").unwrap();
    let held = File::open(&a).unwrap();
    let lock = File::open(side(&a, "lock")).unwrap();
    lock.try_lock().unwrap();
    fs::rename(&a, root.join("a-moved")).unwrap();
    fs::create_dir(&a).unwrap();
    fs::write(a.join("b"), "b").unwrap();
    fs::write(side(&a, "pid"), "b").unwrap();
    assert!(remove_selected(&a, &held).is_err());
    for p in [a.join("b"), side(&a, "pid"), side(&a, "lock")] {
        assert!(p.exists());
    }
    fs::remove_dir_all(root).unwrap();
}
