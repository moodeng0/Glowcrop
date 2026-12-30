//! Catches keys before Windows or another app gets them. This only runs while you're picking a new shortcut, or if
//! your shortcut is one that Windows won't share. Every key is compared with your shortcut and then forgotten.
//! Nothing is kept, and nothing is sent anywhere.

use crate::shortcut::{ALT, Shortcut, WINDOWS_KEY, held_now};
use std::{
    cell::RefCell,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst},
        mpsc::channel,
    },
    thread,
};
use windows::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// The keys for a new shortcut were pressed: which one, and what was held down with it.
pub const RECORDED: u32 = WM_APP + 4;

/// What to look for.
struct Job {
    /// The window that gets the messages
    inbox: isize,
    shortcuts: Vec<(Shortcut, i32)>,
    /// Someone is picking a new shortcut, so every key counts
    records: bool,
    /// The thread that's listening, or 0
    thread: u32,
}

impl Job {
    fn is_needed(&self) -> bool {
        self.records || !self.shortcuts.is_empty()
    }
}

static JOB: Mutex<Job> = Mutex::new(Job { inbox: 0, shortcuts: Vec::new(), records: false, thread: 0 });
/// How many keys were taken and aren't let go yet
static HOLDING: AtomicUsize = AtomicUsize::new(0);
/// When we last heard of one of those, in milliseconds
static LAST: AtomicU32 = AtomicU32::new(0);

fn job() -> MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Says what to look for from now on. With nothing to look for, it stops. False if Windows doesn't allow it.
pub fn watch(inbox: HWND, shortcuts: Vec<(Shortcut, i32)>, records: bool) -> bool {
    let mut job = job();
    (job.inbox, job.shortcuts, job.records) = (inbox.0 as isize, shortcuts, records);
    if job.thread != 0 {
        // If it's not needed anymore, it stops as soon as the keys it took are let go.
        unsafe { _ = PostThreadMessageW(job.thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        return true;
    }
    if !job.is_needed() {
        return true;
    }
    let (tell, answer) = channel();
    // It has a thread of its own, so typing never has to wait for Glowcrop.
    thread::spawn(move || unsafe {
        let hook = GetModuleHandleW(None).and_then(|module| SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0));
        let _ = tell.send(hook.as_ref().ok().map(|_| GetCurrentThreadId()));
        let Ok(hook) = hook else { return };
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let mut job = self::job();
            if !job.is_needed() && HOLDING.load(SeqCst) == 0 {
                job.thread = 0;
                break;
            }
        }
        let _ = UnhookWindowsHookEx(hook);
    });
    job.thread = answer.recv().ok().flatten().unwrap_or(0);
    job.thread != 0
}

/// True while a key that was taken is still down.
pub fn is_holding() -> bool {
    HOLDING.load(SeqCst) != 0 && unsafe { GetTickCount() }.wrapping_sub(LAST.load(SeqCst)) < LONGEST
}

/// A key that's held down repeats itself all the time. If it went quiet for this long, it was let go while we
/// couldn't hear it, such as when Windows asked for a password.
const LONGEST: u32 = 1500;

/// What happens with a key.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    /// Everyone else gets it, as usual
    Pass,
    /// The same, but the Start menu or a menu bar shouldn't open because of it
    PassQuietly,
    /// Nobody else gets it
    Take,
    /// Nobody else gets it, and it's a shortcut
    Press(i32),
    /// Nobody else gets it, and it's for the new shortcut
    Record,
}

/// The keys that were taken and aren't let go yet, and when we last heard of them
#[derive(Default)]
struct Taken(Vec<(u16, u32)>);

impl Taken {
    fn hear(&mut self, job: &Job, key: u16, is_down: bool, with: u8, time: u32, is_in_front: impl Fn() -> bool) -> Answer {
        self.0.retain(|&(_, last)| time.wrapping_sub(last) < LONGEST);
        if let Some(at) = self.0.iter().position(|&(taken, _)| taken == key) {
            if is_down {
                self.0[at].1 = time;
            } else {
                self.0.remove(at);
            }
            return Answer::Take;
        }
        if Shortcut::is_unfinished(key) {
            let opens_menus = [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_MENU].iter().any(|k| k.0 == key);
            return if !is_down && opens_menus && job.records && is_in_front() { Answer::PassQuietly } else { Answer::Pass };
        }
        if !is_down || !Shortcut::is_real(key) {
            return Answer::Pass;
        }
        let answer = if job.records {
            if !is_in_front() {
                return Answer::Pass;
            }
            Answer::Record
        } else {
            match job.shortcuts.iter().find(|(shortcut, _)| *shortcut == Shortcut { key, with }) {
                Some((_, number)) => Answer::Press(*number),
                None => return Answer::Pass,
            }
        };
        self.0.push((key, time));
        answer
    }
}

thread_local! {
    static TAKEN: RefCell<Taken> = RefCell::default();
}

/// Marks the keys we press ourselves.
const OURS: usize = 0x676C6F77;

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let about = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if about.dwExtraInfo != OURS && is_taken(about.vkCode as u16, !about.flags.contains(LLKHF_UP), about.time) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

fn is_taken(key: u16, is_down: bool, time: u32) -> bool {
    let with = held_now();
    let (answer, inbox) = TAKEN.with_borrow_mut(|taken| {
        let job = job();
        let answer = taken.hear(&job, key, is_down, with, time, is_in_front);
        if HOLDING.swap(taken.0.len(), SeqCst) != 0 && taken.0.is_empty() {
            unsafe { _ = PostThreadMessageW(job.thread, WM_NULL, WPARAM(0), LPARAM(0)) }; // maybe it can stop now
        }
        (answer, job.inbox)
    });
    if !matches!(answer, Answer::Pass | Answer::PassQuietly) {
        LAST.store(time, SeqCst);
    }
    let tell = |message: u32, w: usize, l: isize| unsafe { _ = PostMessageW(Some(HWND(inbox as _)), message, WPARAM(w), LPARAM(l)) };
    match answer {
        Answer::Pass => return false,
        Answer::PassQuietly => {
            press_nothing();
            return false;
        }
        Answer::Take => {}
        Answer::Press(number) => tell(WM_HOTKEY, number as usize, 0),
        Answer::Record => tell(RECORDED, key as usize, with as isize),
    }
    if matches!(answer, Answer::Press(_) | Answer::Record) && with & (ALT | WINDOWS_KEY) != 0 {
        press_nothing();
    }
    true
}

fn is_in_front() -> bool {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        process == GetCurrentProcessId()
    }
}

/// Presses a key that doesn't exist. Windows opens the Start menu when only the Windows key was pressed, and the Alt
/// key does the same with menu bars. Now there was another key.
fn press_nothing() {
    let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } };
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u16 = b'S' as u16;

    fn looking_for(shortcuts: &[Shortcut], records: bool) -> Job {
        Job { inbox: 0, shortcuts: shortcuts.iter().copied().zip(1..).collect(), records, thread: 0 }
    }

    #[test]
    fn takes_only_the_shortcut_and_only_once() {
        let (job, mut taken) = (looking_for(&[Shortcut::PRINT_SCREEN, Shortcut { key: S, with: ALT }], false), Taken::default());
        let mut hear = |key, is_down, with, time| taken.hear(&job, key, is_down, with, time, || false);
        assert_eq!(hear(S, true, 0, 0), Answer::Pass);
        assert_eq!(hear(S, false, 0, 50), Answer::Pass);
        assert_eq!(hear(VK_LMENU.0, true, 0, 100), Answer::Pass);
        assert_eq!(hear(S, true, ALT, 200), Answer::Press(2));
        assert_eq!(hear(S, true, ALT, 700), Answer::Take); // it repeats, but that's not a new one
        assert_eq!(hear(S, false, 0, 750), Answer::Take);
        assert_eq!(hear(S, false, 0, 760), Answer::Pass);
        assert_eq!(hear(VK_SNAPSHOT.0, true, 0, 800), Answer::Press(1));
        // It was let go while Windows asked for a password. The next time counts again.
        assert_eq!(hear(VK_SNAPSHOT.0, true, 0, 9000), Answer::Press(1));
    }

    #[test]
    fn records_every_key_but_only_in_our_own_window() {
        let (job, mut taken) = (looking_for(&[], true), Taken::default());
        assert_eq!(taken.hear(&job, S, true, WINDOWS_KEY, 0, || false), Answer::Pass);
        assert_eq!(taken.hear(&job, S, true, WINDOWS_KEY, 10, || true), Answer::Record);
        assert_eq!(taken.hear(&job, S, false, WINDOWS_KEY, 20, || true), Answer::Take);
        assert_eq!(taken.hear(&job, VK_LWIN.0, false, 0, 30, || true), Answer::PassQuietly);
        assert_eq!(taken.hear(&job, VK_ESCAPE.0, true, 0, 40, || true), Answer::Record);
        assert_eq!(taken.hear(&job, 0xE7, true, 0, 50, || true), Answer::Pass);
    }
}
