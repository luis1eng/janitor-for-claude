//! Marketplaces: the catalogues that plugins are installed from. Only the ones that no installed plugin uses can be removed.
use super::*;

pub const KIND: &str = "Marketplace";
/// Claude Code adds it by itself.
pub const OFFICIAL: &str = "claude-plugins-official";

pub struct Market {
    /// `place` is where it was downloaded from and `traces`, the projects that will make Claude add it again.
    pub item: Item,
    pub used_by: Vec<String>,
}

/// Each folder with plugins and the one with its settings.
pub(super) fn stores(r: &Roots) -> Vec<(PathBuf, PathBuf)> {
    let mut stores = vec![(r.plugin_cache.clone(), r.config.clone()), (r.config.join("cowork_plugins"), r.config.clone())];
    for org in r.desktop.iter().flat_map(|b| dirs(&b.join("local-agent-mode-sessions"))).flat_map(|account| dirs(&account)) {
        stores.extend(["cowork_plugins", "remote_cowork_plugins"].map(|sub| (org.join(sub), org.clone())));
    }
    stores
}

pub fn list(r: &Roots, warnings: &mut Vec<Problem>) -> Vec<Market> {
    let mut found = Vec::new();
    let state = read_json(&r.state).unwrap_or_default();
    let projects: Vec<_> = state["projects"].as_object().into_iter().flat_map(|p| p.keys()).map(Path::new).filter(|p| p.is_absolute()).collect();
    for (root, config) in stores(r) {
        let record = root.join("known_marketplaces.json");
        let known = match read_or_empty(&record) {
            Ok(known) => known,
            Err(e) => {
                warnings.push(problem(&record, e));
                continue;
            }
        };
        // If it cannot be read, `scan` says so and there is no telling what is in use.
        let Ok(installed) = read_or_empty(&root.join("installed_plugins.json")) else { continue };
        let plugins: Vec<_> = installed["plugins"].as_object().into_iter().flat_map(|p| p.keys()).filter_map(|id| id.rsplit_once('@')).collect();
        let code = root == r.plugin_cache;
        for (name, entry) in known.as_object().into_iter().flatten().filter(|(name, _)| safe_name(name)) {
            let source = &entry["source"];
            let mut item = Item {
                name: name.clone(),
                kind: KIND,
                origin: if code { "Claude Code" } else if config == r.config { "Cowork" } else { "Claude desktop" },
                place: ["repo", "url", "path"].iter().find_map(|k| source[k].as_str()).map(without_keys).unwrap_or_default(),
                ..Default::default()
            };
            // One added from a folder of the user stays there and has no copy here: only its entry goes.
            for copy in [name.clone(), format!("{name}.json")] {
                item.add_path(root.join("marketplaces").join(copy), "Its copy on this PC", &root);
            }
            item.size = item.paths.iter().map(|t| t.size).sum();
            item.edits.push(Edit { file: record.clone(), section: String::new(), id: name.clone() });
            // Claude downloads again what is declared there.
            let settings: &[&str] = if code { &["settings.json", "settings.local.json"] } else { &["cowork_settings.json"] };
            let declared = |file: PathBuf| Some(Edit::new(file, "extraKnownMarketplaces", name)).filter(|e| read_json(&e.file).is_ok_and(|doc| has_entry(&doc, e)));
            item.edits.extend(settings.iter().filter_map(|file| declared(config.join(file))));
            if code {
                // The settings of a project may be shared with other people. The user folder can be a project too.
                let files = projects.iter().filter(|p| ***p != *r.home).flat_map(|p| ["settings.json", "settings.local.json"].map(|f| p.join(".claude").join(f)));
                item.traces = files.filter_map(declared).map(|e| e.file).collect();
            }
            let used_by = plugins.iter().filter(|(_, market)| market == name).map(|(plugin, _)| plugin.to_string()).collect();
            found.push(Market { item, used_by });
        }
    }
    found.sort_by_cached_key(|m| m.item.name.to_lowercase());
    found
}

/// An address may carry a user and a password.
fn without_keys(source: &str) -> String {
    match source.split_once("://") {
        Some((scheme, rest)) => {
            let rest = rest.split(['?', '#']).next().unwrap_or_default();
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            format!("{scheme}://{}/{path}", host.rsplit('@').next().unwrap_or_default())
        }
        None => source.into(),
    }
}

/// Looks again just before deleting: a plugin from it may have been installed in the meantime.
pub fn remove(r: &Roots, market: &Item) -> Result<(), Failure> {
    let current = list(r, &mut vec![]).into_iter().find(|m| m.item.edits[0] == market.edits[0]);
    match current {
        Some(m) if m.used_by.is_empty() => uninstall(&m.item, &[]).map(|_| ()),
        _ => Err(Failure { untouched: true, problems: vec![(market.name.clone(), "it may be in use again".into())] }),
    }
}

/// The marketplace of a plugin that was just restored, if Claude does not have it any more.
pub fn missing(backup: &backup::Backup) -> Option<String> {
    backup.plugins().into_iter().find_map(|(record, id)| {
        let (_, market) = id.rsplit_once('@')?;
        let known = read_or_empty(&record.with_file_name("known_marketplaces.json")).ok()?;
        known.get(market).is_none().then(|| market.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, sandbox, take};
    use super::*;

    #[test]
    fn removes_only_what_no_plugin_uses() {
        let r = sandbox("markets");
        let p = &r.plugin_cache;
        let mine = r.home.join("my-market");
        let known = serde_json::json!({
            "used": {"source": {"source": "github", "repo": "a/used"}},
            "free": {"source": {"source": "git", "url": "https://me:key@host/free.git"}},
            "local": {"source": {"source": "directory", "path": mine}, "installLocation": mine},
            "../out": {},
        });
        put(p.join("known_marketplaces.json"), &known.to_string());
        put(p.join("installed_plugins.json"), r#"{"plugins":{"one@used":[]}}"#);
        for file in ["marketplaces/used/x", "marketplaces/free/x", "cache/used/one/1/x"] {
            put(p.join(file), "x");
        }
        put(mine.join("x"), "x");
        put(r.config.join("settings.json"), r#"{"model":"opus","extraKnownMarketplaces":{"free":{},"used":{}}}"#);
        put(r.home.join("repo/.claude/settings.json"), r#"{"extraKnownMarketplaces":{"free":{}}}"#);
        put(r.state.clone(), &serde_json::json!({"projects": {r.home.join("repo").to_str().unwrap(): {}, r.home.to_str().unwrap(): {}}}).to_string());

        let mut warnings = vec![];
        let all = list(&r, &mut warnings);
        assert!(warnings.is_empty());
        let names: Vec<_> = all.iter().map(|m| (m.item.name.as_str(), m.used_by.len(), m.item.paths.len())).collect();
        assert_eq!(names, [("free", 0, 1), ("local", 0, 0), ("used", 1, 1)]);
        assert_eq!(all[0].item.place, "https://host/free.git");
        assert_eq!(all[0].item.traces, [r.home.join("repo/.claude/settings.json")]);

        assert!(remove(&r, &all[2].item).unwrap_err().untouched && p.join("marketplaces/used/x").exists());
        remove(&r, &all[0].item).unwrap();
        remove(&r, &all[1].item).unwrap();
        assert!(!p.join("marketplaces/free").exists() && mine.join("x").exists());
        let known = read_json(&p.join("known_marketplaces.json")).unwrap();
        assert!(known.get("used").is_some() && known.get("free").is_none() && known.get("local").is_none());
        assert_eq!(read_json(&r.config.join("settings.json")).unwrap(), serde_json::json!({"model": "opus", "extraKnownMarketplaces": {"used": {}}}));
        assert!(r.home.join("repo/.claude/settings.json").exists());

        // It was free when the list was made, but a plugin came in the meantime.
        put(p.join("known_marketplaces.json"), r#"{"free":{}}"#);
        let old = list(&r, &mut vec![]);
        put(p.join("installed_plugins.json"), r#"{"plugins":{"new@free":[]}}"#);
        assert!(remove(&r, &old[0].item).unwrap_err().untouched);
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn tells_which_marketplace_a_restored_plugin_misses() {
        let r = sandbox("missing-market");
        let p = &r.plugin_cache;
        put(p.join("installed_plugins.json"), r#"{"plugins":{"one@m":[]}}"#);
        put(p.join("cache/m/one/1/x"), "x");
        put(p.join("known_marketplaces.json"), r#"{"m":{}}"#);
        backup::uninstall_saving(&r, &take(&r, "one"), &[]).unwrap();
        let saved = backup::list(&r, &mut vec![]);
        backup::restore(&saved[0]).unwrap();
        assert_eq!(missing(&saved[0]), None);
        put(p.join("known_marketplaces.json"), "{}");
        assert_eq!(missing(&saved[0]), Some("m".into()));
        fs::remove_dir_all(&r.home).unwrap();
    }

    #[test]
    fn an_unreadable_record_removes_nothing() {
        let r = sandbox("market-record");
        let p = &r.plugin_cache;
        put(p.join("known_marketplaces.json"), r#"{"m":{}}"#);
        put(p.join("installed_plugins.json"), "{");
        assert!(list(&r, &mut vec![]).is_empty());
        fs::remove_dir_all(&r.home).unwrap();
    }
}
