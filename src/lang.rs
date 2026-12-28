//! The code speaks English. Line N of each file in `lang/` translates line N of `en.txt`.
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
    texts: &'static str,
}

const fn language(code: &'static str, name: &'static str, texts: &'static str) -> Language {
    Language { code, name, texts }
}

/// English goes first: it is what is used when the system language is not here.
pub static LANGUAGES: [Language; 10] = [
    language("en", "English", include_str!("lang/en.txt")),
    language("es", "Español", include_str!("lang/es.txt")),
    language("pt", "Português", include_str!("lang/pt.txt")),
    language("fr", "Français", include_str!("lang/fr.txt")),
    language("de", "Deutsch", include_str!("lang/de.txt")),
    language("it", "Italiano", include_str!("lang/it.txt")),
    language("ru", "Русский", include_str!("lang/ru.txt")),
    language("id", "Bahasa Indonesia", include_str!("lang/id.txt")),
    language("zh", "中文（简体）", include_str!("lang/zh.txt")),
    language("ja", "日本語", include_str!("lang/ja.txt")),
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn set(code: &str) {
    CURRENT.store(LANGUAGES.iter().position(|l| l.code == code).unwrap_or(0), Relaxed);
}

pub fn current() -> &'static str {
    LANGUAGES[CURRENT.load(Relaxed)].code
}

/// Text without a translation (such as system errors) is returned unchanged.
pub fn t(english: &str) -> &str {
    static TEXTS: LazyLock<Vec<Vec<&str>>> = LazyLock::new(|| LANGUAGES.iter().map(|l| l.texts.lines().collect()).collect());
    let current = CURRENT.load(Relaxed);
    if current == 0 {
        return english;
    }
    TEXTS[0].iter().position(|en| *en == english).map_or(english, |i| TEXTS[current][i])
}

/// From a Windows language identifier. Traditional Chinese is not here, so it gets English.
#[cfg(any(windows, test))]
pub fn from_windows(id: u16) -> &'static str {
    const PRIMARY_LANGUAGE: u16 = 0x3ff;
    match (id & PRIMARY_LANGUAGE, id) {
        (0x0a, _) => "es",
        (0x16, _) => "pt",
        (0x0c, _) => "fr",
        (0x07, _) => "de",
        (0x10, _) => "it",
        (0x19, _) => "ru",
        (0x21, _) => "id",
        (0x11, _) => "ja",
        (_, 0x0004 | 0x0804 | 0x1004) => "zh",
        _ => "en",
    }
}

/// From a name such as `pt_BR.UTF-8`.
#[cfg(any(not(windows), test))]
pub fn from_locale(name: &str) -> &'static str {
    let name = name.split(['.', '@']).next().unwrap_or_default();
    match name.split('_').next().unwrap_or_default() {
        "zh" if !["zh", "zh_CN", "zh_SG"].contains(&name) => "en",
        language => LANGUAGES.iter().map(|l| l.code).find(|code| *code == language).unwrap_or("en"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_on_screen_has_a_translation() {
        let main = include_str!("main.rs");
        let mut texts: Vec<_> = main.split(" t(\"").chain(main.split("(t(\"")).filter_map(|s| s.split_once("\")")).map(|(s, _)| s).collect();
        texts.retain(|s| !s.contains(['\n', '"']));
        assert!(texts.len() > 20);
        // Sentences that reach `t` through a variable.
        let sources = [main, include_str!("claude.rs"), include_str!("claude/backup.rs"), include_str!("claude/clean.rs"), include_str!("claude/connectors.rs"), include_str!("claude/markets.rs"), include_str!("look.rs"), include_str!("system/linux.rs"), include_str!("claude/removed.rs"), include_str!("claude/review.rs")];
        for source in sources {
            let code = source.split("#[cfg(test)]").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//"));
            texts.extend(code.flat_map(|l| l.split('"').skip(1).step_by(2)).filter(|s| s.contains(' ') && s.starts_with(|c: char| c.is_ascii_uppercase())));
        }
        const NAMES: [&str; 10] = [
            "Janitor for Claude", "Claude Janitor", "Claude Code", "Claude Extensions", "Claude Extensions Settings", "Code Cache", "Login Data", "Local Storage", "Service Worker", "Session Storage"];
        texts.retain(|s| !NAMES.contains(s));
        let english: Vec<_> = LANGUAGES[0].texts.lines().collect();
        for text in texts {
            assert!(english.contains(&text), "missing: {text}");
        }
        for language in &LANGUAGES {
            let texts: Vec<_> = language.texts.lines().collect();
            assert_eq!(texts.len(), english.len(), "{}", language.code);
            for (en, text) in english.iter().zip(texts) {
                assert!(!text.trim().is_empty(), "{}: {en}", language.code);
                for mark in ["{}", "{total}", "Claude"] {
                    assert_eq!(en.contains(mark), text.contains(mark), "{}: {en}", language.code);
                }
            }
        }
    }

    #[test]
    fn the_system_language_or_english() {
        for (id, code) in [(0x0c0a, "es"), (0x080a, "es"), (0x0416, "pt"), (0x0c0c, "fr"), (0x0407, "de"), (0x0410, "it"), (0x0419, "ru"), (0x0421, "id"), (0x0411, "ja"), (0x0804, "zh"), (0x0404, "en"), (0x0c04, "en"), (0x0409, "en"), (0x0415, "en")] {
            assert_eq!(from_windows(id), code, "{id:#x}");
            assert!(LANGUAGES.iter().any(|l| l.code == code));
        }
        for (name, code) in [("es_MX.UTF-8", "es"), ("pt_BR", "pt"), ("zh_CN.UTF-8", "zh"), ("zh_TW.UTF-8", "en"), ("ca_ES@valencia", "en"), ("C.UTF-8", "en"), ("", "en")] {
            assert_eq!(from_locale(name), code, "{name}");
        }
    }
}
