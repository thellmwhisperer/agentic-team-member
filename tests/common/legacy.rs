//! Recreate the saved work of a run predating removal of chained follow-ups.
use crate::common::{Repo, read, write};
use serde_json::{Value, json};
use std::path::PathBuf;

pub(super) fn saved(r: &Repo, label: &str) -> PathBuf {
    r.dir(label).join("resume/resume.json")
}

pub(super) fn point(r: &Repo, label: &str) -> Value {
    let p = saved(r, label);
    let mut point: Value = serde_json::from_str(&read(&p)).unwrap();
    point["follow_up"] = json!({"title":"gap","red_test":"c1_test.sh","criterion":"A retry runs once after a timeout.","paths":["a.txt"],"test":"false\n","verified":true,"scope":{"paths":["a.txt","c1_test.sh"],"approved":true}});
    point["pending"] = json!([{"title":"error","red_test":"c2_test.sh","criterion":"The retry error is reported.","test":"false\n","verified":true}]);
    point["gross_lines"] = json!(500);
    write(p, point.to_string());
    point
}
const NOTE: &str = "The retry error is not reported yet.";
pub(super) fn rewrite_bundle(r: &Repo, label: &str, change: &str) {
    let p = saved(r, label);
    fn path(p: &std::path::Path) -> &str {
        p.to_str().unwrap()
    }
    let mut v: Value = serde_json::from_str(&read(&p)).unwrap();
    let base = v["base"].as_str().unwrap().to_owned();
    let work = r.tmp.join(format!("saved-{label}"));
    let bundle = r.dir(label).join("resume/work.bundle");
    r.git(&["clone", "-q", path(&r.top), path(&work)]);
    let git = |args: &[&str]| r.git(&[&["-C", path(&work)][..], args].concat());
    git(&["fetch", "-q", path(&bundle), "refs/atm/resume"]);
    let (parent, msg) = if change == "history" {
        let parent = git(&[
            "commit-tree",
            "FETCH_HEAD^{tree}",
            "-p",
            &base,
            "-m",
            "fix: Retry on timeout\n\natm unit 1",
        ]);
        git(&["reset", "--hard", &parent]);
        let original = git(&["show", "HEAD:a_test.sh"]) + "\n";
        let follow_test = "grep -q u2 a.txt\n";
        write(work.join("a.txt"), "fixed\nu2\nextra\n");
        write(work.join("c1_test.sh"), follow_test);
        v["follow_up"]["test"] = json!(follow_test);
        v["unit"] = json!(2);
        v["proofs"] = json!([[base, "a_test.sh", "fix", original]]);
        v["report"] = json!({"test_file":"c1_test.sh","changed_files":["a.txt","c1_test.sh"],"summary":NOTE,"commands_run":["sh c1_test.sh"],"follow_ups":[{"title":"error","red_test":"c2_test.sh","criterion":"The retry error is reported."}]});
        write(p, v.to_string());
        (parent, "atm unit 2: its work, uncommitted")
    } else {
        git(&["reset", "--hard", "FETCH_HEAD"]);
        match change {
            "original-regression" => write(work.join("a.txt"), "broken\n"),
            "command-commit" => write(r.tmp.join("commit"), ""),
            _ => panic!("{change}"),
        }
        (base.clone(), "saved first unit")
    };
    git(&["add", "-A"]);
    let tree = git(&["write-tree"]);
    git(&["reset", "-q"]);
    let tip = git(&["commit-tree", &tree, "-p", &parent, "-m", msg]);
    git(&["update-ref", "refs/atm/resume", &tip]);
    git(&[
        "bundle",
        "create",
        path(&bundle),
        "refs/atm/resume",
        &format!("^{base}"),
    ]);
}
