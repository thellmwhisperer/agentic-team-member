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
            | "notebookedit"
    )
}
fn changes(name: &str) -> bool {
    writes(name) || matches!(name, "file_change" | "delete" | "move")
}
/// A string whose key names no path is a note or a piece of text. It only
/// counts when it cannot be read as relative to a folder.
fn paths<'a>(input: &'a Value, writing: bool, named: bool, out: &mut Vec<&'a str>) {
    match input {
        Value::String(v) if named || v.starts_with(['/', '~']) || drive(v) => out.push(v),
        Value::Array(a) => {
            for v in a {
                paths(v, writing, named, out)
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
                            | "new_source"
                    )
                {
                    continue;
                }
                let named = k.to_ascii_lowercase().contains("path");
                paths(&o[k], writing, named, out)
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
fn allowed(p: &Path, clone: &Path, scratch: &Path) -> bool {
    p.starts_with(clone) || !scratch.as_os_str().is_empty() && p.starts_with(scratch)
}
fn drive(path: &str) -> bool {
    path.as_bytes().get(1..3) == Some(b":/") && path.as_bytes()[0].is_ascii_alphabetic()
}
/// The folder a command is in, or `None` when the log does not tell it.
type Folder = Option<PathBuf>;
fn start(call: &Call, input: &Value) -> Folder {
    let own = ["workdir", "Cwd", "workingDirectory"].map(|k| s(&input[k]));
    place(&Some(call.clone.into()), first(&own))
}
/// The path a call names from its folder. `None` when that depends on a value
/// the log does not have, which `word` leaves as `$`.
fn place(folder: &Folder, path: &str) -> Folder {
    if drive(path) {
        return Some(Path::new("/").join(path));
    }
    if path == "~" || path.starts_with("~/") {
        let home = crate::launch::variable("HOME").unwrap_or_default();
        return Some(format!("{home}/{}", &path[1..]).into());
    }
    if path.starts_with('/') {
        return Some(path.into());
    }
    let whole = folder.as_ref()?.join(path);
    let unknown = path.starts_with('$')
        || whole
            .components()
            .skip_while(|c| !c.as_os_str().to_string_lossy().contains('$'))
            .any(|c| c == std::path::Component::ParentDir);
    (!unknown).then_some(whole)
}
/// Follow every link of the part of a path that exists. Names that do not
/// exist yet stay as written.
fn resolve(path: &Path) -> PathBuf {
    let names = |p: &Path| {
        let names = p.components().rev().map(|c| c.as_os_str().to_owned());
        names.filter(|c| c != ".").collect::<Vec<_>>()
    };
    let mut left = names(path);
    let mut real = PathBuf::new();
    let mut links = 0;
    while let Some(name) = left.pop() {
        if name == ".." {
            real.pop();
            continue;
        }
        real.push(name);
        // A loop of links has no end: stop where Linux does.
        if links < 40
            && let Ok(target) = real.read_link()
        {
            links += 1;
            real.pop();
            left.extend(names(&target));
        }
    }
    real
}
/// `follow` is false for a call that changes the last name itself, such as
/// `rm` of a link, and not what it points to.
fn outside(p: &Path, follow: bool, call: &Call) -> bool {
    let real = match (p.parent(), p.file_name()) {
        (Some(parent), Some(name)) if !follow => resolve(parent).join(name),
        _ => resolve(p),
    };
    let device = |p: &Path| matches!(shown(p), "/dev/null" | "/dev/stdout" | "/dev/stderr");
    !device(&clean(p))
        && !device(&real)
        && !allowed(&real, &resolve(call.clone), &resolve(&call.scratch))
}
fn leaves(call: &Call, folder: &Folder, name: &str, path: &str) -> bool {
    let follow = !matches!(name, "delete" | "move");
    place(folder, path).is_some_and(|p| outside(&p, follow, call))
}
fn reach(call: &Call, name: &str, cmd: &str, ps: &[&str]) -> String {
    reach_from(call, &mut start(call, &Value::Null), name, cmd, ps)
}
fn reach_from(call: &Call, folder: &mut Folder, name: &str, cmd: &str, ps: &[&str]) -> String {
    let reason = if !cmd.is_empty() {
        let writes = shell_writes(cmd, folder);
        if !writes.iter().any(|(p, follow)| outside(p, *follow, call)) {
            return String::new();
        }
        cmd.to_owned()
    } else {
        if !changes(name) || !ps.iter().any(|d| leaves(call, folder, name, d)) {
            return String::new();
        }
        ps.join(" ")
    };
    format!("{name} {}", reason.chars().take(200).collect::<String>())
}
/// Claude's shell keeps its folder from one call to the next, unless the call
/// fails or ends outside the clone.
#[derive(Default)]
pub struct Kept {
    folder: Folder,
    calls: Vec<(String, Folder)>,
}
impl Kept {
    pub fn new(call: &Call) -> Self {
        Self {
            folder: start(call, &Value::Null),
            calls: Vec::new(),
        }
    }
    fn tool(&mut self, call: &Call, id: &str, name: &str, input: &Value) -> String {
        self.calls.push((id.into(), self.folder.clone()));
        let reason = tool_from(call, &mut self.folder, name, input);
        if let Some(folder) = &mut self.folder {
            *folder = resolve(folder);
            if !folder.starts_with(resolve(call.clone)) {
                *folder = call.clone.into()
            }
        }
        reason
    }
    fn failed(&mut self, id: &str) {
        if let Some(i) = self.calls.iter().position(|c| c.0 == id) {
            self.folder = self.calls.drain(i..).next().unwrap().1
        }
    }
}
fn tool(call: &Call, name: &str, input: &Value) -> String {
    tool_from(call, &mut start(call, input), name, input)
}
fn tool_from(call: &Call, folder: &mut Folder, name: &str, input: &Value) -> String {
    let mut ps = Vec::new();
    let command = if name.eq_ignore_ascii_case("bash") || name.eq_ignore_ascii_case("shell") {
        s(&input["command"])
    } else {
        ""
    };
    if changes(name) {
        paths(input, writes(name), false, &mut ps)
    }
    reach_from(call, folder, name, command, &ps)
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
pub fn check(call: &Call, e: &Value, cursor: Option<(&str, &Value)>, kept: &mut Kept) -> String {
    match (call.harness, s(&e["type"])) {
        ("cursor", "tool_call") => {
            cursor.map_or_else(String::new, |(name, v)| tool(call, name, &v["args"]))
        }
        ("codex", _) => {
            let item = &e["item"];
            match s(&item["type"]) {
                "command_execution" => reach(call, "shell", s(&item["command"]), &[]),
                "mcp_tool_call" => tool(call, s(&item["tool"]), &item["arguments"]),
                "file_change" => arr(&item["changes"])
                    .iter()
                    .map(|v| {
                        let name = if v["kind"] == "delete" {
                            "delete"
                        } else {
                            "file_change"
                        };
                        reach(call, name, "", &[s(&v["path"])])
                    })
                    .find(|r| !r.is_empty())
                    .unwrap_or_default(),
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
            reach_from(
                call,
                &mut start(call, &u["tool_info"]["parameters"]),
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
        ("claude", "user") => {
            for b in arr(&e["message"]["content"]) {
                if b["is_error"] == true {
                    kept.failed(s(&b["tool_use_id"]))
                }
            }
            String::new()
        }
        (_, "assistant" | "message_end") => arr(&e["message"]["content"])
            .iter()
            .filter(|b| matches!(s(&b["type"]), "tool_use" | "toolCall"))
            .map(|b| {
                let name = s(&b["name"]);
                let input = b.get("input").unwrap_or(&b["arguments"]);
                if call.harness == "claude" && e["parent_tool_use_id"].is_null() {
                    kept.tool(call, s(&b["id"]), name, input)
                } else {
                    tool(call, name, input)
                }
            })
            .find(|r| !r.is_empty())
            .unwrap_or_default(),
        _ => String::new(),
    }
}
fn inside(call: &Call, u: &Value) -> bool {
    let restricted = call.cfg["sandbox"]["write_allowed"].is_array();
    let kind = s(&u["kind"]);
    if !restricted && changes(kind) {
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
    paths.iter().all(|p| {
        allowed(&clean(&call.clone.join(p)), call.clone, &call.scratch)
            && !(changes(kind) && leaves(call, &start(call, &Value::Null), kind, p))
    }) && (!restricted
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
/// The words of a command that name files: neither options nor their values.
fn operands(exe: &str, words: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut words = words.iter();
    while let Some(w) = words.next() {
        if w == "--" {
            names.extend(words.by_ref().cloned())
        } else if !w.starts_with('-') {
            names.push(w.clone())
        } else if matches!(
            (exe, w.as_str()),
            ("touch", "-d" | "-r" | "-t")
                | ("truncate", "-r" | "-s")
                | ("mkdir" | "install", "-m")
                | (
                    "cp" | "install" | "ln" | "mv",
                    "-S" | "-t" | "--target-directory"
                )
        ) {
            words.next();
        }
    }
    names
}

/// Reads a command as its shell would, to know in which folder each part runs.
struct Shell<'a> {
    src: &'a str,
    folder: Folder,
    /// The folder where the last command of the last `a && b` read started.
    last: Folder,
    /// Each destination, and whether a link in its last name is followed.
    writes: Vec<(PathBuf, bool)>,
    /// What the shell reads as text in a command the parser read only in part.
    quoted: Vec<std::ops::Range<usize>>,
}
/// Collect shell destinations without executing substitutions. Handles
/// redirections inside process substitutions separately from their outer word.
/// Leaves in `folder` the one the command ends in. Of a command the parser reads
/// only in part, it collects what the parts it did read write.
fn shell_writes(cmd: &str, folder: &mut Folder) -> Vec<(PathBuf, bool)> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .expect("bundled shell grammar");
    let Some(tree) = parser.parse(cmd, None) else {
        return Vec::new();
    };
    let root = tree.root_node();
    // The part not read may move the shell.
    let lost = root.has_error() && cmd.contains("cd ");
    let mut shell = Shell {
        src: cmd,
        folder: folder.take().filter(|_| !lost),
        last: None,
        writes: Vec::new(),
        quoted: if root.has_error() {
            quoted(cmd)
        } else {
            Vec::new()
        },
    };
    shell.visit(root);
    *folder = shell.folder.filter(|_| !lost);
    shell.writes
}

impl Shell<'_> {
    fn write(&mut self, path: &str, follow: bool) {
        self.writes
            .extend(place(&self.folder, path).map(|p| (p, follow)))
    }
    fn command(&mut self, words: &[String]) {
        let Some(exe) = words.first() else { return };
        let exe = exe.rsplit('/').next().unwrap();
        match exe {
            "command" | "exec" | "env" => {
                for i in 1..words.len() {
                    self.command(&words[i..])
                }
            }
            "sh" | "bash" | "zsh" => {
                for arg in &words[1..] {
                    self.writes
                        .extend(shell_writes(arg, &mut self.folder.clone()))
                }
            }
            // Unlike `sh -c`, it runs in this same shell, and may move it.
            "eval" => {
                let args = &words[1..];
                let args = args.strip_prefix(&["--".to_owned()]).unwrap_or(args);
                let writes = shell_writes(&args.join(" "), &mut self.folder);
                self.writes.extend(writes)
            }
            "tee" | "touch" | "truncate" | "mkdir" | "rm" | "rmdir" | "unlink" => {
                let follow = matches!(exe, "tee" | "touch" | "truncate");
                for name in operands(exe, &words[1..]) {
                    self.write(&name, follow)
                }
            }
            "cp" | "ln" | "install" | "rsync" | "mv" => {
                let mut into = Vec::new();
                if exe != "rsync" {
                    flagged(words, &["-t", "--target-directory"], &mut into)
                }
                let mut names = operands(exe, &words[1..]);
                if into.is_empty()
                    && let Some(last) = names.pop()
                {
                    // `ln` with one name puts the link in the folder it runs in.
                    let alone = exe == "ln" && names.is_empty();
                    let last = match Path::new(&last).file_name() {
                        Some(name) if alone => name.to_string_lossy().into_owned(),
                        _ => last,
                    };
                    let follow = match exe {
                        "ln" => false,
                        "mv" => place(&self.folder, &last).is_some_and(|p| p.is_dir()),
                        _ => true,
                    };
                    self.write(&last, follow)
                }
                for dir in into {
                    self.write(&dir, true)
                }
                if exe == "mv" {
                    for name in names {
                        self.write(&name, false)
                    }
                }
            }
            "curl" | "wget" => {
                let mut files = Vec::new();
                flagged(words, &["-o", "-O"], &mut files);
                for file in files.iter().filter(|f| *f != "-") {
                    self.write(file, true)
                }
            }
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
                        // The letters after Perl's -I, -M and -m are a name.
                        let named = ["-I", "-M", "-m"].iter().any(|f| w.starts_with(f));
                        inplace |= w.starts_with("--in-place")
                            || (!w.starts_with("--") && !named && w.contains('i'));
                    } else if !w.is_empty() {
                        operands.push(w.clone())
                    }
                }
                if inplace {
                    // Both write a new file in place of the old name.
                    for name in operands.iter().skip(usize::from(!script)) {
                        self.write(name, false)
                    }
                }
            }
            _ => {}
        }
    }
    /// Follow a command that moves the shell to another folder.
    fn enter(&mut self, words: &[String]) {
        let words = &words[usize::from(words.first().is_some_and(|w| w == "command"))..];
        let Some(exe) = words.first() else { return };
        if !matches!(exe.as_str(), "cd" | "pushd" | "popd") {
            return;
        }
        let mut args = words[1..]
            .iter()
            .skip_while(|w| w.starts_with('-') && *w != "-");
        let dir = match (exe.as_str(), args.next().map(String::as_str)) {
            ("cd", None) => "~",
            // The folder they return to is not in the command.
            ("popd", _) | (_, None | Some("-")) => "$",
            (_, Some(dir)) => dir,
        };
        self.folder = place(&self.folder, dir).map(|p| clean(&p));
    }
    /// Whether the parser stopped reading a command before its end: what follows
    /// on its line is no operator. Its last word, which `cp` and `cd` depend on,
    /// is then not known.
    fn cut(&self, node: tree_sitter::Node<'_>) -> bool {
        let mut up = std::iter::successors(Some(node), |n| n.parent());
        up.find_map(|n| n.next_sibling()).is_some_and(|next| {
            let gap = self.src[node.end_byte()..next.start_byte()].replace("\\\n", "");
            let known = next.kind().ends_with("_redirect") || next.kind() == "comment";
            next.is_named() && !known && !gap.contains('\n')
        })
    }
    fn hidden(&self, node: tree_sitter::Node<'_>) -> bool {
        self.quoted.iter().any(|t| t.contains(&node.start_byte()))
    }
    fn visit(&mut self, node: tree_sitter::Node<'_>) {
        let kind = node.kind();
        let before = self.folder.clone();
        let mut children = node.children(&mut node.walk()).collect::<Vec<_>>();
        // The grammar hangs from the whole of `a && b > file` the redirection
        // of `b`. Any other redirection opens before its command runs.
        let body = node.child_by_field_name("body");
        let of_last = body.is_some_and(|b| b.kind() == "list");
        if !of_last {
            children.sort_by_key(|c| c.kind() != "file_redirect")
        }
        for (i, child) in children.iter().enumerate() {
            let at = self.folder.clone();
            let part = child.kind();
            let or = i > 0 && children[i - 1].kind() == "||";
            // What ran before one of these decides whether it runs at all.
            let branch = or || matches!(part, "elif_clause" | "else_clause" | "case_item");
            if part == "function_definition" || branch && at != before {
                self.folder = None
            }
            let from = self.folder.clone();
            if of_last && part == "file_redirect" {
                self.folder = self.last.clone()
            }
            self.visit(*child);
            if kind == "list" {
                self.last = from
            }
            // These run in a shell of their own, later, or not at all.
            if or
                || of_last && part == "file_redirect"
                || kind == "pipeline"
                || children.get(i + 1).is_some_and(|n| n.kind() == "&")
                || matches!(
                    part,
                    "subshell"
                        | "command_substitution"
                        | "process_substitution"
                        | "function_definition"
                )
            {
                let list = child.child_by_field_name("body");
                self.folder = if kind == "pipeline" && list.is_some_and(|b| b.kind() == "list") {
                    self.last.clone()
                } else {
                    at
                }
            }
        }
        match kind {
            "file_redirect" => {
                let op = |c: &&tree_sitter::Node<'_>| {
                    matches!(c.kind(), ">" | ">>" | ">|" | "<>" | "&>" | "&>>" | ">&")
                };
                if let Some(op) = children.iter().find(op)
                    && !self.hidden(*op)
                {
                    let mut cursor = node.walk();
                    let to = node.children_by_field_name("destination", &mut cursor);
                    // Only the first word is the destination.
                    for path in words(to, self.src).into_iter().next().unwrap_or_default() {
                        // `2>&1` and `2>&1-` name an open file by its number.
                        let number = path.trim_end_matches('-');
                        if op.kind() != ">&" || !number.bytes().all(|b| b.is_ascii_digit()) {
                            self.write(&path, true)
                        }
                    }
                }
            }
            "command"
                if !node
                    .child_by_field_name("name")
                    .is_some_and(|n| self.hidden(n)) =>
            {
                let mut cursor = node.walk();
                let args = node.children_by_field_name("argument", &mut cursor);
                let mut parts = args.collect::<Vec<_>>();
                parts.extend(node.child_by_field_name("name"));
                parts.extend(children.iter().filter(|c| c.is_error()));
                parts.retain(|p| !self.hidden(*p));
                parts.sort_by_key(|p| p.start_byte());
                let mut words = words(parts.into_iter(), self.src).concat();
                if self.cut(node) {
                    words.push("$".into())
                }
                self.command(&words);
                self.enter(&words);
            }
            "if_statement"
            | "while_statement"
            | "for_statement"
            | "c_style_for_statement"
            | "case_statement"
                if self.folder != before =>
            {
                self.folder = None
            }
            _ => {}
        }
    }
}

/// Where the shell reads no syntax: quoted and escaped text, comments and
/// here-documents. Read from the raw text, without the parser.
fn quoted(src: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = src.as_bytes();
    // Where the quote that closes a text is.
    let close = |mut i: usize, quote: u8, escapes: bool| {
        while i < bytes.len() && bytes[i] != quote {
            i += 1 + usize::from(escapes && bytes[i] == b'\\');
        }
        i.min(bytes.len())
    };
    let mut out = Vec::new();
    // Each `"`, `(` and backtick still open.
    let mut open = Vec::new();
    // The marks of the here-documents whose text starts on the next line.
    let mut marks = Vec::new();
    let (mut i, mut from, mut in_word) = (0, 0, false);
    while i < bytes.len() {
        let (mut next, mut word) = (i + 1, true);
        if open.last() == Some(&b'"') {
            match &bytes[i..] {
                [b'\\', ..] => next = i + 2,
                [b'"', ..] => {
                    open.pop();
                    out.push(from..next)
                }
                [b'$', b'(', ..] => {
                    out.push(from..i);
                    open.push(b'(');
                    (next, word) = (i + 2, false)
                }
                [b'`', ..] => {
                    out.push(from..i);
                    open.push(b'`');
                    word = false
                }
                _ => {}
            }
        } else {
            match &bytes[i..] {
                [b'\\', b'\n', ..] => (next, word) = (i + 2, in_word),
                [b'\\', ..] => {
                    next = i + 2;
                    out.push(i + 1..next)
                }
                [b'$', b'$', ..] => next = i + 2,
                [b'$', b'\'', ..] => {
                    let end = close(i + 2, b'\'', true);
                    next = end + 1;
                    out.push(i + 2..next)
                }
                [b'\'', ..] => {
                    next = close(i + 1, b'\'', false) + 1;
                    out.push(i + 1..next)
                }
                [b'"', ..] => {
                    open.push(b'"');
                    from = next
                }
                [b'#', ..] if !in_word => {
                    next = close(i, b'\n', false);
                    out.push(i..next)
                }
                [c @ (b'`' | b')'), ..] => {
                    let opened = if *c == b')' { b'(' } else { b'`' };
                    if open.last() == Some(&opened) {
                        open.pop();
                        from = next
                    } else if *c == b'`' {
                        open.push(b'`')
                    }
                    word = false
                }
                [b'(', ..] => {
                    open.push(b'(');
                    word = false
                }
                [b'<', b'<', b'<', ..] => (next, word) = (i + 3, false),
                [b'<', b'<', ..] => {
                    let mark = src[i + 2..].trim_start_matches(['-', ' ', '\t']);
                    next = src.len() - mark.len();
                    let end = mark.find([' ', '\t', '\n', ';', '&', '|', '<', '>', '(', ')']);
                    let mark = &mark[..end.unwrap_or(mark.len())];
                    marks.push(mark.replace(['\'', '"', '\\'], ""));
                    next += mark.len();
                    word = false
                }
                [b'\n', ..] => {
                    for mark in marks.drain(..) {
                        let start = next;
                        for line in src[start..].split_inclusive('\n') {
                            next += line.len();
                            if line.trim_matches(['\t', '\n']) == mark {
                                break;
                            }
                        }
                        out.push(start..next)
                    }
                    word = false
                }
                [b' ' | b'\t' | b';' | b'&' | b'|' | b'<' | b'>', ..] => word = false,
                _ => {}
            }
        }
        (i, in_word) = (next, word);
    }
    if open.last() == Some(&b'"') {
        out.push(from..bytes.len())
    }
    out
}
/// A character of a word, and whether the shell still reads it as syntax: it is
/// not quoted, escaped or part of a value.
type Letter = (char, bool);
/// The words these nodes stand for, each with every word its braces expand to.
fn words<'t>(nodes: impl Iterator<Item = tree_sitter::Node<'t>>, src: &str) -> Vec<Vec<String>> {
    let mut parts = Vec::new();
    for node in nodes {
        pieces(node, &mut parts)
    }
    let mut words: Vec<Vec<Letter>> = Vec::new();
    let mut end = 0;
    for part in parts {
        // The grammar cuts `{a,$b}` in two after the `$`, and may join two words
        // around a part it cannot read, which may start or end with spaces.
        let mut range = part.byte_range();
        if part.is_error() {
            let text = &src[range.clone()];
            range.start = range.end - text.trim_start().len();
            range.end = range.start + text.trim().len();
        }
        let gap = src[end..range.start].replace("\\\n", "");
        if words.is_empty() || !gap.is_empty() {
            words.push(Vec::new())
        }
        end = range.end;
        letters(part, src, words.last_mut().unwrap())
    }
    words.into_iter().map(expand).collect()
}
fn pieces<'t>(node: tree_sitter::Node<'t>, out: &mut Vec<tree_sitter::Node<'t>>) {
    if matches!(node.kind(), "command_name" | "concatenation") {
        for part in node.children(&mut node.walk()) {
            pieces(part, out)
        }
    } else {
        out.push(node)
    }
}
fn plain(text: &str) -> impl Iterator<Item = Letter> {
    text.chars().map(|c| (c, false))
}
fn variable(name: &str) -> Vec<Letter> {
    let home = (name == "HOME").then(|| crate::launch::variable("HOME").unwrap_or_default());
    plain(home.as_deref().unwrap_or("$")).collect()
}
fn letters(node: tree_sitter::Node<'_>, src: &str, out: &mut Vec<Letter>) {
    let text = &src[node.byte_range()];
    match node.kind() {
        "$" => out.push(('$', true)),
        "string" => {
            for part in node.named_children(&mut node.walk()) {
                letters(part, src, out)
            }
        }
        "simple_expansion" | "expansion" => out.extend(variable(
            node.named_child(0).map_or("", |v| &src[v.byte_range()]),
        )),
        "process_substitution" | "command_substitution" | "arithmetic_expansion" | "ERROR" => {
            out.push(('$', false))
        }
        "raw_string" => out.extend(plain(&text[1..text.len() - 1])),
        "ansi_c_string" => out.extend(plain(&ansi_c(&text[2..text.len() - 1]))),
        kind => {
            let mut chars = text.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\'
                    && let Some(next) = chars.next()
                {
                    if next != '\n' {
                        out.push((next, false))
                    }
                } else {
                    out.push((ch, kind != "string_content"))
                }
            }
        }
    }
}
/// The text of `$'...'`, whose escapes the shell replaces.
fn ansi_c(text: &str) -> String {
    let mut out = Vec::new();
    let mut left = text.as_bytes();
    while let [b, rest @ ..] = left {
        left = rest;
        let (b'\\', [c, rest @ ..]) = (b, rest) else {
            out.push(*b);
            continue;
        };
        // The digits that may follow, how many, and their base.
        let (from, most, base) = match c {
            b'0'..=b'7' => (left, 3, 8),
            b'x' => (rest, 2, 16),
            b'u' => (rest, 4, 16),
            b'U' => (rest, 8, 16),
            _ => (rest, 0, 16),
        };
        let digits = from.iter().take(most);
        let digits = digits.map_while(|b| char::from(*b).to_digit(base));
        let count = digits.clone().count();
        let code = digits.fold(0, |n, d| n * base + d);
        left = &from[count..];
        if count > 0 {
            if matches!(c, b'u' | b'U') {
                let ch = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
                out.extend(ch.to_string().bytes())
            } else {
                out.push(code as u8)
            }
        } else if let Some(i) = b"abeEfnrtv\\'\"?".iter().position(|e| e == c) {
            out.push(b"\x07\x08\x1b\x1b\x0c\n\r\t\x0b\\'\"?"[i])
        } else if let (b'c', [key, rest @ ..]) = (c, rest) {
            out.push(key & 0x1f);
            left = rest
        } else {
            out.extend([b'\\', *c])
        }
    }
    // The shell ends the text at a NUL.
    let text = out.split(|b| *b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
}
/// The words `{a,b}` makes of one. After a thousand the rest stay as written.
fn expand(mut word: Vec<Letter>) -> Vec<String> {
    while let Some(i) = word.iter().position(|l| *l == ('$', true)) {
        let name = word[i + 1..].iter().map(|l| l.0);
        let name = name
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>();
        word.splice(i..=i + name.len(), variable(&name));
    }
    let mut left = vec![word];
    let mut out = Vec::new();
    while let Some(word) = left.pop() {
        let room = left.len() + out.len() < 1000;
        if let Some(parts) = room.then(|| alternatives(&word)).flatten() {
            left.extend(parts.into_iter().rev())
        } else {
            out.push(word.iter().map(|l| l.0).collect::<String>())
        }
    }
    if out.len() > 1 {
        out.retain(|w| !w.is_empty())
    }
    out
}
/// One word for each part of the first `{a,b}` to close.
fn alternatives(word: &[Letter]) -> Option<Vec<Vec<Letter>>> {
    // Where each open brace is, and the commas that are its own.
    let mut open: Vec<Vec<usize>> = Vec::new();
    for (i, letter) in word.iter().enumerate() {
        match letter {
            ('{', true) => open.push(vec![i]),
            (',', true) => {
                if let Some(cuts) = open.last_mut() {
                    cuts.push(i)
                }
            }
            ('}', true) => {
                if let Some(mut cuts) = open.pop()
                    && cuts.len() > 1
                {
                    cuts.push(i);
                    let (head, tail) = (&word[..cuts[0]], &word[i + 1..]);
                    let part = |w: &[usize]| [head, &word[w[0] + 1..w[1]], tail].concat();
                    return Some(cuts.windows(2).map(part).collect());
                }
            }
            _ => {}
        }
    }
    None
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
                shell_writes(command, &mut Some(PathBuf::new()))
                    .iter()
                    .any(|(p, _)| p.starts_with("/elsewhere")),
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
                !shell_writes(command, &mut Some(PathBuf::new()))
                    .iter()
                    .any(|(p, _)| p.starts_with("/")),
                "{command}"
            )
        }
    }
}
