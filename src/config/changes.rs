//! The check against the original base follows renames and only discounts
//! tests removed by accepted cuts, never the worker's own deletions.
//! It runs only when a test name of the base is missing from the work.
use crate::{git, strings};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use tree_sitter::{Node, Parser};

pub fn check_changes(
    clone: &Path,
    base: &str,
    issue: Option<&str>,
    need_change: bool,
    cfg: &Value,
    cuts: &[String],
) -> Result<(), String> {
    git(clone, &["add", "-A"])?;
    let verify = || {
        let names = git(
            clone,
            &[
                "diff",
                "--cached",
                "--name-only",
                "--no-renames",
                "-z",
                base,
            ],
        )?;
        let rules = &cfg["checks"];
        if need_change && rules["require_change"] == true && names.is_empty() {
            return Err("no change to prove".into());
        }
        let patterns = strings(&cfg["test_patterns"]);
        if let Some(issue) =
            issue.filter(|_| rules["guard_test_count"] == true && !patterns.is_empty())
        {
            let removed = removals(&strings(&rules["removal_phrases"]), issue)?;
            let go = strings(&rules["test_count_languages"]).contains(&"go");
            Inventory {
                clone,
                patterns,
                removed,
                go,
            }
            .compare(base, cuts)?;
        }
        Ok(())
    };
    let result: Result<(), String> = verify();
    let reset = git(clone, &["reset", "-q"]).map(|_| ());
    match (result, reset) {
        (Err(e), Err(r)) => Err(format!("{e}\n{r}")),
        (v, w) => v.and(w),
    }
}

fn removals(phrases: &[&str], mut issue: &str) -> Result<HashSet<String>, String> {
    let mut removed = HashSet::new();
    if phrases.is_empty() {
        return Ok(removed);
    }
    let words = phrases
        .iter()
        .map(|p| {
            p.split_whitespace()
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join(r"[ \t]+")
        })
        .collect::<Vec<_>>()
        .join("|");
    let pattern=Regex::new(&format!(r#"(?im)(?:^[ \t]*(?:[-*][ \t]+)?|[.!?][ \t]+|[ \t]+and[ \t]+)(?:{words})[ \t]+(?:\x60([^\x60]+)\x60|"([^"]+)"|([[:alnum:]_/-]+))([.!](?:[ \t]|$)|[ \t]*$)"#)).map_err(crate::err)?;
    while let Some(m) = pattern.captures(issue) {
        for n in 1..=3 {
            if let Some(name) = m.get(n) {
                removed.insert(name.as_str().to_owned());
            }
        }
        issue = &issue[m.get(4).unwrap().start()..];
    }
    Ok(removed)
}

/// The kind of a test and its full name, or nothing when its name cannot be read.
type Test = Option<(&'static str, String)>;
struct Change {
    from: String,
    to: String,
    before: Vec<Test>,
    after: Vec<Test>,
}
struct Count {
    from: String,
    before: usize,
    after: usize,
}
struct Inventory<'a> {
    clone: &'a Path,
    patterns: Vec<&'a str>,
    removed: HashSet<String>,
    go: bool,
}
impl Inventory<'_> {
    /// Whether every test name of the base is in the work as many times,
    /// whatever changed test file holds it.
    fn kept(&self, base: &str) -> Result<bool, String> {
        let all = Inventory {
            patterns: self.patterns.clone(),
            removed: HashSet::new(),
            ..*self
        };
        let mut before = vec![];
        let mut after = HashMap::<_, usize>::new();
        for c in all.changes(base, "")? {
            before.extend(c.before);
            for test in c.after.into_iter().flatten() {
                *after.entry(test).or_default() += 1;
            }
        }
        for test in before {
            match test.and_then(|t| after.get_mut(&t)) {
                Some(left) if *left > 0 => *left -= 1,
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
    fn compare(&self, base: &str, cuts: &[String]) -> Result<(), String> {
        // An error here comes up again in the count below, which reports it.
        if self.kept(base) == Ok(true) {
            return Ok(());
        }
        let mut required = Vec::<Count>::new();
        let mut tracked = HashMap::new();
        let mut previous = base;
        let versions = cuts
            .iter()
            .flat_map(|c| [format!("{c}^"), c.to_owned()])
            .chain([String::new()])
            .collect::<Vec<_>>();
        for (i, rev) in versions.iter().enumerate() {
            let changes = self.changes(previous, rev)?;
            let mut next = tracked.clone();
            for c in &changes {
                next.remove(&c.from);
            }
            for c in changes {
                let (before, after) = (c.before.len(), c.after.len());
                let index = *tracked.get(&c.from).unwrap_or(&required.len());
                if index == required.len() {
                    required.push(Count {
                        from: c.from,
                        before,
                        after: 0,
                    });
                }
                let p = &mut required[index];
                if i % 2 == 1 {
                    p.before -= p.before.min(before).saturating_sub(after)
                }
                p.after = after;
                next.insert(c.to, index);
            }
            tracked = next;
            previous = rev;
        }
        for c in required {
            if c.after < c.before {
                return Err(format!(
                    "the test file {} loses tests: {} before, {} after",
                    c.from, c.before, c.after
                ));
            }
        }
        Ok(())
    }
    fn tests(&self, rev: &str, path: &str, absent: bool) -> Result<Vec<Test>, String> {
        if absent || !self.go || !path.ends_with(".go") {
            return Ok(vec![]);
        }
        let text = git(self.clone, &["show", &format!("{rev}:{path}")])?;
        find_tests(&text, &self.removed)
    }
    fn changes(&self, base: &str, rev: &str) -> Result<Vec<Change>, String> {
        let patterns = self
            .patterns
            .iter()
            .map(|g| format!(":(glob){g}"))
            .collect::<Vec<_>>();
        let mut args = vec![
            "diff",
            "--name-status",
            "-M",
            "-z",
            base,
            if rev.is_empty() { "--cached" } else { rev },
            "--",
        ];
        args.extend(patterns.iter().map(String::as_str));
        let output = git(self.clone, &args)?;
        let mut fields = output.split_terminator('\0');
        let mut changes = vec![];
        while let Some(kind) = fields.next() {
            let Some(from) = fields.next() else { break };
            let to = if kind.starts_with('R') {
                fields.next().unwrap_or(from)
            } else {
                from
            };
            let before = self.tests(base, from, kind == "A");
            let after = self.tests(rev, to, kind == "D");
            let (before, after) = match (before, after) {
                (Ok(a), Ok(b)) => (a, b),
                (a, b) => {
                    return Err(format!(
                        "count tests in {from}: {}",
                        [a.err(), b.err()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join("\n")
                    ));
                }
            };
            changes.push(Change {
                from: from.to_owned(),
                to: to.to_owned(),
                before,
                after,
            });
        }
        Ok(changes)
    }
}
fn find_tests(src: &str, removed: &HashSet<String>) -> Result<Vec<Test>, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_go::LANGUAGE.into())
        .map_err(crate::err)?;
    let tree = parser.parse(src, None).ok_or("could not parse Go source")?;
    let root = tree.root_node();
    if root.has_error() {
        if src.ends_with("\nfunc") {
            return Err(format!(
                "{}:5: expected 'IDENT', found 'EOF'",
                src.lines().count()
            ));
        }
        let mut node = root;
        while let Some(child) = (0..node.child_count())
            .filter_map(|i| node.child(i))
            .find(Node::has_error)
        {
            node = child
        }
        let pos = node.start_position();
        return Err(format!(
            "{}:{}: invalid Go syntax",
            pos.row + 1,
            pos.column + 1
        ));
    }
    if !(0..root.named_child_count())
        .filter_map(|i| root.named_child(i))
        .any(|n| n.kind() == "package_clause")
    {
        return Err("1:1: expected 'package'".to_owned());
    }
    Ok(walk(root, src, removed, ""))
}
/// A test's own name, if it can be read, and its body.
fn identity<'a>(node: Node<'a>, src: &str) -> Option<(Option<String>, Node<'a>)> {
    let text = |n: Node<'_>| &src[n.byte_range()];
    match node.kind() {
        "function_declaration" => {
            let name = text(node.child_by_field_name("name")?);
            if !name.starts_with("Test") {
                return None;
            }
            Some((Some(name.into()), node.child_by_field_name("body")?))
        }
        "call_expression" => {
            let fun = node.child_by_field_name("function")?;
            if fun.kind() != "selector_expression"
                || text(fun.child_by_field_name("operand")?) != "t"
                || text(fun.child_by_field_name("field")?) != "Run"
            {
                return None;
            }
            let args = node.child_by_field_name("arguments")?;
            let mut values = (0..args.named_child_count())
                .filter_map(|i| args.named_child(i))
                .filter(|a| a.kind() != "comment");
            let literal = values.next()?;
            let body = values.next()?;
            if values.next().is_some() {
                return None;
            }
            let name = match literal.kind() {
                "interpreted_string_literal" => {
                    serde_json::from_str::<String>(text(literal)).ok()
                }
                "raw_string_literal" => Some(text(literal).trim_matches(char::from(96)).to_owned()),
                _ => None,
            };
            Some((name, body))
        }
        _ => None,
    }
}
fn walk(node: Node<'_>, src: &str, removed: &HashSet<String>, parent: &str) -> Vec<Test> {
    if let Some((name, body)) = identity(node, src) {
        let own = name.as_deref().unwrap_or_default();
        let full = if parent.is_empty() {
            own.to_owned()
        } else {
            format!("{parent}/{own}")
        };
        if !own.is_empty() && (removed.contains(own) || removed.contains(&full)) {
            return vec![];
        }
        let mut tests = walk(body, src, removed, &full);
        if name.is_none() {
            tests.fill(None)
        }
        tests.push(name.map(|_| (node.kind(), full)));
        return tests;
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .flat_map(|child| walk(child, src, removed, parent))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_calls_and_nested_tests() {
        let src = r#"package b
func TestCheckout(t *testing.T) {
  t.Run("outer", func(t *testing.T) { t.Run("inner", func(t *testing.T) {}) })
  worker.Run("helper", func(){})
  t.Run(dynamic, cb)
}
// t.Run("literal", f)"#;
        assert_eq!(find_tests(src, &HashSet::new()).unwrap().len(), 4);
        let authorized = removals(
            &["delete subtest"],
            r#"Delete subtest "TestCheckout/outer". Keep TestCheckout."#,
        )
        .unwrap();
        assert_eq!(find_tests(src, &authorized).unwrap().len(), 2);
    }
    #[test]
    fn removals_are_sentences() {
        let names = removals(
            &["remove subtest"],
            "Do not remove subtest one. Remove subtest two. Remove subtest three.",
        )
        .unwrap();
        assert_eq!(
            names,
            HashSet::from(["two".to_string(), "three".to_string()])
        );
    }
}
