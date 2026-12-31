//! Looks on GitHub for a newer Glowcrop, and puts it in place if you want it. This only asks which version is the
//! newest. Nothing about you or your PC is sent. The other Glowware apps have the same file.

use crate::{app::App, setup, system};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    fs,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        Networking::WinHttp::*,
        Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

const NAME: &str = "Glowcrop";

/// The thread that looks or downloads has news.
pub const NEWS: u32 = WM_APP + 30;
/// The timer that says it's time to look
pub const TIMER: usize = 30;

const FIRST: u32 = 20_000; // after signing in, everything else goes first
const HOUR: u32 = 60 * 60 * 1000;

/// What to do when there's a new version
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Updates {
    #[default]
    Ask,
    Automatic,
    Off,
}

impl Updates {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Automatic, Self::Off];
    pub const NAMES: [&str; 3] = ["Ask me", "Automatic", "Off"];

    pub fn place(self) -> usize {
        self as usize
    }
}

/// A version that's newer than this one
#[derive(Clone, Debug, PartialEq)]
struct Update {
    version: String,
    size: usize,
    sha256: String,
}

enum News {
    Found(Update),
    /// It's downloaded and checked. True if you asked for it yourself.
    Ready(bool),
    Failed(String),
}

type Result<T> = std::result::Result<T, String>;

pub struct Updater {
    window: HWND,
    sender: Sender<News>,
    news: Receiver<News>,
    found: RefCell<Option<Update>>,
    is_working: Cell<bool>,
}

impl Updater {
    /// `window` gets the timer and the news.
    pub fn start(window: HWND) -> Self {
        let (sender, news) = channel();
        if setup::is_installed_copy() {
            unsafe { SetTimer(Some(window), TIMER, if test_folder().is_some() { 500 } else { FIRST }, None) };
        }
        Self { window, sender, news, found: RefCell::default(), is_working: Cell::new(false) }
    }

    /// The new version, if there is one.
    pub fn offer(&self) -> Option<String> {
        self.found.borrow().as_ref().map(|update| update.version.clone())
    }

    fn work(&self, job: impl FnOnce() -> Option<News> + Send + 'static) {
        let (sender, window) = (self.sender.clone(), self.window.0 as isize);
        thread::spawn(move || {
            if let Some(news) = job() {
                let _ = sender.send(news);
                unsafe { _ = PostMessageW(Some(HWND(window as _)), NEWS, WPARAM(0), LPARAM(0)) };
            }
        });
    }

    /// It's time to look.
    pub fn look(&self, app: &App) {
        unsafe { SetTimer(Some(self.window), TIMER, HOUR, None) };
        if app.settings().borrow().updates != Updates::Off && !is_busy() && !self.is_working.get() {
            // Without internet there's simply no news.
            self.work(|| newer(&latest().ok()?, setup::VERSION).map(News::Found));
        }
    }

    pub fn hear(&self, app: &App) {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Found(update) => {
                    let version = update.version.clone();
                    *self.found.borrow_mut() = Some(update);
                    let how = app.settings().borrow().updates;
                    if how == Updates::Automatic && !app.is_in_use() {
                        self.get(false);
                    } else if how == Updates::Ask && app.settings().borrow().told_about != version {
                        // Once for each version. After that it's only in the menu.
                        app.settings().borrow_mut().told_about = version.clone();
                        app.settings().borrow().save();
                        app.tray().ask(&format!("{NAME} {version} is out"), "Click here to update. It takes a few seconds. In the settings you can make this automatic.");
                    }
                }
                News::Ready(is_asked) => {
                    if app.is_in_use() && !is_asked {
                        self.is_working.set(false); // it tries again in an hour
                        continue;
                    }
                    let is_hidden = !app.is_open();
                    // If it works, the new version closes this one, so this only comes back with bad news.
                    self.work(move || Some(News::Failed(setup::switch_to_new(is_hidden))));
                }
                News::Failed(why) => {
                    self.is_working.set(false);
                    app.tray().say(&format!("{NAME} couldn't update"), &why);
                }
            }
        }
    }

    /// Downloads the new version, and then puts it in place.
    pub fn get(&self, is_asked: bool) {
        let Some(update) = self.found.borrow().clone() else { return };
        if !self.is_working.replace(true) {
            self.work(move || Some(download(&update).map_or_else(News::Failed, |_| News::Ready(is_asked))));
        }
    }
}

/// True while a game or a video fills the screen, during a presentation, and while the PC is locked.
fn is_busy() -> bool {
    let state = unsafe { SHQueryUserNotificationState() };
    test_folder().is_none() && state.is_ok_and(|state| state != QUNS_ACCEPTS_NOTIFICATIONS && state != QUNS_APP)
}

/// Test copies read files from here instead of going online.
fn test_folder() -> Option<std::path::PathBuf> {
    if cfg!(feature = "film") { Some(system::folder(system::Folder::Local).join("Update")) } else { None }
}

fn latest() -> Result<Vec<u8>> {
    match test_folder() {
        Some(folder) => fs::read(folder.join("latest.json")).map_err(|e| e.to_string()),
        None => read("api.github.com", &format!("/repos/moodeng0/{NAME}/releases/latest"), 1_000_000),
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    /// The file's fingerprint, worked out by GitHub when it was uploaded
    digest: Option<String>,
}

/// Only says yes to a version that's newer, finished and complete.
fn newer(answer: &[u8], now: &str) -> Option<Update> {
    let release: Release = serde_json::from_slice(answer).ok()?;
    if release.draft || release.prerelease || numbers(&release.tag_name)? <= numbers(now)? {
        return None;
    }
    let setup = release.assets.into_iter().find(|asset| asset.name == format!("{NAME}Setup.exe"))?;
    let sha256 = setup.digest?.strip_prefix("sha256:")?.to_lowercase();
    let is_whole = sha256.len() == 64 && (1..100_000_000).contains(&setup.size);
    is_whole.then_some(Update { version: release.tag_name, size: setup.size, sha256 })
}

/// "0.10.2" becomes [0, 10, 2]. Anything that isn't three plain numbers is turned down.
fn numbers(version: &str) -> Option<[u32; 3]> {
    if !version.bytes().all(|letter| letter.is_ascii_digit() || letter == b'.') {
        return None;
    }
    version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()?.try_into().ok()
}

fn download(update: &Update) -> Result<()> {
    let bytes = match test_folder() {
        Some(folder) => fs::read(folder.join("new.exe")).map_err(|e| e.to_string())?,
        None => read("github.com", &format!("/moodeng0/{NAME}/releases/download/{}/{NAME}Setup.exe", update.version), update.size)
            .map_err(|why| format!("The download didn't work: {why}. Check your internet connection."))?,
    };
    if bytes.len() != update.size || sha256(&bytes) != update.sha256 {
        return Err("The download was damaged. Try again later.".into());
    }
    fs::write(setup::new_app(), bytes).map_err(|_| "Windows didn't let it save the new version.".into())
}

fn sha256(bytes: &[u8]) -> String {
    let mut hash = [0; 32];
    if unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }.is_err() {
        return String::new(); // never matches
    }
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Closes a web connection by itself when we're done with it.
struct Web(*mut core::ffi::c_void);

impl Web {
    fn new(handle: *mut core::ffi::c_void) -> Result<Self> {
        if handle.is_null() { Err(reason(Error::from_thread())) } else { Ok(Self(handle)) }
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        unsafe { _ = WinHttpCloseHandle(self.0) };
    }
}

/// Windows has no words for these, only numbers.
fn reason(problem: Error) -> String {
    match problem.code().0 as u32 & 0xFFFF {
        12002 => "no answer".into(),
        12007 => "couldn't find the website".into(),
        12029 | 12030 => "couldn't connect".into(),
        12175 => "couldn't make a secure connection".into(),
        code => format!("problem {code}"),
    }
}

/// Gets a page or a file, but never more than `most` bytes. Always over a secure connection, and Windows checks that
/// it's the real website.
fn read(host: &str, path: &str, most: usize) -> Result<Vec<u8>> {
    unsafe {
        let none = PCWSTR::null();
        let session = Web::new(WinHttpOpen(&HSTRING::from(NAME), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0))?;
        WinHttpSetTimeouts(session.0, 30_000, 30_000, 30_000, 30_000).map_err(reason)?;
        let connection = Web::new(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Web::new(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(path), none, none, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(reason)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(reason)?;
        let (mut status, mut length) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, none, Some((&raw mut status).cast()), &mut length, std::ptr::null_mut()).map_err(reason)?;
        if status != 200 {
            return Err(format!("the website said {status}"));
        }
        let (mut all, mut piece) = (Vec::new(), vec![0u8; 64 * 1024]);
        loop {
            let mut count = 0;
            WinHttpReadData(request.0, piece.as_mut_ptr().cast(), piece.len() as u32, &mut count).map_err(reason)?;
            if count == 0 {
                return Ok(all);
            }
            all.extend_from_slice(&piece[..count as usize]);
            if all.len() > most {
                return Err("it was too long".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "71909d4dc7ba218fb50b700b23cf5cf825a095a623b57a52cdf6670dc9387df8";

    fn answer(tag: &str, more: &str, digest: &str) -> Vec<u8> {
        format!(r#"{{ "tag_name": "{tag}", {more} "assets": [ {{ "name": "{NAME}Setup.exe", "size": 1498624, "digest": {digest} }} ] }}"#).into()
    }

    #[test]
    fn only_a_newer_finished_version_counts() {
        let digest = format!(r#""sha256:{HASH}""#);
        let found = |tag, more| newer(&answer(tag, more, &digest), "0.9.0").map(|update| update.version);
        assert_eq!(found("0.10.0", "").as_deref(), Some("0.10.0"));
        for tag in ["0.9.0", "0.8.9", "v0.9.1", "0.9.1-test", "0.9.1/../../someone/else", ""] {
            assert_eq!(found(tag, ""), None, "{tag}");
        }
        assert_eq!(found("0.9.1", r#""draft": true,"#), None);
        assert_eq!(found("0.9.1", r#""prerelease": true,"#), None);
        for no_digest in ["null", r#""sha256:abc""#] {
            assert_eq!(newer(&answer("0.9.1", "", no_digest), "0.9.0"), None, "{no_digest}");
        }
        assert_eq!(newer(b"<html>", "0.9.0"), None);
    }

    #[test]
    fn fingerprints_match_the_known_answer() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    // Uses the internet, so it only runs when asked: cargo test -- --ignored
    #[test]
    #[ignore]
    fn the_latest_release_can_be_downloaded() {
        let answer = read("api.github.com", &format!("/repos/moodeng0/{NAME}/releases/latest"), 1_000_000).unwrap();
        let update = newer(&answer, "0.0.1").expect("a release with a fingerprint");
        let file = read("github.com", &format!("/moodeng0/{NAME}/releases/download/{}/{NAME}Setup.exe", update.version), update.size).unwrap();
        assert_eq!((file.len(), sha256(&file)), (update.size, update.sha256));
    }
}
