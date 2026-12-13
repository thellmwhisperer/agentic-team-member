//! Offline substitutes for the CLI programs used by the repository scripts.
use std::{env, fs, io::Write, path::Path};
fn var(k: &str) -> String {
    env::var(k).unwrap_or_default()
}
fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
    args.windows(2).find(|p| p[0] == flag).map_or("", |p| &p[1])
}
pub fn fixture() -> Option<i32> {
    let argv = env::args().collect::<Vec<_>>();
    let args = &argv[1..];
    match Path::new(&argv[0]).file_name()?.to_str()? {
        "gh" => Some(gh(args)),
        _ => None,
    }
}
fn gh(args: &[String]) -> i32 {
    let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(var("FAKE_GH_LOG"))
    else {
        return 2;
    };
    writeln!(f, "{}", args.join(" ")).unwrap();
    drop(f);
    if !var("FAKE_GH_FAIL").is_empty() {
        return 1;
    }
    if args.first().is_some_and(|s| s == "api") {
        if args.get(1).is_some_and(|s| !s.ends_with("/commits")) {
            println!("{}", var("FAKE_GH_TOTAL"));
            return 0;
        }
        let limit = if args.iter().any(|s| s == "--paginate") {
            250
        } else {
            100
        };
        println!(
            "{}",
            var("FAKE_GH_COMMITS")
                .trim_end_matches('\n')
                .split('\n')
                .take(limit)
                .collect::<Vec<_>>()
                .join("\n")
        );
        return 0;
    }
    match after(args, "--json") {
        "headRefOid" => println!("{}", var("FAKE_GH_HEAD_READ")),
        fields if fields.contains("comments") => print!("{}", var("FAKE_GH_COMMENTS")),
        "body" => println!("{}", var("FAKE_GH_BODY")),
        "headRefName,files" => print!("{}", var("FAKE_GH_FILES")),
        fields if fields.contains("labels") => print!("{}", var("FAKE_GH_LABELS")),
        _ => (),
    }
    let head = after(args, "--match-head-commit");
    if !head.is_empty() && head != var("FAKE_GH_HEAD") {
        eprintln!("head moved");
        return 1;
    }
    0
}
pub fn published() -> crate::Res {
    use crate::commands::release::{contents, release};
    let args = env::args().skip(2).collect::<Vec<_>>();
    assert!(args[0].starts_with("http://127.0.0.1:"));
    let rel = release(&args[0], &format!("tags/{}", args[1]))?;
    let (bin, texts) = contents(&rel)?;
    fs::write(&args[2], bin).map_err(crate::err)?;
    println!(
        "{}",
        serde_json::json!({"texts":texts.keys().collect::<Vec<_>>()})
    );
    Ok(())
}
