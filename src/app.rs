//! Starts everything up, takes the screenshots, and shuts it all down again.

use crate::{
    capture::{files, screen::Shot, thumbs::Thumbs, words},
    hook,
    settings::{STARTED_BY_WINDOWS, Settings, to_hex},
    setup,
    shortcut::Shortcut,
    system,
    tray::Tray,
    updates::Updater,
    ui::{
        paint::{Gpu, Pixels},
        window::{Kind, Place, Window},
    },
    views::{
        main_view::MainView,
        message_view::{Message, MessageView},
        options_view::OptionsView,
        overlay_view::{Job, OverlayView, Saves},
        setup_view::SetupView,
    },
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{Receiver, Sender, channel},
    thread::JoinHandle,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::*},
        UI::WindowsAndMessaging::*,
    },
    core::*,
};

/// Something a view wants from the window or from the app. It happens after drawing is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    Minimize,
    Maximize,
    Close,
    /// Close to the tray
    Hide,
    /// Show the settings
    OpenOptions,
    /// The glass changed
    Refresh,
    Quit,
    /// A window is gone
    Closed(isize),
    /// Take a screenshot, after waiting if that's what you want
    New,
    /// The countdown is over
    Now,
    /// Or you don't want it anymore
    Cancel,
    /// A screenshot is ready to be copied or saved
    Finish,
    PickFolder,
    /// The next keys are for a new shortcut, so they shouldn't take a screenshot
    RecordKeys(bool),
    /// Show the screenshot that the message is about
    View,
}

/// A picture for the main window is ready.
pub const THUMB: u32 = WM_APP + 1;
/// A screenshot was copied or saved.
pub const DONE: u32 = WM_APP + 2;
/// There may be a new screenshot in the folder.
pub const REFRESH: u32 = WM_APP + 3;

pub type Shared<T> = Rc<RefCell<T>>;

/// For both shortcuts: true if there's no way to get those keys.
pub type Failed = Cell<[bool; 2]>;

const TAKE: i32 = 1;
const TAKE_WHOLE_SCREEN: i32 = 2;
/// The timer that gives a window time to disappear
pub const SOON: usize = 1;
/// The timer that waits until you let go of the keys
pub const KEYS: usize = 2;
/// The timer that starts when a window closes
pub const REST: usize = 3;

/// What came out of a screenshot, after the slow work on another thread.
struct Done {
    copies: Copies,
    file: Option<PathBuf>,
    problem: Option<String>,
    picture: Pixels,
}

enum Copies {
    Nothing,
    Picture { png: Vec<u8> },
    Words(String),
}

pub struct App {
    settings: Shared<Settings>,
    failed: Rc<Failed>,
    main: Rc<Window>,
    options: RefCell<Option<Rc<Window>>>,
    overlay: RefCell<Option<Rc<Window>>>,
    message: RefCell<Option<Rc<Window>>>,
    outbox: Shared<Option<Job>>,
    tray: Tray,
    pub updater: Updater,
    sender: Sender<Done>,
    results: Receiver<Done>,
    workers: RefCell<Vec<JoinHandle<()>>>,
    /// The window that was in front before the screenshot
    before: Cell<isize>,
    /// The main window was open, and comes back afterwards
    returns: Cell<bool>,
    is_quitting: Cell<bool>,
    /// A new shortcut is being picked
    is_recording: Cell<bool>,
    /// How many times the timer looked if the keys are let go, or nothing if it isn't waiting for that
    looks: Cell<Option<u32>>,
    /// What the last message is about, and what the main window should show next
    last_file: RefCell<Option<PathBuf>>,
    to_view: Shared<Option<PathBuf>>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

pub fn current() -> Option<Rc<App>> {
    APP.with(|app| app.borrow().clone())
}

pub fn run(words: &[String]) {
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let is_removing = words.iter().any(|word| word == setup::REMOVE);
    if is_removing || setup::is_setup_copy() {
        run_setup(is_removing);
    } else {
        run_app(words);
    }
    Gpu::forget();
}

fn run_setup(is_removing: bool) {
    let Some(open) = Signal::listen(setup::SETUP_SIGNAL) else { return };
    let title = if is_removing { w!("Remove Glowcrop") } else { w!("Glowcrop Setup") };
    let kind = Kind::normal(title, 800.0, 480.0);
    let Ok(window) = Window::open(kind, Box::new(SetupView::new(is_removing))) else { return complain() };
    window.show();
    wait_for_messages(&[(&open, &|| window.show())]);
}

fn run_app(words: &[String]) {
    let has = |word: &str| words.iter().any(|w| w == word);
    if has(setup::UPDATED) && !setup::take_over() {
        return; // the old one is still there, and carries on
    }
    let Some(open) = Signal::listen(setup::OPEN_SIGNAL) else { return };
    let Some(close) = Signal::listen(setup::CLOSE_SIGNAL) else { return };
    setup::clear_leftovers();
    let settings = Rc::new(RefCell::new(Settings::load()));
    let Ok(tray) = Tray::new() else { return complain() };
    let inbox = tray.window().0 as isize;
    let thumbs = Thumbs::start(move || unsafe { _ = PostMessageW(Some(HWND(inbox as _)), THUMB, WPARAM(0), LPARAM(0)) });
    let failed = Rc::new(Failed::default());
    let kind = Kind { least: Some((900.0, 520.0)), ..Kind::normal(w!("Glowcrop"), 1000.0, 740.0) };
    let to_view = Shared::default();
    let view = MainView::new(settings.clone(), failed.clone(), thumbs, to_view.clone());
    let Ok(main) = Window::open(kind, Box::new(view)) else { return complain() };

    let starts_hidden = has(setup::HIDDEN) || has(STARTED_BY_WINDOWS) && settings.borrow().start_hidden;
    let (sender, results) = channel();
    let app = Rc::new(App {
        settings,
        failed,
        main,
        options: RefCell::default(),
        overlay: RefCell::default(),
        message: RefCell::default(),
        outbox: Rc::default(),
        updater: Updater::start(tray.window()),
        tray,
        sender,
        results,
        workers: RefCell::default(),
        before: Cell::new(0),
        returns: Cell::new(false),
        is_quitting: Cell::new(false),
        is_recording: Cell::new(false),
        looks: Cell::new(None),
        last_file: RefCell::default(),
        to_view,
    });
    APP.with(|current| *current.borrow_mut() = Some(app.clone()));
    app.listen();
    if !starts_hidden {
        app.open();
    }
    if has(setup::UPDATED) {
        app.tray.say(concat!("Glowcrop is now ", env!("CARGO_PKG_VERSION")), "Your settings are the same as before.");
    }
    wait_for_messages(&[(&close, &|| app.quit()), (&open, &|| app.open())]);
    APP.with(|current| current.borrow_mut().take());
}

/// The next window opens a lot faster if everything for drawing is still there, so it stays for a moment.
pub fn rest_soon() {
    if let Some(app) = current() {
        unsafe { SetTimer(Some(app.tray.window()), REST, 20_000, None) };
    }
}

fn complain() {
    let words = w!("Glowcrop couldn't open its window. Restarting your PC usually helps.");
    unsafe { MessageBoxW(None, words, w!("Glowcrop"), MB_ICONERROR) };
}

impl App {
    pub fn open(&self) {
        if !self.is_quitting.get() && self.overlay.borrow().is_none() {
            self.main.show();
        }
    }

    pub fn settings(&self) -> &Shared<Settings> {
        &self.settings
    }

    pub fn is_open(&self) -> bool {
        self.main.is_visible()
    }

    /// An automatic update waits until you're done.
    pub fn is_in_use(&self) -> bool {
        self.is_open() || self.overlay.borrow().is_some() || self.returns.get() || self.is_recording.get()
    }

    pub fn tray(&self) -> &Tray {
        &self.tray
    }

    pub fn main(&self) -> &Window {
        &self.main
    }

    pub fn open_folder(&self) {
        let folder = self.settings.borrow().folder();
        let _ = std::fs::create_dir_all(&folder);
        system::open(&folder);
    }

    pub fn quit(&self) {
        if self.is_quitting.replace(true) {
            return;
        }
        self.listen(); // or rather, stop listening
        for window in [self.overlay.take(), self.message.take(), self.options.take()].into_iter().flatten() {
            window.hide();
        }
        self.main.hide();
        // A screenshot that's still being saved gets finished first.
        for worker in self.workers.take() {
            let _ = worker.join();
        }
        while let Ok(done) = self.results.try_recv() {
            self.put_on_clipboard(&done);
        }
        self.tray.remove();
        unsafe { PostQuitMessage(0) };
    }

    fn open_options(&self) {
        if self.options.borrow().is_some() {
            return;
        }
        let kind = Kind { owner: Some(self.main.handle()), ..Kind::normal(w!("Glowcrop settings"), 460.0, OptionsView::HEIGHT) };
        if let Ok(window) = Window::open(kind, Box::new(OptionsView::new(self.settings.clone()))) {
            window.show();
            *self.options.borrow_mut() = Some(window);
        }
    }

    fn hide(&self) {
        self.main.hide();
        let mut settings = self.settings.borrow_mut();
        if !std::mem::replace(&mut settings.has_shown_tray_tip, true) {
            settings.save();
            self.tray.tip(w!("Glowcrop is still running"), w!("It waits for your shortcut. Right-click this icon to exit."));
        }
    }

    /// No window was opened for a while, so give the memory back.
    pub fn rest(&self) {
        unsafe { _ = KillTimer(Some(self.tray.window()), REST) };
        if Gpu::is_idle() {
            Gpu::forget();
            system::give_back_memory();
        }
    }

    // ---- Shortcuts ----

    /// Listens for the shortcuts that make sense right now.
    fn listen(&self) {
        let window = self.tray.window();
        let shortcuts = {
            let settings = self.settings.borrow();
            [(settings.shortcut, TAKE), (settings.whole_screen_shortcut, TAKE_WHOLE_SCREEN)]
        };
        let (is_recording, is_drawing) = (self.is_recording.get(), self.overlay.borrow().is_some());
        let mut failed = Vec::new();
        for (shortcut, number) in shortcuts {
            Shortcut::stop(window, number);
            // While you're drawing, you need your keys for that. Print Screen would only get in the way.
            let is_wanted = !shortcut.is_none() && !self.is_quitting.get() && !is_recording && (!is_drawing || shortcut.is_print_screen());
            if is_wanted && !shortcut.listen(window, number) {
                failed.push((shortcut, number)); // so take them the hard way
            }
        }
        let works = hook::watch(window, failed.clone(), is_recording);
        self.failed.set([TAKE, TAKE_WHOLE_SCREEN].map(|number| !works && failed.iter().any(|(_, failed)| *failed == number)));
        self.main.redraw();
    }

    /// The same, but only after you let go of the keys. Or holding them a little too long would count twice:
    /// Windows can leave out the repeats, but it lets some of them through.
    fn listen_soon(&self) {
        self.looks.set(Some(0));
        unsafe { SetTimer(Some(self.tray.window()), KEYS, 30, None) };
    }

    pub fn listen_if_let_go(&self) {
        const MOST: u32 = 330; // 10 seconds
        let looks = self.looks.get().unwrap_or(0);
        self.looks.set(Some(looks + 1));
        let is_held = {
            let settings = self.settings.borrow();
            hook::is_holding() || settings.shortcut.is_down() || settings.whole_screen_shortcut.is_down()
        };
        if !is_held || looks >= MOST {
            unsafe { _ = KillTimer(Some(self.tray.window()), KEYS) };
            self.looks.set(None);
            self.listen();
        }
    }

    fn record_keys(&self, is_on: bool) {
        self.is_recording.set(is_on);
        if is_on {
            return self.listen();
        }
        hook::watch(self.tray.window(), Vec::new(), false);
        self.listen_soon();
    }

    pub fn shortcut_pressed(&self, which: i32) {
        // Not while there's one already, or while the keys are still down from the last time
        if self.overlay.borrow().is_none() && !self.is_quitting.get() && !self.is_recording.get() && !self.returns.get() && self.looks.get().is_none() {
            self.listen_soon();
            self.take(which == TAKE_WHOLE_SCREEN);
        }
    }

    // ---- Taking a screenshot ----

    /// From the main window or the tray menu.
    pub fn new_screenshot(&self) {
        if self.overlay.borrow().is_some() || self.returns.get() {
            return;
        }
        self.returns.set(self.main.is_visible());
        self.main.vanish();
        let delay = self.settings.borrow().delay;
        if delay == 0 {
            return self.soon();
        }
        self.show_message(MessageView::countdown(self.settings.clone(), delay));
    }

    /// Gives a window that's closing enough time to be gone from the screen.
    fn soon(&self) {
        unsafe { SetTimer(Some(self.tray.window()), SOON, 150, None) };
    }

    pub fn time_is_up(&self) {
        unsafe { _ = KillTimer(Some(self.tray.window()), SOON) };
        self.take(false);
    }

    fn take(&self, is_whole_screen: bool) {
        self.close_message();
        if !is_whole_screen {
            Gpu::prepare(); // while Windows copies the screen
        }
        let Ok(shot) = Shot::take(self.settings.borrow().shows_pointer) else {
            self.come_back();
            return self.tell("That didn't work", "Windows didn't give a picture of the screen.", false, None, None);
        };
        if is_whole_screen {
            let pixels = shot.cut(shot.monitors[shot.current].area);
            return self.work(Job::Picture { pixels, copies: true, saves: Saves::InFolder });
        }
        self.before.set(unsafe { GetForegroundWindow() }.0 as isize);
        let area = (shot.start.0, shot.start.1, shot.pixels.width as i32, shot.pixels.height as i32);
        let place = Place::Cover { area, scale: shot.monitors[shot.current].scale };
        let kind = Kind { place, ..Kind::normal(w!("Glowcrop screenshot"), 0.0, 0.0) };
        self.outbox.borrow_mut().take();
        match Window::open(kind, Box::new(OverlayView::new(self.settings.clone(), Rc::new(shot), self.outbox.clone()))) {
            Ok(window) => {
                *self.overlay.borrow_mut() = Some(window.clone());
                window.show();
                self.listen_soon(); // from now on, you need your keys for drawing
            }
            Err(_) => self.come_back(),
        }
    }

    /// The overlay is gone. Shows what was there before.
    fn come_back(&self) {
        if self.returns.replace(false) {
            self.main.show();
        } else if let before @ 1.. = self.before.take() as usize {
            unsafe { _ = SetForegroundWindow(HWND(before as _)) };
        }
    }

    fn finish(&self) {
        let Some(mut job) = self.outbox.borrow_mut().take() else { return };
        let Some(overlay) = self.overlay.borrow().clone() else { return };
        if let Job::Picture { saves: saves @ Saves::Ask, .. } = &mut job {
            let (folder, is_jpg) = {
                let settings = self.settings.borrow();
                (settings.folder(), settings.is_jpg)
            };
            // If you click Cancel, you're still where you were.
            let Some(path) = system::ask_where(overlay.handle(), &files::name_for(&system::now()), &folder, is_jpg) else { return };
            *saves = Saves::As(path);
        }
        overlay.close();
        self.work(job);
    }

    /// Making a file takes a moment, so another thread does it.
    fn work(&self, job: Job) {
        let (folder, is_jpg, saves_copies) = {
            let settings = self.settings.borrow();
            (settings.folder(), settings.is_jpg, settings.saves_copies)
        };
        if let Job::Color(color) = job {
            let code = to_hex(color);
            system::copy_for(Some(self.tray.window()), &code);
            let picture = Pixels { width: 1, height: 1, bytes: vec![color.b, color.g, color.r, 255] };
            return self.tell("Color copied", &code, true, Some(Pixels { width: 200, height: 140, bytes: picture.bytes.repeat(200 * 140) }), None);
        }
        let (sender, inbox) = (self.sender.clone(), self.tray.window().0 as isize);
        let worker = std::thread::spawn(move || {
            unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
            let done = match job {
                Job::Words(pixels) => {
                    let (copies, problem) = match words::read(&pixels) {
                        Ok(words) => (Copies::Words(words), None),
                        Err(problem) => (Copies::Nothing, Some(problem)),
                    };
                    Done { copies, file: None, problem, picture: pixels }
                }
                Job::Picture { pixels, copies, saves } => finish_picture(pixels, copies, saves, &folder, is_jpg, saves_copies),
                Job::Color(_) => return,
            };
            let _ = sender.send(done);
            unsafe { _ = PostMessageW(Some(HWND(inbox as _)), DONE, WPARAM(0), LPARAM(0)) };
        });
        let mut workers = self.workers.borrow_mut();
        workers.retain(|w| !w.is_finished());
        workers.push(worker);
    }

    fn put_on_clipboard(&self, done: &Done) -> bool {
        let owner = self.tray.window();
        match &done.copies {
            Copies::Nothing => true,
            Copies::Picture { png } => system::copy_picture(owner, png, &done.picture),
            Copies::Words(words) => system::copy_for(Some(owner), words),
        }
    }

    pub fn hear_results(&self) {
        while let Ok(mut done) = self.results.try_recv() {
            if !self.put_on_clipboard(&done) {
                done.problem = Some("Another app is busy with the clipboard.".into());
            }
            self.main.tell(REFRESH, 0, 0);
            let name = |path: &PathBuf| path.file_name().unwrap_or_default().to_string_lossy().to_string();
            let folder = |path: &PathBuf| path.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy().to_string();
            let (title, words) = match (&done.problem, &done.copies, &done.file) {
                (Some(problem), Copies::Picture { .. }, None) => ("Copied, but not saved", problem.clone()),
                (Some(problem), ..) => ("That didn't work", problem.clone()),
                (_, Copies::Words(words), _) => ("Text copied", words.split_whitespace().collect::<Vec<_>>().join(" ")),
                (_, Copies::Picture { .. }, Some(file)) => ("Copied", format!("Also saved in {}", folder(file))),
                (_, Copies::Picture { .. }, None) => ("Copied", format!("{} × {}", done.picture.width, done.picture.height)),
                (_, Copies::Nothing, Some(file)) => ("Saved", name(file)),
                (_, Copies::Nothing, None) => continue,
            };
            if self.settings.borrow().shows_message || done.problem.is_some() {
                self.tell(title, &words, done.problem.is_none(), Some(done.picture), done.file);
            }
        }
    }

    // ---- Messages near the clock ----

    fn tell(&self, title: &str, words: &str, is_good: bool, picture: Option<Pixels>, file: Option<PathBuf>) {
        let message = Message { title: title.into(), words: words.into(), is_good, picture: picture.map(small), can_be_viewed: file.is_some() };
        *self.last_file.borrow_mut() = file;
        self.show_message(MessageView::new(self.settings.clone(), message));
    }

    fn show_message(&self, view: MessageView) {
        self.close_message();
        let kind = Kind { place: Place::Corner, ..Kind::normal(w!("Glowcrop message"), MessageView::WIDTH, MessageView::HEIGHT) };
        if let Ok(window) = Window::open(kind, Box::new(view)) {
            *self.message.borrow_mut() = Some(window.clone());
            window.show();
        }
    }

    fn close_message(&self) {
        // Taken out first, because closing it brings us back here.
        let message = self.message.take();
        if let Some(message) = message {
            message.close();
        }
    }
}

fn finish_picture(pixels: Pixels, copies: bool, saves: Saves, folder: &std::path::Path, is_jpg: bool, saves_copies: bool) -> Done {
    let mut problem = None;
    let mut note = |what: String| problem = Some(what);
    let png = if copies { files::encode(&pixels, false).map_err(|e| note(e.message())).ok() } else { None };
    let to_save = |is_jpg: bool| match &png {
        Some(png) if !is_jpg => Ok(png.clone()),
        _ => files::encode(&pixels, is_jpg).map_err(|e| e.message()),
    };
    let saved = match saves {
        Saves::IfWanted if !saves_copies => None,
        Saves::Ask => None,
        Saves::IfWanted | Saves::InFolder => Some(to_save(is_jpg).and_then(|file| files::save_new(folder, &files::name_for(&system::now()), is_jpg, &file).map_err(|e| e.to_string()))),
        // Windows asked already if it's fine to replace a file.
        Saves::As(path) => Some(to_save(files::is_jpg(&path)).and_then(|file| std::fs::write(&path, file).map_err(|e| e.to_string())).map(|_| path)),
    };
    let file = match saved {
        Some(Ok(path)) => Some(path),
        Some(Err(what)) => {
            problem = Some(what);
            None
        }
        None => None,
    };
    let copies = png.map_or(Copies::Nothing, |png| Copies::Picture { png });
    Done { copies, file, problem, picture: pixels }
}

/// A picture that's just big enough for a message.
fn small(pixels: Pixels) -> Pixels {
    let times = (pixels.width / 280).min(pixels.height / 180).max(1);
    if times == 1 {
        return pixels;
    }
    let (w, h) = (pixels.width / times, pixels.height / times);
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..times {
                for dx in 0..times {
                    let at = (((y * times + dy) * pixels.width + x * times + dx) * 4) as usize;
                    (0..4).for_each(|i| sum[i] += pixels.bytes[at + i] as u32);
                }
            }
            bytes.extend(sum.map(|s| (s / (times * times)) as u8));
        }
    }
    Pixels { width: w, height: h, bytes }
}

pub fn grant(wish: Wish) {
    let Some(app) = current() else {
        // Only setup runs without the app.
        if matches!(wish, Wish::Closed(_)) {
            unsafe { PostQuitMessage(0) };
        }
        return;
    };
    match wish {
        Wish::Hide => app.hide(),
        Wish::OpenOptions => app.open_options(),
        Wish::Quit => app.quit(),
        Wish::Refresh => {
            let options = app.options.borrow().clone();
            for window in [Some(app.main.clone()), options].into_iter().flatten() {
                window.refresh_glass();
                window.redraw();
            }
        }
        Wish::New => app.new_screenshot(),
        Wish::Now => {
            app.close_message();
            app.soon();
        }
        Wish::Cancel => {
            app.close_message();
            app.come_back();
        }
        Wish::Finish => app.finish(),
        Wish::PickFolder => {
            let folder = app.settings.borrow().folder();
            if let Some(folder) = system::ask_folder(app.main.handle(), &folder) {
                let mut settings = app.settings.borrow_mut();
                settings.set_folder(folder);
                settings.save();
                drop(settings);
                app.main.tell(REFRESH, 0, 0);
            }
        }
        Wish::RecordKeys(is_on) => app.record_keys(is_on),
        Wish::View => {
            let file = app.last_file.borrow().clone();
            if let Some(file) = file {
                *app.to_view.borrow_mut() = Some(file);
                app.open();
            }
        }
        Wish::Closed(which) => {
            let is_it = |window: &RefCell<Option<Rc<Window>>>| window.borrow().as_ref().is_some_and(|w| w.handle().0 as isize == which);
            if is_it(&app.options) {
                app.options.take();
            } else if is_it(&app.message) {
                app.message.take();
            } else if is_it(&app.overlay) {
                app.overlay.take();
                if !app.is_quitting.get() {
                    app.come_back();
                    app.listen_soon();
                }
            }
        }
        Wish::Minimize | Wish::Maximize | Wish::Close => {}
    }
}

// ---- Signals from other copies of Glowcrop ----

struct Signal(HANDLE);

impl Signal {
    /// Waits for a signal from another copy. If another copy is already waiting for the same one, this sends it the
    /// signal instead (so it shows its window) and returns nothing.
    fn listen(name: PCWSTR) -> Option<Self> {
        unsafe {
            let Ok(signal) = CreateEventW(None, false, false, name) else {
                let words = w!("Glowcrop is already open, but it was started as administrator. Look for its icon near the clock.");
                MessageBoxW(None, words, w!("Glowcrop"), MB_ICONINFORMATION);
                return None;
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(signal);
                let _ = CloseHandle(signal);
                return None;
            }
            Some(Self(signal))
        }
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        unsafe { _ = CloseHandle(self.0) };
    }
}

/// Runs until the app closes.
fn wait_for_messages(signals: &[(&Signal, &dyn Fn())]) {
    let handles: Vec<HANDLE> = signals.iter().map(|(signal, _)| signal.0).collect();
    let mut message = MSG::default();
    unsafe {
        loop {
            let first = MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0 as usize;
            if let Some((_, act)) = signals.get(first) {
                act();
            }
            // One at a time, so signals get their turn while something on the window is moving.
            if PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_small_picture_for_the_message() {
        let big = Pixels { width: 1920, height: 1080, bytes: [1, 2, 3, 255].repeat(1920 * 1080) };
        let little = small(big);
        assert_eq!((little.width, little.height), (320, 180));
        assert!(little.bytes.chunks(4).all(|dot| dot == [1, 2, 3, 255]));
    }

    #[test]
    fn saves_and_copies_what_was_asked() {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = std::env::temp_dir().join(format!("glowcrop-done-{}", std::process::id()));
        let pixels = || Pixels { width: 4, height: 4, bytes: vec![200; 64] };
        let done = finish_picture(pixels(), true, Saves::IfWanted, &folder, false, false);
        assert!(matches!(done.copies, Copies::Picture { .. }) && done.file.is_none() && !folder.exists());
        let done = finish_picture(pixels(), true, Saves::IfWanted, &folder, true, true);
        assert!(done.file.is_some_and(|f| f.exists() && files::is_jpg(&f)));
        let done = finish_picture(pixels(), false, Saves::InFolder, &folder, false, false);
        assert!(matches!(done.copies, Copies::Nothing) && done.file.is_some_and(|f| !files::is_jpg(&f)));
        // A file can't be a folder, so this one can't be saved. It's still copied.
        let done = finish_picture(pixels(), true, Saves::InFolder, &files::newest(&folder, 1)[0].0, false, true);
        assert!(matches!(done.copies, Copies::Picture { .. }) && done.problem.is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
