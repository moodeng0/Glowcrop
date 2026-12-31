//! Small things Windows does for us: folders, settings in the registry, the clipboard, the recycle bin.

use crate::ui::paint::Pixels;
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE, HGLOBAL, HWND, SYSTEMTIME},
        Globalization::*,
        System::{Com::*, DataExchange::*, Memory::*, Registry::*, SystemInformation::GetLocalTime, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::*,
};

// ---- Folders and files ----

#[derive(Clone, Copy)]
pub enum Folder {
    /// Settings that belong to the person
    Roaming,
    /// Files that belong to this PC
    Local,
    StartMenu,
    Desktop,
    Pictures,
}

pub fn folder(which: Folder) -> PathBuf {
    // Test copies keep everything in a folder of their own.
    #[cfg(feature = "film")]
    if let Some(folder) = std::env::var_os("GLOWCROP_TEST_FOLDER") {
        let folder = PathBuf::from(folder).join(["Roaming", "Local", "Start menu", "Desktop", "Pictures"][which as usize]);
        let _ = std::fs::create_dir_all(&folder);
        return folder;
    }
    let id = match which {
        Folder::Roaming => FOLDERID_RoamingAppData,
        Folder::Local => FOLDERID_LocalAppData,
        Folder::StartMenu => FOLDERID_Programs,
        Folder::Desktop => FOLDERID_Desktop,
        Folder::Pictures => FOLDERID_Pictures,
    };
    unsafe {
        let Ok(path) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) else { return PathBuf::new() };
        let text = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0 as _));
        text.into()
    }
}

/// Opens a file or folder with the program you normally use for it.
pub fn open(path: &Path) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL) };
}

/// Opens the folder a file is in, with the file selected.
pub fn show_in_folder(path: &Path) {
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(path.as_os_str()));
        if !item.is_null() {
            let _ = SHOpenFolderAndSelectItems(item, None, 0);
            ILFree(Some(item));
        }
    }
}

/// Moves a file to the recycle bin. If there's no recycle bin on that drive, Windows asks first.
pub fn recycle(owner: HWND, path: &Path) -> bool {
    // The list of files ends with an empty one.
    let list: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut job = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(list.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut job) == 0 && !job.fAnyOperationsAborted.as_bool() }
}

/// Asks where to save a picture. Nothing if you clicked Cancel.
pub fn ask_where(owner: HWND, name: &str, folder: &Path, is_jpg: bool) -> Option<PathBuf> {
    unsafe {
        let ask: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kinds = [
            Common::COMDLG_FILTERSPEC { pszName: w!("PNG picture"), pszSpec: w!("*.png") },
            Common::COMDLG_FILTERSPEC { pszName: w!("JPG picture"), pszSpec: w!("*.jpg;*.jpeg") },
        ];
        ask.SetFileTypes(&kinds).ok()?;
        ask.SetFileTypeIndex(1 + is_jpg as u32).ok()?;
        ask.SetDefaultExtension(if is_jpg { w!("jpg") } else { w!("png") }).ok()?;
        ask.SetFileName(&HSTRING::from(name)).ok()?;
        if let Ok(start) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder.as_os_str()), None) {
            let _ = ask.SetDefaultFolder(&start);
        }
        ask.Show(Some(owner)).ok()?;
        path_of(&ask.GetResult().ok()?)
    }
}

/// Asks for a folder.
pub fn ask_folder(owner: HWND, now: &Path) -> Option<PathBuf> {
    unsafe {
        let ask: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        ask.SetOptions(ask.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        if let Ok(start) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(now.as_os_str()), None) {
            let _ = ask.SetFolder(&start);
        }
        ask.Show(Some(owner)).ok()?;
        path_of(&ask.GetResult().ok()?)
    }
}

fn path_of(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as _));
        path
    }
}

/// Gives back memory that's only kept in case it's needed again.
pub fn give_back_memory() {
    let version_and_flags = [1u32, 0];
    unsafe {
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(version_and_flags.as_ptr() as _), size_of_val(&version_and_flags));
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

// ---- The registry, only the part that belongs to this person ----

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(u32),
}

/// Where Windows keeps its settings for this person
pub const WINDOWS: &str = if cfg!(feature = "film") { r"Software\GlowcropTest" } else { r"Software\Microsoft\Windows\CurrentVersion" };

pub fn read(key: &str, name: &str) -> Option<Value> {
    read_from(HKEY_CURRENT_USER, key, name)
}

fn read_from(root: HKEY, key: &str, name: &str) -> Option<Value> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe {
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0;
        if RegGetValueW(root, &key, &name, RRF_RT_REG_SZ | RRF_RT_REG_DWORD, Some(&mut kind), None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        if RegGetValueW(root, &key, &name, RRF_RT_REG_SZ | RRF_RT_REG_DWORD, Some(&mut kind), Some(bytes.as_mut_ptr() as _), Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        if kind == REG_DWORD {
            return Some(Value::Number(u32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?)));
        }
        let wide: Vec<u16> = bytes[..size as usize].as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes(*b)).collect();
        Some(Value::Text(String::from_utf16_lossy(&wide).trim_end_matches('\0').to_string()))
    }
}

pub fn write(key: &str, name: &str, value: Value) -> bool {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let (kind, bytes) = match value {
        Value::Number(n) => (REG_DWORD, n.to_ne_bytes().to_vec()),
        Value::Text(text) => (REG_SZ, text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect()),
    };
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, kind.0, Some(bytes.as_ptr() as _), bytes.len() as u32) == ERROR_SUCCESS }
}

pub fn remove(key: &str, name: &str) {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name);
    }
}

pub fn remove_all(key: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
}

/// Windows 11 has a number for every version, such as 22621.
pub fn windows_version() -> u32 {
    match read_from(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber") {
        Some(Value::Text(number)) => number.parse().unwrap_or(0),
        _ => 0,
    }
}

// ---- The time ----

pub fn now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

/// When a file was changed, in your own time zone.
pub fn local_time(moment: std::time::SystemTime) -> SYSTEMTIME {
    use windows::Win32::{Foundation::FILETIME, System::Time::*};
    let ticks = moment.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut world, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut world);
        let _ = SystemTimeToTzSpecificLocalTime(None, &world, &mut local);
    }
    local
}

/// The time the way Windows is set up to write it, such as 14:05 or 2:05 PM.
pub fn write_time(moment: &SYSTEMTIME) -> String {
    let mut text = [0u16; 80];
    let length = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(moment), None, Some(&mut text)) };
    String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize]).trim().to_string()
}

/// The date in your language, such as 30 Dec.
pub fn write_date(moment: &SYSTEMTIME) -> String {
    let mut text = [0u16; 80];
    let length = unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(moment), w!("d MMM"), Some(&mut text), PCWSTR::null()) };
    String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize])
}

// ---- The clipboard ----

const TEXT: u32 = 13;
const PICTURE: u32 = 8;

/// The clipboard is shared, so another program can be busy with it for a moment.
fn with_clipboard<T>(owner: Option<HWND>, work: impl FnOnce() -> T) -> Option<T> {
    for _ in 0..10 {
        if unsafe { OpenClipboard(owner) }.is_ok() {
            let result = work();
            unsafe { _ = CloseClipboard() };
            return Some(result);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    None
}

/// Call this with the clipboard open and empty.
fn put(kind: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
        let place = GlobalLock(memory) as *mut u8;
        if place.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
        let _ = GlobalUnlock(memory);
        SetClipboardData(kind, Some(HANDLE(memory.0))).is_ok()
    }
}

pub fn copy(text: &str) -> bool {
    copy_for(None, text)
}

pub fn copy_for(owner: Option<HWND>, text: &str) -> bool {
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect();
    with_clipboard(owner, || unsafe { EmptyClipboard() }.is_ok() && put(TEXT, &bytes)).unwrap_or(false)
}

/// Copies a picture in two ways: as a PNG for programs that know see-through pictures, and the old way for all others.
pub fn copy_picture(owner: HWND, png: &[u8], pixels: &Pixels) -> bool {
    let plain = plain_picture(pixels);
    with_clipboard(Some(owner), || unsafe {
        if EmptyClipboard().is_err() {
            return false;
        }
        let has_png = put(RegisterClipboardFormatW(w!("PNG")), png);
        put(PICTURE, &plain) || has_png
    })
    .unwrap_or(false)
}

/// The oldest kind of picture Windows knows: a few numbers and then every row from the bottom up.
/// It can't be see-through, so that part turns white.
fn plain_picture(pixels: &Pixels) -> Vec<u8> {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    let row = (width * 3).next_multiple_of(4);
    let mut bytes = Vec::with_capacity(40 + row * height);
    for number in [40, pixels.width, pixels.height, 1 | 24 << 16, 0, (row * height) as u32, 0, 0, 0, 0] {
        bytes.extend_from_slice(&u32::to_le_bytes(number));
    }
    for line in pixels.bytes.chunks_exact(width * 4).rev() {
        for dot in line.as_chunks::<4>().0 {
            bytes.extend(dot[..3].iter().map(|c| c.saturating_add(255 - dot[3])));
        }
        bytes.resize(bytes.len().next_multiple_of(4), 0); // the 40 bytes in front are a multiple of 4 too
    }
    bytes
}

pub fn paste() -> String {
    let read = || unsafe {
        let Ok(data) = GetClipboardData(TEXT) else { return String::new() };
        let memory = HGLOBAL(data.0);
        let place = GlobalLock(memory) as *const u16;
        if place.is_null() {
            return String::new();
        }
        let most = GlobalSize(memory) / 2;
        let wide = std::slice::from_raw_parts(place, most);
        let text = String::from_utf16_lossy(&wide[..wide.iter().position(|&c| c == 0).unwrap_or(most)]);
        let _ = GlobalUnlock(memory);
        text
    };
    with_clipboard(None, read).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_picture_is_upside_down_and_turns_see_through_into_white() {
        // Red and see-through on top, blue and half black below
        let pixels = Pixels { width: 2, height: 2, bytes: vec![0, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 0, 128] };
        let bytes = plain_picture(&pixels);
        assert_eq!(bytes.len(), 40 + 2 * 8);
        assert_eq!(bytes[40..48], [255, 0, 0, 127, 127, 127, 0, 0]);
        assert_eq!(bytes[48..56], [0, 0, 255, 255, 255, 255, 0, 0]);
    }

    #[test]
    fn knows_the_time_of_a_file() {
        let moment = local_time(std::time::SystemTime::now());
        let now = now();
        assert_eq!((moment.wYear, moment.wMonth, moment.wDay), (now.wYear, now.wMonth, now.wDay));
    }
}
