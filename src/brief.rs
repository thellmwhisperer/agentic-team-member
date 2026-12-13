use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
pub const NAMES: &[&str] = &[
    "system-md",
    "brief-template",
    "fix-brief-template",
    "ponytail-brief-template",
    "ponytail-skill",
    "ponytail-review-skill",
    "rejection-message",
    "resume-prompt",
];
pub fn texts(c: &mut V, f: &V, from: &V) -> Res {
    for k in std::iter::once("system-prompt").chain(NAMES.iter().copied()) {
        let mut file = if k == "system-prompt" {
            from["system_prompt"].clone()
        } else {
            from["text_overrides"][k].clone()
        };
        if let Some(p) = f[k]
            .as_str()
            .filter(|v| k != "system-prompt" || !v.is_empty())
        {
            let path = preflight::absolute(p)?;
            let bytes = fs::read(&path).map_err(|e| {
                let op = if e.kind() == std::io::ErrorKind::IsADirectory {
                    "read"
                } else {
                    "open"
                };
                format!("--{k}: {}", config::io_error(op, &path, e))
            })?;
            file = json!({"file":path,"sha256":format!("{:x}",Sha256::digest(&bytes)),"text":String::from_utf8_lossy(&bytes)});
        }
        if !file.is_object() {
            continue;
        }
        c["texts"][k] = file["text"].clone();
        if k == "system-prompt" {
            c["system_prompt"] = file
        } else {
            c["text_overrides"][k] = file.clone();
            file.as_object_mut().unwrap().shift_remove("text");
            c["metadata"][k] = file
        }
    }
    let mut errors = Vec::new();
    for (k, name) in [
        ("system-md", "SYSTEM.md"),
        ("brief-template", "brief.md.tmpl"),
        ("ponytail-brief-template", "brief-ponytail.md.tmpl"),
        ("ponytail-skill", "skills/ponytail/SKILL.md"),
        ("ponytail-review-skill", "skills/ponytail-review/SKILL.md"),
        ("acp-skill", "acp-skill.md.tmpl"),
        ("resume-prompt", "resume-prompt.md.tmpl"),
    ] {
        match config::share(name) {
            Ok(text) if c["texts"][k].is_null() => c["texts"][k] = json!(text),
            Err(e) => errors.push(e),
            _ => (),
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    sort(&mut c["metadata"]);
    sort(&mut c["text_overrides"]);
    Ok(())
}
pub fn data(c: &V, issue: &V, dir: &Path) -> V {
    let mut v = json!({});
    let field = |key: &str| {
        key.split('_')
            .filter(|x| !x.is_empty())
            .map(|a| a[..1].to_uppercase() + &a[1..])
            .collect::<String>()
    };
    for key in [
        "harness",
        "model",
        "effort",
        "install",
        "test",
        "typecheck",
        "lint",
        "test_patterns",
        "docs_patterns",
        "compile",
    ] {
        v[field(key)] = c[key].clone();
    }
    v["E2E"] = json!(s(&c["e2e"]));
    v["Ponytail"] = c["ponytail_enabled"].clone();
    v["Delivery"] = c["delivery"]["command"].clone();
    // Go promotes the fields of embedded structs, so each of .Model,
    // .Agent.Model, .Config.Model and .Config.Agent.Model names the same value.
    for field in ["Harness", "Model", "Effort"] {
        v["Agent"][field] = v[field].clone();
    }
    for (key, group) in [
        ("ponytail", "PonytailRules"),
        ("checks", "Checks"),
        ("limits", "Limits"),
        ("delivery", "DeliveryRules"),
        ("decisions", "Decisions"),
    ] {
        if let Some(settings) = c[key].as_object() {
            for (k, val) in settings {
                v[group][field(k)] = val.clone()
            }
            if group != "Limits" {
                v["Policy"][group] = v[group].clone()
            }
        }
    }
    v["Config"] = v.clone();
    v["Issue"] = issue.clone();
    for key in ["Title", "Body", "Number", "Text"] {
        v[key] = issue[key].clone()
    }
    v["Scratch"] = json!(dir.join("worker-scratch"));
    v["Families"] = c["ponytail"]["families"].clone();
    v
}
// Only substitute actions from the template, never rescan the issue or a diff.
pub fn render(template: &str, values: &V) -> Res<String> {
    render_block(template, values, values, &BTreeMap::new())
}

// Locate the else and end belonging to this range, skipping nested actions.
// Only these template slices are rendered on each iteration, never values.
fn range_body(mut source: &str, line: usize) -> Res<(&str, &str, &str)> {
    let mut depth = 0;
    let mut body = None;
    let mut rest = source;
    while let Some((prefix, after)) = rest.split_once("{{") {
        let Some((tag, tail)) = after.split_once("}}") else {
            return Err(format!("template: brief:{line}: unclosed action"));
        };
        let part = &source[..source.len() - rest.len() + prefix.len()];
        let part = if tag.starts_with("- ") {
            part.trim_end()
        } else {
            part
        };
        rest = if tag.ends_with(" -") {
            tail.trim_start()
        } else {
            tail
        };
        match tag.trim_matches('-').split_whitespace().next() {
            Some("if" | "range") => depth += 1,
            Some("end") if depth == 0 => {
                return Ok(match body {
                    Some(before) => (before, part, rest),
                    None => (part, "", rest),
                });
            }
            Some("end") => depth -= 1,
            Some("else") if depth == 0 => {
                body = Some(part);
                source = rest;
            }
            _ => {}
        }
    }
    Err(format!("template: brief:{line}: unexpected EOF"))
}

fn render_block(template: &str, root: &V, dot: &V, vars: &BTreeMap<String, V>) -> Res<String> {
    let mut out = String::new();
    let mut rest = template;
    let mut conditions = vec![true];
    while let Some((prefix, body)) = rest.split_once("{{") {
        let line = template[..template.len() - body.len()].lines().count();
        let Some((tag, tail)) = body.split_once("}}") else {
            return Err(format!("template: brief:{line}: unclosed action"));
        };
        let active = *conditions.last().unwrap();
        if active {
            out += if tag.starts_with("- ") {
                prefix.trim_end()
            } else {
                prefix
            }
        }
        rest = if tag.ends_with(" -") {
            tail.trim_start()
        } else {
            tail
        };
        let tag = tag.trim_matches('-').trim();
        let get = |key: &str| {
            let mut path = key.trim().split('.');
            let start = match path.next().unwrap_or("") {
                "$" => root,
                "" => dot,
                name => vars.get(name).unwrap_or(&V::Null),
            };
            path.filter(|k| !k.is_empty()).fold(start, |v, k| &v[k])
        };
        if tag.starts_with("/*") {
            continue;
        }
        if let Some(expr) = tag.strip_prefix("range ") {
            let (body, empty, after) = range_body(rest, line)?;
            rest = after;
            if !active {
                continue;
            }
            let (binding, key) = expr.split_once(":=").unwrap_or(("", expr));
            let (index, item) = binding.split_once(',').unwrap_or(("", binding));
            let list = arr(get(key));
            if list.is_empty() {
                out += &render_block(empty, root, dot, vars)?;
            } else {
                let mut scope = vars.clone();
                for (i, value) in list.iter().enumerate() {
                    if !index.is_empty() {
                        scope.insert(index.trim().into(), json!(i));
                    }
                    if !item.is_empty() {
                        scope.insert(item.trim().into(), value.clone());
                    }
                    out += &render_block(body, root, value, &scope)?;
                }
            }
            continue;
        }
        if let Some(cond) = tag.strip_prefix("if ") {
            let (neg, cond) = cond
                .strip_prefix("not ")
                .map_or((false, cond), |v| (true, v));
            let truth = if let Some(expr) = cond.strip_prefix("eq ") {
                let (a, b) = expr.split_once(' ').unwrap_or(("", ""));
                get(a) == b.trim_matches('"')
            } else {
                let v = get(cond);
                v == true
                    || !arr(v).is_empty()
                    || !s(v).is_empty()
                    || v.as_i64().is_some_and(|x| x != 0)
            };
            conditions.push(active && (truth != neg));
            continue;
        }
        if tag == "else" || tag == "end" {
            if conditions.len() == 1 {
                return Err(format!("template: brief:{line}: unexpected {{{{{tag}}}}}"));
            }
            let was = conditions.pop().unwrap();
            if tag == "else" {
                conditions.push(!was && *conditions.last().unwrap())
            }
            continue;
        }
        if !active {
            continue;
        }
        let (fun, k) = tag.split_once(' ').unwrap_or(("", tag));
        let v = get(k);
        match fun {
            "cmd" | "code" => {
                let txt = if fun == "cmd" {
                    s(v).into()
                } else {
                    strings(v).join("`, `")
                };
                if txt.is_empty() {
                    out += "none"
                } else {
                    out += &format!("`{txt}`")
                }
            }
            "" if k.starts_with(['.', '$']) && !v.is_null() => {
                if let Some(t) = v.as_str() {
                    out += t
                } else {
                    out += &v.to_string()
                }
            }
            "" if k.starts_with('.') => {
                return Err(format!(
                    "template: brief:{line}:{}: executing \"brief\" at <{k}>: can't evaluate field {} in type struct {{ run.Issue; config.Config; Scratch string }}",
                    prefix.lines().last().unwrap_or("").len() + 2,
                    &k[1..]
                ));
            }
            _ => {
                return Err(format!(
                    "template: brief:{line}: function {:?} not defined",
                    if fun.is_empty() { k } else { fun }
                ));
            }
        }
    }
    if conditions.len() > 1 {
        return Err(format!(
            "template: brief:{}: unexpected EOF",
            template.lines().count()
        ));
    }
    out += rest;
    Ok(out)
}
