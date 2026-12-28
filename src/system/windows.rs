use std::ffi::c_void;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> isize;
    fn Process32FirstW(list: isize, process: *mut Process) -> i32;
    fn Process32NextW(list: isize, process: *mut Process) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}
#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(dialog: *mut OpenFile) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(window: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
}

pub fn language() -> &'static str {
    // SAFETY: takes no arguments and only returns a number.
    crate::lang::from_windows(unsafe { GetUserDefaultUILanguage() })
}

/// Contents and position inside the file.
pub fn font(japanese: bool) -> Option<(Vec<u8>, u32)> {
    let fonts = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    Some((std::fs::read(fonts.join(if japanese { "YuGothM.ttc" } else { "msyh.ttc" })).ok()?, 0))
}

/// Without a window or a console, the error would go unseen.
pub fn show_error(text: &str) {
    const MB_ICONERROR: u32 = 0x10;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (text, title) = (wide(text), wide(crate::TITLE));
    // SAFETY: both strings end in NUL and outlive the call; a null window is allowed.
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// `OPENFILENAMEW` of `commdlg.h`.
#[repr(C)]
struct OpenFile {
    size: u32,
    owner: *mut c_void,
    instance: *mut c_void,
    filter: *const u16,
    custom_filter: *mut u16,
    custom_filter_size: u32,
    filter_index: u32,
    file: *mut u16,
    file_size: u32,
    title_only: *mut u16,
    title_only_size: u32,
    folder: *const u16,
    title: *const u16,
    flags: u32,
    name_offset: u16,
    extension_offset: u16,
    extension: *const u16,
    data: isize,
    hook: *const c_void,
    template: *const u16,
    reserved: *mut c_void,
    reserved_size: u32,
    more_flags: u32,
}

/// Waits for the user, so it is not called from the thread of the window. `None` if they cancel.
pub fn choose_zip() -> Result<Option<PathBuf>, &'static str> {
    const OFN_HIDEREADONLY: u32 = 0x4;
    const OFN_NOCHANGEDIR: u32 = 0x8;
    const OFN_FILEMUSTEXIST: u32 = 0x1000;
    const OFN_EXPLORER: u32 = 0x8_0000;
    let filter: Vec<u16> = "*.zip; *.plugin; *.skill\0*.zip;*.plugin;*.skill\0\0".encode_utf16().collect();
    let mut file = [0u16; 4096];
    // SAFETY: every field is a number or a pointer, for which zero is valid.
    let mut dialog: OpenFile = unsafe { std::mem::zeroed() };
    dialog.size = size_of::<OpenFile>() as u32;
    dialog.filter = filter.as_ptr();
    dialog.file = file.as_mut_ptr();
    dialog.file_size = file.len() as u32;
    dialog.flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
    // SAFETY: `dialog` has the layout and the size that Windows expects; the buffers it points to outlive the call.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return Ok(None);
    }
    let end = file.iter().position(|c| *c == 0).unwrap_or(file.len());
    Ok(Some(std::ffi::OsString::from_wide(&file[..end]).into()))
}

/// `PROCESSENTRY32W` of `tlhelp32.h`.
#[repr(C)]
struct Process {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file: [u16; 260],
}

/// The desktop app and Claude Code are both called `claude.exe`. It runs every two seconds: starting `tasklist` would be too slow.
pub fn claude_running() -> bool {
    const TH32CS_SNAPPROCESS: u32 = 2;
    const INVALID_HANDLE: isize = -1;
    let mut process = Process { size: size_of::<Process>() as u32, usage: 0, id: 0, heap: 0, module: 0, threads: 0, parent: 0, priority: 0, flags: 0, file: [0; 260] };
    // SAFETY: `process` has the layout and the size that Windows expects and outlives the calls; the handle is closed once.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE {
            return false;
        }
        let mut more = Process32FirstW(list, &mut process);
        let mut found = false;
        while more != 0 && !found {
            let end = process.file.iter().position(|c| *c == 0).unwrap_or(process.file.len());
            found = String::from_utf16_lossy(&process.file[..end]).eq_ignore_ascii_case("claude.exe");
            more = Process32NextW(list, &mut process);
        }
        CloseHandle(list);
        found
    }
}
