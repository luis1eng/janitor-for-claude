//! Detection and removal. Paths are documented in README.md.
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

pub mod backup;
pub mod clean;
pub mod connectors;
pub mod markets;
pub mod removed;
mod review;

/// Where it happened and why. The window translates the reason.
pub type Problem = (String, String);

#[derive(Debug)]
pub struct Failure {
    pub untouched: bool,
    pub problems: Vec<Problem>,
}

/// Folders to search; the tests point them at a temporary directory.
pub struct Roots {
    pub home: PathBuf,
    /// `~/.claude`
    pub config: PathBuf,
    /// `~/.claude.json`
    pub state: PathBuf,
    pub plugin_cache: PathBuf,
    pub desktop: Vec<PathBuf>,
    pub app_data: Vec<PathBuf>,
    /// Other folders of the desktop app. They hold no plugins, only caches and logs next to the program.
    pub local: Vec<PathBuf>,
    pub temp: PathBuf,
    /// In the local folder, which is private to the user and not synchronized: a backup may hold keys.
    pub backups: PathBuf,
    pub seen: PathBuf,
}

#[derive(Default)]
pub struct Item {
    pub name: String,
    pub kind: &'static str,
    pub origin: &'static str,
    /// Marketplace or project, if any.
    pub place: String,
    pub skills: Vec<String>,
    pub paths: Vec<Target>,
    /// Only the name matches: the user decides.
    pub maybe: Vec<Target>,
    /// They exist and its code mentions them, but under another name: only reported.
    pub mentioned: Vec<PathBuf>,
    /// Every path its code names, whether it exists or not, and the folder it hangs from.
    uses: Vec<(PathBuf, PathBuf)>,
    /// Only leftovers: other names that Claude gave it.
    ids: Vec<String>,
    /// Configuration files where the name will still appear.
    pub traces: Vec<PathBuf>,
    pub edits: Vec<Edit>,
    /// Comes from the claude.ai account: downloaded again unless removed there.
    pub account: bool,
    pub built_in: bool,
    pub version: String,
    pub switch: Option<Switch>,
    pub findings: Vec<(&'static str, PathBuf)>,
    /// Files of code too large or from `node_modules`.
    pub unreviewed: usize,
    /// Positions of the items with the same name and whether the files are equal; `None` if it is a skill inside a plugin.
    pub twins: Vec<(usize, Option<bool>)>,
    /// Only connectors: program or address.
    pub command: String,
    pub broken: Option<&'static str>,
    pub size: u64,
}

#[derive(Clone)]
pub struct Target {
    pub path: PathBuf,
    pub what: &'static str,
    pub size: u64,
    pub files: Vec<PathBuf>,
    /// The real path must stay inside this folder.
    root: PathBuf,
}

#[derive(Clone, PartialEq)]
pub struct Edit {
    pub file: PathBuf,
    /// JSON pointer, such as `/plugins`.
    section: String,
    id: String,
}

#[derive(Clone)]
pub struct Switch {
    pub file: PathBuf,
    /// `enabledPlugins`, `skillOverrides` or empty for the settings of an extension.
    section: &'static str,
    id: String,
    pub on: bool,
}

impl Roots {
    pub fn detect() -> Result<Self, Problem> {
        let home = env::home_dir().ok_or_else(|| ("~".to_string(), "user folder not found".to_string()))?;
        let var = |k| env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let custom = var("CLAUDE_CONFIG_DIR");
        let config = custom.clone().unwrap_or_else(|| home.join(".claude"));
        let [roaming, local] = if cfg!(windows) {
            [var("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming")), var("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local"))]
        } else {
            // The specification says to ignore the ones that are not absolute.
            let xdg = |k, or: &str| var(k).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(or));
            [xdg("XDG_CONFIG_HOME", ".config"), xdg("XDG_DATA_HOME", ".local/share")]
        };

        let mut desktop = vec![roaming.join("Claude"), (if cfg!(windows) { &local } else { &roaming }).join("Claude-3p")];
        desktop.extend(dirs(&local.join("Claude-Data")));
        let mut others = vec![local.join("Claude")];
        for package in dirs(&local.join("Packages")) {
            if file_name(&package).starts_with("Claude_") {
                desktop.push(package.join("LocalCache/Roaming/Claude"));
                desktop.push(package.join("LocalCache/Local/Claude-3p"));
                others.push(package.join("LocalCache/Local/Claude"));
            }
        }
        // An NTFS junction can make two paths the same folder.
        let mut seen = Vec::new();
        let mut unseen = |d: &PathBuf| d.canonicalize().is_ok_and(|c| !seen.contains(&c) && { seen.push(c); true });
        desktop.retain(&mut unseen);
        others.retain(unseen);

        Ok(Roots {
            state: custom.unwrap_or_else(|| home.clone()).join(".claude.json"),
            plugin_cache: var("CLAUDE_CODE_PLUGIN_CACHE_DIR").unwrap_or_else(|| config.join("plugins")),
            // The first name of the app: changing it would hide the backups already saved.
            backups: local.join("Claude Janitor").join("Backups"),
            seen: local.join("Claude Janitor").join("seen.json"),
            app_data: vec![roaming, local],
            local: others,
            temp: env::temp_dir(),
            home,
            config,
            desktop,
        })
    }
}

/// What is installed, without looking for what it saved elsewhere.
fn installed(r: &Roots, warnings: &mut Vec<Problem>) -> Vec<Item> {
    let mut items = Vec::new();

    scan_marketplace(r, &r.config, &r.plugin_cache, "Claude Code", &mut items, warnings);
    scan_marketplace(r, &r.config, &r.config.join("cowork_plugins"), "Cowork", &mut items, warnings);
    for bucket in dirs(&r.config.join("plugins/synced")) {
        for dir in dirs(&bucket) {
            let name = file_name(&dir);
            let id = format!("{name}@synced");
            let mut item = Item::new(&name, "Plugin", "Claude Code, from your account", &dir, &r.config);
            item.account = true;
            item.add_path(bucket.join(format!("{name}.meta.json")), "Account record", &r.config);
            item.add_path(r.plugin_cache.join("data").join(data_dir_name(&id)), "Saved data", &r.plugin_cache);
            item.edits.push(Edit::new(bucket.join("manifest.json"), "plugins", &name));
            item.edits.extend(settings_edits(&r.config, &r.state, &id));
            items.push(item);
        }
    }

    let skills = r.config.join("skills");
    for dir in find_skills(&skills, 0) {
        items.push(skill(r, &dir, "Claude Code", &skills));
    }
    for dir in find_skills(&skills.join("synced"), 1) {
        let mut item = skill(r, &dir, "Claude Code, from your account", &skills);
        item.account = true;
        items.push(item);
    }
    match read_json(&r.state) {
        Ok(state) => {
            // The user folder can be a project too, and Windows may list one project with several spellings.
            let mut seen: Vec<_> = skills.canonicalize().into_iter().collect();
            for project in state["projects"].as_object().into_iter().flat_map(|p| p.keys()).filter(|p| Path::new(p).is_absolute()) {
                let root = Path::new(project).join(".claude/skills");
                let Ok(real) = root.canonicalize() else { continue };
                if seen.contains(&real) {
                    continue;
                }
                seen.push(real);
                for dir in find_skills(&root, 0) {
                    let mut item = skill(r, &dir, "Project", &root);
                    item.place = project.clone();
                    // The order matters: `/skills` writes in the local file.
                    for file in ["settings.local.json", "settings.json"] {
                        item.edits.push(Edit::new(root.with_file_name(file), "skillOverrides", &item.name));
                    }
                    items.push(item);
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => warnings.push(problem(&r.state, e)),
    }

    for base in &r.desktop {
        let sessions = base.join("local-agent-mode-sessions");
        for org in dirs(&sessions).iter().flat_map(|account| dirs(account)) {
            scan_account_plugins(r, base, &org.join("rpm"), &mut items);
            for sub in ["cowork_plugins", "remote_cowork_plugins"] {
                scan_marketplace(r, &org, &org.join(sub), "Claude desktop", &mut items, warnings);
            }
        }
        for org in dirs(&base.join("rpm")).iter().flat_map(|account| dirs(account)) {
            scan_account_plugins(r, base, &org, &mut items);
        }
        for dir in find_skills(&sessions.join("skills-plugin"), 3) {
            let mut item = skill(r, &dir, "Claude desktop, from your account", base);
            item.account = true;
            // An account plugin with one skill also gets a copy here: one row that removes both.
            let backing = manifest_entry(&item).and_then(|e| e["backingPluginId"].as_str().map(String::from));
            let is_backing = |t: &Target| t.path.starts_with(base) && Some(file_name(&t.path)) == backing;
            match items.iter_mut().find(|i| i.paths.first().is_some_and(is_backing)) {
                Some(plugin) => {
                    plugin.paths.append(&mut item.paths);
                    plugin.edits.append(&mut item.edits);
                }
                None => items.push(item),
            }
        }
        for dir in dirs(&base.join("Claude Extensions")) {
            let id = file_name(&dir);
            let manifest = read_json(&dir.join("manifest.json")).unwrap_or_default();
            let name = manifest["display_name"].as_str().or(manifest["name"].as_str()).unwrap_or(&id);
            let mut item = Item::new(name, "Extension", "Claude desktop", &dir, base);
            item.version = manifest["version"].as_str().unwrap_or_default().into();
            let settings = base.join("Claude Extensions Settings").join(format!("{id}.json"));
            let on = read_json(&settings).ok().and_then(|s| s["isEnabled"].as_bool());
            item.switch = on.map(|on| Switch { file: settings.clone(), section: "", id: "isEnabled".into(), on });
            item.add_path(settings, "Saved settings", base);
            item.edits.push(Edit::new(base.join("extensions-installations.json"), "extensions", &id));
            items.push(item);
        }
    }

    items
}

pub fn scan(r: &Roots) -> (Vec<Item>, Vec<Problem>) {
    let mut warnings = Vec::new();
    let mut items = installed(r, &mut warnings);
    let named = claude_entries(r);
    let owned: Vec<PathBuf> = items.iter().flat_map(|i| &i.paths).map(|t| lower(&t.path)).collect();
    let configs = trace_files(r);
    let mut docs = Docs::default();
    for item in &mut items {
        find_related(r, &named, &owned, item);
        review::finish(item);
        if item.kind != "Extension" {
            item.switch = switch(item, &mut docs);
        }
        item.edits.retain(|e| match docs.get(&e.file) {
            Ok(doc) => has_entry(doc, e),
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => {
                let warning = problem(&e.file, err);
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
                true // Kept so that uninstall() fails before deleting anything.
            }
        });
        item.traces = traces(&configs, item);
        item.size = item.paths.iter().map(|t| t.size).sum();
    }
    items.extend(connectors::connectors(r, &mut docs, &mut warnings));
    items.sort_by_cached_key(|i| i.name.to_lowercase());
    find_twins(&mut items);
    (items, warnings)
}

/// Deletes the folders first and the records last, so a partial failure can be retried.
/// Checks the disk at the end and returns what is still there because the user did not tick it.
pub fn uninstall(item: &Item, extra: &[Target]) -> Result<Vec<PathBuf>, Failure> {
    let targets: Vec<_> = item.paths.iter().chain(extra).collect();
    let unreadable = item.edits.iter().filter_map(|e| read_json(&e.file).err().map(|err| problem(&e.file, err)));
    let unsafe_paths = targets.iter().filter_map(|t| t.check().err().map(|err| problem(&t.path, err)));
    let mut problems: Vec<_> = unreadable.chain(unsafe_paths).collect();
    problems.dedup();
    if !problems.is_empty() {
        return Err(Failure { untouched: true, problems });
    }
    for target in targets {
        if let Err(e) = remove(&target.path) {
            problems.push(problem(&target.path, e));
        } else if exists(&target.path) {
            problems.push(problem(&target.path, "still on disk"));
        }
    }
    if problems.is_empty() {
        for edit in &item.edits {
            if let Err(e) = edit.apply() {
                problems.push(problem(&edit.file, e));
            } else if read_json(&edit.file).is_ok_and(|doc| has_entry(&doc, edit)) {
                problems.push(problem(&edit.file, "the entry is still there"));
            }
        }
    }
    if problems.is_empty() {
        Ok(item.maybe.iter().map(|t| &t.path).filter(|p| exists(p)).chain(&item.traces).cloned().collect())
    } else {
        Err(Failure { untouched: false, problems })
    }
}

pub struct Several {
    pub done: Vec<Item>,
    /// What still exists with their names.
    pub left: Vec<PathBuf>,
    pub failed: Vec<(String, Failure)>,
}

/// One after another, each with its backup. If one fails, the others go on.
pub fn uninstall_many(r: &Roots, items: Vec<(Item, Vec<Target>)>, save: bool) -> Several {
    let mut result = Several { done: vec![], left: vec![], failed: vec![] };
    for (item, mut extra) in items {
        // Two of them may have offered the same folder.
        extra.retain(|t| exists(&t.path));
        match if save { backup::uninstall_saving(r, &item, &extra) } else { uninstall(&item, &extra) } {
            Ok(left) => {
                result.left.extend(left);
                result.done.push(item);
            }
            Err(failure) => result.failed.push((item.name, failure)),
        }
    }
    result.left.retain(|p| exists(p));
    result.left.sort();
    result.left.dedup();
    result
}

/// The account puts a copy in each Claude app: two of those are not a duplicate.
fn find_twins(items: &mut [Item]) {
    let code = |i: &Item| i.kind != "Connector" && i.kind != "Extension";
    for a in 0..items.len() {
        let mut twins = Vec::new();
        for (b, other) in items.iter().enumerate() {
            let item = &items[a];
            if a == b || !code(item) || !code(other) || (item.account && other.account) {
                continue;
            }
            if item.name.eq_ignore_ascii_case(&other.name) {
                twins.push((b, Some(same_files(item, other))));
            } else if (item.kind == "Skill" && other.skills.contains(&item.name)) || (other.kind == "Skill" && item.skills.contains(&other.name)) {
                twins.push((b, None));
            }
        }
        items[a].twins = twins;
    }
}

fn same_files(a: &Item, b: &Item) -> bool {
    let (Some(a), Some(b)) = (a.paths.first(), b.paths.first()) else { return false };
    let names = |t: &Target| {
        let mut names: Vec<_> = t.files.iter().filter_map(|f| Some(f.strip_prefix(&t.path).ok()?.to_path_buf())).collect();
        names.sort();
        names
    };
    let equal = |name: &PathBuf| fs::read(a.path.join(name)).is_ok_and(|x| fs::read(b.path.join(name)).is_ok_and(|y| x == y));
    names(a) == names(b) && names(a).iter().all(equal)
}

fn problem(path: &Path, reason: impl ToString) -> Problem {
    (path.display().to_string(), reason.to_string())
}

impl Item {
    fn new(name: &str, kind: &'static str, origin: &'static str, dir: &Path, root: &Path) -> Self {
        let mut item = Item {
            // An empty name would match every file when looking for leftovers.
            name: if name.trim().is_empty() { file_name(dir) } else { name.into() },
            kind,
            origin,
            skills: find_skills(&dir.join("skills"), 0).iter().map(|s| file_name(s)).collect(),
            version: read_json(&dir.join(".claude-plugin/plugin.json")).ok().and_then(|own| Some(own["version"].as_str()?.into())).unwrap_or_default(),
            ..Default::default()
        };
        item.add_path(dir.into(), "Installed files", root);
        item
    }

    fn add_path(&mut self, path: PathBuf, what: &'static str, root: &Path) {
        if exists(&path) {
            self.paths.push(Target::new(path, what, root));
        }
    }
}

impl Target {
    fn new(path: PathBuf, what: &'static str, root: &Path) -> Self {
        let (mut size, mut files) = (0, Vec::new());
        measure(&path, &mut size, &mut files);
        Target { path, what, size, files, root: root.into() }
    }

    /// Also what is behind a link to a folder: `files` leaves it out because it is not deleted.
    fn readable(&self) -> Vec<PathBuf> {
        let mut files = self.files.clone();
        if self.path.is_symlink() {
            fs::read_dir(&self.path).into_iter().flatten().flatten().for_each(|e| measure(&e.path(), &mut 0, &mut files));
        }
        files
    }

    fn check(&self) -> io::Result<()> {
        let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        if self.path.file_name().is_some() && parent.canonicalize()?.starts_with(self.root.canonicalize()?) {
            Ok(())
        } else {
            Err(io::Error::other("the path leaves the expected folder"))
        }
    }
}

impl Edit {
    fn new(file: PathBuf, section: &str, id: &str) -> Self {
        Edit { file, section: format!("/{section}"), id: id.into() }
    }

    fn apply(&self) -> io::Result<()> {
        let mut doc = read_json(&self.file)?;
        if !has_entry(&doc, self) {
            return Ok(());
        }
        remove_entry(&mut doc, self);
        write_json(&self.file, &doc)
    }
}

impl Switch {
    pub fn flip(&self) -> io::Result<()> {
        let mut doc = read_or_empty(&self.file)?;
        let pointer = if self.section.is_empty() { String::new() } else { format!("/{}", self.section) };
        let map = section_mut(&mut doc, &pointer, Value::Object(Default::default()))?;
        let map = map.as_object_mut().ok_or_else(|| io::Error::other("the file has another format now"))?;
        if self.section != "skillOverrides" {
            map.insert(self.id.clone(), (!self.on).into());
        } else if self.on {
            map.insert(self.id.clone(), "off".into());
        } else {
            map.remove(&self.id);
        }
        write_json(&self.file, &doc)
    }
}

/// What the documentation says can be turned off here. `edits` still has the files without its entry.
fn switch(item: &Item, docs: &mut Docs) -> Option<Switch> {
    let section = if item.kind == "Skill" { "skillOverrides" } else { "enabledPlugins" };
    let places: Vec<_> = item.edits.iter().filter(|e| e.section[1..] == *section).collect();
    let mut set = places.iter().filter_map(|e| Some((*e, docs.get(&e.file).as_ref().ok()?.pointer(&e.section)?.get(&e.id)?.clone())));
    let (edit, on) = match (set.next(), set.next()) {
        // The entries of the desktop app are not documented: they are only changed where it already wrote one.
        (None, _) => (*places.first().filter(|_| item.origin.starts_with("Claude Code") || item.origin == "Project")?, true),
        (Some((edit, Value::Bool(on))), None) => (edit, on),
        // The other states, such as `name-only`, would be lost: turning it on again only removes the entry.
        (Some((edit, Value::String(state))), None) if item.kind == "Skill" && (state == "on" || state == "off") => (edit, state == "on"),
        // Set in several places: which one wins depends on the project.
        _ => return None,
    };
    Some(Switch { file: edit.file.clone(), section, id: edit.id.clone(), on })
}

#[derive(Default)]
struct Docs(HashMap<PathBuf, io::Result<Value>>);

impl Docs {
    fn get(&mut self, file: &Path) -> &io::Result<Value> {
        self.0.entry(file.into()).or_insert_with(|| read_json(file))
    }
}

fn read_or_empty(file: &Path) -> io::Result<Value> {
    match read_json(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Object(Default::default())),
        other => other,
    }
}

fn section_mut<'a>(doc: &'a mut Value, pointer: &str, empty: Value) -> io::Result<&'a mut Value> {
    let mut place = doc;
    let mut keys = pointer.split('/').skip(1).map(|k| k.replace("~1", "/").replace("~0", "~")).peekable();
    while let Some(key) = keys.next() {
        let missing = if keys.peek().is_none() { empty.clone() } else { Value::Object(Default::default()) };
        let map = place.as_object_mut().ok_or_else(|| io::Error::other("the file has another format now"))?;
        place = map.entry(key).or_insert(missing);
    }
    Ok(place)
}

/// Never leaves the file half written.
fn write_json(file: &Path, doc: &Value) -> io::Result<()> {
    let text = unmark_halves(&serde_json::to_string_pretty(doc)?);
    if !file.exists() {
        fs::create_dir_all(file.parent().unwrap_or(file))?;
        fs::write(file, "{}")?;
    }
    // Real path: renaming over a link would replace it.
    let file = file.canonicalize()?;
    let tmp = file.with_extension("janitor-tmp");
    let write = || {
        fs::copy(&file, &tmp)?; // keeps the permissions of the original
        let mut out = fs::File::create(&tmp)?;
        out.write_all(text.as_bytes())?;
        out.sync_all()?; // otherwise a power cut after the rename could leave it empty
        drop(out); // Windows cannot rename an open file
        fs::rename(&tmp, &file)
    };
    let written = write();
    if written.is_err() {
        let _ = fs::remove_file(&tmp); // may hold credentials
    }
    written
}

fn scan_marketplace(r: &Roots, config: &Path, root: &Path, origin: &'static str, items: &mut Vec<Item>, warnings: &mut Vec<Problem>) {
    let record = root.join("installed_plugins.json");
    let doc = match read_json(&record) {
        Ok(doc) => doc,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => return warnings.push(problem(&record, e)),
    };
    let Some(plugins) = doc["plugins"].as_object() else { return };
    for (id, installs) in plugins {
        let Some((name, market)) = id.rsplit_once('@').filter(|(n, m)| safe_name(n) && safe_name(m)) else {
            warnings.push((format!("{} ({id})", record.display()), "invalid plugin identifier".into()));
            continue;
        };
        // Claude writes `my.market` as `my-market` in the disk.
        let data = data_dir_name(id);
        let shared = plugins.keys().any(|k| k != id && data_dir_name(k).eq_ignore_ascii_case(&data));
        let renamed = root.join("cache").join(data_dir_name(market)).join(data_dir_name(name));
        let dir = if !shared && exists(&renamed) { renamed } else { root.join("cache").join(market).join(name) };
        let mut item = Item::new(name, "Plugin", origin, &dir, root);
        item.place = market.into();
        item.version = installs[0]["version"].as_str().unwrap_or_default().into();
        for version in dirs(&dir) {
            item.skills.extend(find_skills(&version.join("skills"), 0).iter().map(|s| file_name(s)));
        }
        item.skills.sort();
        item.skills.dedup();
        if !shared {
            item.add_path(root.join("data").join(data), "Saved data", root);
        }
        item.edits.push(Edit::new(record.clone(), "plugins", id));
        item.edits.extend(settings_edits(config, &r.state, id));
        for project in installs.as_array().into_iter().flatten().filter_map(|i| i["projectPath"].as_str()) {
            for file in ["settings.json", "settings.local.json"] {
                let file = Path::new(project).join(".claude").join(file);
                if item.edits.iter().all(|e| e.file != file) {
                    item.edits.push(Edit::new(file, "enabledPlugins", id));
                }
            }
        }
        items.push(item);
    }
}

fn scan_account_plugins(r: &Roots, base: &Path, rpm: &Path, items: &mut Vec<Item>) {
    let manifest = rpm.join("manifest.json");
    let doc = read_json(&manifest).unwrap_or_default();
    for dir in dirs(rpm).into_iter().filter(|d| file_name(d).starts_with("plugin_")) {
        let id = file_name(&dir);
        let own = read_json(&dir.join(".claude-plugin/plugin.json")).unwrap_or_default();
        let entry = doc["plugins"].as_array().into_iter().flatten().find(|e| entry_is(e, &id));
        let name = entry.and_then(|e| e["name"].as_str()).or(own["name"].as_str()).unwrap_or(&id);
        let mut item = Item::new(name, "Plugin", "Claude desktop, from your account", &dir, base);
        item.account = true;
        item.edits.push(Edit::new(manifest.clone(), "plugins", &id));
        item.edits.extend(settings_edits(&r.config, &r.state, &id));
        items.push(item);
    }
}

fn skill(r: &Roots, dir: &Path, origin: &'static str, root: &Path) -> Item {
    let name = file_name(dir);
    let is_plugin = dir.join(".claude-plugin/plugin.json").exists();
    let mut item = Item::new(&name, if is_plugin { "Plugin" } else { "Skill" }, origin, dir, root);
    // The manifest sits next to the skills or one level up, depending on the version.
    for parent in dir.ancestors().skip(1).take(2).filter(|p| p.starts_with(root)) {
        item.edits.push(Edit::new(parent.join("manifest.json"), "skills", &name));
    }
    item.built_in = manifest_entry(&item).is_some_and(|e| ships_with_claude(&e));
    if root == r.config.join("skills") && dir.parent() == Some(root) {
        item.edits.push(Edit::new(r.config.join("settings.json"), "skillOverrides", &name));
        item.edits.push(Edit::new(r.state.clone(), "skillUsage", &name));
        if is_plugin {
            let own = read_json(&dir.join(".claude-plugin/plugin.json")).unwrap_or_default();
            let id = format!("{}@skills-dir", own["name"].as_str().unwrap_or(&name));
            item.add_path(r.plugin_cache.join("data").join(data_dir_name(&id)), "Saved data", &r.plugin_cache);
            item.edits.extend(settings_edits(&r.config, &r.state, &id));
        }
    }
    item
}

fn manifest_entry(skill: &Item) -> Option<Value> {
    skill.edits.iter().filter(|e| e.section == "/skills").find_map(|e| {
        let doc = read_json(&e.file).ok()?;
        doc.pointer(&e.section)?.as_array()?.iter().find(|s| entry_is(s, &e.id)).cloned()
    })
}

/// The manifest is undocumented and varies by version. The ids of user skills look like `skill_01…`.
fn ships_with_claude(entry: &Value) -> bool {
    entry["source"].as_str().is_some_and(|s| s.starts_with("anthropic"))
        || entry["creatorType"] == "anthropic"
        || entry["skillId"].as_str().is_some_and(|id| entry["name"] == id)
}

fn settings_edits(config: &Path, state: &Path, id: &str) -> Vec<Edit> {
    let mut edits = Vec::new();
    for file in ["settings.json", "settings.local.json", "cowork_settings.json"] {
        for section in ["enabledPlugins", "pluginConfigs", "prependPlugins", "appendPlugins"] {
            edits.push(Edit::new(config.join(file), section, id));
        }
    }
    edits.push(Edit::new(config.join(".credentials.json"), "pluginSecrets", id));
    edits.push(Edit::new(state.into(), "pluginUsage", id));
    edits
}

/// Claude's own entries, at any depth of its folders: never leftovers of a skill.
const CLAUDE_OWN: [&str; 42] = [
    "agents", "backups", "blob_storage", "cache", "claude-code", "claude extensions", "claude extensions settings", "claude.md", "commands", "config.json",
    "cookies", "cowork_plugins", "debug", "file-history", "history.jsonl", "hooks", "ide", "indexeddb", "local state", "local storage",
    "local-agent-mode-sessions", "logs", "marketplaces", "network", "output-styles", "plans", "plugins", "preferences", "projects", "rpm",
    "session storage", "sessions", "shell-snapshots", "skills", "statsig", "todos",
    ".trash", "data", "mcpb", "skills-plugin", "synced", "vm_bundles",
];
const CLAUDE_FILES: [&str; 10] = [
    "settings.json", "settings.local.json", ".credentials.json", "claude_desktop_config.json", "cowork_settings.json", "extensions-installations.json",
    "installed_plugins.json", "known_marketplaces.json", "manifest.json", "remote-settings.json",
];
/// Personal, shared or key folders that a skill called `aws` or `documents` must never offer.
const SHARED: [&str; 40] = [
    ".aws", ".azure", ".cache", ".cargo", ".docker", ".git-credentials", ".gitconfig", ".gnupg", ".kube", ".local", ".npmrc", ".rustup", ".ssh", ".vscode",
    "anthropicclaude", "claude", "claude janitor", "contacts", "desktop", "documents", "downloads", "google", "microsoft", "music", "onedrive", "packages", "pictures", "programs", "temp", "videos",
    ".config", ".mozilla", ".password-store", ".pki", "applications", "fonts", "gh", "git", "keyrings", "trash",
];

/// The system and the shells run what is in them, or it gives access to other computers. Takes a lowercase path.
fn runs_by_itself(r: &Roots, path: &Path) -> bool {
    const ENDS: [&str; 15] = [
        "start menu", "windowspowershell", "documents/powershell", ".ssh", ".bashrc", ".bash_profile", ".profile", ".zshrc", ".zshenv", ".zprofile", ".local/bin",
        ".local/share/applications", ".config/autostart", ".config/systemd", ".config/fish",
    ];
    path.ancestors().any(|p| ENDS.iter().any(|end| p.ends_with(end))) || r.app_data.iter().any(|root| path.starts_with(lower(&root.join("Microsoft"))))
}

/// Takes a lowercase path.
fn off_limits(r: &Roots, path: &Path) -> bool {
    let name = file_name(path);
    let directly_in = |roots: &[&PathBuf]| path.parent().is_some_and(|parent| roots.iter().any(|root| lower(root) == parent));
    let claude: Vec<_> = r.desktop.iter().chain([&r.config]).collect();
    let shared = [&r.home, &r.home.join(".config"), &r.app_data[0], &r.app_data[1]];
    // `.claude.json` holds the login; Claude keeps backups next to it.
    name.starts_with(".claude.json")
        || runs_by_itself(r, path)
        || ((CLAUDE_FILES.contains(&name.as_str()) || CLAUDE_OWN.contains(&name.as_str())) && claude.iter().any(|root| path.starts_with(lower(root))))
        || (SHARED.contains(&name.as_str()) && directly_in(&shared))
}

/// A plugin can write anywhere: search by name and by the paths its code mentions.
fn find_related(r: &Roots, claude: &[Entry], owned: &[PathBuf], item: &mut Item) {
    let config_home = r.home.join(".config");
    let name = item.name.to_lowercase();
    let names: Vec<_> = item.skills.iter().map(|s| s.to_lowercase()).chain([name.clone()]).collect();
    let ids: Vec<_> = item.ids.iter().map(|id| id.to_lowercase()).collect();
    // Its code cannot be read any more: its skills may have saved something under their own name too.
    let names_at_home = if item.kind == removed::KIND { &names[..] } else { std::slice::from_ref(&name) };
    let mut found: Vec<(PathBuf, &'static str, PathBuf)> = Vec::new();
    for (path, file, root) in claude {
        // The `name-` prefix only counts where Claude adds something to the name; elsewhere it would give false positives.
        let parent = path.parent().unwrap_or(path);
        let loose = parent == r.config || parent.ends_with(".trash") || parent.ends_with("plugins/data");
        if (loose && has_name(file, &name)) || same_name(file, &name) || ids.iter().any(|id| same_name(file, id)) {
            found.push((path.clone(), "Same name", root.to_path_buf()));
        }
    }
    for root in [&r.home, &config_home].into_iter().chain(&r.app_data) {
        for path in fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()) {
            // In the user folder, hidden ones only.
            let file = file_name(&path).to_lowercase();
            if names_at_home.iter().any(|n| same_name(&file, n)) && (root != &r.home || file.starts_with('.')) {
                found.push((path, "Same name", root.clone()));
            }
        }
    }
    let mut mentions = std::mem::take(&mut item.uses);
    for target in &item.paths {
        if target.path.is_symlink() && let Ok(real) = target.path.canonicalize() {
            let real = real_path(&real);
            let root = real.parent().unwrap_or(&real).to_path_buf();
            found.push((real, "Original folder of the link", root));
        }
        for file in target.readable().iter().filter(|f| is_code(f)) {
            if let Ok(bytes) = fs::read(file) {
                // PowerShell may save in UTF-16: without the zeros its words can be found.
                let text = String::from_utf8_lossy(&bytes).replace('\0', "");
                if target.what == "Installed files" {
                    review::review(file, &text, &mut item.findings);
                }
                mentioned_paths(r, &text, &mut mentions);
            }
        }
    }
    mentions.sort();
    mentions.dedup();
    item.uses = mentions.clone();
    for (path, root) in mentions {
        // Offer the folder with its name, not the single file inside.
        let own = path.ancestors().take_while(|p| *p != root).filter(|p| names.iter().any(|n| has_name(&file_name(p).to_lowercase(), n))).last();
        match own {
            Some(own) if !off_limits(r, &lower(own)) => found.push((own.into(), "Its code uses it", root)),
            _ if path != root => item.mentioned.push(path),
            _ => {}
        }
    }
    // Lowercase, because Windows ignores case and the code of a plugin may write `%APPDATA%\claude`.
    let protected: Vec<_> = r.desktop.iter().chain(&r.local).chain(&r.app_data).chain([&r.home, &r.config, &config_home, &r.plugin_cache]).map(|p| lower(p)).chain(owned.iter().cloned()).collect();
    let holds_protected = |p: &Path| protected.iter().any(|u| u.starts_with(p));
    found.retain(|(path, ..)| {
        let p = lower(path);
        !holds_protected(&p) && !owned.iter().any(|o| p.starts_with(o)) && !off_limits(r, &p) && exists(path)
    });
    found.sort_by_cached_key(|(path, ..)| lower(path));
    found.dedup_by(|b, a| lower(&b.0).starts_with(lower(&a.0)));
    item.maybe = found.into_iter().map(|(p, what, root)| Target::new(p, what, &root)).collect();
    // ~/.claude was already searched; whatever is left there belongs to Claude.
    item.mentioned.retain(|p| !lower(p).starts_with(lower(&r.config)) && !holds_protected(&lower(p)) && p.exists());
    item.mentioned.sort();
    item.mentioned.dedup();
}

/// Path, lowercase name and root.
type Entry<'a> = (PathBuf, String, &'a Path);

fn claude_entries(r: &Roots) -> Vec<Entry<'_>> {
    const SKIP: [&str; 18] = [
        "blob_storage", "Crashpad", "IndexedDB", "Local Storage", "Network", "Service Worker", "Session Storage", "node_modules", ".git", "Cache", "Code Cache", "GPUCache", "claude-code", "vm_bundles", "marketplaces", "projects", "claude-code-sessions", "file-history",
    ];
    let mut found = Vec::new();
    for root in r.desktop.iter().chain([&r.config]) {
        let mut pending = vec![root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
                if SKIP.contains(&name.as_str()) {
                    continue;
                }
                // A Cowork conversation with the files it made: only what plugins saved in it.
                if name.starts_with("local_") {
                    let saved = dirs(&path.join(".claude/plugins/data"));
                    found.extend(saved.into_iter().map(|d| (d.clone(), file_name(&d).to_lowercase(), root.as_path())));
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    pending.push(path.clone());
                }
                found.push((path, name.to_lowercase(), root.as_path()));
            }
        }
    }
    found
}

fn trace_files(r: &Roots) -> Vec<(PathBuf, String, Option<Value>)> {
    let own = ["settings.json", "settings.local.json", "CLAUDE.md"].map(|f| r.config.join(f));
    let files = own.into_iter().chain(r.desktop.iter().map(|d| d.join("claude_desktop_config.json")));
    files.filter_map(|f| fs::read_to_string(&f).ok().map(|text| (f.clone(), text, read_json(&f).ok()))).collect()
}

/// Configuration files that name the item outside the entries removed automatically.
fn traces(configs: &[(PathBuf, String, Option<Value>)], item: &Item) -> Vec<PathBuf> {
    let mentions = |(file, text, doc): &&(PathBuf, String, Option<Value>)| {
        let edits: Vec<_> = item.edits.iter().filter(|e| e.file == *file).collect();
        match doc {
            Some(doc) if !edits.is_empty() => {
                let mut doc = doc.clone();
                edits.iter().for_each(|e| remove_entry(&mut doc, e));
                contains_word(&doc.to_string(), &item.name)
            }
            _ => contains_word(text, &item.name),
        }
    };
    configs.iter().filter(mentions).map(|(file, ..)| file.clone()).collect()
}

fn contains_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.match_indices(&word).any(|(i, _)| edge(text[..i].chars().next_back()) && edge(text[i + word.len()..].chars().next()))
}

/// `name`, `.name` or `name.ext`. Both arguments in lowercase.
fn same_name(file: &str, name: &str) -> bool {
    file.trim_start_matches('.').strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// Also `name-anything` and `name_anything`.
fn has_name(file: &str, name: &str) -> bool {
    file.trim_start_matches('.').strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '-', '_']))
}

fn lower(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

/// Without the prefix that Windows adds to canonical paths.
fn real_path(path: &Path) -> PathBuf {
    let path = path.to_string_lossy();
    match path.strip_prefix(r"\\?\UNC\") {
        Some(network) => format!(r"\\{network}").into(),
        None => path.strip_prefix(r"\\?\").unwrap_or(&path).into(),
    }
}

fn has_code_extension(path: &Path) -> bool {
    const CODE: [&str; 24] = [
        "md", "js", "mjs", "cjs", "jsx", "ts", "tsx", "py", "pyw", "rb", "go", "rs", "php", "sh", "ps1", "psm1", "bat", "cmd", "vbs", "wsf", "json", "toml", "yaml", "yml",
    ];
    // Many hooks have no extension.
    !path.iter().any(|c| c == ".git") && path.extension().is_none_or(|e| CODE.iter().any(|c| e.eq_ignore_ascii_case(c)))
}

fn is_code(path: &Path) -> bool {
    has_code_extension(path) && !path.iter().any(|c| c == "node_modules") && path.metadata().is_ok_and(|m| m.len() < 1_048_576)
}

/// Paths written in the code: `~/.x/y`, `%APPDATA%\x` or `join(homedir(), ".x", "y")`.
// shortcut: misses paths built from variables, interpret the code if more precision is needed.
fn mentioned_paths(r: &Roots, text: &str, found: &mut Vec<(PathBuf, PathBuf)>) {
    let (home, roaming, local) = (&r.home, &r.app_data[0], &r.app_data[1]);
    let literal = [
        ("~/", home), ("~\\", home), ("$HOME/", home), ("${HOME}/", home), ("%USERPROFILE%", home), ("$env:USERPROFILE", home),
        ("%APPDATA%", roaming), ("$env:APPDATA", roaming), ("%LOCALAPPDATA%", local), ("$env:LOCALAPPDATA", local),
    ];
    for (mark, base) in literal {
        for (i, _) in text.match_indices(mark) {
            let rest = &text[i + mark.len()..];
            let end = rest.find(|c: char| !(c.is_alphanumeric() || "._-/\\".contains(c))).unwrap_or(rest.len());
            push_mention(base, rest[..end].split(['/', '\\']), found);
        }
    }
    let joined = [
        ("homedir()", home), ("Path.home()", home), ("env.HOME", home), ("env.USERPROFILE", home), ("env.APPDATA", roaming), ("env.LOCALAPPDATA", local),
    ];
    for (mark, base) in joined {
        for (i, _) in text.match_indices(mark) {
            let mut rest = &text[i + mark.len()..];
            let mut parts = Vec::new();
            loop {
                rest = rest.trim_start_matches([' ', ',', '/', '\n', '\r', '\t']);
                let Some(quote) = rest.chars().next().filter(|c| "'\"".contains(*c)) else { break };
                let Some((part, after)) = rest[1..].split_once(quote) else { break };
                parts.extend(part.split(['/', '\\']));
                rest = after;
            }
            push_mention(base, parts.into_iter(), found);
        }
    }
}

fn push_mention<'a>(base: &Path, parts: impl Iterator<Item = &'a str>, found: &mut Vec<(PathBuf, PathBuf)>) {
    let parts: Vec<_> = parts.map(|p| p.trim_end_matches('.')).filter(|p| !p.is_empty()).collect();
    if !parts.is_empty() && parts.iter().all(|p| safe_name(p)) {
        found.push((base.join(parts.iter().collect::<PathBuf>()), base.into()));
    }
}

fn has_entry(doc: &Value, edit: &Edit) -> bool {
    match doc.pointer(&edit.section) {
        Some(Value::Object(map)) => map.keys().any(|k| key_is(k, edit)),
        Some(Value::Array(list)) => list.iter().any(|e| entry_is(e, &edit.id)),
        _ => false,
    }
}

fn remove_entry(doc: &mut Value, edit: &Edit) {
    match doc.pointer_mut(&edit.section) {
        Some(Value::Object(map)) => map.retain(|k, _| !key_is(k, edit)),
        Some(Value::Array(list)) => list.retain(|e| !entry_is(e, &edit.id)),
        _ => {}
    }
}

/// The secrets of a plugin are under `id` or `id/server`.
fn key_is(key: &str, edit: &Edit) -> bool {
    key.strip_prefix(&edit.id).is_some_and(|rest| rest.is_empty() || (edit.section == "/pluginSecrets" && rest.starts_with('/')))
}

fn entry_is(entry: &Value, id: &str) -> bool {
    entry == id || ["id", "pluginId", "name"].iter().any(|k| entry[k] == id)
}

fn read_json(path: &Path) -> io::Result<Value> {
    parse_json(&fs::read_to_string(path)?)
}

fn parse_json(text: &str) -> io::Result<Value> {
    // PowerShell saves with a BOM and serde_json rejects it. An empty file has no settings: it must not block everything else.
    let text = text.trim_start_matches('\u{feff}');
    let text = mark_halves(text);
    Ok(serde_json::from_str(if text.trim().is_empty() { "{}" } else { &text })?)
}

/// Stands for the `\u` of half an emoji (`\ud83d` alone). Claude writes them when it cuts a text, and serde_json rejects them.
const HALF: char = '\u{10ffff}';

fn mark_halves(text: &str) -> String {
    let unit = |s: &str| u16::from_str_radix(s.strip_prefix("\\u")?.get(..4)?, 16).ok();
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let taken = match unit(rest) {
            Some(0xd800..0xdc00) if matches!(rest.get(6..).and_then(unit), Some(0xdc00..0xe000)) => 12,
            Some(0xd800..0xe000) => {
                out.push(HALF);
                rest = &rest[2..];
                4
            }
            _ => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        out.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    out + rest
}

fn unmark_halves(text: &str) -> String {
    let mut parts = text.split(HALF);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let half = part.get(..4).and_then(|hex| u16::from_str_radix(hex, 16).ok()).is_some_and(|unit| (0xd800..0xe000).contains(&unit));
        if half { out.push_str("\\u") } else { out.push(HALF) }
        out.push_str(part);
    }
    out
}

/// Names come from a JSON file: they must not leave their folder.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !(cfg!(windows) && name.contains(':')) && !name.ends_with(['.', ' '])
}

fn data_dir_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '-' }).collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Visible subfolders, including links to folders.
fn dirs(path: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path());
    entries.filter(|p| p.is_dir() && !file_name(p).starts_with('.')).collect()
}

/// With `depth`, `root` holds containers. Claude marks the one with every account skill as a plugin, so there
/// `plugin.json` does not make an item: uninstalling it would delete them all.
fn find_skills(root: &Path, depth: u8) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in dirs(root) {
        if dir.join("SKILL.md").exists() || (depth == 0 && dir.join(".claude-plugin/plugin.json").exists()) {
            found.push(dir);
        } else if depth > 0 && !dir.is_symlink() {
            found.extend(find_skills(&dir, depth - 1));
        }
    }
    found
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn measure(path: &Path, size: &mut u64, files: &mut Vec<PathBuf>) {
    // Not recursive: very deep folders would overflow the stack and close the app.
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        match path.symlink_metadata() {
            Ok(m) if m.is_dir() => pending.extend(fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path())),
            Ok(m) => {
                *size += m.len();
                files.push(path);
            }
            Err(_) => {}
        }
    }
}

/// A link is removed without touching its target.
fn remove(path: &Path) -> io::Result<()> {
    let result = match path.symlink_metadata() {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        // Windows removes links to folders and to files differently, and a broken link does not tell which it is.
        Ok(m) if cfg!(windows) && m.is_symlink() => fs::remove_dir(path).or_else(|_| fs::remove_file(path)),
        Ok(_) => fs::remove_file(path),
        Err(e) => Err(e),
    };
    result.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn put(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn sandbox(test: &str) -> Roots {
        let home = env::temp_dir().join(format!("janitor-for-claude-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let config = home.join(".claude");
        let desktop = home.join("AppData/Local/Claude-Data/claude_x");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&desktop).unwrap();
        Roots {
            state: home.join(".claude.json"),
            plugin_cache: config.join("plugins"),
            desktop: vec![desktop],
            app_data: vec![home.join("AppData/Roaming"), home.join("AppData/Local")],
            local: vec![home.join("AppData/Local/Claude")],
            temp: home.join("AppData/Local/Temp"),
            backups: home.join("AppData/Local/Claude Janitor/Backups"),
            seen: home.join("AppData/Local/Claude Janitor/seen.json"),
            config,
            home,
        }
    }

    pub fn take(r: &Roots, name: &str) -> Item {
        let (items, warnings) = scan(r);
        assert!(warnings.is_empty(), "{warnings:?}");
        items.into_iter().find(|i| i.name == name).unwrap_or_else(|| panic!("missing {name}"))
    }

    #[test]
    fn marketplace_plugin_goes_entirely_and_its_neighbour_stays() {
        let r = sandbox("market");
        let p = &r.plugin_cache;
        put(p.join("installed_plugins.json"), r#"{"version":2,"plugins":{"one@m":[{"scope":"user"}],"two@m":[{"scope":"user"}]}}"#);
        put(p.join("cache/m/one/1.0/skills/hello/SKILL.md"), "12345");
        put(p.join("cache/m/two/1.0/x"), "x");
        put(p.join("data/one-m/db"), "x");
        put(p.join("data/two-m/db"), "x");
        put(
            r.config.join("settings.json"),
            "\u{feff}{\"model\":\"opus\",\"enabledPlugins\":{\"one@m\":true,\"two@m\":true},\"pluginConfigs\":{\"one@m\":{}}}",
        );
        put(r.config.join(".credentials.json"), r#"{"claudeAiOauth":{"t":1},"pluginSecrets":{"one@m":{},"one@m/srv":{},"two@m":{}}}"#);
        put(r.config.join("one-cache/x"), "x");

        let item = take(&r, "one");
        assert_eq!((item.skills.as_slice(), item.size, item.maybe.len()), (&["hello".to_string()][..], 6, 1));
        assert_eq!(uninstall(&item, &[]).unwrap(), [r.config.join("one-cache")]);

        assert!(!p.join("cache/m/one").exists() && !p.join("data/one-m").exists());
        assert!(p.join("cache/m/two/1.0/x").exists() && p.join("data/two-m/db").exists());
        assert!(r.config.join("one-cache").exists(), "doubtful paths are not deleted unless ticked");
        let settings = read_json(&r.config.join("settings.json")).unwrap();
        assert_eq!(settings, serde_json::json!({"model":"opus","enabledPlugins":{"two@m":true},"pluginConfigs":{}}));
        let secrets = read_json(&r.config.join(".credentials.json")).unwrap();
        assert_eq!(secrets, serde_json::json!({"claudeAiOauth":{"t":1},"pluginSecrets":{"two@m":{}}}));
        assert_eq!(scan(&r).0.len(), 1);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn finds_and_uninstalls_desktop_and_synced_items() {
        let r = sandbox("desktop");
        let b = &r.desktop[0];
        let sessions = b.join("local-agent-mode-sessions");
        put(b.join("rpm/acc/org/plugin_1/.claude-plugin/plugin.json"), r#"{"name":"fresh"}"#);
        put(b.join("rpm/acc/org/manifest.json"), r#"{"plugins":[{"id":"plugin_1","name":"fresh"},{"id":"plugin_9","name":"other"}]}"#);
        put(sessions.join("acc/org/rpm/plugin_2/.claude-plugin/plugin.json"), r#"{"name":"older"}"#);
        put(sessions.join("skills-plugin/org/acc/skills/pdf/SKILL.md"), "x");
        put(sessions.join("skills-plugin/org/acc/.claude-plugin/plugin.json"), r#"{"name":"anthropic-skills"}"#);
        put(sessions.join("skills-plugin/org/acc/skills/fresh/SKILL.md"), "x");
        put(
            sessions.join("skills-plugin/org/acc/manifest.json"),
            r#"{"skills":[{"name":"pdf","skillId":"pdf","source":"anthropic"},{"name":"docx"},{"name":"fresh","backingPluginId":"plugin_1"}]}"#,
        );
        put(sessions.join("acc/org/cowork_plugins/installed_plugins.json"), r#"{"plugins":{"cw@m":[]}}"#);
        put(sessions.join("acc/org/cowork_plugins/cache/m/cw/1/x"), "x");
        put(sessions.join("acc/org/cowork_settings.json"), r#"{"enabledPlugins":{"cw@m":true}}"#);
        put(b.join("Claude Extensions/ext.id/manifest.json"), r#"{"display_name":"My extension"}"#);
        put(b.join("Claude Extensions Settings/ext.id.json"), "{}");
        put(b.join("extensions-installations.json"), r#"{"extensions":{"ext.id":{}}}"#);
        put(r.config.join("plugins/synced/acc/sync/x"), "x");
        put(r.config.join("plugins/synced/acc/sync.meta.json"), "{}");
        put(r.config.join("plugins/synced/acc/manifest.json"), r#"{"plugins":[{"pluginId":"p","name":"sync"}]}"#);
        put(r.config.join("plugins/data/sync-synced/x"), "x");
        put(r.config.join("skills/mine/SKILL.md"), "x");
        put(r.config.join("skills/synced/acc/xlsx/SKILL.md"), "x");
        put(r.home.join("repo/.claude/skills/deploy/SKILL.md"), "x");
        put(r.state.clone(), &serde_json::json!({"projects":{r.home.join("repo").to_str().unwrap():{}},"skillUsage":{"mine":{}}}).to_string());

        let (items, warnings) = scan(&r);
        assert!(warnings.is_empty(), "{warnings:?}");
        let names: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.account)).collect();
        assert_eq!(
            names,
            [("cw", false), ("deploy", false), ("fresh", true), ("mine", false), ("My extension", false), ("older", true), ("pdf", true), ("sync", true), ("xlsx", true)]
        );
        assert!(items.iter().all(|i| i.built_in == (i.name == "pdf")));
        for item in &items {
            uninstall(item, &[]).unwrap();
        }
        assert!(scan(&r).0.is_empty());
        assert!(sessions.join("skills-plugin/org/acc/.claude-plugin/plugin.json").exists());
        assert!(!sessions.join("skills-plugin/org/acc/skills/fresh").exists());
        assert_eq!(read_json(&b.join("rpm/acc/org/manifest.json")).unwrap()["plugins"].as_array().unwrap().len(), 1);
        assert_eq!(read_json(&sessions.join("skills-plugin/org/acc/manifest.json")).unwrap(), serde_json::json!({"skills":[{"name":"docx"}]}));
        assert_eq!(read_json(&r.state).unwrap()["skillUsage"], serde_json::json!({}));
        assert!(!r.config.join("plugins/data/sync-synced").exists() && !b.join("Claude Extensions Settings/ext.id.json").exists());
        assert!(r.home.join("repo/.claude/skills").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn finds_what_it_saved_and_does_not_offer_what_is_not_its_own() {
        let r = sandbox("related");
        let roaming = &r.app_data[0];
        put(
            r.config.join("skills/memo/SKILL.md"),
            "Saves to `~/.config/memo/band/<p>.csv`, ~/.cursor/hooks.json, ~/.ssh and %APPDATA%\\Editor\\memo-db\\x.db. Reads ~/.claude/settings.json",
        );
        put(r.config.join("skills/memo/run.js"), "join(homedir(), '.other', \"memo_log\"); join(homedir(), 'Documents')");
        put(r.config.join("skills/memo/.git/config"), "x");
        for file in [".config/memo/band/a.csv", ".cursor/hooks.json", ".ssh/id", ".other/memo_log", "Documents/x", "memo/x"] {
            put(r.home.join(file), "x");
        }
        put(roaming.join("Editor/memo-db/x.db"), "x");
        put(r.config.join(".memo-active"), "x");
        put(r.config.join("skills/.trash/1/memo/SKILL.md"), "x");
        put(r.config.join("projects/memo/x.jsonl"), "x");
        put(r.config.join("settings.json"), r#"{"statusLine":{"command":"memo-line.sh"}}"#);

        let item = take(&r, "memo");
        let mut maybe: Vec<_> = item.maybe.iter().map(|t| t.path.clone()).collect();
        let mut expected = vec![
            r.home.join(".config/memo"),
            r.home.join(".other/memo_log"),
            roaming.join("Editor/memo-db"),
            r.config.join(".memo-active"),
            r.config.join("skills/.trash/1/memo"),
        ];
        maybe.sort();
        expected.sort();
        assert_eq!(maybe, expected);
        assert_eq!(item.mentioned, [r.home.join(".cursor/hooks.json"), r.home.join(".ssh"), r.home.join("Documents")]);
        assert_eq!(uninstall(&item, &item.maybe).unwrap(), [r.config.join("settings.json")]);
        assert!(maybe.iter().all(|p| !exists(p)) && !exists(&r.config.join("skills/memo")));
        assert!(r.home.join(".cursor/hooks.json").exists() && r.home.join("memo/x").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn an_empty_settings_file_does_not_block_the_rest() {
        let r = sandbox("empty");
        put(r.config.join("settings.json"), "");
        put(r.config.join("skills/mine/SKILL.md"), "x");
        take(&r, "mine").switch.unwrap().flip().unwrap();
        uninstall(&take(&r, "mine"), &[]).unwrap();
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn never_leaves_its_folder_nor_deletes_with_broken_json() {
        let r = sandbox("safety");
        put(r.home.join("important/x"), "x");
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{"../../../../important@m":[],"..@m":[],"ok@..":[]}}"#);
        fs::create_dir_all(r.plugin_cache.join("cache/m")).unwrap();
        let (items, warnings) = scan(&r);
        assert_eq!((items.len(), warnings.len()), (0, 3));

        let outside = Target::new(r.home.join("important"), "", &r.config);
        fs::remove_file(r.plugin_cache.join("installed_plugins.json")).unwrap();
        put(r.config.join("skills/mine/SKILL.md"), "x");
        assert!(uninstall(&take(&r, "mine"), &[outside]).is_err());
        assert!(r.home.join("important/x").exists() && r.config.join("skills/mine").exists());

        put(r.config.join("settings.json"), "{broken");
        let (items, warnings) = scan(&r);
        assert_eq!(warnings.len(), 1);
        assert!(uninstall(&items[0], &[]).unwrap_err().untouched);
        assert!(r.config.join("skills/mine").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn link_is_removed_without_deleting_its_target() {
        let r = sandbox("link");
        let (real, link) = (r.home.join("real"), r.config.join("skills/linked"));
        put(real.join("SKILL.md"), "x");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(&real, &link).is_err() {
            return; // Windows needs developer mode to create links
        }
        let item = take(&r, "linked");
        assert_eq!(item.maybe[0].what, "Original folder of the link");
        uninstall(&item, &[]).unwrap();
        assert!(!link.is_symlink() && real.join("SKILL.md").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn never_offers_claude_files_personal_folders_or_keys() {
        let r = sandbox("offlimits");
        put(r.config.join("skills/claude/SKILL.md"), "~/.claude.json, %APPDATA%\\claude and ~/.claude/projects");
        put(r.config.join("skills/projects/SKILL.md"), "~/.claude/projects and ~/Documents");
        for name in ["settings", "ssh", "documents", "manifest", "microsoft"] {
            put(r.config.join(format!("skills/{name}/SKILL.md")), "~/.ssh/id ~/Documents/x %APPDATA%\\Microsoft\\x ~/.claude/Settings.json");
        }
        for file in [".claude.json.backup", ".ssh/id", "Documents/x", "AppData/Roaming/Microsoft/x", "AppData/Roaming/claude/x", "AppData/Roaming/Claude/x"] {
            put(r.home.join(file), "x");
        }
        put(r.config.join("settings.json"), "{}");
        put(r.config.join("projects/p/x.jsonl"), "x");
        put(r.desktop[0].join("rpm/a/o/manifest.json"), "{}");
        put(r.state.clone(), "{}");
        let r = Roots { desktop: vec![r.desktop[0].clone(), r.home.join("AppData/Roaming/Claude")], ..r };

        let (items, warnings) = scan(&r);
        assert!(items.len() == 7 && warnings.is_empty());
        for item in &items {
            assert!(item.maybe.is_empty(), "{}: {:?}", item.name, item.maybe.iter().map(|t| &t.path).collect::<Vec<_>>());
        }
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn repeated_projects_are_listed_once_and_other_settings_survive() {
        let r = sandbox("projects");
        let repo = r.home.join("repo");
        put(repo.join(".claude/skills/deploy/SKILL.md"), "x");
        let state = serde_json::json!({"projects": {repo.to_str().unwrap(): {}, repo.join(".").to_str().unwrap(): {}, "relative": {}}});
        put(r.state.clone(), &state.to_string());
        assert_eq!(scan(&r).0.len(), 1);

        let file = r.config.join("settings.json");
        put(file.clone(), r#"{"cost":0.12345678901234567890,"big":123456789012345678901234567890,"enabledPlugins":{"a@m":true}}"#);
        Edit::new(file.clone(), "enabledPlugins", "a@m").apply().unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("0.12345678901234567890") && text.contains("123456789012345678901234567890") && !text.contains("a@m"));
        assert_eq!(fs::read_dir(&r.config).unwrap().count(), 1, "no temporary file left");
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn turns_off_and_on_where_the_documentation_says() {
        let r = sandbox("switch");
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{"one@m":[{"version":"1.2"}],"twice@m":[{"projectPath":"PROJECT"}]}}"#.replace("PROJECT", r.home.join("repo").to_str().unwrap()).replace('\\', "\\\\").as_str());
        put(r.config.join("settings.json"), r#"{"enabledPlugins":{"one@m":true,"twice@m":true},"skillOverrides":{"quiet":"name-only"}}"#);
        put(r.home.join("repo/.claude/settings.json"), r#"{"enabledPlugins":{"twice@m":false}}"#);
        put(r.home.join("repo/.claude/skills/deploy/SKILL.md"), "x");
        put(r.state.clone(), &serde_json::json!({"projects":{r.home.join("repo").to_str().unwrap():{}}}).to_string());
        put(r.config.join("skills/mine/SKILL.md"), "x");
        put(r.config.join("skills/quiet/SKILL.md"), "x");
        put(r.config.join("skills/synced/acc/xlsx/SKILL.md"), "x");
        put(r.config.join("plugins/synced/acc/sync/x"), "x");
        put(r.desktop[0].join("rpm/acc/org/plugin_1/.claude-plugin/plugin.json"), r#"{"name":"account"}"#);
        put(r.desktop[0].join("Claude Extensions/ext/manifest.json"), r#"{"name":"ext"}"#);
        put(r.desktop[0].join("Claude Extensions Settings/ext.json"), r#"{"isEnabled":true,"userConfig":{"k":1}}"#);

        for name in ["twice", "xlsx", "account", "quiet"] {
            assert!(take(&r, name).switch.is_none(), "{name}");
        }
        for name in ["one", "mine", "sync", "ext", "deploy"] {
            let state = || take(&r, name).switch.unwrap();
            assert!(state().on, "{name}");
            state().flip().unwrap();
            assert!(!state().on, "{name}");
        }
        assert_eq!(take(&r, "one").version, "1.2");
        let settings = read_json(&r.config.join("settings.json")).unwrap();
        assert_eq!(settings["enabledPlugins"], serde_json::json!({"one@m":false,"twice@m":true,"sync@synced":false}));
        assert_eq!(settings["skillOverrides"], serde_json::json!({"quiet":"name-only","mine":"off"}));
        assert_eq!(read_json(&r.home.join("repo/.claude/settings.local.json")).unwrap(), serde_json::json!({"skillOverrides":{"deploy":"off"}}));
        assert_eq!(read_json(&r.desktop[0].join("Claude Extensions Settings/ext.json")).unwrap()["userConfig"]["k"], 1);
        for name in ["one", "mine", "sync", "ext", "deploy"] {
            take(&r, name).switch.unwrap().flip().unwrap();
            assert!(take(&r, name).switch.unwrap().on, "{name}");
        }
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn finds_repeated_names() {
        let r = sandbox("twins");
        put(r.config.join("skills/memo/SKILL.md"), "x");
        put(r.home.join("repo/.claude/skills/memo/SKILL.md"), "x");
        put(r.config.join("skills/synced/acc/memo/SKILL.md"), "y");
        put(r.config.join("skills/synced/acc/pdf/SKILL.md"), "y");
        put(r.desktop[0].join("local-agent-mode-sessions/skills-plugin/o/a/skills/pdf/SKILL.md"), "y");
        put(r.plugin_cache.join("installed_plugins.json"), r#"{"plugins":{"pack@m":[]}}"#);
        put(r.plugin_cache.join("cache/m/pack/1/skills/memo/SKILL.md"), "x");
        put(r.state.clone(), &serde_json::json!({"projects":{r.home.join("repo").to_str().unwrap():{}}}).to_string());
        let (items, _) = scan(&r);
        let twins = |origin: &str, name: &str| {
            let item = items.iter().find(|i| i.origin == origin && i.name == name).unwrap();
            let mut found: Vec<_> = item.twins.iter().map(|(i, same)| (items[*i].origin, *same)).collect();
            found.sort();
            found
        };
        assert_eq!(twins("Project", "memo"), [("Claude Code", None), ("Claude Code", Some(true)), ("Claude Code, from your account", Some(false))]);
        assert_eq!(twins("Claude Code", "pack").len(), 3);
        assert!(twins("Claude desktop, from your account", "pdf").is_empty());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn finds_the_cache_folder_that_claude_renames() {
        let r = sandbox("renamed");
        let p = &r.plugin_cache;
        put(p.join("installed_plugins.json"), r#"{"plugins":{"one@my.m":[]}}"#);
        put(p.join("cache/my-m/one/1.0/x"), "x");
        uninstall(&take(&r, "one"), &[]).unwrap();
        assert!(!p.join("cache/my-m/one").exists());
        // With two that share the folder, neither may delete it.
        put(p.join("installed_plugins.json"), r#"{"plugins":{"one@my.m":[],"one@my_m":[],"two@a.b":[],"two@a-b":[]}}"#);
        put(p.join("cache/a-b/two/1.0/x"), "x");
        let owners = scan(&r).0.iter().filter(|i| i.place == "a.b" && !i.paths.is_empty()).count();
        assert_eq!(owners, 0);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn never_offers_conversations_nor_the_same_folder_twice() {
        let r = sandbox("sessions");
        put(r.config.join("skills/memo/SKILL.md"), "~/.Memo/x");
        put(r.home.join(".memo/x"), "x");
        put(r.home.join(".Memo/x"), "x"); // Windows: the same folder
        put(r.desktop[0].join("local-agent-mode-sessions/a/o/local_1/outputs/memo.docx"), "x");
        put(r.config.join("file-history/memo/x"), "x");
        put(r.config.join("skills/claude/SKILL.md"), "x");
        put(r.local[0].join("x"), "x");
        assert_eq!(take(&r, "memo").maybe.len(), 1);
        assert!(take(&r, "claude").maybe.iter().all(|t| !lower(&t.path).ends_with("appdata/local/claude")));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn real_path_keeps_network_folders() {
        assert_eq!(real_path(Path::new(r"\\?\C:\x")), Path::new(r"C:\x"));
        assert_eq!(real_path(Path::new(r"\\?\UNC\server\x")), Path::new(r"\\server\x"));
    }

    #[test]
    fn uninstalls_several_and_one_failure_does_not_stop_the_rest() {
        let r = sandbox("several");
        for name in ["one", "two", "three"] {
            put(r.config.join("skills").join(name).join("SKILL.md"), "Uses ~/.one-two-three/x");
        }
        put(r.home.join(".one-two-three/x"), "x");
        let shared = Target::new(r.home.join(".one-two-three"), "Same name", &r.home);
        let mut two = take(&r, "two");
        two.paths[0].root = r.home.join("elsewhere"); // `check` will refuse it
        let items = vec![(take(&r, "one"), vec![shared.clone()]), (two, vec![]), (take(&r, "three"), vec![shared])];
        let result = uninstall_many(&r, items, true);
        let names: Vec<_> = result.done.iter().map(|i| i.name.as_str()).collect();
        assert_eq!((names, result.failed.len()), (vec!["one", "three"], 1));
        assert!(result.failed[0].0 == "two" && result.failed[0].1.untouched);
        assert_eq!(scan(&r).0.len(), 1);
        let backups = backup::list(&r, &mut vec![]);
        assert_eq!(backups.len(), 2);
        backups.iter().for_each(|b| backup::restore(b).unwrap());
        assert!(scan(&r).0.len() == 3 && r.home.join(".one-two-three/x").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn half_an_emoji_blocks_nothing_and_survives() {
        let r = sandbox("half");
        put(r.config.join("skills/memo/SKILL.md"), "x");
        put(r.state.clone(), r#"{"a":"hi \ud83d","b":"\ud83d\ude00 \\ud83d \udE00\u00e9","skillUsage":{"memo":{}}}"#);
        backup::uninstall_saving(&r, &take(&r, "memo"), &[]).unwrap();
        let text = fs::read_to_string(&r.state).unwrap();
        assert!(text.contains(r#""hi \ud83d""#) && text.contains(r#""😀 \\ud83d \udE00é""#) && !text.contains("memo"), "{text}");
        assert_eq!(unmark_halves("x\u{10ffff}y"), "x\u{10ffff}y");
        for broken in ["\\", "\\u", "\\ud83", "\\ud83é", "\\é"] {
            assert_eq!(mark_halves(broken), broken);
        }
        fs::remove_dir_all(&r.home).unwrap();
    }
}
