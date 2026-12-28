//! Judge the proposed cuts per file, repeat the checks, and either restore
//! the worker's tree or commit the worker's unit followed by the surviving cut.
use super::*;
use crate::engine::Run;
use regex::Regex;
use std::{collections::BTreeMap, time::Instant};

type Rejections = BTreeMap<String, String>;

pub struct Review {
    base: String,
    unit: String,
    files: Vec<String>,
    test: String,
    pub proof: Vec<u8>,
}

fn state(ok: bool) -> &'static str {
    if ok { "passed" } else { "failed" }
}

fn moved(dir: &Path, expected: &str, who: &str) -> Res {
    let head = git(dir, &["rev-parse", "HEAD"])?;
    if head != expected {
        return Err(format!(
            "{who} made commits: HEAD is {head}, not the base {expected}"
        ));
    }
    Ok(())
}

pub fn review(r: &mut Run) -> Res<(Review, String)> {
    let base = git(&r.clone, &["rev-parse", "HEAD"])?;
    let unit = checks::snapshot(&r.clone)?;
    let diff = git(&r.clone, &["diff", &r.base, &unit])?;
    let files = git(&r.clone, &["diff", "--name-only", "-z", &r.base, &unit])?
        .trim_end_matches('\0')
        .split('\0')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let test = s(&r.worker["test_file"]).to_owned();
    let proof = if test.is_empty() {
        vec![]
    } else {
        checks::read_test(&r.clone, &test)?
    };
    let mut data = brief::data(&r.cfg, &r.issue, &r.dir);
    data["Tests"] = if test.is_empty() {
        json!([])
    } else {
        json!([test])
    };
    data["Diff"] = json!(diff);
    let text = brief::render(s(&r.cfg["texts"]["ponytail-brief-template"]), &data)?;
    let path = r.dir.join("brief-ponytail.md");
    fs::write(&path, &text).map_err(|e| config::io_error("open", &path, e))?;
    r.cfg["diff_files"] = json!(files);
    let skill = s(&r.cfg["texts"]["ponytail-review-skill"]);
    let name = if skill.is_empty() {
        ""
    } else {
        "ponytail-review"
    };
    agent::place_skill(&r.clone, s(&r.cfg["harness"]), name, skill)?;
    r.before = checks::before(&r.clone)?;
    Ok((
        Review {
            base,
            unit,
            files,
            test,
            proof,
        },
        text,
    ))
}

fn cutter(r: &mut Run, ev: &mut V, text: &str) -> Res<Vec<V>> {
    let name = "agent reading the diff";
    r.live(json!({"check":name,"state":"started"}));
    let start = Instant::now();
    let call = r.invoke("ponytail", text, "");
    *ev = call.ev;
    let elapsed = start.elapsed().as_millis() as u64;
    r.live(json!({"check":name,"state":state(call.error.is_empty()),"duration_ms":elapsed}));
    if !call.error.is_empty() {
        return Err(call.error);
    }
    let findings = arr(&call.report["findings"]).to_vec();
    r.live(json!({"check":format!("{} findings",findings.len()),"state":"passed"}));
    Ok(findings)
}

fn sentence_fault(f: &V) -> Option<String> {
    if f["issue_sentence"].is_null() {
        Some(format!(
            "the cut touches the issue: finding {:?} lacks issue_sentence",
            s(&f["finding"])
        ))
    } else {
        None
    }
}
fn matches_glob(glob: &str, path: &str) -> bool {
    let body = regex::escape(glob)
        .replace(r"\*\*/", "(.*/)?")
        .replace(r"\*\*", ".*")
        .replace(r"\*", "[^/]*")
        .replace(r"\?", "[^/]");
    Regex::new(&format!("^{body}$")).is_ok_and(|re| re.is_match(path))
}
fn file_fault(cfg: &V, files: &[String], status: &str, path: &str) -> Option<String> {
    let rules = &cfg["ponytail"];
    match status {
        "D" if rules["may_delete_files"] != true
            && !strings(&cfg["test_patterns"])
                .into_iter()
                .any(|g| matches_glob(g, path)) =>
        {
            Some(format!("the cut deletes {path}"))
        }
        "A" if rules["may_add_files"] == true => None,
        "A" => Some(format!("the cut adds {path}")),
        _ if !files.iter().any(|f| f == path) => {
            Some(format!("the cut touches {path}, outside the run's diff"))
        }
        _ => None,
    }
}
fn changed(r: &Run, before: &str, after: &str) -> Res<Vec<(String, String)>> {
    let diff = git(
        &r.clone,
        &["diff", "--name-status", "--no-renames", "-z", before, after],
    )?;
    let fields = diff.split_terminator('\0').collect::<Vec<_>>();
    let (pairs, _) = fields.as_chunks::<2>();
    Ok(pairs
        .iter()
        .map(|&[status, path]| (status.to_owned(), path.to_owned()))
        .collect())
}
fn net_added(r: &Run, tree: &str) -> Res<i64> {
    let output = git(&r.clone, &["diff", "--numstat", &r.base, tree])?;
    Ok(output
        .lines()
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let added = cols.next()?.parse::<i64>().ok()?;
            let removed = cols.next()?.parse::<i64>().ok()?;
            Some(added - removed)
        })
        .sum())
}
fn fault(r: &Run, ev: &mut V, review: &Review, after: &str, found: &[V]) -> Res<String> {
    let before_lines = net_added(r, &review.unit)?;
    let after_lines = net_added(r, after)?;
    ev["net_lines"] = json!([before_lines, after_lines]);
    if r.cfg["ponytail"]["require_shorter_diff"] == true && after_lines >= before_lines {
        return Ok(format!(
            "the cut does not shorten the diff: {after_lines} net added lines, {before_lines} before"
        ));
    }
    if r.cfg["ponytail"]["require_finding"] == true && found.is_empty() {
        return Ok("the cut reports no finding".into());
    }
    if let Some(reason) = found.iter().find_map(sentence_fault) {
        return Ok(reason);
    }
    for (status, path) in changed(r, &review.unit, after)? {
        if let Some(reason) = file_fault(&r.cfg, &review.files, &status, &path) {
            return Ok(reason);
        }
    }
    Ok(String::new())
}

fn rejected_files(rejected: &Rejections) -> V {
    V::Array(
        rejected
            .iter()
            .map(|(path, reason)| json!({"path":path,"reason":reason}))
            .collect(),
    )
}
fn judge(
    r: &Run,
    ev: &mut V,
    review: &Review,
    found: &mut Vec<V>,
    rejected: &mut Rejections,
) -> Res<String> {
    let mut after = checks::snapshot(&r.clone)?;
    let diff = changed(r, &review.unit, &after)?;
    let mut bad = Rejections::new();
    for f in found.iter() {
        if let Some(reason) = sentence_fault(f) {
            bad.entry(s(&f["file"]).to_owned()).or_insert(reason);
        }
    }
    let mut live = false;
    for (status, path) in &diff {
        if let Some(reason) = file_fault(&r.cfg, &review.files, status, path) {
            bad.entry(path.clone()).or_insert(reason);
        }
        if let Some(reason) = bad.get(path) {
            rejected.insert(path.clone(), reason.clone());
        } else {
            live = true
        }
    }
    ev["rejected_files"] = rejected_files(rejected);
    if live && !bad.is_empty() {
        let paths = rejected.keys().cloned().collect::<Vec<_>>();
        r.before.restore(&r.clone, Some(&paths))?;
        after = checks::snapshot(&r.clone)?;
        found.retain(|f| !bad.contains_key(s(&f["file"])));
    }
    fault(r, ev, review, &after, found)
}

fn judged(r: &mut Run, reported: &[V], found: &[V], rejected: &Rejections, why: &str) -> Vec<V> {
    let mut denied = vec![];
    let mut verdicts = vec![];
    for f in reported {
        let path = s(&f["file"]);
        let reason = if !found.contains(f) {
            sentence_fault(f)
        } else {
            None
        };
        let reason = reason
            .as_deref()
            .or_else(|| rejected.get(path).map(String::as_str))
            .unwrap_or(why);
        let mut verdict = String::new();
        if !reason.is_empty() {
            let gist = if reason.starts_with("the cut adds ") {
                "adds code"
            } else {
                reason.strip_prefix("the cut ").unwrap_or(reason)
            };
            verdict = format!("rejected: {gist}");
            denied.push(verdict.clone());
        }
        verdicts.push(json!({"File":path,"Finding":f["finding"],"Verdict":verdict}));
    }
    let mut note = format!("{} kept", reported.len() - denied.len());
    if let Some(first) = denied.first() {
        note += &format!(" · {} {first}", denied.len())
    }
    r.live(json!({"check":"judged","state":"passed","note":note}));
    verdicts
}

// Only sweep new ignored files. Checks restores older ignored content
// according to checks.restore_ignored_files.
fn sweep(r: &Run) -> Res {
    let ignored = git(
        &r.clone,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ],
    )?;
    let paths = ignored
        .split_terminator('\0')
        .map(|p| p.trim_end_matches('/'))
        .filter(|p| !p.is_empty() && !r.before.contains(p))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if paths.is_empty() {
        return Ok(());
    }
    r.before.restore(&r.clone, Some(&paths))?;
    for p in paths {
        let mut path = p.as_str();
        while let Some((dir, _)) = path.rsplit_once('/') {
            if r.before.contains(dir) {
                break;
            }
            let _ = fs::remove_dir(r.clone.join(dir));
            path = dir;
        }
    }
    Ok(())
}

pub fn reprove(r: &mut Run, ev: &mut V, review: &Review, attempt: usize) -> (String, u64) {
    let check = format!("checks run {attempt}");
    r.live(json!({"check":check,"state":"started","note":format!("run {attempt}")}));
    let start = Instant::now();
    let mut time = millis();
    let mut when = Instant::now();
    let mut result = Ok(());
    if !review.test.is_empty() {
        result = checks::read_test(&r.clone, &review.test)
            .and_then(|b| {
                if b == review.proof {
                    Ok(())
                } else {
                    Err(format!(
                        "test {} changed since it was recorded",
                        review.test
                    ))
                }
            })
            .map_err(|e| format!("unit 1: {e}"));
    }
    let mut check_ev = json!({});
    if result.is_ok() {
        time = millis();
        when = Instant::now();
        result = r.checks(&mut check_ev, true);
    }
    let ms = when.elapsed().as_millis() as u64;
    let ok = result.is_ok();
    ev["reproofs"] = json!([{
        "unit": 1, "base": r.base, "test_file": review.test,
        "result": state(ok), "started_at": time, "duration_ms": ms
    }]);
    ev["commands"] = check_ev["commands"].take();
    let elapsed = start.elapsed().as_millis() as u64;
    let note = format!("run {attempt} {}", if ok { "ok" } else { "failed" });
    r.live(json!({"check":check,"state":state(ok),"duration_ms":elapsed,"note":note}));
    (result.err().unwrap_or_default(), elapsed)
}
fn names(failure: &str, path: &str) -> bool {
    let pattern = format!(
        r#"(^|[[:space:]"'(\[{{=:;,])(\./)?{}($|[[:space:]"')\]}}:;,])"#,
        regex::escape(path)
    );
    Regex::new(&pattern).is_ok_and(|re| re.is_match(&failure.replace('\\', "/")))
}

fn halt(r: &Run) -> Res {
    if r.stopped() {
        return Err("interrupted".into());
    }
    Ok(())
}

// First put back the files named by the failure. If there are none, one round
// without the cuts tells whether they are the cause. If they are, try removing
// one file at a time, always restoring that file before the next try.
fn undo(r: &mut Run, ev: &mut V, review: &Review, undone: &mut Rejections) -> Res<String> {
    let cut = checks::Tree::capture(&r.clone, true)?;
    // Git's own list leaves out the ignored files, which the checks change.
    let mut left = changed(r, &review.unit, &checks::snapshot(&r.clone)?)?
        .into_iter()
        .map(|(_, path)| path)
        .collect::<Vec<_>>();
    let limit =
        (r.cfg["ponytail"]["max_rechecks"].as_u64().unwrap_or(4) as usize).saturating_add(1);
    let mut attempt = 0;
    loop {
        halt(r)?;
        attempt += 1;
        let (reason, ms) = reprove(r, ev, review, attempt);
        if reason.is_empty() || attempt >= limit {
            return Ok(reason);
        }
        let named = left
            .iter()
            .filter(|p| names(&reason, p))
            .cloned()
            .collect::<Vec<_>>();
        if !named.is_empty() {
            r.live(
                json!({"check":format!("checks run {attempt}"),"state":"failed","duration_ms":ms,
                "note":format!("run {attempt} failed: {}",named.join(", "))}),
            );
            for p in &named {
                undone.insert(p.clone(), reason.clone());
            }
            left.retain(|p| !undone.contains_key(p));
            r.before.restore(&r.clone, Some(&named))?;
            if left.is_empty() {
                return Ok(reason);
            }
            continue;
        }
        if left.len() < 2 {
            return Ok(reason);
        }
        r.before.restore(&r.clone, Some(&left))?;
        halt(r)?;
        attempt += 1;
        if !reprove(r, &mut json!({}), review, attempt).0.is_empty() {
            return Ok(format!("the checks also fail without the cuts: {reason}"));
        }
        cut.restore(&r.clone, Some(&left))?;
        for path in left.iter().take(limit - attempt) {
            let only = Some(std::slice::from_ref(path));
            r.before.restore(&r.clone, only)?;
            halt(r)?;
            attempt += 1;
            let mut trial = json!({});
            if reprove(r, &mut trial, review, attempt).0.is_empty() {
                ev["reproofs"] = trial["reproofs"].take();
                ev["commands"] = trial["commands"].take();
                undone.insert(path.clone(), reason);
                return Ok(String::new());
            }
            cut.restore(&r.clone, only)?;
        }
        return Ok(reason);
    }
}
fn hold(
    r: &mut Run,
    ev: &mut V,
    review: &Review,
    found: &mut Vec<V>,
    rejected: &mut Rejections,
) -> Res<String> {
    let mut undone = Rejections::new();
    let mut why = undo(r, ev, review, &mut undone)?;
    halt(r)?;
    if !undone.is_empty() {
        if why.is_empty() {
            found.retain(|f| !undone.contains_key(s(&f["file"])));
            why = fault(r, ev, review, &checks::snapshot(&r.clone)?, found)?;
        }
        rejected.extend(undone);
        ev["rejected_files"] = rejected_files(rejected);
    }
    Ok(why)
}

fn local_stamp() -> (String, String) {
    // Match time.Now's local timestamp. The report's times remain UTC.
    let now = OffsetDateTime::now_utc();
    let stamp = now.unix_timestamp() as libc::time_t;
    let local = unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        if libc::localtime_r(&stamp, &mut tm).is_null() {
            now
        } else {
            time::UtcOffset::from_whole_seconds(tm.tm_gmtoff as i32)
                .map(|offset| now.to_offset(offset))
                .unwrap_or(now)
        }
    };
    (
        local
            .format(time::macros::format_description!(
                "[year][month][day]-[hour][minute][second]"
            ))
            .unwrap(),
        local.date().to_string(),
    )
}
pub fn tombstones(r: &Run, tree: &str, found: &[V], ev: &mut V) -> Res {
    let (stamp, day) = local_stamp();
    let dir = Path::new(s(&r.cfg["ponytail"]["tombstones_dir"]));
    if dir.components().any(|c| {
        matches!(
            c,
            std::path::Component::ParentDir | std::path::Component::RootDir
        )
    }) {
        return Err("ponytail.tombstones_dir must be a path in the clone".into());
    }
    for (n, f) in found.iter().enumerate() {
        let id = format!("T-PONYTAIL-{stamp}-{}", n + 1);
        let rel = dir.join(format!("{id}.yml"));
        let file = r.clone.join(&rel);
        let path = s(&f["file"]);
        let mut example = s(&f["finding"]).to_string();
        if let Some(sentence) = f["issue_sentence"].as_str().filter(|s| !s.is_empty()) {
            example += &format!("\nissue_sentence: {sentence}");
        }
        let mut artifact = path.to_string();
        match fs::symlink_metadata(r.clone.join(path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let content = run_cmd(
                    &r.clone,
                    "git",
                    &["cat-file", "-p", &format!("{tree}:{path}")],
                )?;
                example += &format!("\nDeleted {path}:\n{content}");
                artifact = rel.display().to_string();
            }
            other => {
                other.map_err(|e| config::io_error("cannot read", &r.clone.join(path), e))?;
            }
        }
        let finding = &f["finding"];
        let family = s(&f["family"]);
        let text = format!(
            r#"schema: 1
id: {id}
status: accepted
category: alien_code
title: {finding}
created_at: {day}
incident:
  pattern: {finding}
  what_went_wrong: "A coding agent wrote it and the ponytail pass cut it before delivery."
  root_cause: "The coding agent wrote more than the issue needed."
  rule_established: "Cut by the ponytail pass; it does not come back."
  evidence:
    - family: {family}
      example: {example}
      artifact: {artifact}
match:
  family: {family}
  artifact: {artifact}
"#,
            example = json!(example),
            artifact = json!(artifact)
        );
        let parent = file.parent().unwrap();
        fs::create_dir_all(parent).map_err(|e| config::io_error("mkdir", parent, e))?;
        fs::write(&file, text).map_err(|e| config::io_error("open", &file, e))?;
        append(&mut ev["tombstones"], json!(rel));
    }
    Ok(())
}

fn commit(r: &mut Run, ev: &mut V, unit: &str, found: &[V], title: &str) -> Res {
    ev["commits"] = V::Null;
    ev["tombstones"] = V::Null;
    tombstones(r, unit, found, ev)?;
    let cut = checks::snapshot(&r.clone)?;
    let mut message = format!("{title}\n");
    for f in found {
        message += &format!(
            "\n- {}: {} ({})",
            s(&f["file"]),
            s(&f["finding"]),
            s(&f["family"])
        );
    }
    let base = git(&r.clone, &["rev-parse", "HEAD"])?;
    let unit_title =
        s(&r.cfg["delivery"]["commit_message"]).replace("{title}", s(&r.issue["Title"]));
    let mut commits = Vec::<String>::new();
    for (tree, msg) in [(unit, unit_title), (cut.as_str(), message)] {
        let result = git(&r.clone, &["read-tree", tree]).and_then(|_| delivery::commit(r, &msg));
        match result {
            Ok(sha) => commits.push(sha),
            Err(e) => {
                git(&r.clone, &["reset", "-q", &base]).map_err(|reset| format!("{e}\n{reset}"))?;
                return Err(e);
            }
        }
    }
    r.cuts.push(commits[1].clone());
    r.head = commits[1].clone();
    ev["commits"] = json!(commits);
    Ok(())
}

pub fn run(r: &mut Run, ev: &mut V) -> Res {
    let (review, text) = review(r)?;
    apply(r, ev, review, &text)
}

pub fn apply(r: &mut Run, ev: &mut V, review: Review, text: &str) -> Res {
    let reported = cutter(r, ev, text)?;
    moved(&r.clone, &review.base, "the ponytail agent")?;
    let mut found = reported.clone();
    let mut rejected = Rejections::new();
    let mut why = judge(r, ev, &review, &mut found, &mut rejected)?;
    if why.is_empty() {
        sweep(r)?;
    }
    let mut verdicts = judged(r, &reported, &found, &rejected, &why);
    if why.is_empty() {
        why = hold(r, ev, &review, &mut found, &mut rejected)?;
    }
    if r.cfg["delivery"]["checks_may_commit"] != true {
        moved(&r.clone, &review.base, "the commands")?;
    }
    let kept = why.is_empty();
    for (f, v) in reported.iter().zip(verdicts.iter_mut()) {
        if v["Verdict"] == "" {
            v["Verdict"] = json!(if kept && found.contains(f) {
                "kept"
            } else {
                "discarded: checks failed"
            });
        }
    }
    ev["kept"] = json!(kept);
    ev["verdicts"] = json!(verdicts);
    if kept {
        let title =
            s(&r.cfg["ponytail"]["commit_message"]).replace("{n}", &found.len().to_string());
        let result = commit(r, ev, &review.unit, &found, &title);
        r.live(json!({"check":"commit","state":state(result.is_ok()),"note":title}));
        result?;
    } else {
        ev["reason"] = json!(why);
        let current = checks::Tree::capture(&r.clone, false)?;
        for path in r.before.changed(&current) {
            rejected.entry(path).or_insert_with(|| why.clone());
        }
        ev["rejected_files"] = rejected_files(&rejected);
        r.before.restore(&r.clone, None)?;
        git(&r.clone, &["reset", "-q"])?;
    }
    if !rejected.is_empty() {
        r.live(json!({"check":format!("put back {} files",rejected.len()),"state":"passed"}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_diagnostic_matches_whole_path() {
        for line in ["dryrun.go:1: broken", "run.go.bak", "d/run.go", r"d\run.go"] {
            assert!(!names(line, "run.go"))
        }
        for line in ["run.go:1: broken", "./run.go:2", "test run.go"] {
            assert!(names(line, "run.go"))
        }
    }
    #[test]
    fn tests_match_at_root_and_in_nested_packages() {
        assert!(matches_glob("**/*_test.go", "b_test.go"));
        assert!(matches_glob("**/*_test.go", "pkg/b_test.go"));
        assert!(!matches_glob("*_test.go", "pkg/b_test.go"));
    }
}
