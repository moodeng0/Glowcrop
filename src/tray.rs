//! The small icon near the clock, with its right-click menu.
//! Its window is never shown, but Windows sends it all the news that isn't for one window.

use crate::{
    app::{self, DONE, KEYS, REST, SOON, THUMB},
    hook::RECORDED,
    updates,
};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

const CLICKED: u32 = WM_APP + 9;
const OPEN: usize = 1;
const TAKE: usize = 2;
const FOLDER: usize = 3;
const EXIT: usize = 4;
const UPDATE: usize = 5;

thread_local! {
    /// Windows sends this when Explorer started again and the tray is empty.
    static NEW_TASKBAR: Cell<u32> = const { Cell::new(0) };
}

pub struct Tray {
    window: HWND,
    icon: HICON,
    /// The message that's shown now asks if you want an update.
    is_asking: Cell<bool>,
}

impl Tray {
    pub fn new() -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None)?.into();
            let class = w!("Glowcrop tray");
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(on_message),
                hInstance: module,
                lpszClassName: class,
                ..Default::default()
            });
            NEW_TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let window = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("Glowcrop"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
            let size = GetSystemMetrics(SM_CXSMICON);
            let icon = LoadImageW(Some(module), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).map(|i| HICON(i.0)).unwrap_or_default();
            use_dark_menus();
            let tray = Self { window, icon, is_asking: Cell::new(false) };
            tray.add();
            Ok(tray)
        }
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    fn about(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.window, uID: 1, hIcon: self.icon, ..Default::default() }
    }

    fn add(&self) {
        let mut icon = self.about();
        icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        icon.uCallbackMessage = CLICKED;
        fill(&mut icon.szTip, w!("Glowcrop"));
        unsafe { _ = Shell_NotifyIconW(NIM_ADD, &icon) };
    }

    pub fn remove(&self) {
        unsafe { _ = Shell_NotifyIconW(NIM_DELETE, &self.about()) };
    }

    pub fn say(&self, title: &str, words: &str) {
        let (title, words) = (HSTRING::from(title), HSTRING::from(words));
        self.tip(PCWSTR(title.as_ptr()), PCWSTR(words.as_ptr()));
    }

    /// The same, but clicking it starts the update.
    pub fn ask(&self, title: &str, words: &str) {
        self.say(title, words);
        self.is_asking.set(true);
    }

    pub fn tip(&self, title: PCWSTR, words: PCWSTR) {
        self.is_asking.set(false);
        let mut icon = self.about();
        icon.uFlags = NIF_INFO;
        fill(&mut icon.szInfoTitle, title);
        fill(&mut icon.szInfo, words);
        unsafe { _ = Shell_NotifyIconW(NIM_MODIFY, &icon) };
    }

    fn show_menu(&self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let app = app::current();
            if let Some(version) = app.as_ref().and_then(|app| app.updater.offer()) {
                let _ = AppendMenuW(menu, MF_STRING, UPDATE, &HSTRING::from(format!("Update to {version}")));
            }
            let _ = AppendMenuW(menu, MF_STRING, OPEN, w!("Open Glowcrop"));
            let _ = AppendMenuW(menu, MF_STRING, TAKE, w!("New screenshot"));
            let _ = AppendMenuW(menu, MF_STRING, FOLDER, w!("Open my screenshots"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, EXIT, w!("Exit"));
            let _ = SetMenuDefaultItem(menu, OPEN as u32, 0);
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let _ = SetForegroundWindow(self.window); // or the menu stays open when you click somewhere else
            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, at.x, at.y, None, self.window, None);
            let _ = DestroyMenu(menu);
            let Some(app) = app else { return };
            match picked.0 as usize {
                OPEN => app.open(),
                UPDATE => app.updater.get(true),
                TAKE => app.new_screenshot(),
                FOLDER => app.open_folder(),
                EXIT => app.quit(),
                _ => {}
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        unsafe { _ = DestroyWindow(self.window) };
    }
}

fn fill(room: &mut [u16], words: PCWSTR) {
    let words = unsafe { words.as_wide() };
    let length = words.len().min(room.len() - 1);
    room[..length].copy_from_slice(&words[..length]);
}

/// Menus follow the dark mode of Windows, like the ones on the taskbar. Without this they're always white.
fn use_dark_menus() {
    unsafe {
        let Ok(themes) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        const SET_APP_MODE: usize = 135;
        const FOLLOW_WINDOWS: i32 = 1;
        if let Some(set) = GetProcAddress(themes, PCSTR(SET_APP_MODE as _)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(FOLLOW_WINDOWS);
        }
    }
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(app) = app::current() {
        match message {
            CLICKED if l.0 as u32 == WM_LBUTTONUP => app.open(),
            CLICKED if l.0 as u32 == NIN_BALLOONUSERCLICK => {
                if app.tray().is_asking.take() {
                    app.updater.get(true);
                }
            }
            CLICKED if l.0 as u32 == WM_RBUTTONUP => app.tray().show_menu(),
            WM_HOTKEY => app.shortcut_pressed(w.0 as i32),
            WM_TIMER if w.0 == SOON => app.time_is_up(),
            WM_TIMER if w.0 == KEYS => app.listen_if_let_go(),
            WM_TIMER if w.0 == REST => app.rest(),
            RECORDED => app.main().press(w.0 as u16, l.0 as u8),
            DONE => app.hear_results(),
            THUMB => app.main().tell(THUMB, 0, 0),
            WM_TIMER if w.0 == updates::TIMER => app.updater.look(&app),
            updates::NEWS => app.updater.hear(&app),
            WM_ENDSESSION if w.0 != 0 => app.quit(), // Windows is shutting down
            _ if message == NEW_TASKBAR.get() => app.tray().add(),
            _ => {}
        }
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}
