use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

pub fn language() -> &'static str {
    // In the order that the system gives them.
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    crate::lang::from_locale(&set.unwrap_or_default())
}

/// Contents and position inside the file of the font that the system uses for Chinese or Japanese.
pub fn font(japanese: bool) -> Option<(Vec<u8>, u32)> {
    let language = if japanese { ":lang=ja" } else { ":lang=zh-cn" };
    let found = Command::new("fc-match").args(["-f", "%{index} %{file}", language]).output().ok()?;
    let found = String::from_utf8(found.stdout).ok()?;
    let (index, file) = found.split_once(' ')?;
    // The upper half is the variation of a variable font.
    Some((std::fs::read(file).ok()?, index.parse::<u32>().ok()? & 0xffff))
}

/// The dialog of GNOME or the one of KDE. `None` if neither is installed.
fn dialog(zenity: &[&str], kdialog: &[&str]) -> Option<Output> {
    [("zenity", zenity), ("kdialog", kdialog)].iter().find_map(|(program, args)| Command::new(program).args(*args).stderr(Stdio::null()).output().ok())
}

/// Without a terminal, the error would go unseen.
pub fn show_error(text: &str) {
    eprintln!("{text}");
    let zenity = ["--error", "--no-markup", "--title", crate::TITLE, "--text", text];
    let _ = dialog(&zenity, &["--title", crate::TITLE, "--error", text]);
}

/// Waits for the user, so it is not called from the thread of the window. `None` if they cancel.
pub fn choose_zip() -> Result<Option<PathBuf>, &'static str> {
    let zenity = ["--file-selection", "--title", crate::TITLE, "--file-filter=*.zip *.plugin *.skill"];
    let chosen = dialog(&zenity, &["--title", crate::TITLE, "--getopenfilename", ".", "*.zip *.plugin *.skill"]);
    let mut path = chosen.ok_or("No file dialog was found. Install zenity, or drop the .zip on this window.")?.stdout;
    if path.last() == Some(&b'\n') {
        path.pop();
    }
    Ok((!path.is_empty()).then(|| OsString::from_vec(path).into()))
}

/// Claude Code calls its process `claude`; the desktop app runs from a folder called `claude-desktop`, also the unofficial packages.
pub fn claude_running() -> bool {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten().map(|e| e.path());
    processes.filter(|p| p.file_name().is_some_and(|n| n.as_encoded_bytes()[0].is_ascii_digit())).any(|process| {
        let read = |file| std::fs::read(process.join(file)).unwrap_or_default();
        let arguments = read("cmdline");
        let program = arguments.split(|b| *b == 0).next().unwrap_or_default();
        read("comm") == b"claude\n" || String::from_utf8_lossy(program).contains("claude-desktop")
    })
}
