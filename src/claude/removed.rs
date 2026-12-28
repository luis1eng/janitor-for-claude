//! Plugins and skills that are no longer installed: what the app remembers of them, what is left and whether they come back.
use super::*;
use serde_json::json;
use zip::ZipArchive;

pub const KIND: &str = "Leftovers";
/// Enough for any real plugin; it keeps the file small.
const MAX_USES: usize = 500;
const MAX_FILE: u64 = 1 << 20;
const MAX_ZIP_TEXT: u64 = 200 << 20;

/// Only names and paths, never what the files hold.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Known {
    pub name: String,
    pub kind: String,
    skills: Vec<String>,
    /// Folder names and configuration keys that Claude gave it.
    ids: Vec<String>,
    uses: Vec<PathBuf>,
    pub account: bool,
    /// Where this app uninstalled it from, when it was in the account: there it could come back.
    pub removed: Vec<String>,
    /// It did not come back after opening Claude.
    pub clean: bool,
}

pub struct Gone {
    pub known: Known,
    pub back: Vec<&'static str>,
    /// Other copies, which were never uninstalled.
    pub elsewhere: Vec<&'static str>,
    /// What is left: `maybe`, `edits` and `traces`. `None` while a copy is installed, which may be using it.
    pub left: Option<Item>,
}

impl Known {
    fn is(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.to_lowercase()
    }

    fn of(item: &Item) -> Self {
        let mut ids: Vec<_> = item.edits.iter().map(|e| e.id.clone()).chain(item.paths.first().map(|t| file_name(&t.path))).collect();
        ids.sort();
        ids.dedup();
        ids.retain(|id| *id != item.name);
        let uses = item.uses.iter().take(MAX_USES).map(|(path, _)| path.clone()).collect();
        Known { name: item.name.clone(), kind: item.kind.into(), skills: item.skills.clone(), ids, uses, account: item.account, ..Default::default() }
    }

    /// Adds what is new. What older versions used may still be on disk.
    fn merge(&mut self, new: Known) {
        fn add<T: PartialEq>(old: &mut Vec<T>, new: Vec<T>) {
            new.into_iter().for_each(|x| if !old.contains(&x) { old.push(x) });
        }
        add(&mut self.skills, new.skills);
        add(&mut self.ids, new.ids);
        add(&mut self.uses, new.uses);
        self.uses.truncate(MAX_USES);
        self.account |= new.account;
        if self.kind.is_empty() {
            self.kind = new.kind;
        }
    }

    fn to_json(&self) -> Value {
        let uses: Vec<_> = self.uses.iter().filter_map(|p| p.to_str()).collect();
        json!({
            "name": self.name, "kind": self.kind, "skills": self.skills, "ids": self.ids, "uses": uses,
            "account": self.account, "removed": self.removed, "clean": self.clean,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let list = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|x| Some(x.as_str()?.to_string())).collect::<Vec<_>>();
        let name = v["name"].as_str().filter(|n| !n.trim().is_empty())?;
        Some(Known {
            name: name.into(),
            kind: v["kind"].as_str().unwrap_or_default().into(),
            skills: list("skills"),
            ids: list("ids"),
            uses: list("uses").into_iter().map(PathBuf::from).collect(),
            account: v["account"] == true,
            removed: list("removed"),
            clean: v["clean"] == true,
        })
    }
}

/// `None` if it could not be the name of a plugin. Accepts `name@marketplace`.
pub fn named(name: &str) -> Option<Known> {
    let name = name.split('@').next().unwrap_or_default().trim().trim_start_matches('.');
    let valid = (2..=100).contains(&name.chars().count()) && safe_name(name) && name.chars().any(char::is_alphanumeric);
    valid.then(|| Known { name: name.into(), ..Default::default() })
}

pub fn from_zip(r: &Roots, file: &Path) -> io::Result<Vec<Known>> {
    let mut zip = ZipArchive::new(fs::File::open(file)?)?;
    let mut texts: Vec<(PathBuf, String)> = Vec::new();
    let mut total = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        // Some programs write Windows separators.
        let path = PathBuf::from(entry.name()?.replace('\\', "/"));
        if entry.is_dir() || !has_code_extension(&path) || path.iter().any(|c| c == "node_modules") {
            continue;
        }
        let mut bytes = Vec::new();
        entry.take(MAX_FILE).read_to_end(&mut bytes)?;
        total += bytes.len() as u64;
        if total > MAX_ZIP_TEXT {
            return Err(io::Error::other("the file is too large"));
        }
        texts.push((path, String::from_utf8_lossy(&bytes).replace('\0', "")));
    }
    let above = |end: &str, up: usize| -> Vec<PathBuf> {
        texts.iter().filter(|(p, _)| p.ends_with(end)).filter_map(|(p, _)| p.ancestors().nth(up).map(Path::to_path_buf)).collect()
    };
    let skills = above("SKILL.md", 1);
    let plugins = above(".claude-plugin/plugin.json", 2);
    let is_plugin = !plugins.is_empty();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut found = Vec::new();
    for root in if is_plugin { plugins } else { skills.clone() } {
        let read = |name: &str| texts.iter().find(|(p, _)| *p == root.join(name)).map(|(_, text)| text.trim_start_matches('\u{feff}'));
        let own = if is_plugin {
            read(".claude-plugin/plugin.json").and_then(|text| parse_json(text).ok()?["name"].as_str().map(String::from))
        } else {
            read("SKILL.md").and_then(skill_name)
        };
        let folder = file_name(&root);
        let Some(mut known) = own.as_deref().and_then(named).or_else(|| named(&folder)).or_else(|| named(&stem)) else { continue };
        known.kind = if is_plugin { "Plugin" } else { "Skill" }.into();
        if is_plugin {
            known.skills = skills.iter().filter(|s| **s != root && s.starts_with(&root)).map(|s| file_name(s)).collect();
        }
        let mut uses = Vec::new();
        texts.iter().filter(|(p, _)| p.starts_with(&root)).for_each(|(_, text)| mentioned_paths(r, text, &mut uses));
        known.uses = uses.into_iter().map(|(path, _)| path).collect();
        known.uses.sort();
        known.uses.dedup();
        known.uses.truncate(MAX_USES);
        found.push(known);
    }
    if found.is_empty() { Err(io::Error::other("it has no plugin or skill inside")) } else { Ok(found) }
}

fn skill_name(text: &str) -> Option<String> {
    let header = text.trim_start().strip_prefix("---")?.split("\n---").next()?;
    let name = header.lines().find_map(|l| l.strip_prefix("name:"))?;
    Some(name.trim().trim_matches(['"', '\'']).to_string())
}

fn load(r: &Roots) -> io::Result<Vec<Known>> {
    let doc = read_or_empty(&r.seen)?;
    Ok(doc["seen"].as_array().into_iter().flatten().filter_map(Known::from_json).collect())
}

fn update<T>(r: &Roots, change: impl FnOnce(&mut Vec<Known>) -> T) -> io::Result<T> {
    let old = load(r)?;
    let mut all = old.clone();
    let result = change(&mut all);
    if all != old {
        write_json(&r.seen, &json!({"format": 1, "seen": all.iter().map(Known::to_json).collect::<Vec<_>>()}))?;
    }
    Ok(result)
}

pub fn look_for(r: &Roots, new: Vec<Known>) -> io::Result<()> {
    update(r, |all| {
        for known in new {
            let old = all.iter().position(|k| k.is(&known.name)).map(|i| all.remove(i));
            let mut entry = old.unwrap_or_else(|| Known { name: known.name.clone(), ..Default::default() });
            entry.merge(known);
            all.push(entry);
        }
    })
}

pub fn uninstalled(r: &Roots, item: &Item) -> io::Result<()> {
    look_for(r, vec![Known::of(item)])?;
    update(r, |all| {
        if let Some(known) = all.iter_mut().find(|k| k.is(&item.name) && item.account) {
            known.clean = false;
            if !known.removed.iter().any(|o| o == item.origin) {
                known.removed.push(item.origin.into());
            }
        }
    })
}

pub fn mark_clean(r: &Roots, name: &str) -> io::Result<()> {
    update(r, |all| all.iter_mut().filter(|k| k.is(name)).for_each(|k| k.clean = true))
}

pub fn restored(r: &Roots, name: &str) -> io::Result<()> {
    update(r, |all| all.iter_mut().filter(|k| k.is(name)).for_each(|k| (k.removed, k.clean) = (vec![], false)))
}

pub fn forget(r: &Roots, name: &str) -> io::Result<()> {
    update(r, |all| all.retain(|k| !k.is(name)))
}

/// Files that only list connectors say nothing about what is installed.
pub fn complete(warnings: &[Problem]) -> bool {
    warnings.iter().all(|(place, _)| [".mcp.json", "claude_desktop_config.json"].iter().any(|f| Path::new(place).ends_with(f)))
}

/// Remembers what is installed and returns what no longer is, with what is left of it. `items` and `warnings` are the result of `scan`.
pub fn gone(r: &Roots, items: &[Item], warnings: &mut Vec<Problem>) -> Vec<Gone> {
    // With a record that cannot be read, something installed would look removed and its data would be offered.
    let complete = complete(warnings);
    let code: Vec<_> = items.iter().filter(|i| i.kind != "Connector").collect();
    let remembered = update(r, |all| {
        for item in code.iter().filter(|i| !i.built_in) {
            let new = Known::of(item);
            match all.iter_mut().find(|k| k.is(&new.name)) {
                Some(old) => old.merge(new),
                None => all.push(new),
            }
        }
        all.clone()
    });
    let all = match remembered {
        Ok(all) => all,
        Err(e) => {
            warnings.push(problem(&r.seen, e));
            return vec![];
        }
    };
    if !complete {
        return vec![];
    }
    let entries = claude_entries(r);
    // What an installed plugin has or may have is not a leftover of another one.
    let owned: Vec<_> = items.iter().flat_map(|i| i.paths.iter().chain(&i.maybe)).map(|t| lower(&t.path)).collect();
    let configs = trace_files(r);
    let mut found = Vec::new();
    for known in all.into_iter().rev() {
        let copies: Vec<_> = code.iter().filter(|i| known.is(&i.name)).collect();
        let inside = code.iter().any(|i| i.skills.iter().any(|s| known.is(s)));
        let (back, elsewhere): (Vec<_>, Vec<_>) = copies.iter().map(|i| i.origin).partition(|o| known.removed.iter().any(|removed| removed == o));
        let installed = inside || !copies.is_empty();
        if installed && known.removed.is_empty() {
            continue;
        }
        let left = (!installed).then(|| leftovers(r, &entries, &owned, &configs, &known, warnings));
        found.push(Gone { known, back, elsewhere, left });
    }
    found
}

fn leftovers(r: &Roots, entries: &[Entry], owned: &[PathBuf], configs: &[(PathBuf, String, Option<Value>)], known: &Known, warnings: &mut Vec<Problem>) -> Item {
    let bases = [&r.home, &r.app_data[0], &r.app_data[1]];
    // The file could have been edited: a path outside the folders where mentions come from is ignored.
    let rooted = |path: &PathBuf| {
        let clean = !path.components().any(|c| c == std::path::Component::ParentDir);
        let base = bases.iter().filter(|b| clean && path.starts_with(b) && path != **b).max_by_key(|b| b.as_os_str().len())?;
        Some((path.clone(), base.to_path_buf()))
    };
    let mut item = Item {
        name: known.name.clone(),
        kind: KIND,
        skills: known.skills.clone(),
        account: known.account,
        uses: known.uses.iter().filter_map(rooted).collect(),
        ids: known.ids.clone(),
        ..Default::default()
    };
    find_related(r, entries, owned, &mut item);
    item.edits = left_entries(r, known, warnings);
    item.traces = traces(configs, &item);
    item
}

/// Entries of the configuration files under its name, whatever the marketplace.
fn left_entries(r: &Roots, known: &Known, warnings: &mut Vec<Problem>) -> Vec<Edit> {
    let mut files: Vec<_> = ["settings.json", "settings.local.json", "cowork_settings.json", ".credentials.json"].map(|f| r.config.join(f)).into();
    files.push(r.state.clone());
    for org in r.desktop.iter().flat_map(|b| dirs(&b.join("local-agent-mode-sessions"))).flat_map(|account| dirs(&account)) {
        files.push(org.join("cowork_settings.json"));
    }
    let mut edits = Vec::new();
    for file in files {
        let doc = match read_or_empty(&file) {
            Ok(doc) => doc,
            Err(e) => {
                let warning = problem(&file, e);
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
                continue;
            }
        };
        for section in ["enabledPlugins", "pluginConfigs", "prependPlugins", "appendPlugins", "pluginSecrets", "pluginUsage", "skillOverrides", "skillUsage"] {
            let keys: Vec<(&str, &Value)> = match &doc[section] {
                Value::Object(map) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
                Value::Array(list) => list.iter().filter_map(|v| Some((v.as_str()?, v))).collect(),
                _ => continue,
            };
            for (key, value) in keys {
                // Secrets are under `id/server`.
                let id = if section == "pluginSecrets" { key.split('/').next().unwrap_or(key) } else { key };
                let own = match id.rsplit_once('@') {
                    Some((name, _)) => known.is(name) || known.ids.iter().any(|i| i == id),
                    None => section.starts_with("skill") && known.is(id) || known.ids.iter().any(|i| i.starts_with("plugin_") && i == id),
                };
                // Turned off for the plugins of the account: without it, Claude Code would turn it on if it came back.
                let guard = section == "enabledPlugins" && id.ends_with("@synced") && *value == false;
                if own && !guard && !edits.iter().any(|e: &Edit| e.file == file && e.id == id && e.section[1..] == *section) {
                    edits.push(Edit::new(file.clone(), section, id));
                }
            }
        }
    }
    edits
}

/// Installed again after its leftovers were listed: they are in use.
pub fn is_back(r: &Roots, name: &str) -> bool {
    let name = name.to_lowercase();
    installed(r, &mut vec![]).iter().any(|i| i.name.to_lowercase() == name || i.skills.iter().any(|s| s.to_lowercase() == name))
}

/// Name and origin of what came from the account and is on this PC. Faster than `scan`.
pub fn from_account(r: &Roots) -> Vec<(String, &'static str)> {
    installed(r, &mut vec![]).into_iter().filter(|i| i.account).map(|i| (i.name, i.origin)).collect()
}

/// How long Claude must stay open. A user report says that it asks the account when it starts and every 10 minutes.
pub const WAIT: u64 = 12 * 60;

#[derive(Debug, PartialEq)]
pub struct Watched {
    pub name: String,
    pub origins: Vec<String>,
    /// Seconds with Claude open; `None` until it has been seen closed, because it asks the account when it starts.
    pub open: Option<u64>,
    pub back: bool,
}

impl Watched {
    pub fn tick(&mut self, claude_open: bool, seconds: u64) {
        self.open = match self.open {
            _ if !claude_open => Some(0),
            open => open.map(|s| s + seconds),
        };
    }

    pub fn see(&mut self, present: &[(String, &'static str)]) {
        self.back = present.iter().any(|(name, origin)| name.to_lowercase() == self.name.to_lowercase() && self.origins.iter().any(|o| o == origin));
    }

    pub fn finished(&self) -> bool {
        self.back || self.open.is_some_and(|s| s >= WAIT)
    }
}

/// Keeps the progress of the ones that were already there.
pub fn watch(watched: &mut Vec<Watched>, gone: &[Gone]) {
    let waiting = gone.iter().filter(|g| !g.known.removed.is_empty() && !g.known.clean && g.back.is_empty());
    let new = waiting.map(|g| {
        let open = watched.iter().find(|w| w.name == g.known.name && w.origins == g.known.removed).and_then(|w| w.open);
        Watched { name: g.known.name.clone(), origins: g.known.removed.clone(), open, back: false }
    });
    *watched = new.collect();
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox, take};
    use super::*;

    fn look(r: &Roots) -> Vec<Gone> {
        let (items, mut warnings) = scan(r);
        gone(r, &items, &mut warnings)
    }

    fn left(gone: &Gone) -> Vec<PathBuf> {
        let mut paths: Vec<_> = gone.left.as_ref().unwrap().maybe.iter().map(|t| t.path.clone()).collect();
        paths.sort();
        paths
    }

    /// What a plugin called `tool` with the skill `helper` may leave, and things that only look like it.
    fn leave(r: &Roots) -> Vec<PathBuf> {
        let org = r.desktop[0].join("local-agent-mode-sessions/acc/org");
        let mut own = vec![
            r.plugin_cache.join("data/tool-synced"), r.plugin_cache.join("data/tool-inline"), r.config.join("plugins/.trash/tool"),
            org.join("local_1/.claude/plugins/data/tool-inline"), r.home.join(".tool"), r.home.join(".helper"), r.app_data[0].join("tool"),
            r.home.join(".cache/tool-models"),
        ];
        own.iter().for_each(|d| put(d.join("f"), "x"));
        for other in [
            org.join("local_1/outputs/tool.docx"), r.home.join("tool/mine"), r.home.join(".toolbox/f"), r.plugin_cache.join("data/pro-tool-m/f"),
            r.config.join("projects/tool/x.jsonl"), r.desktop[0].join("IndexedDB/tool/f"),
        ] {
            put(other, "x");
        }
        put(r.config.join("settings.json"), r#"{"enabledPlugins":{"tool@synced":false,"tool@m":true,"tools@m":true},"pluginConfigs":{"tool@synced":{}}}"#);
        put(r.config.join(".credentials.json"), r#"{"claudeAiOauth":{"t":1},"pluginSecrets":{"tool@synced/srv":{},"pro@m":{}}}"#);
        own.sort();
        own
    }

    fn zip(file: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(file).unwrap());
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn removed_from_claude_first_its_leftovers_are_still_found() {
        let r = sandbox("gone");
        let plugin = r.desktop[0].join("rpm/acc/org/plugin_1");
        put(plugin.join(".claude-plugin/plugin.json"), r#"{"name":"Tool"}"#);
        put(plugin.join("skills/helper/SKILL.md"), "Saves in ~/.cache/tool-models and ~/.ssh");
        assert!(look(&r).is_empty());
        fs::remove_dir_all(&plugin).unwrap();
        let own = leave(&r);
        put(r.home.join(".ssh/id"), "x");
        let found = look(&r);
        assert_eq!(found.len(), 1);
        assert_eq!(left(&found[0]), own);
        assert!(found[0].known.account && found[0].known.removed.is_empty());

        let item = found[0].left.as_ref().unwrap();
        uninstall(item, &item.maybe).unwrap();
        assert!(own.iter().all(|p| !p.exists()) && r.home.join(".toolbox/f").exists() && r.home.join(".ssh/id").exists());
        let settings = read_json(&r.config.join("settings.json")).unwrap();
        assert_eq!(settings, json!({"enabledPlugins":{"tool@synced":false,"tools@m":true},"pluginConfigs":{}}));
        assert_eq!(read_json(&r.config.join(".credentials.json")).unwrap(), json!({"claudeAiOauth":{"t":1},"pluginSecrets":{"pro@m":{}}}));
        let found = look(&r);
        assert!(left(&found[0]).is_empty() && found[0].left.as_ref().unwrap().edits.is_empty());
        forget(&r, "tool").unwrap();
        assert!(look(&r).is_empty());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn finds_leftovers_with_the_zip_and_fewer_with_the_name() {
        let r = sandbox("zip");
        let own = leave(&r);
        look_for(&r, vec![named(" tool@m ").unwrap()]).unwrap();
        let by_name = left(&look(&r)[0]);
        assert!(by_name.len() == own.len() - 2 && by_name.iter().all(|p| own.contains(p)), "{by_name:?}");

        let file = r.home.join("my upload.zip");
        zip(&file, &[
            ("pack/.claude-plugin/plugin.json", "\u{feff}{\"name\":\"tool\"}"), ("pack/skills/helper/SKILL.md", "---\nname: helper\n---\n"),
            ("pack\\run.js", "join(homedir(), '.cache', 'tool-models')"), ("pack/node_modules/x/i.js", "~/.x/y"), ("pack/logo.png", "~/.tool-png/x"),
        ]);
        let known = from_zip(&r, &file).unwrap();
        assert_eq!((known.len(), known[0].skills.as_slice(), known[0].uses.as_slice()), (1, &["helper".to_string()][..], &[r.home.join(".cache/tool-models")][..]));
        look_for(&r, known).unwrap();
        assert_eq!(left(&look(&r)[0]), own);

        zip(&file, &[("SKILL.md", "---\ndescription: x\nname: \"solo\"\n---\n~/.solo/x")]);
        assert_eq!(from_zip(&r, &file).unwrap()[0].name, "solo");
        zip(&file, &[("SKILL.md", "no header")]);
        assert_eq!(from_zip(&r, &file).unwrap()[0].name, "my upload");
        zip(&file, &[("a.txt", "x")]);
        assert!(from_zip(&r, &file).is_err());
        put(file.clone(), "not a zip");
        assert!(from_zip(&r, &file).is_err());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn a_typed_name_never_offers_claude_personal_or_installed_things() {
        let r = sandbox("typed");
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{"one-pro@m":[]}}"#);
        put(r.plugin_cache.join("cache/m/one-pro/1/run.js"), "~/.one-pro/x");
        put(r.plugin_cache.join("data/one-pro-m/f"), "x");
        put(r.config.join("one-pro-state/f"), "x");
        put(r.home.join(".one-pro/x"), "x");
        put(r.config.join("skills/mine/SKILL.md"), "x");
        put(r.config.join("skills/synced/acc/xlsx/SKILL.md"), "x");
        put(r.config.join("projects/p/x.jsonl"), "x");
        put(r.config.join("settings.json"), "{}");
        put(r.config.join(".credentials.json"), "{}");
        put(r.home.join(".ssh/id"), "x");
        put(r.backups.join("a.zip"), "x");
        for dir in ["Local Storage/leveldb", "Network"] {
            put(r.desktop[0].join(dir).join("LOG"), "x");
        }
        look(&r);
        let names = [
            "one", "claude", "plugins", "data", "cache", "skills", "synced", "trash", "projects", "settings", "credentials", "ssh", "rpm", "network",
            "local-agent-mode-sessions", "log", "backups", "claude janitor", "local", "roaming", "temp", "documents",
        ];
        look_for(&r, names.iter().filter_map(|n| named(n)).collect()).unwrap();
        let found = look(&r);
        assert_eq!(found.len(), names.len());
        for gone in &found {
            assert!(left(gone).is_empty(), "{}: {:?}", gone.known.name, left(gone));
        }
        for name in ["", "x", "..", "a/b", "a\\b", "---", "@m"] {
            assert!(named(name).is_none(), "{name}");
        }
        assert_eq!(named("c:").is_none(), cfg!(windows));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn with_an_unreadable_record_nothing_looks_removed() {
        let r = sandbox("unreadable");
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{"one@m":[]}}"#);
        put(r.plugin_cache.join("data/one-m/f"), "x");
        assert!(look(&r).is_empty());
        put(r.plugin_cache.join("installed_plugins.json"), "{broken");
        assert!(look(&r).is_empty());
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{}}"#);
        assert_eq!(left(&look(&r)[0]), [r.plugin_cache.join("data/one-m")]);
        put(r.seen.clone(), &json!({"seen":[{"name":"../x"},{"name":"evil","uses":[r.home.join("../evil"), "/evil", r.home.clone()]},7]}).to_string());
        put(r.home.with_file_name("evil").join("f"), "x");
        assert!(look(&r).iter().all(|g| left(g).is_empty()));
        put(r.seen.clone(), "{broken");
        let (items, mut warnings) = scan(&r);
        assert!(gone(&r, &items, &mut warnings).is_empty() && warnings.len() == 1);
        fs::remove_dir_all(r.home.with_file_name("evil")).unwrap();
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn tells_whether_it_came_back() {
        let r = sandbox("back");
        let desktop = r.desktop[0].join("rpm/acc/org/plugin_1/.claude-plugin/plugin.json");
        let code = r.config.join("plugins/synced/acc/tool/x");
        let install = || [&desktop, &code].iter().for_each(|f| put(f.to_path_buf(), r#"{"name":"tool"}"#));
        let uninstall_one = |origin: &str| {
            let item = scan(&r).0.into_iter().find(|i| i.origin == origin).unwrap();
            backup::uninstall_saving(&r, &item, &[]).unwrap();
            uninstalled(&r, &item).unwrap();
        };
        let mut watched = vec![];
        install();
        look(&r);
        uninstall_one("Claude desktop, from your account");
        // The other copy was never uninstalled: it did not come back.
        let found = look(&r);
        assert_eq!((found[0].back.len(), found[0].elsewhere.as_slice(), found[0].left.is_none()), (0, &["Claude Code, from your account"][..], true));
        uninstall_one("Claude Code, from your account");
        let found = look(&r);
        assert!(found[0].back.is_empty() && found[0].left.is_some());

        watch(&mut watched, &found);
        watched[0].tick(true, WAIT);
        assert!(!watched[0].finished(), "Claude was already open");
        watched[0].tick(false, 2);
        watched[0].tick(true, WAIT - 1);
        watched[0].see(&from_account(&r));
        assert!(!watched[0].finished());
        watch(&mut watched, &found);
        watched[0].tick(true, 1);
        assert!(watched[0].finished() && !watched[0].back);
        mark_clean(&r, "tool").unwrap();
        let found = look(&r);
        watch(&mut watched, &found);
        assert!(found[0].known.clean && watched.is_empty());

        put(desktop.clone(), r#"{"name":"tool"}"#);
        assert_eq!(look(&r)[0].back, ["Claude desktop, from your account"]);
        uninstall_one("Claude desktop, from your account");
        watch(&mut watched, &look(&r));
        put(desktop.clone(), r#"{"name":"tool"}"#);
        watched[0].see(&from_account(&r));
        assert!(watched[0].finished() && watched[0].back);
        watch(&mut watched, &look(&r));
        assert!(watched.is_empty(), "the window must not scan for ever");

        restored(&r, "Tool").unwrap();
        assert!(look(&r).is_empty());
        assert_eq!(take(&r, "tool").origin, "Claude desktop, from your account");
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn remembers_any_name_despite_a_broken_connector_file() {
        let r = sandbox("anyname");
        put(r.home.join("repo/.mcp.json"), "{broken");
        put(r.state.clone(), &json!({"projects":{r.home.join("repo").to_str().unwrap():{}}}).to_string());
        let names = ["Files: local", "Docs / Notes", "x", "Foo @bar"];
        for (i, name) in names.iter().enumerate() {
            put(r.desktop[0].join(format!("Claude Extensions/{i}/manifest.json")), &json!({"display_name": name}).to_string());
        }
        assert!(look(&r).is_empty() && is_back(&r, "docs / notes"));
        fs::remove_dir_all(r.desktop[0].join("Claude Extensions")).unwrap();
        let mut found: Vec<_> = look(&r).into_iter().map(|g| g.known.name).collect();
        found.sort();
        assert_eq!(found, ["Docs / Notes", "Files: local", "Foo @bar", "x"]);
        assert!(!is_back(&r, "docs / notes"));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn a_plugin_that_names_thousands_of_paths_is_capped() {
        let r = sandbox("many");
        put(r.config.join("skills/memo/SKILL.md"), &(0..5000).map(|i| format!("~/.q/{i} ")).collect::<String>());
        look(&r);
        assert_eq!(load(&r).unwrap()[0].uses.len(), MAX_USES);
        fs::remove_dir_all(&r.home).unwrap();
    }
}
