//! One `.zip` per uninstalled item: its files plus `index.json`, which says where everything goes.
use super::*;
use serde_json::json;
use std::fs::File;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const INDEX: &str = "index.json";
/// A backup only puts entries back in these files and sections: one edited by someone else must not reach, say, `hooks`.
const FILES: [&str; 11] = [
    ".claude.json", ".credentials.json", ".mcp.json", "claude_desktop_config.json", "cowork_settings.json", "extensions-installations.json",
    "installed_plugins.json", "manifest.json", "settings.json", "settings.local.json", "known_marketplaces.json",
];
const SECTIONS: [&str; 12] = [
    "appendPlugins", "enabledPlugins", "extensions", "mcpServers", "pluginConfigs", "pluginSecrets", "pluginUsage", "plugins", "prependPlugins",
    "skillOverrides", "skillUsage", "skills",
];

pub struct Backup {
    pub file: PathBuf,
    pub name: String,
    pub kind: String,
    pub saved: SystemTime,
    pub size: u64,
    pub paths: Vec<PathBuf>,
    index: Value,
}

impl Backup {
    /// More than three months old. They are only pointed out, never deleted by themselves.
    pub fn old(&self) -> bool {
        self.saved.elapsed().is_ok_and(|age| age.as_secs() >= 90 * 24 * 60 * 60)
    }

    /// The record of each plugin and its identifier.
    pub(super) fn plugins(&self) -> Vec<(PathBuf, String)> {
        let entries = parts(&self.index).map(|(_, _, entries)| entries).unwrap_or_default();
        let records = entries.into_iter().filter(|(file, ..)| file_name(file) == "installed_plugins.json");
        records.flat_map(|(file, _, values)| values.as_object().into_iter().flat_map(|v| v.keys()).map(move |id| (file.clone(), id.clone()))).collect()
    }
}

/// `uninstall`, but nothing is deleted unless the backup was saved, and what was deleted comes back if it cannot be finished.
pub fn uninstall_saving(r: &Roots, item: &Item, extra: &[Target]) -> Result<Vec<PathBuf>, Failure> {
    let file = save(r, item, extra).map_err(|e| Failure { untouched: true, problems: vec![problem(&r.backups, e)] })?;
    uninstall(item, extra).map_err(|mut failure| {
        failure.untouched = failure.untouched || put_all_back(r, &file).is_ok();
        if failure.untouched {
            let _ = fs::remove_file(&file);
        }
        failure
    })
}

fn save(r: &Roots, item: &Item, extra: &[Target]) -> io::Result<PathBuf> {
    const MAX_NAME: usize = 100; // Windows allows 255 for the whole file name
    let dir = &r.backups;
    fs::create_dir_all(dir)?;
    // Windows already keeps other users out of the local folder.
    #[cfg(unix)]
    set_mode(dir, 0o700)?;
    // Left by a power cut: they may hold keys and appear in no list.
    for old in fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "janitor-tmp")) {
        let _ = fs::remove_file(old);
    }
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let file = dir.join(format!("{:.MAX_NAME$}-{millis}.zip", data_dir_name(&item.name)));
    let tmp = file.with_extension("janitor-tmp");
    let saved = write(&tmp, item, extra).and_then(|()| open(r, &tmp)).and_then(|_| fs::rename(&tmp, &file));
    if saved.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    saved.map(|()| file)
}

fn write(tmp: &Path, item: &Item, extra: &[Target]) -> io::Result<()> {
    let mut zip = ZipWriter::new(File::create_new(tmp)?);
    let (mut folders, mut links, mut entries) = (vec![], vec![], vec![]);
    for target in item.paths.iter().chain(extra) {
        if !target.path.is_symlink() {
            pack(&mut zip, &target.path, folders.len().to_string(), &mut links)?;
            folders.push(text(&target.path)?);
        } else {
            links.push([text(&target.path)?, text(&fs::read_link(&target.path)?)?]);
        }
    }
    for edit in &item.edits {
        let values = match read_json(&edit.file)?.pointer(&edit.section) {
            Some(Value::Object(map)) => Value::Object(map.iter().filter(|(k, _)| key_is(k, edit)).map(|(k, v)| (k.clone(), v.clone())).collect()),
            Some(Value::Array(list)) => list.iter().filter(|e| entry_is(e, &edit.id)).cloned().collect(),
            _ => continue,
        };
        entries.push(json!({"file": text(&edit.file)?, "section": edit.section, "values": values}));
    }
    let index = json!({"format": 1, "name": item.name, "kind": item.kind, "folders": folders, "links": links, "entries": entries});
    zip.start_file(INDEX, SimpleFileOptions::default())?;
    zip.write_all(index.to_string().as_bytes())?;
    zip.finish()?.sync_all()
}

fn pack(zip: &mut ZipWriter<File>, path: &Path, name: String, links: &mut Vec<[String; 2]>) -> io::Result<()> {
    let mut pending = vec![(path.to_path_buf(), name)];
    while let Some((path, name)) = pending.pop() {
        let meta = path.symlink_metadata()?;
        if meta.is_symlink() {
            links.push([text(&path)?, text(&fs::read_link(&path)?)?]);
            continue;
        }
        #[cfg(unix)]
        let options = SimpleFileOptions::default().unix_permissions(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()));
        #[cfg(not(unix))]
        let options = SimpleFileOptions::default();
        if meta.is_dir() {
            zip.add_directory(name.as_str(), options)?;
            for entry in fs::read_dir(&path)? {
                let entry = entry?.path();
                let child = text(Path::new(entry.file_name().unwrap_or_default()))?;
                if !safe_name(&child) {
                    return Err(io::Error::other("the path has invalid characters"));
                }
                pending.push((entry, format!("{name}/{child}")));
            }
        } else {
            zip.start_file(name, options.large_file(meta.len() > u32::MAX as u64))?;
            let mut file = File::open(&path).map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
            io::copy(&mut file, zip)?;
        }
    }
    Ok(())
}

/// Better no backup than one that restores to another path.
fn text(path: &Path) -> io::Result<String> {
    path.to_str().map(String::from).ok_or_else(|| io::Error::other("the path has invalid characters"))
}

pub fn list(r: &Roots, warnings: &mut Vec<Problem>) -> Vec<Backup> {
    let mut found = Vec::new();
    for file in fs::read_dir(&r.backups).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "zip")) {
        match open(r, &file) {
            Ok(backup) => found.push(backup),
            Err(e) => warnings.push(problem(&file, e)),
        }
    }
    found.sort_by_key(|b| std::cmp::Reverse(b.saved));
    found
}

fn open(r: &Roots, file: &Path) -> io::Result<Backup> {
    let meta = file.metadata()?;
    let mut text = String::new();
    let mut zip = ZipArchive::new(File::open(file)?)?;
    zip.by_name(INDEX)?.take(16 << 20).read_to_string(&mut text)?;
    let index: Value = serde_json::from_str(&text)?;
    let (folders, links, entries) = parts(&index).ok_or_else(|| io::Error::other("the backup is not valid"))?;
    // Skills of projects and the originals of links can be anywhere; the rest is in the folders of the user or of Claude.
    let skills = zip.file_names().filter_map(|n| {
        let name = n.ok()?;
        let (i, file) = name.split_once('/')?;
        ["SKILL.md", ".claude-plugin/plugin.json"].iter().any(|f| file.eq_ignore_ascii_case(f)).then(|| i.parse::<usize>().ok())?
    });
    let skills: Vec<_> = skills.collect();
    let known: Vec<_> = r.app_data.iter().chain(&r.desktop).chain([&r.home, &r.config, &r.plugin_cache]).map(|p| lower(p)).collect();
    let inside = |p: &Path| known.iter().any(|root| lower(p).starts_with(root));
    let expected = folders.iter().enumerate().all(|(i, p)| inside(p) || skills.contains(&i))
        && links.iter().all(|(p, _)| inside(p) || p.parent().is_some_and(|dir| dir.ends_with(".claude/skills")) || folders.iter().any(|f| p.starts_with(f)));
    if !expected || folders.iter().chain(links.iter().map(|(p, _)| p)).any(|p| runs_by_itself(r, &lower(p))) {
        return Err(io::Error::other("the backup is not valid"));
    }
    let paths = folders.iter().chain(links.iter().map(|(path, _)| path)).chain(entries.iter().map(|e| &e.0)).cloned().collect();
    let string = |k: &str| index[k].as_str().unwrap_or_default().to_string();
    Ok(Backup { file: file.into(), name: string("name"), kind: string("kind"), saved: meta.modified()?, size: meta.len(), paths, index })
}

type Parts<'a> = (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>, Vec<(PathBuf, &'a str, &'a Value)>);

/// `None` if anything points where a backup of this app never would.
fn parts(index: &Value) -> Option<Parts<'_>> {
    let path = |v: &Value| {
        let path = PathBuf::from(v.as_str()?);
        (path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir)).then_some(path)
    };
    let folders = index["folders"].as_array()?.iter().map(path).collect::<Option<_>>()?;
    let links = index["links"].as_array()?.iter().map(|l| Some((path(&l[0])?, l[1].as_str()?.into()))).collect::<Option<_>>()?;
    let entry = |e: &'_ Value| -> Option<PathBuf> {
        let file = path(&e["file"])?;
        let section = e["section"].as_str()?.rsplit('/').next()?;
        (FILES.contains(&file_name(&file).as_str()) && SECTIONS.contains(&section)).then_some(file)
    };
    let entries = index["entries"].as_array()?.iter().map(|e| Some((entry(e)?, e["section"].as_str()?, &e["values"]))).collect::<Option<_>>()?;
    Some((folders, links, entries))
}

/// Never overwrites: if something is already in its place, nothing is restored.
pub fn restore(backup: &Backup) -> Result<(), Failure> {
    let untouched = |problems| Err(Failure { untouched: true, problems });
    let Some((folders, links, entries)) = parts(&backup.index) else {
        return untouched(vec![problem(&backup.file, "the backup is not valid")]);
    };
    let taken = folders.iter().chain(links.iter().map(|(path, _)| path)).filter(|p| exists(p)).map(|p| problem(p, "it already exists"));
    let unreadable = entries.iter().filter_map(|(file, ..)| read_json(file).err().filter(|e| e.kind() != io::ErrorKind::NotFound).map(|e| problem(file, e)));
    let problems: Vec<_> = taken.chain(unreadable).collect();
    if !problems.is_empty() {
        return untouched(problems);
    }
    // Next to their place first, so that Claude never sees half an item.
    let tmps: Vec<_> = folders.iter().map(|f| f.with_file_name(format!("{}.janitor-tmp", file_name(f)))).collect();
    let mut moved = 0;
    let unpacked = unpack(&backup.file, &tmps).map_err(|e| problem(&backup.file, e)).and_then(|()| {
        tmps.iter().zip(&folders).try_for_each(|(tmp, folder)| fs::rename(tmp, folder).map(|()| moved += 1).map_err(|e| problem(folder, e)))
    });
    if let Err(e) = unpacked {
        folders[..moved].iter().chain(&tmps).for_each(|p| _ = remove(p));
        return untouched(vec![e]);
    }
    let mut problems = Vec::new();
    for (path, target) in &links {
        if let Err(e) = link(target, path) {
            problems.push(problem(path, e));
        }
    }
    for (file, section, values) in entries {
        if let Err(e) = put_back(&file, section, values) {
            problems.push(problem(&file, e));
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(Failure { untouched: false, problems }) }
}

/// Only what is missing, after an uninstall that stopped halfway: a program in use can be read but not deleted.
fn put_all_back(r: &Roots, file: &Path) -> io::Result<()> {
    let backup = open(r, file)?;
    let (folders, links, entries) = parts(&backup.index).ok_or(io::ErrorKind::InvalidData)?;
    extract(file, &folders)?;
    links.iter().filter(|(path, _)| !exists(path)).try_for_each(|(path, target)| link(target, path))?;
    entries.iter().try_for_each(|(file, section, values)| put_back(file, section, values))
}

fn unpack(file: &Path, roots: &[PathBuf]) -> io::Result<()> {
    for root in roots {
        remove(root)?; // left by an interrupted restore
        fs::create_dir_all(root.parent().unwrap_or(root))?;
    }
    extract(file, roots)
}

/// Skips the files that already exist.
fn extract(file: &Path, roots: &[PathBuf]) -> io::Result<()> {
    let mut zip = ZipArchive::new(File::open(file)?)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.trim_end_matches('/').to_string();
        if name == INDEX {
            continue;
        }
        let mut parts = name.split('/');
        let root = parts.next().and_then(|n| roots.get(n.parse::<usize>().ok()?));
        let rest: Vec<_> = parts.collect();
        let Some(root) = root.filter(|_| rest.iter().all(|p| safe_name(p))) else { return Err(io::Error::other("the backup is not valid")) };
        let path = rest.iter().fold(root.clone(), |path, part| path.join(part));
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
        } else if !exists(&path) {
            io::copy(&mut entry, &mut File::create_new(&path)?)?;
        } else {
            continue;
        }
        // Without it, a program would come back but not run. The owner can always write, to put in the rest of the folder.
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            set_mode(&path, mode & 0o777 | if entry.is_dir() { 0o700 } else { 0 })?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))
}

fn link(target: &Path, path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return if target.is_file() {
        std::os::windows::fs::symlink_file(target, path)
    } else {
        std::os::windows::fs::symlink_dir(target, path).or_else(|e| junction(target, path).ok_or(e))
    };
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, path)
}

/// Without developer mode Windows only lets a user create this kind of link to a folder.
#[cfg(windows)]
fn junction(target: &Path, path: &Path) -> Option<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (target, path) = (target.to_str()?, path.to_str()?);
    // The paths come from a file: none may end the quotes or expand a variable.
    if !Path::new(target).is_absolute() || [target, path].iter().any(|p| p.contains(['"', '%', '\r', '\n'])) {
        return None;
    }
    // Full path: a `cmd.exe` next to the app must not run.
    let mut cmd = std::process::Command::new(Path::new(&env::var_os("SystemRoot")?).join(r"System32\cmd.exe"));
    cmd.raw_arg(format!(r#"/D /V:OFF /S /C "mklink /J "{path}" "{target}"""#)).creation_flags(CREATE_NO_WINDOW).status().ok()?;
    Path::new(path).is_symlink().then_some(())
}

/// Adds what is missing and keeps what is there.
fn put_back(file: &Path, section: &str, values: &Value) -> io::Result<()> {
    let mut doc = read_or_empty(file)?;
    let before = doc.clone();
    let place = section_mut(&mut doc, section, if values.is_array() { json!([]) } else { json!({}) })?;
    match (place, values) {
        (Value::Object(map), Value::Object(values)) => values.iter().for_each(|(k, v)| _ = map.entry(k).or_insert_with(|| v.clone())),
        (Value::Array(list), Value::Array(values)) => {
            let id = |v: &Value| ["id", "pluginId", "name"].iter().find_map(|k| v[k].as_str().map(String::from));
            for value in values {
                if !list.iter().any(|e| e == value || id(value).is_some_and(|id| entry_is(e, &id))) {
                    list.push(value.clone());
                }
            }
        }
        _ => return Err(io::Error::other("the file has another format now")),
    }
    if doc == before { Ok(()) } else { write_json(file, &doc) }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox, take};
    use super::*;

    #[test]
    fn restores_everything_it_deleted_and_overwrites_nothing() {
        let r = sandbox("backup");
        let p = &r.plugin_cache;
        let record = r#"{"version":2,"plugins":{"one@m":[{"scope":"user"}],"two@m":[]}}"#;
        put(p.join("installed_plugins.json"), record);
        put(p.join("cache/m/one/1.0/skills/ñandú/SKILL.md"), "hello");
        fs::create_dir_all(p.join("cache/m/one/1.0/empty")).unwrap();
        put(p.join("data/one-m/db"), "saved");
        put(r.config.join("settings.json"), r#"{"model":"opus","enabledPlugins":{"one@m":true}}"#);
        put(r.config.join(".credentials.json"), r#"{"pluginSecrets":{"one@m/srv":{"k":1}}}"#);
        #[cfg(unix)]
        std::os::unix::fs::symlink("1.0", p.join("cache/m/one/latest")).unwrap();

        uninstall_saving(&r, &take(&r, "one"), &[]).unwrap();
        assert!(!p.join("cache/m/one").exists() && !p.join("data/one-m").exists());
        let backup = || list(&r, &mut vec![]).remove(0);
        assert_eq!((backup().name.as_str(), backup().kind.as_str()), ("one", "Plugin"));
        put(r.config.join("settings.json"), r#"{"model":"haiku"}"#);
        restore(&backup()).unwrap();
        assert_eq!(fs::read_to_string(p.join("cache/m/one/1.0/skills/ñandú/SKILL.md")).unwrap(), "hello");
        assert!(p.join("cache/m/one/1.0/empty").is_dir() && p.join("data/one-m/db").exists());
        #[cfg(unix)]
        assert!(p.join("cache/m/one/latest").is_symlink());
        assert_eq!(read_json(&r.config.join("settings.json")).unwrap(), json!({"model":"haiku","enabledPlugins":{"one@m":true}}));
        assert_eq!(read_json(&r.config.join(".credentials.json")).unwrap(), json!({"pluginSecrets":{"one@m/srv":{"k":1}}}));
        assert_eq!(read_json(&p.join("installed_plugins.json")).unwrap()["plugins"].as_object().unwrap().len(), 2);

        fs::remove_file(p.join("cache/m/one/1.0/skills/ñandú/SKILL.md")).unwrap();
        put(p.join("data/one-m/db"), "in use");
        put(r.config.join("settings.json"), r#"{"model":"haiku"}"#);
        put_all_back(&r, &backup().file).unwrap();
        assert!(p.join("cache/m/one/1.0/skills/ñandú/SKILL.md").exists() && read_json(&r.config.join("settings.json")).unwrap()["enabledPlugins"]["one@m"] == true);
        assert_eq!(fs::read_to_string(p.join("data/one-m/db")).unwrap(), "in use");

        put(p.join("data/one-m/db"), "newer");
        assert!(restore(&backup()).unwrap_err().untouched);
        assert_eq!(fs::read_to_string(p.join("data/one-m/db")).unwrap(), "newer");
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn programs_still_run_after_coming_back_and_nobody_else_reads_the_backup() {
        use std::os::unix::fs::PermissionsExt;
        let r = sandbox("modes");
        let (hook, key) = (r.config.join("skills/one/hook"), r.config.join("skills/one/a:key"));
        put(r.config.join("skills/one/SKILL.md"), "x");
        put(hook.clone(), "x");
        put(key.clone(), "x");
        set_mode(&hook, 0o755).unwrap();
        set_mode(&key, 0o400).unwrap();
        uninstall_saving(&r, &take(&r, "one"), &[]).unwrap();
        let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&r.backups), 0o700);
        restore(&list(&r, &mut vec![])[0]).unwrap();
        assert_eq!((mode(&hook), mode(&key)), (0o755, 0o400));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn nothing_is_deleted_without_its_backup() {
        let r = sandbox("nobackup");
        put(r.config.join("skills/memo/SKILL.md"), "x");
        put(r.home.join("file"), "x");
        assert!(uninstall_saving(&Roots { backups: r.home.join("file/dir"), ..sandbox("nobackup2") }, &take(&r, "memo"), &[]).unwrap_err().untouched);
        assert!(r.config.join("skills/memo/SKILL.md").exists());
        let outside = Target::new(r.home.join("file"), "", &r.config);
        assert!(uninstall_saving(&r, &take(&r, "memo"), &[outside]).unwrap_err().untouched);
        assert_eq!(fs::read_dir(&r.backups).unwrap().count(), 0);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn a_tampered_backup_writes_nothing() {
        let r = sandbox("tampered");
        let home = r.home.to_str().unwrap();
        let make = |index: Value, name: &str| {
            fs::create_dir_all(&r.backups).unwrap();
            let file = r.backups.join("bad.zip");
            let mut zip = ZipWriter::new(File::create(&file).unwrap());
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
            zip.start_file(INDEX, SimpleFileOptions::default()).unwrap();
            zip.write_all(index.to_string().as_bytes()).unwrap();
            zip.finish().unwrap();
        };
        let index = |folder: String, file: &str, section: &str| {
            json!({"name":"x","folders":[folder],"links":[],"entries":[{"file":format!("{home}/{file}"),"section":section,"values":{"a":1}}]})
        };
        for bad in [
            index("relative".into(), "settings.json", "/plugins"),
            index(format!("{home}/a/../../b"), "settings.json", "/plugins"),
            index(format!("{home}/a"), "other.json", "/plugins"),
            index(format!("{home}/a"), "settings.json", "/hooks"),
        ] {
            make(bad, "0/f");
            let mut warnings = vec![];
            assert!(list(&r, &mut warnings).is_empty() && warnings.len() == 1);
        }
        for name in ["0/../../evil", "7/f", "0/a\\..\\..\\evil", "evil"] {
            make(index(format!("{home}/a"), "settings.json", "/plugins"), name);
            assert!(restore(&list(&r, &mut vec![])[0]).unwrap_err().untouched, "{name}");
        }
        assert!(!r.home.join("a").exists() && !r.home.join("evil").exists() && !r.home.join("settings.json").exists());
        assert!(!r.home.join("a.janitor-tmp").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_leaves_everything_as_it_was() {
        use std::os::windows::fs::OpenOptionsExt;
        let r = sandbox("inuse");
        let dir = r.config.join("skills/memo");
        ["SKILL.md", "a/1.js", "b/2.js", "c/3.js"].iter().for_each(|f| put(dir.join(f), f));
        let running = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join("b/2.js")).unwrap();
        assert!(uninstall_saving(&r, &take(&r, "memo"), &[]).unwrap_err().untouched);
        assert!(["SKILL.md", "a/1.js", "b/2.js", "c/3.js"].iter().all(|f| fs::read_to_string(dir.join(f)).unwrap() == *f));
        assert!(list(&r, &mut vec![]).is_empty());
        drop(running);
        uninstall_saving(&r, &take(&r, "memo"), &[]).unwrap();
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn links_to_folders_do_not_need_developer_mode() {
        let r = sandbox("junction");
        let (real, path) = (r.home.join("a & b"), r.home.join("the link"));
        put(real.join("SKILL.md"), "x");
        junction(&real, &path).unwrap();
        assert!(path.join("SKILL.md").exists() && path.is_symlink());
        assert!(junction(&real, &r.home.join("%TEMP%")).is_none() && junction(Path::new("relative"), &r.home.join("b")).is_none());
        remove(&path).unwrap();
        assert!(real.join("SKILL.md").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn a_backup_only_goes_back_where_plugins_live() {
        let r = sandbox("places");
        let other = r.home.with_file_name("janitor-other-disk");
        let make = |folder: PathBuf, name: &str| {
            fs::create_dir_all(&r.backups).unwrap();
            let mut zip = ZipWriter::new(File::create(r.backups.join("a.zip")).unwrap());
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.start_file(INDEX, SimpleFileOptions::default()).unwrap();
            zip.write_all(json!({"name":"x","folders":[folder],"links":[],"entries":[]}).to_string().as_bytes()).unwrap();
            zip.finish().unwrap();
            list(&r, &mut vec![]).len()
        };
        let startup = r.app_data[0].join("Microsoft/Windows/Start Menu/Programs/Startup/x");
        for bad in [startup, r.home.join("Documents/PowerShell/x"), r.home.join(".bashrc"), r.home.join(".ssh/x"), other.clone()] {
            assert_eq!(make(bad.clone(), "0/f"), 0, "{bad:?}");
        }
        assert_eq!((make(r.home.join(".tool"), "0/f"), make(other, "0/SKILL.md")), (1, 1));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn long_names_and_deep_folders_go_and_come_back() {
        let r = sandbox("deep");
        let dir = r.desktop[0].join("Claude Extensions/e");
        put(dir.join("manifest.json"), &json!({"display_name": "n".repeat(300)}).to_string());
        let deep = (0..1500).fold(dir.clone(), |path, _| path.join("a"));
        fs::create_dir_all(&deep).unwrap();
        put(deep.join("f"), "x");
        // A small stack, so that a recursive version would fail.
        let small = |work: &(dyn Fn() + Sync)| std::thread::scope(|s| std::thread::Builder::new().stack_size(512 << 10).spawn_scoped(s, work).unwrap().join().unwrap());
        small(&|| _ = save(&r, &scan(&r).0[0], &[]).unwrap());
        uninstall(&scan(&r).0[0], &[]).unwrap();
        restore(&list(&r, &mut vec![])[0]).unwrap();
        assert!(deep.join("f").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }
}
