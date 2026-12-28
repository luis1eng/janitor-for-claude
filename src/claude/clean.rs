//! What can be cleaned. Only the names written here are ever offered: never conversations, projects, settings or the login.
use super::*;
use std::collections::HashSet;

pub struct Group {
    pub title: &'static str,
    pub note: &'static str,
    /// Claude creates it again by itself: ticked from the start.
    pub safe: bool,
    pub targets: Vec<Target>,
}

impl Group {
    pub fn size(&self) -> u64 {
        self.targets.iter().map(|t| t.size).sum()
    }
}

/// `items` is the result of `scan`: whatever belongs to something installed is not a leftover.
pub fn cleanable(r: &Roots, items: &[Item]) -> Vec<Group> {
    const CACHE: [&str; 7] = ["Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache", "ShaderCache"];
    let mut groups = [
        ("App cache", "Claude creates it again. The next start may be slower.", true),
        ("Logs and temporary files", "Technical records and crash reports. Claude does not need them.", true),
        ("Old plugin versions", "Claude already replaced them with a newer version.", false),
        ("Leftovers of uninstalled plugins", "Files, saved data and Claude's own trash. You will not be able to recover them.", false),
        ("Scratch files of past sessions", "Claude's working folder. It may hold drafts that you did not save elsewhere.", false),
        (
            "Large downloads",
            "Claude downloads them again when it needs them, and they can take several GB. There is a report of files kept inside the Cowork virtual machine being lost when it was reinstalled.",
            false,
        ),
    ]
    .map(|(title, note, safe)| Group { title, note, safe, targets: vec![] });
    let [cache, logs, old, leftovers, scratch, large] = &mut groups;
    let add = |group: &mut Group, path: PathBuf, what, root: &Path| {
        if exists(&path) {
            group.targets.push(Target::new(path, what, root));
        }
    };

    for base in r.desktop.iter().chain(&r.local) {
        CACHE.iter().for_each(|name| add(cache, base.join(name), "Cache", base));
        add(logs, base.join("logs"), "Logs", base);
        add(logs, base.join("Crashpad/reports"), "Crash reports", base);
        // Next to them, `sessiondata.vhdx` holds what the user saved in Cowork.
        for file in ["rootfs.vhdx", "rootfs.vhdx.zst"] {
            add(large, base.join("vm_bundles/claudevm.bundle").join(file), "Cowork virtual machine", base);
        }
    }
    for base in &r.desktop {
        add(large, base.join("claude-code"), "Copy of Claude Code inside the app", base);
    }
    for name in ["debug", "logs", "statsig", "todos", "shell-snapshots", "image-cache"] {
        add(logs, r.config.join(name), "Temporary files", &r.config);
    }
    add(scratch, r.temp.join("claude"), "Scratch files", &r.temp);
    // `/tmp` is shared, so there the folder carries the number of the user.
    #[cfg(unix)]
    if let Ok(home) = r.home.metadata() {
        add(scratch, r.temp.join(format!("claude-{}", std::os::unix::fs::MetadataExt::uid(&home))), "Scratch files", &r.temp);
    }
    for trash in ["skills/.trash", "plugins/.trash"] {
        add(leftovers, r.config.join(trash), "Claude's trash", &r.config);
    }

    let names: Vec<_> = items.iter().map(|i| data_dir_name(&i.name).to_lowercase()).collect();
    for (root, _) in &markets::stores(r) {
        // Without the record there is no way to tell what is in use.
        let doc = read_json(&root.join("installed_plugins.json")).unwrap_or_default();
        let Some(plugins) = doc["plugins"].as_object() else { continue };
        for dir in dirs(&root.join("cache")).iter().flat_map(|market| dirs(market)) {
            let market = dir.parent().map(file_name).unwrap_or_default();
            let id = data_dir_name(&format!("{}@{market}", file_name(&dir)));
            match plugins.iter().find(|(k, _)| data_dir_name(k).eq_ignore_ascii_case(&id)) {
                None => add(leftovers, dir, "Installed files", root),
                Some((_, installs)) => {
                    for version in dirs(&dir).into_iter().filter(|v| v.join(".orphaned_at").exists() && !in_use(installs, v)) {
                        add(old, version, "Old version", root);
                    }
                }
            }
        }
        for dir in dirs(&root.join("data")) {
            let name = file_name(&dir).to_lowercase();
            // `-inline` plugins are loaded from any folder and appear in no record; the folder of a `-skills-dir` one may have another name.
            if !name.ends_with("-inline") && !name.ends_with("-skills-dir") && !names.iter().any(|n| has_name(&name, n)) {
                add(leftovers, dir, "Saved data", root);
            }
        }
    }
    groups.into_iter().filter(|g| !g.targets.is_empty()).collect()
}

const PARTS: [&str; 5] = ["Cowork virtual machine", "What Cleanup can delete", "Conversations and projects", "Plugins and skills", "Other Claude files"];

/// Where the space goes. Always in the same order, so that each part keeps its color.
pub fn usage(r: &Roots, items: &[Item], groups: &[Group]) -> [(&'static str, u64); 5] {
    let mut known: HashSet<&Path> = items.iter().flat_map(|i| &i.paths).map(|t| t.path.as_path()).collect();
    let mut totals = HashMap::from([("Plugins and skills", items.iter().map(|i| i.size).sum::<u64>())]);
    for target in groups.iter().flat_map(|g| &g.targets) {
        // Old versions are already counted in their plugin.
        if !target.path.ancestors().any(|p| known.contains(p)) {
            *totals.entry("What Cleanup can delete").or_default() += target.size;
        }
    }
    known.extend(groups.iter().flat_map(|g| &g.targets).map(|t| t.path.as_path()));
    let mut pending: Vec<_> = r.desktop.iter().chain([&r.config]).map(|root| (root.clone(), "Other Claude files")).collect();
    while let Some((dir, label)) = pending.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let label = match entry.file_name().to_str() {
                Some("projects" | "local-agent-mode-sessions" | "claude-code-sessions" | "file-history") => "Conversations and projects",
                Some("marketplaces") => "Plugins and skills",
                Some("vm_bundles") => "Cowork virtual machine",
                _ => label,
            };
            match entry.metadata() {
                _ if known.contains(path.as_path()) => {}
                Ok(m) if m.is_dir() => pending.push((path, label)),
                Ok(m) => *totals.entry(label).or_default() += m.len(),
                Err(_) => {}
            }
        }
    }
    PARTS.map(|part| (part, totals.get(part).copied().unwrap_or_default()))
}

/// Claude sometimes marks the current version as replaced, so the record decides. In doubt, it is in use.
fn in_use(installs: &Value, version: &Path) -> bool {
    let version = file_name(version);
    installs.as_array().is_none_or(|list| {
        list.is_empty()
            || list.iter().any(|i| {
                let last = i["installPath"].as_str().and_then(|p| p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next());
                last.is_none_or(|l| l.eq_ignore_ascii_case(&version))
            })
    })
}

/// Returns the bytes freed and what could not be deleted. The list may be old: something in it may have been installed again.
pub fn clean(r: &Roots, targets: &[Target]) -> (u64, Vec<Problem>) {
    let (mut freed, mut problems) = (0, vec![]);
    let current: Vec<_> = cleanable(r, &installed(r, &mut vec![])).into_iter().flat_map(|g| g.targets).map(|t| t.path).collect();
    for target in targets.iter().filter(|t| exists(&t.path)) {
        if !current.contains(&target.path) {
            problems.push(problem(&target.path, "it may be in use again"));
            continue;
        }
        if let Err(e) = target.check().and_then(|()| remove(&target.path)) {
            problems.push(problem(&target.path, e));
        }
        let mut left = 0;
        measure(&target.path, &mut left, &mut vec![]);
        freed += target.size.saturating_sub(left);
    }
    (freed, problems)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox};
    use super::*;

    #[test]
    fn cleans_only_what_it_lists() {
        let r = sandbox("clean");
        let (b, p) = (&r.desktop[0], &r.plugin_cache);
        let session = b.join("local-agent-mode-sessions/acc/org");
        put(
            p.join("installed_plugins.json"),
            r#"{"plugins":{"one@my.m":[{"installPath":"C:\\x\\cache\\my-m\\one\\2.0"}],"odd@m":[{}]}}"#,
        );
        put(session.join("cowork_plugins/installed_plugins.json"), r#"{"plugins":{}}"#);
        put(r.config.join("skills/memo/SKILL.md"), "x");
        let safe = [
            b.join("Cache/f"), b.join("Code Cache/js/f"), b.join("logs/main.log"), b.join("Crashpad/reports/f"),
            r.local[0].join("logs/f"), r.config.join("debug/f"), r.config.join("shell-snapshots/f"),
        ];
        let optional = [
            p.join("cache/my-m/one/1.0/.orphaned_at"), p.join("cache/m/gone/1.0/f"), p.join("data/gone-m/f"),
            session.join("cowork_plugins/cache/m/cw/1/f"), r.config.join("skills/.trash/1/f"), r.temp.join("claude/p/f"),
            b.join("vm_bundles/claudevm.bundle/rootfs.vhdx"), b.join("claude-code/2.1/claude.exe"),
        ];
        let never = [
            // The current version, although Claude marked it; without a path in the record; not marked.
            p.join("cache/my-m/one/2.0/.orphaned_at"), p.join("cache/m/odd/1/.orphaned_at"), p.join("cache/my-m/one/1.5/f"),
            p.join("data/one-my-m/f"), p.join("data/memo-skills-dir/f"), p.join("data/dev-inline/f"), p.join("data/othername-skills-dir/f"),
            r.config.join("cowork_plugins/cache/m/x/1/f"),
            b.join("vm_bundles/claudevm.bundle/sessiondata.vhdx"), session.join("local_1/outputs/f"), b.join("claude-code-sessions/f"),
            b.join("Local Storage/f"), b.join("IndexedDB/f"), b.join("Network/Cookies"), b.join("claude_desktop_config.json"), b.join("config.json"),
            r.config.join("projects/p/x.jsonl"), r.config.join("history.jsonl"), r.config.join("settings.json"), r.config.join(".credentials.json"),
            r.config.join("file-history/f"), r.config.join("plans/f"), r.config.join("agent-memory/f"), r.state.clone(), r.temp.join("other/f"),
            r.local[0].join("claude.exe"),
        ];
        safe.iter().chain(&optional).chain(&never).for_each(|f| put(f.clone(), "{}"));

        let (items, _) = scan(&r);
        let total: u64 = usage(&r, &items, &cleanable(&r, &items)).iter().map(|(_, size)| size).sum();
        let mut on_disk = 0;
        for root in [&r.desktop[0], &r.config, &r.local[0].join("logs"), &r.temp.join("claude")] {
            measure(root, &mut on_disk, &mut vec![]);
        }
        assert_eq!(total, on_disk);

        let find = || cleanable(&r, &scan(&r).0);
        let targets = |ticked: bool| find().into_iter().filter(|g| g.safe == ticked).flat_map(|g| g.targets).collect::<Vec<_>>();
        assert_eq!(clean(&r, &targets(true)), (2 * safe.len() as u64, vec![]));
        assert!(safe.iter().all(|f| !f.exists()) && optional.iter().chain(&never).all(|f| f.exists()));
        assert_eq!(clean(&r, &targets(false)), (2 * optional.len() as u64, vec![]));
        for file in &never {
            assert!(file.exists(), "{}", file.display());
        }
        assert!(optional.iter().all(|f| !f.exists()) && find().is_empty());

        put(p.join("installed_plugins.json"), "{broken");
        assert!(find().is_empty());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn does_not_clean_through_a_link() {
        let r = sandbox("cleanlink");
        put(r.home.join("mine/logs/f"), "x");
        let outside = Target::new(r.home.join("mine/logs"), "Logs", &r.config);
        let (freed, problems) = clean(&r, &[outside]);
        assert_eq!((freed, problems.len()), (0, 1));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(r.home.join("mine/logs"), r.desktop[0].join("logs")).unwrap();
            clean(&r, &cleanable(&r, &[]).remove(0).targets);
            assert!(!exists(&r.desktop[0].join("logs")));
        }
        assert!(r.home.join("mine/logs/f").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn does_not_clean_what_was_installed_again() {
        let r = sandbox("cleanold");
        let p = &r.plugin_cache;
        put(p.join("installed_plugins.json"), r#"{"plugins":{}}"#);
        put(p.join("cache/m/tool/1.0/f"), "x");
        put(p.join("data/tool-m/f"), "x");
        put(p.join("data/gone-m/f"), "x");
        let targets: Vec<_> = cleanable(&r, &[]).into_iter().flat_map(|g| g.targets).collect();
        put(p.join("installed_plugins.json"), r#"{"plugins":{"tool@m":[]}}"#);
        let (freed, problems) = clean(&r, &targets);
        assert_eq!((targets.len(), freed, problems.len()), (3, 1, 2));
        assert!(p.join("cache/m/tool/1.0/f").exists() && p.join("data/tool-m/f").exists() && !p.join("data/gone-m").exists());
        fs::remove_dir_all(&r.home).unwrap();
    }
}
