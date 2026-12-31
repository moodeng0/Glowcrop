//! Puts Glowcrop on this PC, and takes it off again. The installer and the app are the same file:
//! a downloaded copy shows the installer, and the installed copy runs the app.

use crate::{
    settings::{Settings, set_starts_with_windows},
    system::{self, Folder, Value},
};
use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ACCESS_DENIED},
        System::{Com::*, Threading::*},
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::*,
};

/// Windows starts Glowcrop with this word when you click Uninstall.
pub const REMOVE: &str = "--uninstall";

// ---- Signals between copies of Glowcrop ----

/// Test copies have names of their own, so they never disturb the real one.
const fn signal(name: PCWSTR, for_tests: PCWSTR) -> PCWSTR {
    if cfg!(feature = "film") { for_tests } else { name }
}

/// The app exits when it hears this.
pub const CLOSE_SIGNAL: PCWSTR = signal(w!("Glowcrop.Close"), w!("GlowcropTest.Close"));
/// The app shows its window.
pub const OPEN_SIGNAL: PCWSTR = signal(w!("Glowcrop.Open"), w!("GlowcropTest.Open"));
/// Setup shows its window.
pub const SETUP_SIGNAL: PCWSTR = signal(w!("Glowcrop.Setup"), w!("GlowcropTest.Setup"));

/// Windows shows everything listed here under Settings > Apps.
fn apps_list() -> String {
    format!(r"{}\Uninstall\Glowcrop", system::WINDOWS)
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Your own user folder, so Glowcrop doesn't need administrator permission.
fn folder() -> PathBuf {
    system::folder(Folder::Local).join("Programs").join("Glowcrop")
}

fn app() -> PathBuf {
    folder().join("Glowcrop.exe")
}

fn shortcut_in(place: Folder) -> PathBuf {
    system::folder(place).join("Glowcrop.lnk")
}

fn this_file() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// True for a finished copy that isn't the installed one, such as a download.
/// While you're building Glowcrop, cargo has a file of its own next to it, and then it just runs as the app.
pub fn is_setup_copy() -> bool {
    !is_installed_copy() && !this_file().with_file_name(".cargo-lock").exists()
}

pub fn is_installed_copy() -> bool {
    // The same file can be written in more than one way, so let Windows look it up.
    matches!((this_file().canonicalize(), app().canonicalize()), (Ok(this), Ok(app)) if this == app)
}

pub fn size() -> u64 {
    this_file().metadata().map_or(0, |m| m.len())
}

pub fn is_installed() -> bool {
    app().exists()
}

pub fn installed_version() -> Option<String> {
    match system::read(&apps_list(), "DisplayVersion") {
        Some(Value::Text(version)) => Some(version),
        _ => None,
    }
}

pub fn has_desktop_shortcut() -> bool {
    shortcut_in(Folder::Desktop).exists()
}

fn explain(problem: io::Error) -> String {
    format!("That didn't work: {problem}")
}

// ---- Installing ----

/// Stops with a few words about what's wrong if it can't.
pub fn install(starts_with_windows: bool, on_desktop: bool) -> std::result::Result<(), String> {
    clear_leftovers();
    close_running_copy()?;
    copy_app().map_err(explain)?;
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    make_shortcut(&shortcut_in(Folder::StartMenu)).map_err(|e| explain(e.into()))?;
    if on_desktop {
        make_shortcut(&shortcut_in(Folder::Desktop)).map_err(|e| explain(e.into()))?;
    } else {
        let _ = fs::remove_file(shortcut_in(Folder::Desktop));
    }
    set_starts_with_windows(starts_with_windows, &app());
    add_to_apps_list();
    Ok(())
}

fn copy_app() -> io::Result<()> {
    fs::create_dir_all(folder())?;
    // Copy to a spare name first, so stopping halfway never leaves a broken app behind.
    let spare = app().with_extension("exe.new");
    // Reading and writing it ourselves leaves out the "this came from the internet" mark.
    let done = fs::read(this_file()).and_then(|bytes| fs::write(&spare, bytes)).and_then(|_| {
        replace(&app(), &spare)
    });
    if done.is_err() {
        let _ = fs::remove_file(&spare);
    }
    done
}

/// Puts the new copy where the old one is.
fn replace(app: &Path, new: &Path) -> io::Result<()> {
    // The old file stays locked for a moment after the app closes.
    for _ in 0..8 {
        if fs::rename(new, app).is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(250));
    }
    fs::metadata(new)?; // if something took the new one away, keep the old one
    // Windows never replaces a program that's still running, but it does let us move it out of the way.
    let old = move_away(app)?;
    fs::rename(new, app).inspect_err(|_| {
        let _ = fs::rename(&old, app);
    })
}

/// Where old copies go when they can't be deleted yet.
fn leftovers() -> PathBuf {
    system::folder(Folder::Local).join("Temp").join("Glowcrop")
}

fn move_away(app: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(leftovers())?;
    let old = (1..).map(|number| leftovers().join(format!("Old Glowcrop {number}.exe"))).find(|path| !path.exists()).unwrap_or_default();
    fs::rename(app, &old)?;
    Ok(old)
}

/// Deletes old copies that aren't running anymore.
pub fn clear_leftovers() {
    let _ = fs::remove_dir_all(leftovers());
}

fn make_shortcut(path: &Path) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(app().as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(folder().as_os_str()))?;
        link.SetDescription(w!("Take screenshots and draw on them"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_os_str()), true)
    }
}

fn add_to_apps_list() {
    let text = |words: String| Value::Text(words);
    let app = app();
    for (name, value) in [
        ("DisplayName", text("Glowcrop".into())),
        ("DisplayVersion", text(VERSION.into())),
        ("DisplayIcon", text(app.display().to_string())),
        ("Publisher", text("Glowcrop".into())),
        ("InstallLocation", text(folder().display().to_string())),
        ("UninstallString", text(format!("\"{}\" {REMOVE}", app.display()))),
        ("EstimatedSize", Value::Number((size() / 1024) as u32)), // in KB
        ("NoModify", Value::Number(1)),
        ("NoRepair", Value::Number(1)),
    ] {
        system::write(&apps_list(), name, value);
    }
}

/// Opens the installed app the way clicking its shortcut would, even if setup is running as administrator.
pub fn open_app() {
    let _ = Command::new("explorer.exe").raw_arg(format!("\"{}\"", app().display())).spawn();
}

// ---- Updating from inside the app ----

/// Passed to a new version when it takes the place of an old one.
pub const UPDATED: &str = "--updated";
/// Then it stays in the tray, because the old one was there too.
pub const HIDDEN: &str = "--hidden";

/// Where a new version waits before it takes the place of the old one.
pub fn new_app() -> PathBuf {
    app().with_extension("exe.new")
}

/// Puts the new version where this one is and starts it. Windows lets a program move while it's running, so this one
/// carries on until the new one closes it. If that doesn't happen, everything goes back to how it was, and this says
/// what went wrong.
pub fn switch_to_new(is_hidden: bool) -> String {
    const FAILED: &str = "Windows didn't let it put the new version in place. You still have the old one.";
    let app = app();
    let Ok(old) = move_away(&app) else { return FAILED.into() };
    let go_back = || {
        let _ = fs::remove_file(&app);
        let _ = fs::rename(&old, &app);
    };
    if fs::rename(new_app(), &app).is_err() {
        go_back();
        return FAILED.into();
    }
    let started = Command::new(&app).args([UPDATED, HIDDEN].into_iter().take(1 + is_hidden as usize)).spawn();
    if let Ok(mut new) = started {
        for _ in 0..120 {
            if !matches!(new.try_wait(), Ok(None)) {
                break; // it stopped by itself, so something is wrong with it
            }
            sleep(Duration::from_millis(250));
        }
        let _ = new.kill();
        let _ = new.wait();
    }
    go_back();
    "The new version didn't start, so you still have the old one.".into()
}

/// The first thing a new version does: close the old one and take its place in Windows' list of apps. False if the old
/// one is still there.
pub fn take_over() -> bool {
    let is_alone = close_running_copy().is_ok();
    if is_alone {
        add_to_apps_list();
    }
    is_alone
}

// ---- Removing ----

pub fn remove(also_settings: bool) -> std::result::Result<(), String> {
    clear_leftovers();
    close_running_copy()?;
    // This is the program that's running now. It can't delete itself, but it can move itself to the Temp folder,
    // which Windows cleans up.
    if app().exists() {
        move_away(&app()).map_err(explain)?;
    }
    let _ = fs::remove_dir(folder()); // stays if there's something of yours in it
    set_starts_with_windows(false, &app());
    let _ = fs::remove_file(shortcut_in(Folder::StartMenu));
    let _ = fs::remove_file(shortcut_in(Folder::Desktop));
    if also_settings {
        Settings::delete_all();
    }
    system::remove_all(&apps_list());
    Ok(())
}

// ---- Closing the copy that's running now ----

fn close_running_copy() -> std::result::Result<(), String> {
    /// True if a copy is listening for it, or nothing if we're not allowed to know.
    fn has(signal: PCWSTR, sends: bool) -> Option<bool> {
        unsafe {
            match OpenEventW(EVENT_MODIFY_STATE, false, signal) {
                Ok(event) => {
                    if sends {
                        let _ = SetEvent(event);
                    }
                    let _ = CloseHandle(event);
                    Some(true)
                }
                Err(problem) if problem.code() == ERROR_ACCESS_DENIED.to_hresult() => None, // it was started as administrator
                Err(_) => Some(false),
            }
        }
    }
    if has(CLOSE_SIGNAL, true).is_some() {
        for _ in 0..50 {
            if has(OPEN_SIGNAL, false) == Some(false) {
                return Ok(());
            }
            sleep(Duration::from_millis(200));
        }
    }
    Err("Glowcrop is still open. Right-click its icon near the clock, click Exit, then try again.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_copy_replaces_the_old_one_and_a_missing_one_changes_nothing() {
        let here = std::env::temp_dir().join(format!("glowcrop-replace-{}", std::process::id()));
        fs::create_dir_all(&here).unwrap();
        let (app, new) = (here.join("app"), here.join("new"));
        fs::write(&app, "old").unwrap();
        assert!(replace(&app, &new).is_err());
        assert_eq!(fs::read_to_string(&app).unwrap(), "old");
        fs::write(&new, "new").unwrap();
        replace(&app, &new).unwrap();
        assert_eq!(fs::read_to_string(&app).unwrap(), "new");
        fs::remove_dir_all(here).unwrap();
    }
}
