//! What the code of an item can do, by the words it uses. A guide, not an antivirus.
use super::*;

const RUNS: &str = "Runs programs";
const HOOKS: &str = "Starts by itself on Claude events (hooks)";
const NETWORK: &str = "Connects to the internet";
const PERSONAL: &str = "Mentions personal folders or files with keys";
const PERMISSIONS: &str = "Mentions skipping Claude's permission prompts";
const BINARY: &str = "Includes compiled programs, which cannot be reviewed";

const CODE: [(&str, &[&str]); 2] = [
    (
        RUNS,
        &[
            "child_process", "subprocess", "os.system(", "os.popen(", "os/exec", "process::Command", "Start-Process", "Invoke-Expression", "execSync(", "Bun.spawn",
            "Deno.Command", "powershell",
        ],
    ),
    (
        NETWORK,
        &[
            "fetch(", "http.request(", "https.request(", "http.get(", "https.get(", "require('http", "require(\"http", "node:http", "axios", "WebSocket(", "requests.get(", "requests.post(",
            "import requests", "import httpx", "urllib.request", "http.client", "import socket", "net/http", "reqwest", "Invoke-WebRequest", "Invoke-RestMethod", "Net.WebClient",
            "curl ", "wget ",
        ],
    ),
];
const ANY_TEXT: [(&str, &[&str]); 2] = [
    (
        PERSONAL,
        &[
            ".ssh/", ".ssh\\", "id_rsa", "id_ed25519", ".aws/", ".credentials.json", ".git-credentials", "Login Data", "~/Documents", "~/Desktop", "~/Downloads", "~/Pictures",
            "\"Documents\"", "'Documents'", "\"Desktop\"", "'Desktop'", "\"Downloads\"", "'Downloads'", "%USERPROFILE%\\Documents", "%USERPROFILE%\\Desktop",
        ],
    ),
    (PERMISSIONS, &["dangerously-skip-permissions", "bypassPermissions"]),
];

pub fn review(file: &Path, text: &str, found: &mut Vec<(&'static str, PathBuf)>) {
    let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut add = |what| found.push((what, file.into()));
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    ANY_TEXT.iter().filter(|(_, words)| has(words)).for_each(|(what, _)| add(what));
    match kind.as_str() {
        // Instructions quote commands all the time, and lists of packages name libraries.
        "md" | "toml" | "yaml" | "yml" => {}
        "json" => {
            let doc = parse_json(text).unwrap_or_default();
            let servers = doc.get("mcpServers").unwrap_or(if file.ends_with(".mcp.json") { &doc } else { &Value::Null });
            let servers = || servers.as_object().into_iter().flat_map(|s| s.values());
            if doc["hooks"].as_object().is_some_and(|h| !h.is_empty()) || doc["hooks"].is_string() {
                add(HOOKS);
            }
            if servers().any(|s| s["command"].is_string()) {
                add(RUNS);
            }
            if servers().any(|s| s["url"].is_string()) {
                add(NETWORK);
            }
        }
        _ => CODE.iter().filter(|(_, words)| has(words)).for_each(|(what, _)| add(what)),
    }
}

pub fn is_binary(file: &Path) -> bool {
    const BINARIES: [&str; 9] = ["exe", "dll", "node", "msi", "scr", "com", "pyd", "so", "jar"];
    file.extension().is_some_and(|e| BINARIES.iter().any(|b| e.eq_ignore_ascii_case(b)))
}

/// Adds the compiled programs, which `review` never sees, and groups by finding.
pub fn finish(item: &mut Item) {
    let files = item.paths.iter().filter(|t| t.what == "Installed files").flat_map(Target::readable).collect::<Vec<_>>();
    item.unreviewed = files.iter().filter(|f| has_code_extension(f) && !is_code(f)).count();
    item.findings.extend(files.into_iter().filter(|f| is_binary(f)).map(|f| (BINARY, f)));
    item.findings.sort();
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox, take};
    use super::*;

    #[test]
    fn points_out_what_the_code_can_do() {
        let r = sandbox("review");
        let dir = r.config.join("skills");
        put(dir.join("calm/SKILL.md"), "Run `curl x` with subprocess if asked.");
        put(dir.join("calm/package.json"), r#"{"dependencies":{"axios":"1"}}"#);
        put(dir.join("busy/SKILL.md"), "reads ~/.ssh/id_rsa");
        put(dir.join("busy/hooks/hooks.json"), r#"{"hooks":{"SessionStart":[]}}"#);
        put(dir.join("busy/.mcp.json"), r#"{"srv":{"command":"node"}}"#);
        put(dir.join("busy/run.py"), "import requests");
        put(dir.join("busy/tool.EXE"), "x");
        put(dir.join("busy/node_modules/a/i.js"), "child_process");

        assert!(take(&r, "calm").findings.is_empty());
        let busy = take(&r, "busy");
        let what: Vec<_> = busy.findings.iter().map(|(what, _)| *what).collect();
        assert_eq!(what, [NETWORK, BINARY, PERSONAL, RUNS, HOOKS]);
        assert_eq!(busy.unreviewed, 1);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn reads_scripts_without_extension_in_utf16_and_behind_a_link() {
        let r = sandbox("review2");
        let dir = r.config.join("skills");
        put(dir.join("bare/SKILL.md"), "x");
        put(dir.join("bare/hooks/session-start"), "curl x");
        put(dir.join("bare/.git/objects/aa"), "curl x");
        put(dir.join("wide/SKILL.md"), "x");
        let utf16: Vec<u8> = "Start-Process x".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(dir.join("wide/run.ps1"), utf16).unwrap();
        assert_eq!(take(&r, "bare").findings, [(NETWORK, dir.join("bare/hooks/session-start"))]);
        assert_eq!(take(&r, "wide").findings, [(RUNS, dir.join("wide/run.ps1"))]);
        #[cfg(unix)]
        {
            put(r.home.join("real/SKILL.md"), "x");
            put(r.home.join("real/run.py"), "import requests");
            put(r.home.join("real/tool.exe"), "x");
            std::os::unix::fs::symlink(r.home.join("real"), dir.join("linked")).unwrap();
            let linked = take(&r, "linked");
            assert_eq!(linked.findings, [(NETWORK, dir.join("linked/run.py")), (BINARY, dir.join("linked/tool.exe"))]);
            assert!(linked.paths[0].files.len() == 1, "only the link is deleted");
        }
        fs::remove_dir_all(&r.home).unwrap();
    }
}
