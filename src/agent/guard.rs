//! Inspect logged tool inputs. No shell or worker code is evaluated here.
use super::*;

fn writes(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "write"
            | "edit"
            | "write_file"
            | "edit_file"
            | "write_to_file"
            | "replace_file_content"
            | "multi_replace_file_content"
    )
}
fn changes(name: &str) -> bool {
    writes(name) || matches!(name, "file_change" | "delete" | "move")
}
fn paths<'a>(input: &'a Value, writing: bool, out: &mut Vec<&'a str>) {
    match input {
        Value::String(v) => out.push(v),
        Value::Array(a) => {
            for v in a {
                paths(v, writing, out)
            }
        }
        Value::Object(o) => {
            let mut keys = o.keys().collect::<Vec<_>>();
            keys.sort_unstable();
            for k in keys {
                if writing
                    && matches!(
                        k.as_str(),
                        "content"
                            | "old_string"
                            | "new_string"
                            | "oldString"
                            | "newString"
                            | "oldText"
                            | "newText"
                            | "fileText"
                    )
                {
                    continue;
                }
                paths(&o[k], writing, out)
            }
        }
        _ => {}
    }
}
fn clean(p: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for c in p.components() {
        if c == std::path::Component::ParentDir {
            clean.pop();
        } else {
            clean.push(c)
        }
    }
    clean
}
fn allowed(p: &Path, call: &Call) -> bool {
    p.starts_with(call.clone)
        || !call.scratch.as_os_str().is_empty() && p.starts_with(&call.scratch)
}
fn outside(path: &str, call: &Call) -> bool {
    if path.as_bytes().get(1..3) == Some(b":/") && path.as_bytes()[0].is_ascii_alphabetic() {
        return true;
    }
    let home;
    let path = if path == "~" || path.starts_with("~/") {
        let Ok(root) = std::env::var("HOME") else {
            return true;
        };
        if root.is_empty() {
            return true;
        }
        home = format!("{}{}", root, &path[1..]);
        &home
    } else {
        path
    };
    let p = clean(Path::new(path));
    p.is_absolute()
        && !matches!(shown(&p), "/dev/null" | "/dev/stdout" | "/dev/stderr")
        && !allowed(&p, call)
}
fn reach(call: &Call, name: &str, cmd: &str, ps: &[&str]) -> String {
    let reason = if !cmd.is_empty() {
        if !shell_writes(cmd).iter().any(|d| outside(d, call)) {
            return String::new();
        }
        cmd.to_owned()
    } else {
        if !changes(name) || !ps.iter().any(|d| outside(d, call)) {
            return String::new();
        }
        ps.join(" ")
    };
    format!("{name} {}", reason.chars().take(200).collect::<String>())
}
fn tool(call: &Call, name: &str, input: &Value) -> String {
    let mut ps = Vec::new();
    let command = if name.eq_ignore_ascii_case("bash") || name.eq_ignore_ascii_case("shell") {
        s(&input["command"])
    } else {
        ""
    };
    if changes(name) {
        paths(input, writes(name), &mut ps)
    }
    reach(call, name, command, &ps)
}
fn commands(u: &Value) -> Vec<&str> {
    let mut list = arr(&u["content"])
        .iter()
        .filter(|v| v["content"]["type"] == "text")
        .filter_map(|v| s(&v["content"]["text"]).strip_prefix("$ "))
        .collect::<Vec<_>>();
    if let Some(cmd) = u["rawInput"]["command"].as_str() {
        list.push(cmd)
    }
    list
}
pub fn agy_path(u: &Value) -> &str {
    let p = &u["tool_info"]["parameters"];
    if u["tool_name"] == "run_command" && !s(&p["CommandLine"]).is_empty() {
        return s(&p["CommandLine"]);
    }
    first(&[s(&p["Path"]), s(&p["TargetFile"]), s(&p["AbsolutePath"])])
}
pub fn check(call: &Call, e: &Value, cursor: Option<(&str, &Value)>) -> String {
    match (call.harness, s(&e["type"])) {
        ("cursor", "tool_call") => {
            cursor.map_or_else(String::new, |(name, v)| tool(call, name, &v["args"]))
        }
        ("codex", _) => {
            let item = &e["item"];
            match s(&item["type"]) {
                "command_execution" => reach(call, "shell", s(&item["command"]), &[]),
                "mcp_tool_call" => tool(call, s(&item["tool"]), &item["arguments"]),
                "file_change" => reach(
                    call,
                    "file_change",
                    "",
                    &arr(&item["changes"])
                        .iter()
                        .map(|v| s(&v["path"]))
                        .collect::<Vec<_>>(),
                ),
                _ => String::new(),
            }
        }
        ("pi", "tool_execution_start") => tool(call, s(&e["toolName"]), &e["args"]),
        ("opencode", "tool_use") => tool(call, s(&e["part"]["tool"]), &e["part"]["state"]["input"]),
        ("antigravity", _)
            if e["event"] == "step_update" && e["step_update"]["step_type"] == "tool" =>
        {
            let u = &e["step_update"];
            let name = s(&u["tool_name"]);
            let target = agy_path(u);
            reach(
                call,
                name,
                if name == "run_command" { target } else { "" },
                &[target],
            )
        }
        ("hermes", _) if e["method"] == "session/update" => {
            let u = &e["params"]["update"];
            let name = s(&u["kind"]);
            let reason = tool(call, name, &u["rawInput"]);
            if !reason.is_empty() {
                return reason;
            }
            for loc in arr(&u["locations"]) {
                let violation = reach(call, name, "", &[s(&loc["path"])]);
                if !violation.is_empty() {
                    return violation;
                }
            }
            commands(u)
                .iter()
                .map(|cmd| reach(call, name, cmd, &[]))
                .find(|r| !r.is_empty())
                .unwrap_or_default()
        }
        (_, "assistant" | "message_end") => arr(&e["message"]["content"])
            .iter()
            .filter(|b| matches!(s(&b["type"]), "tool_use" | "toolCall"))
            .map(|b| {
                tool(
                    call,
                    s(&b["name"]),
                    b.get("input").unwrap_or(&b["arguments"]),
                )
            })
            .find(|r| !r.is_empty())
            .unwrap_or_default(),
        _ => String::new(),
    }
}
fn inside(call: &Call, u: &Value) -> bool {
    let restricted = call.cfg["sandbox"]["write_allowed"].is_array();
    if !restricted && changes(s(&u["kind"])) {
        return true;
    }
    let mut paths = arr(&u["locations"])
        .iter()
        .map(|v| s(&v["path"]))
        .collect::<Vec<_>>();
    if let Some(o) = u["rawInput"].as_object() {
        for (key, v) in o {
            if key == "cwd" || key.to_ascii_lowercase().contains("path") {
                paths.extend(v.as_str());
                paths.extend(arr(v).iter().filter_map(Value::as_str));
            }
        }
    }
    paths
        .iter()
        .all(|p| allowed(&clean(&call.clone.join(p)), call))
        && (!restricted
            || commands(u)
                .iter()
                .all(|cmd| reach(call, "", cmd, &[]).is_empty()))
}
pub fn permit(call: &Call, params: &Value) -> Value {
    let mut kind = s(&call.cfg["harnesses"]["acp_permissions"]);
    if kind.is_empty() || kind == "by_path" {
        kind = if inside(call, &params["toolCall"]) {
            "allow_once"
        } else {
            "reject_once"
        }
    }
    for option in arr(&params["options"]) {
        if option["kind"] == kind {
            return json!({"outcome":{"outcome":"selected","optionId":s(&option["optionId"])}});
        }
    }
    json!({"outcome":{"outcome":"cancelled"}})
}

fn flagged(words: &[String], flags: &[&str], dest: &mut Vec<String>) {
    for (i, word) in words.iter().enumerate() {
        for &f in flags {
            if let Some(v) = word.strip_prefix(f) {
                if v.is_empty() {
                    dest.extend(words.get(i + 1).cloned())
                } else {
                    dest.push(v.trim_start_matches('=').into())
                }
            }
        }
    }
}
fn command(words: &[String], dest: &mut Vec<String>) {
    let Some(exe) = words.first() else { return };
    match exe.rsplit('/').next().unwrap() {
        "command" | "exec" | "env" => {
            for i in 1..words.len() {
                command(&words[i..], dest)
            }
        }
        "sh" | "bash" | "zsh" => {
            for arg in &words[1..] {
                dest.extend(shell_writes(arg))
            }
        }
        "tee" | "touch" | "mkdir" | "rm" | "rmdir" | "mv" | "truncate" | "unlink" => {
            dest.extend_from_slice(&words[1..])
        }
        "cp" | "ln" | "install" | "rsync" => {
            if !exe.ends_with("rsync") {
                flagged(words, &["-t", "--target-directory"], dest)
            }
            dest.push(words.last().unwrap().clone());
        }
        "curl" | "wget" => flagged(words, &["-o", "-O"], dest),
        "sed" | "perl" => {
            let mut operands = Vec::new();
            let mut inplace = false;
            let mut script = false;
            let mut args = words[1..].iter();
            while let Some(w) = args.next() {
                if let Some(flag) = ["-e", "-f", "--expression", "--file"]
                    .iter()
                    .find(|f| w.starts_with(**f))
                {
                    script = true;
                    if w == flag {
                        args.next();
                    }
                } else if w.starts_with('-') {
                    inplace |=
                        w.starts_with("--in-place") || (!w.starts_with("--") && w.contains('i'));
                } else if !w.is_empty() {
                    operands.push(w.clone())
                }
            }
            if inplace {
                dest.extend(operands.into_iter().skip(usize::from(!script)))
            }
        }
        _ => {}
    }
}
/// Collect shell destinations without executing substitutions. Handles
/// redirections inside process substitutions separately from their outer word.
fn shell_writes(cmd: &str) -> Vec<String> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .expect("bundled shell grammar");
    let Some(tree) = parser.parse(cmd, None) else {
        return Vec::new();
    };
    let root = tree.root_node();
    if root.has_error() {
        return Vec::new();
    }
    let mut dest = Vec::new();
    visit(root, cmd, &mut dest);
    dest
}

fn visit(node: tree_sitter::Node<'_>, src: &str, dest: &mut Vec<String>) {
    let mut cursor = node.walk();
    match node.kind() {
        "file_redirect" => {
            if node
                .children(&mut cursor)
                .any(|c| matches!(c.kind(), ">" | ">>" | ">|" | "<>" | "&>" | "&>>" | ">&"))
                && let Some(path) = node.child_by_field_name("destination")
            {
                dest.push(word(path, src))
            }
        }
        "command" => {
            let mut words = Vec::new();
            if let Some(name) = node.child_by_field_name("name") {
                words.push(word(name, src))
            }
            words.extend(
                node.children_by_field_name("argument", &mut cursor)
                    .map(|v| word(v, src)),
            );
            command(&words, dest);
        }
        _ => {}
    }
    for child in node.named_children(&mut cursor) {
        visit(child, src, dest)
    }
}

fn word(node: tree_sitter::Node<'_>, src: &str) -> String {
    let text = &src[node.byte_range()];
    match node.kind() {
        "command_name" | "string" | "concatenation" => node
            .named_children(&mut node.walk())
            .map(|c| word(c, src))
            .collect(),
        "simple_expansion" | "expansion" => {
            if node
                .named_child(0)
                .is_some_and(|v| &src[v.byte_range()] == "HOME")
            {
                std::env::var("HOME").unwrap_or_default()
            } else {
                "$".into()
            }
        }
        "process_substitution" | "command_substitution" | "arithmetic_expansion" => "$".into(),
        "raw_string" => text[1..text.len() - 1].into(),
        "ansi_c_string" => text[2..text.len() - 1].into(),
        _ => {
            let mut chars = text.chars();
            let mut result = String::new();
            while let Some(ch) = chars.next() {
                if ch == '\\'
                    && let Some(next) = chars.next()
                {
                    if next != '\n' {
                        result.push(next)
                    }
                } else {
                    result.push(ch)
                }
            }
            result
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_destination_examples() {
        for command in [
            "cp -t/elsewhere a",
            "printf x > /elsewhere",
            "echo x >> /elsewhere",
            "cat 2> /elsewhere",
            "cmd=(a b); touch /elsewhere",
            "VALUE=1 cp a /elsewhere",
            "cat > >(cat > /elsewhere)",
            "echo $(touch /elsewhere)",
            "command cp a /elsewhere",
            "exec cp a /elsewhere",
            "bash -o pipefail -c 'cp a /elsewhere'",
            "env -u DEBUG cp a /elsewhere",
            "curl -o /elsewhere https://example.com",
            "ln -t /elsewhere a",
            "install -t /elsewhere a",
            "sed -i '' 's/a/b/' /elsewhere",
            "perl -pi -e 's/a/b/' '/elsewhere/x y'",
            "echo x >& /elsewhere",
            "cat > >(tee /elsewhere)",
            "env LANG=C bash -lc 'touch /elsewhere'",
        ] {
            assert!(
                shell_writes(command)
                    .iter()
                    .any(|p| p.starts_with("/elsewhere")),
                "{command}"
            )
        }
        for command in [
            "cat <(printf x)",
            "cat < /elsewhere",
            "echo 'cat >/elsewhere'",
            "cat > local <<'EOF'\ncat > /elsewhere\nEOF",
            "curl https://example.com",
            "sed -i '' '1s@/foo@/bar@' x",
            "printf x > >(cat)",
            "cp /elsewhere here",
            "sed -i -e 's/a/b/' -f /elsewhere x",
        ] {
            assert!(
                !shell_writes(command).iter().any(|p| p.starts_with('/')),
                "{command}"
            )
        }
    }
}
