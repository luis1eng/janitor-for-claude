//! Local connectors (MCP servers) of the configuration files. They are never started: only whether their program exists is checked.
use super::*;

pub(super) fn connectors(r: &Roots, docs: &mut Docs, warnings: &mut Vec<Problem>) -> Vec<Item> {
    let mut found = Vec::new();
    let state = docs.get(&r.state).as_ref().ok().and_then(|s| s["projects"].as_object());
    let projects: Vec<String> = state.into_iter().flat_map(|p| p.keys()).filter(|p| Path::new(p).is_absolute()).cloned().collect();
    let mut add = |file: PathBuf, section: String, origin: &'static str, project: &str| {
        let doc = match docs.get(&file) {
            Ok(doc) => doc,
            Err(e) => {
                let warning = problem(&file, e);
                if e.kind() != io::ErrorKind::NotFound && !warnings.contains(&warning) {
                    warnings.push(warning);
                }
                return;
            }
        };
        for (name, server) in doc.pointer(&section).and_then(Value::as_object).into_iter().flatten() {
            let mut item = Item { name: name.clone(), kind: "Connector", origin, place: project.into(), ..Default::default() };
            item.command = describe(server);
            item.broken = if project.is_empty() || Path::new(project).exists() { broken(server) } else { Some("Its project folder was not found.") };
            item.edits.push(Edit { file: file.clone(), section: section.clone(), id: name.clone() });
            found.push(item);
        }
    };
    for base in &r.desktop {
        add(base.join("claude_desktop_config.json"), "/mcpServers".into(), "Claude desktop", "");
    }
    add(r.state.clone(), "/mcpServers".into(), "Claude Code", "");
    let mut seen = Vec::new();
    for project in &projects {
        let escaped = project.replace('~', "~0").replace('/', "~1");
        add(r.state.clone(), format!("/projects/{escaped}/mcpServers"), "Project", project);
        // Windows may list one project with several spellings.
        if let Ok(real) = Path::new(project).canonicalize() && !seen.contains(&real) {
            add(real_path(&real).join(".mcp.json"), "/mcpServers".into(), "Project", project);
            seen.push(real);
        }
    }
    found
}

/// Without arguments, variables or the end of the address: they often hold keys.
fn describe(server: &Value) -> String {
    match (server["command"].as_str(), server["url"].as_str()) {
        (Some(command), _) => command.into(),
        (_, Some(url)) => {
            let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            format!("{scheme}://{}", host.rsplit('@').next().unwrap_or_default())
        }
        _ => String::new(),
    }
}

/// `\\server\share`. A project from someone else can name one, and Windows sends the user's credentials just by looking at it.
pub fn on_network(path: &str) -> bool {
    path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\'])
}

fn broken(server: &Value) -> Option<&'static str> {
    const SCRIPTS: [&str; 6] = ["js", "mjs", "cjs", "ts", "py", "jar"];
    let Some(command) = server["command"].as_str() else {
        return if server["url"].is_string() { None } else { Some("It has neither a program nor an address.") };
    };
    let variable = |s: &str| s.contains(['$', '%']);
    if !variable(command) && !on_network(command) && !installed(command) {
        return Some("Its program was not found on this PC.");
    }
    let script = |a: &&str| !on_network(a) && Path::new(a).is_absolute() && !variable(a) && Path::new(a).extension().is_some_and(|e| SCRIPTS.iter().any(|s| e.eq_ignore_ascii_case(s)));
    let missing = server["args"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(script).any(|a| !Path::new(a).exists());
    missing.then_some("One of its files was not found.")
}

fn installed(command: &str) -> bool {
    // Windows also runs `npx.cmd` when asked for `npx`.
    let runs = |path: PathBuf| ["", ".exe", ".cmd", ".bat", ".com"].iter().any(|end| Path::new(&format!("{}{end}", path.display())).is_file());
    let path = Path::new(command);
    if path.is_absolute() {
        return runs(path.into());
    }
    // A relative path depends on the folder where Claude starts it.
    command.contains(['/', '\\']) || env::var_os("PATH").is_some_and(|all| env::split_paths(&all).any(|dir| runs(dir.join(command))))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox};
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_checks_and_removes_connectors_without_showing_keys() {
        let r = sandbox("mcp");
        let (repo, script) = (r.home.join("re~po"), r.home.join("server.js"));
        let program = r.home.join("tool.exe");
        put(program.clone(), "x");
        put(script.clone(), "x");
        put(repo.join(".mcp.json"), r#"{"mcpServers":{"shared":{"url":"https://user:pass@example.com/mcp?key=SECRET"}}}"#);
        let desktop = r.desktop[0].join("claude_desktop_config.json");
        put(
            desktop.clone(),
            &json!({"globalShortcut":"x","mcpServers":{
                "good": {"command": program, "args": [script, "--key", "SECRET"], "env": {"K":"SECRET"}},
                "good/other": {"command": "no-such-program-here"},
                "moved": {"command": program, "args": [r.home.join("gone.py")]},
            }}).to_string(),
        );
        let gone = r.home.join("gone");
        put(r.state.clone(), &json!({"mcpServers":{"mine":{"command":"${TOOL}"}},"projects":{repo.to_str().unwrap():{"mcpServers":{"local":{}}},gone.to_str().unwrap():{"mcpServers":{"old":{"command":program}}}}}).to_string());

        let (items, warnings) = scan(&r);
        assert!(warnings.is_empty(), "{warnings:?}");
        let state: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.broken.is_some())).collect();
        assert_eq!(state, [("good", false), ("good/other", true), ("local", true), ("mine", false), ("moved", true), ("old", true), ("shared", false)]);
        assert!(items.iter().all(|i| !i.command.contains("SECRET") && !i.command.contains("pass") && i.maybe.is_empty()));
        assert_eq!(items.last().unwrap().command, "https://example.com");

        uninstall(&items[0], &[]).unwrap();
        let doc = read_json(&desktop).unwrap();
        assert!(doc["globalShortcut"] == "x" && doc["mcpServers"]["good"].is_null() && doc["mcpServers"]["good/other"].is_object());
        for item in &items[1..] {
            backup::uninstall_saving(&r, item, &[]).unwrap();
        }
        assert!(scan(&r).0.is_empty() && script.exists());
        for saved in backup::list(&r, &mut vec![]) {
            backup::restore(&saved).unwrap();
        }
        assert_eq!(scan(&r).0.len(), 6);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn never_looks_at_another_computer() {
        for path in [r"\\server\share\x.exe", "//server/share/x.js", r"\/server\x"] {
            assert!(on_network(path));
            assert!(broken(&json!({"command": path})).is_none() && broken(&json!({"command": env::current_exe().unwrap(), "args": [path]})).is_none());
        }
        assert!(!on_network(r"C:\x") && !on_network("/x") && !on_network("") && !on_network("é"));
    }
}
