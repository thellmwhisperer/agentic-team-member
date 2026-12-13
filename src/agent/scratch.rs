use super::*;
use std::os::unix::fs::PermissionsExt;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Remove links as links. The worker may have made entire directory trees read-only.
pub(super) fn clear(path: &Path) -> io::Result<()> {
    let md = match path.symlink_metadata() {
        Ok(md) => md,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !md.is_dir() {
        return fs::remove_file(path);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    for child in fs::read_dir(path)? {
        clear(&child?.path())?
    }
    fs::remove_dir(path)
}
pub fn remove_scratch(dir: &Path) {
    let path = dir.join("worker-scratch");
    if path.symlink_metadata().is_err() {
        return;
    }
    let outcome = match clear(&path) {
        Ok(()) => "passed <nil>".to_owned(),
        Err(e) => format!("failed {e}"),
    };
    if let Ok(mut f) = OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join("scratch-cleanup.log"))
    {
        let now = OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .unwrap()
            .format(&Rfc3339)
            .unwrap();
        let _ = writeln!(f, "{now} {outcome}");
    }
}
fn expired(dir: &Path, history: &[Value], cutoff: OffsetDateTime) -> Option<bool> {
    let name = dir.file_name()?.to_str()?;
    if let Some(row) = history.iter().find(|r| r["run"] == name) {
        let ended = OffsetDateTime::parse(s(&row["ended"]), &Rfc3339).ok()?;
        return Some(
            ended.year() > 1
                && (row["outcome"] == "passed"
                    || row["outcome"] == "failed"
                        && (row["reason"] == "stopped by operator" || ended < cutoff)),
        );
    }
    let path = dir.join("report.json");
    let report: Value = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    if arr(&report["decisions"])
        .iter()
        .any(|d| s(&d["answer"]).is_empty())
    {
        return Some(false);
    }
    if report["reason"] == "stopped by operator" {
        return Some(true);
    }
    if !s(&report["failed_node"]).is_empty() {
        return Some(OffsetDateTime::from(path.metadata().ok()?.modified().ok()?) < cutoff);
    }
    Some(
        !arr(&report["units"]).is_empty()
            && arr(&report["nodes"]).iter().any(|n| {
                n["name"] == "delivery" && matches!(s(&n["result"]), "passed" | "skipped")
            }),
    )
}
pub fn sweep(runs: &Path, history: &[Value], retention_ns: u64) {
    let cutoff = OffsetDateTime::now_utc() - Duration::from_nanos(retention_ns);
    for item in fs::read_dir(runs).into_iter().flatten().flatten() {
        let dir = item.path();
        if item.file_type().is_ok_and(|t| t.is_dir())
            && dir.join("worker-scratch").symlink_metadata().is_ok()
            && expired(&dir, history, cutoff) == Some(true)
        {
            remove_scratch(&dir)
        }
    }
}
