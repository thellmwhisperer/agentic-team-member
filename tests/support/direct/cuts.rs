//! Run a ponytail pass on a pre-existing unit and leave the checkout for inspection.
use super::*;

pub fn launch() -> Res {
    let a = env::args().skip(2).collect::<Vec<_>>();
    if a[0] == "pair" {
        return check_pair(&a[1..]);
    }
    if a[0] == "lint" {
        return lint(&a[1..]);
    }
    let root = root()?;
    let clone = root.join(".atm/clones/unit");
    let dir = root.join(".atm/runs/t");
    fs::create_dir_all(&dir).map_err(err)?;
    let (server, job) = server::empty(root.clone());
    let flags = json!({"env":[],"skip":[],"set":[],"harness-arg":[]});
    let mut cfg = config::parse(
        &root,
        ".atm.yaml",
        Some(&fs::read(root.join(".atm.yaml")).map_err(err)?),
        &flags,
    )?;
    brief::texts(&mut cfg, &flags, &V::Null)?;
    let settings = serde_json::from_str::<V>(&a[1]).map_err(err)?;
    for (k, v) in settings.as_object().unwrap() {
        if k == "delivery" {
            for (key, value) in v.as_object().unwrap() {
                cfg[k][key] = value.clone();
            }
        } else {
            cfg[k] = v.clone();
        }
    }
    let sha = git(&clone, &["rev-parse", "HEAD"])?;
    let nodes = engine::STEPS
        .iter()
        .map(|name| json!({"name":name}))
        .collect::<Vec<_>>();
    let mut run = engine::Run {
        root,
        dir,
        clone,
        cfg,
        base: sha.clone(),
        head: sha,
        flags,
        issue: json!({"Title":"Retry on timeout","Body":"Type: fix\nRetry once."}),
        worker: json!({"test_file":"a_test.sh"}),
        report: json!({"nodes":nodes,"units":[]}),
        ..fixture(&server, job, 5)
    };
    let mut ev = json!({});
    let result = match a[0].as_str() {
        "tomb" => ponytail::tombstones(
            &run,
            "",
            &[json!({"file":"a.txt","family":"speculative_feature","finding":"dropped two lines"})],
            &mut ev,
        ),
        "reprove" => {
            let (review, _) = ponytail::review(&mut run)?;
            // Both proofs name the same file and base. The first failure stops reproof.
            for n in 1..=2 {
                let (why, _) = ponytail::reprove(&mut run, &mut ev, &review, n);
                if !why.is_empty() {
                    ev["reason"] = json!(why);
                    break;
                }
            }
            Ok(())
        }
        "earlier" => {
            let (mut review, text) = ponytail::review(&mut run)?;
            review.proof = fs::read(&a[2]).map_err(err)?;
            ponytail::apply(&mut run, &mut ev, review, &text)
        }
        "report" => {
            run.node(5, ponytail::run)?;
            run.write()
        }
        "run" => ponytail::run(&mut run, &mut ev),
        _ => return Err(a[0].clone()),
    };
    println!("{}", line(&ev));
    result
}

// The two Go inputs are fixed. Parse their declaration and call and compare
// parameter counts without needing a Go compiler on PATH.
fn check_pair(args: &[String]) -> Res {
    if args != ["test", "x.go", "y.go"] {
        return Err(format!("{args:?}"));
    }
    fn arity(node: tree_sitter::Node, kind: &str) -> Option<usize> {
        if node.kind() == kind {
            return Some(node.named_child_count());
        }
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .find_map(|child| arity(child, kind))
    }
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_go::LANGUAGE.into())
        .map_err(err)?;
    let mut count = |i: usize, kind: &str| -> Res<usize> {
        let input = fs::read(&args[i]).map_err(err)?;
        let tree = parser.parse(&input, None).unwrap();
        if tree.root_node().has_error() {
            return Err(format!("{}: syntax error", args[i]));
        }
        arity(tree.root_node(), kind).ok_or_else(|| format!("{}: no {kind}", args[i]))
    };
    let want = count(1, "parameter_list")?;
    let got = count(2, "argument_list")?;
    if want != got {
        return Err(format!(
            "y.go:2: wrong number of arguments in call to x, got {got}, want {want}"
        ));
    }
    Ok(())
}

// Offline structural check of these tombstones. Do not download a lint tool.
fn lint(args: &[String]) -> Res {
    assert_eq!(&args[..3], ["tombstone", "check", "--repo-root"]);
    let root = Path::new(&args[3]);
    assert!(root.join(".slop/config.yml").is_file());
    for file in fs::read_dir(root.join(".slop/tombstones")).map_err(err)? {
        let file = file.map_err(err)?.path();
        let v: V = serde_yaml::from_slice(&fs::read(&file).map_err(err)?).map_err(err)?;
        assert_eq!(v["schema"], 1);
        assert_eq!(v["status"], "accepted");
        assert_eq!(v["category"], "alien_code");
        assert_eq!(s(&v["id"]), file.file_stem().unwrap().to_str().unwrap());
        let incident = &v["incident"];
        for key in [
            "pattern",
            "what_went_wrong",
            "root_cause",
            "rule_established",
        ] {
            assert!(!s(&incident[key]).is_empty());
        }
        let evidence = &incident["evidence"][0];
        for k in ["family", "artifact"] {
            assert!(!s(&evidence[k]).is_empty());
            assert_eq!(evidence[k], v["match"][k]);
        }
        assert!(!s(&evidence["example"]).is_empty());
        assert!(root.join(s(&evidence["artifact"])).exists());
    }
    Ok(())
}
