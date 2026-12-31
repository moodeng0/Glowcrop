//! The main window: your newest screenshots, and how you take them.

use super::{
    BLUE, VIOLET, dark_layer, fill_with, light, logo, uses_glass,
    viewer::{Asked, From, Viewer},
};
use crate::{
    app::{Failed, REFRESH, Shared, THUMB, Wish},
    capture::{
        files::{self, newest},
        thumbs::{REAL_SIZE, Thumbs},
    },
    settings::{DELAYS, Mode, Settings},
    shortcut::Shortcut,
    system,
    ui::{Event, Key, Pointer, Role, Ui, id, paint::*, widgets::*, window::View},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};
use windows::Win32::Foundation::HWND;

struct Item {
    path: PathBuf,
    changed: SystemTime,
    /// When it was taken, in words
    label: String,
}

enum Thumb {
    Asked,
    Ready(Pixels),
    Broken,
}

pub struct MainView {
    settings: Shared<Settings>,
    /// Shortcuts that don't work
    failed: Rc<Failed>,
    thumbs: Thumbs,
    items: Vec<Item>,
    pictures: HashMap<(PathBuf, SystemTime), Thumb>,
    /// The screenshot you're looking at, if you clicked one
    viewer: Option<Viewer>,
    /// The app wants this one shown
    to_view: Shared<Option<PathBuf>>,
    /// Which shortcut is waiting for its new keys
    recording: Option<usize>,
    /// Something to say about the last thing you did, until the next one
    note: Option<(String, bool)>,
    gallery_scroll: f32,
    scroll: f32,
}

const TITLE: f32 = 52.0;
const FOOTER: f32 = 62.0;
const EDGE: f32 = 28.0;
const RIGHT_SIDE: f32 = 316.0;
const GOOD: Color = rgb(0x9A6BFF);
const BAD: Color = rgb(0xFF6B5E);
const MOST_PICTURES: usize = 150;

impl MainView {
    pub fn new(settings: Shared<Settings>, failed: Rc<Failed>, thumbs: Thumbs, to_view: Shared<Option<PathBuf>>) -> Self {
        Self { settings, failed, thumbs, items: Vec::new(), pictures: HashMap::new(), viewer: None, to_view, recording: None, note: None, gallery_scroll: 0.0, scroll: 0.0 }
    }

    fn look_again(&mut self) {
        let today = system::now();
        let is_today = |t: &windows::Win32::Foundation::SYSTEMTIME| (t.wYear, t.wMonth, t.wDay) == (today.wYear, today.wMonth, today.wDay);
        self.items = newest(&self.settings.borrow().folder(), MOST_PICTURES)
            .into_iter()
            .map(|(path, changed)| {
                let moment = system::local_time(changed);
                let time = system::write_time(&moment);
                let label = if is_today(&moment) { time } else { format!("{}, {time}", system::write_date(&moment)) };
                Item { path, changed, label }
            })
            .collect();
        let items = &self.items;
        self.pictures.retain(|(path, changed), _| items.iter().any(|item| item.path == *path && item.changed == *changed));
    }

    fn say(&mut self, words: impl Into<String>, is_good: bool) {
        self.note = Some((words.into(), is_good));
    }

    // ---- What you can do with a screenshot ----

    fn copy(&mut self, path: &Path) {
        use windows::Win32::{Graphics::Imaging::*, System::Com::*};
        let wic: windows::core::Result<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) };
        let pixels = wic.and_then(|wic| files::decode(&wic, path, None));
        let is_copied = pixels.is_ok_and(|pixels| files::encode(&pixels, false).is_ok_and(|png| system::copy_picture(HWND::default(), &png, &pixels)));
        match is_copied {
            true => self.say("Copied", true),
            false => self.say("That picture couldn't be copied", false),
        }
    }

    fn delete(&mut self, path: &Path) -> bool {
        let is_gone = system::recycle(HWND::default(), path);
        match is_gone {
            true => {
                self.items.retain(|item| item.path != path);
                self.say("Moved to the recycle bin", true);
            }
            false => self.say("That picture couldn't be deleted", false),
        }
        is_gone
    }

    /// Shows one screenshot, as big as possible.
    fn view(&mut self, path: PathBuf, came: From) {
        self.thumbs.want(path.clone(), REAL_SIZE);
        self.viewer = Some(Viewer::new(path, came));
        self.note = None;
    }

    fn draw_viewer(&mut self, ui: &mut Ui, area: Rect) {
        if self.recording.is_some() {
            self.stop_recording(ui);
        }
        let Some(viewer) = &mut self.viewer else { return };
        let path = viewer.path.clone();
        let at = self.items.iter().position(|item| item.path == path);
        let neighbor = |by: isize| at.and_then(|at| self.items.get(at.checked_add_signed(by)?)).map(|item| item.path.clone());
        let (previous, next) = (neighbor(-1), neighbor(1));
        // One that's saved in some other folder isn't in the list.
        let label = at.map_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().to_string(), |at| self.items[at].label.clone());
        let Some(asked) = viewer.draw(ui, area, &label, (previous.is_some(), next.is_some())) else { return };
        ui.focus(0); // so the arrow keys and Esc keep working after a click
        ui.again();
        match asked {
            Asked::Back => self.viewer = None,
            Asked::Previous | Asked::Next => {
                let (path, side) = if asked == Asked::Next { (next, 1.0) } else { (previous, -1.0) };
                if let Some(path) = path {
                    self.view(path, From::Side(side));
                }
            }
            Asked::Copy => self.copy(&path),
            Asked::Folder => system::show_in_folder(&path),
            Asked::Open => system::open(&path),
            Asked::Delete => {
                if self.delete(&path) {
                    let note = self.note.take();
                    self.viewer = None;
                    if let Some(path) = next.or(previous) {
                        self.view(path, From::Side(0.0));
                    }
                    self.note = note;
                }
            }
        }
    }

    // ---- Drawing ----

    fn draw_title(&self, ui: &mut Ui) {
        logo(ui.paint, rect(24.0, 10.0, 32.0, 32.0));
        ui.paint.text("Glowcrop", rect(64.0, 0.0, 200.0, TITLE), TITLE_FONT, Align::Left, TEXT);
        let button = |i: f32| rect(ui.width - 46.0 * i, 0.0, 46.0, 36.0);
        let (settings, minimize, maximize, close) = (button(4.0), button(3.0), button(2.0), button(1.0));
        if ui.window_button("Settings", settings, |paint, area, color| {
            let (x, y) = (area.x + 15.0, area.y + 10.0);
            for (row, knob) in [(2.5, 11.0), (8.0, 5.0), (13.5, 9.0)] {
                paint.line(&[(x, y + row), (x + 16.0, y + row)], 1.5, color);
                paint.line(&[(x + knob, y + row - 2.5), (x + knob, y + row + 2.5)], 1.5, color);
            }
        }) {
            ui.wish(Wish::OpenOptions);
        }
        if ui.icon_button("Minimize", minimize, "\u{E921}") {
            ui.wish(Wish::Minimize);
        }
        let (name, icon) = if ui.state.is_maximized { ("Restore", "\u{E923}") } else { ("Maximize", "\u{E922}") };
        if ui.icon_button(name, maximize, icon) {
            ui.wish(Wish::Maximize);
        }
        if ui.icon_button("Close", close, "\u{E8BB}") {
            ui.wish(Wish::Close);
        }
    }

    fn draw_gallery(&mut self, ui: &mut Ui, area: Rect) {
        const GAP: f32 = 12.0;
        ui.heading("Recent", if self.items.is_empty() { "" } else { "Click one to open it" }, area.x, area.y, area.w);
        // A little bigger on every side, so there's room for the light around a picture
        const ROOM: f32 = 12.0;
        let view = rect(area.x - ROOM, area.y + 31.0 - ROOM, area.w + 2.0 * ROOM, area.h - 31.0 + 2.0 * ROOM);
        if self.items.is_empty() {
            return self.draw_nothing_yet(ui, view.inset(ROOM));
        }
        let columns = ((area.w + GAP) / (190.0 + GAP)).floor().max(2.0);
        let wide = (area.w - GAP * (columns - 1.0)) / columns;
        let tall = (wide * 0.64).round();
        let rows = (self.items.len() as f32 / columns).ceil();
        let most = (rows * (tall + GAP) - GAP + 2.0 * ROOM - view.h).max(0.0);
        if let Some(Event::Wheel(turns)) = ui.event()
            && view.has(ui.mouse())
        {
            self.gallery_scroll -= turns * 84.0;
        }
        self.gallery_scroll = self.gallery_scroll.clamp(0.0, most);
        let down = ui.glide(id("gallery"), self.gallery_scroll, 24.0);
        let place = |column: f32, row: f32| rect(area.x + column * (wide + GAP), view.y + ROOM - down + row * (tall + GAP), wide, tall);
        ui.inside(view, |ui| {
            for i in 0..self.items.len() {
                let (column, row) = (i as f32 % columns, (i as f32 / columns).floor());
                let goal = place(column, row);
                if goal.bottom() < view.y - tall || goal.y > view.bottom() + tall {
                    continue;
                }
                // When one is added or deleted, the others move over. Only in their own row, or they'd fly across each other.
                let me = id(&self.items[i].path.to_string_lossy()) ^ ((row as u64 + 1) << 8);
                let now = place(ui.glide(me, column, 16.0), row);
                if !self.draw_picture(ui, i, now) {
                    break; // the list has changed
                }
            }
        });
        if most > 0.0 {
            let part = view.h / (view.h + most);
            let bar = rect(view.right() - 3.0, view.y + down / most * view.h * (1.0 - part), 3.0, view.h * part);
            ui.paint.fill(bar, 1.5, white(0.28));
        }
    }

    /// False if the picture is gone now.
    fn draw_picture(&mut self, ui: &mut Ui, i: usize, area: Rect) -> bool {
        let key = (self.items[i].path.clone(), self.items[i].changed);
        let path = &key.0;
        let me = id(&path.to_string_lossy());
        let label = self.items[i].label.clone();

        // The three little buttons come first, because they're on top of the picture.
        let is_near = area.has(ui.mouse()) || ui.state.focus() == me;
        let mut asked = None;
        let buttons = [("Copy", "\u{E8C8}"), ("Show in folder", "\u{E838}"), ("Delete", "\u{E74D}")];
        let place = |n: usize| rect(area.right() - 7.0 - (3 - n) as f32 * 30.0 + 2.0, area.y + 7.0, 28.0, 28.0);
        let mut touches = Vec::new();
        for (n, (name, _)) in buttons.iter().enumerate() {
            let one = me ^ id(name);
            let touch = ui.touch(one, place(n), Pointer::Hand);
            ui.skip_with_tab();
            ui.tip(one, place(n), name, &touch);
            if touch.is_clicked {
                asked = Some(n);
            }
            touches.push(touch);
        }
        let is_on_button = touches.iter().any(|t| t.is_over || t.is_down);
        let touch = ui.touch(me, if is_on_button { rect(0.0, 0.0, 0.0, 0.0) } else { area }, Pointer::Hand);
        ui.describe(me, Role::Button, &format!("Screenshot, {label}"), area, String::new(), false);

        let over = ui.glide(me ^ 2, is_near as u8 as f32, 18.0);
        if over > 0.0 {
            ui.paint.glow(area, 10.0, 12.0, &ACCENT, 0.42 * over);
        }
        ui.paint.fill(area, 10.0, black(0.3));
        let size = ((area.w * ui.paint.scale).ceil() as u32, (area.h * ui.paint.scale).ceil() as u32);
        match self.pictures.get(&key) {
            None => {
                self.thumbs.want(path.clone(), size);
                self.pictures.insert(key.clone(), Thumb::Asked);
            }
            Some(Thumb::Asked) => {}
            Some(Thumb::Broken) => ui.paint.text("Can't be opened", area, NORMAL, Align::Center, SOFT),
            Some(Thumb::Ready(pixels)) => {
                if let Some(picture) = ui.paint.keep((&key, "small"), || ui.paint.picture_of(pixels)) {
                    fill_with(ui.paint, &picture, area, 10.0, 1.0 + 0.05 * over, ui.appear(me ^ 64, 12.0));
                }
            }
        }
        let low = rect(area.x, area.bottom() - 44.0, area.w, 44.0);
        ui.paint.fill(area, 10.0, Ink::down(low, &[(0.0, black(0.0)), (0.5, black(0.42)), (1.0, black(0.72))]));
        ui.paint.text(&label, rect(area.x + 11.0, area.bottom() - 26.0, area.w - 20.0, 18.0), Font::semibold(12.0), Align::Left, TEXT);
        ui.paint.outline(area, 10.0, 1.0, white(0.13));

        if over > 0.0 {
            ui.paint.outline(area.inset(-1.0), 11.0, 2.0, Ink::corner_to_corner(area, &ACCENT.map(|(at, c)| (at, c.with(over)))));
            for (n, (_, icon)) in buttons.iter().enumerate() {
                let button = place(n);
                let is_over = touches[n].is_over;
                ui.paint.fill(button, 7.0, if is_over { rgb(0x4A4150).with(over) } else { super::DARK.with(0.84 * over) });
                ui.paint.outline(button, 7.0, 1.0, white(0.16 * over));
                ui.paint.text(icon, button, Font::icons(13.0), Align::Center, TEXT.with(over));
            }
        }
        if touch.has_focus {
            ui.focus_ring(area, 10.0);
        }

        let path = key.0;
        if touch.is_clicked {
            self.view(path.clone(), From::Small(area));
            ui.focus(0);
            ui.again();
        } else if ui.key(me) == Some(Key::Delete) {
            asked = Some(2);
        } else if ui.key(me) == Some(Key::Command('C')) {
            asked = Some(0);
        }
        match asked {
            Some(0) => self.copy(&path),
            Some(1) => system::show_in_folder(&path),
            Some(_) => {
                if self.delete(&path) {
                    ui.again();
                    return false;
                }
            }
            None => {}
        }
        true
    }

    fn draw_nothing_yet(&self, ui: &mut Ui, area: Rect) {
        ui.paint.fill(area, 14.0, black(0.18));
        ui.paint.outline(area, 14.0, 1.0, white(0.08));
        let (x, y) = (area.x + area.w / 2.0, area.middle() - 24.0);
        light(ui.paint, rect(x - 190.0, y - 150.0, 380.0, 300.0), VIOLET, 0.22);
        logo(ui.paint, rect(x - 44.0, y - 62.0, 88.0, 88.0));
        ui.paint.text("No screenshots yet", rect(area.x, y + 42.0, area.w, 26.0), TITLE_FONT, Align::Center, TEXT);
        let shortcut = self.settings.borrow().shortcut;
        let words = if shortcut.is_none() { "Click New screenshot to take one.".into() } else { format!("Press {} to take one, wherever you are.", shortcut.name()) };
        ui.paint.text(&words, rect(area.x, y + 70.0, area.w, 20.0), NORMAL, Align::Center, SOFT);
    }

    fn draw_right(&mut self, ui: &mut Ui, area: Rect) {
        const HEIGHT: f32 = 554.0;
        // It can scroll, if the window is small. A little wider, for outlines at the edges.
        let view = rect(area.x - 12.0, area.y - 6.0, area.w + 28.0, area.h + 18.0);
        let most = (HEIGHT + 6.0 - (view.h - 12.0)).max(0.0);
        if let Some(Event::Wheel(turns)) = ui.event()
            && view.has(ui.mouse())
        {
            self.scroll -= turns * 56.0;
        }
        self.scroll = self.scroll.clamp(0.0, most);
        let down = ui.glide(id("right side"), self.scroll, 24.0);
        ui.inside(view, |ui| self.draw_choices(ui, area.x, view.y + 6.0 - down, area.w));
        if most > 0.0 {
            let part = view.h / (view.h + most);
            let bar = rect(view.right() - 5.0, view.y + down / most * view.h * (1.0 - part), 3.0, view.h * part);
            ui.paint.fill(bar, 1.5, white(0.28));
        }
    }

    fn draw_choices(&mut self, ui: &mut Ui, x: f32, mut y: f32, w: f32) {
        let shared = self.settings.clone();
        let mut settings = shared.borrow_mut();
        let mut is_changed = false;

        ui.heading("What to capture", "", x, y, w);
        y += 29.0;
        let wide = (w - 30.0) / 4.0;
        for (i, (mode, name)) in Mode::ALL.into_iter().enumerate() {
            let place = rect(x + i as f32 * (wide + 10.0), y, wide, 64.0);
            if ui.picture_choice(name, place, mode == settings.mode, |ui, at| draw_mode(ui.paint, mode, at)) {
                settings.mode = mode;
                is_changed = true;
            }
        }
        y += 64.0 + 14.0;
        ui.label("Wait first", rect(x, y, 80.0, 32.0), TEXT);
        let chosen = DELAYS.iter().position(|&d| d == settings.delay).unwrap_or(0);
        if let Some(i) = ui.choices("Wait first", rect(x + 92.0, y, w - 92.0, 32.0), &["No", "3 s", "5 s", "10 s"], chosen) {
            settings.delay = DELAYS[i];
            is_changed = true;
        }

        y += 32.0 + 16.0;
        ui.heading("Shortcuts", "Click one to change it", x, y, w);
        y += 30.0;
        for (i, name) in ["Take a screenshot", "Whole screen, right away"].into_iter().enumerate() {
            ui.label(name, rect(x, y, 160.0, 32.0), TEXT);
            let now = if i == 0 { settings.shortcut } else { settings.whole_screen_shortcut };
            if let Some(new) = self.shortcut_box(ui, i, name, now, rect(x + 162.0, y, w - 162.0, 32.0)) {
                let (this, other) = match i {
                    0 => (0, 1),
                    _ => (1, 0),
                };
                let mut both = [settings.shortcut, settings.whole_screen_shortcut];
                both[this] = new;
                if both[other] == new {
                    both[other] = Shortcut::NONE; // the same keys can't do two things
                }
                [settings.shortcut, settings.whole_screen_shortcut] = both;
                is_changed = true;
            }
            y += 40.0;
        }

        y += 8.0;
        ui.heading("After that", "", x, y, w);
        y += 31.0;
        is_changed |= ui.check("Save the ones I copy too", x, y, &mut settings.saves_copies);
        is_changed |= ui.check("Tell me when it's done", x, y + 28.0, &mut settings.shows_message);
        is_changed |= ui.check("Include the mouse pointer", x, y + 56.0, &mut settings.shows_pointer);
        y += 84.0;

        y += 8.0;
        ui.heading("Files", "", x, y, w);
        y += 30.0;
        let folder = settings.folder();
        let change = ui.button_width("Change");
        let place = rect(x, y, w - change - 8.0, 32.0);
        ui.paint.fill(place, 6.0, black(0.25));
        ui.paint.text(&shorten(&folder), place.inset_by(11.0, 0.0), NORMAL, Align::Left, SOFT);
        if ui.button("Change", rect(x + w - change, y, change, 32.0)) {
            ui.wish(Wish::PickFolder);
        }
        y += 42.0;
        ui.label("Save as", rect(x, y, 80.0, 32.0), TEXT);
        if let Some(i) = ui.choices("Save as", rect(x + 92.0, y, w - 92.0, 32.0), &["PNG", "JPG"], settings.is_jpg as usize) {
            settings.is_jpg = i == 1;
            is_changed = true;
        }
        if is_changed {
            settings.save();
            ui.again();
        }
    }

    /// Shows the keys. After a click it waits for new ones. Returns those.
    fn shortcut_box(&mut self, ui: &mut Ui, number: usize, name: &str, now: Shortcut, area: Rect) -> Option<Shortcut> {
        let me = id(name);
        let is_recording = self.recording == Some(number);
        let mut new = None;
        // The little cross turns the shortcut off. It's on top, so it comes first.
        let cross = rect(area.right() - 32.0, area.y, 32.0, area.h);
        let over_cross = is_recording.then(|| ui.touch(me ^ 8, cross, Pointer::Hand));
        if let Some(touch) = &over_cross {
            ui.describe(me ^ 8, Role::Button, "No shortcut", cross, String::new(), false);
            ui.tip(me ^ 8, cross, "No shortcut", touch);
        }
        let is_on_cross = over_cross.as_ref().is_some_and(|touch| touch.is_over || touch.is_down);
        let touch = ui.touch(me, if is_on_cross { rect(0.0, 0.0, 0.0, 0.0) } else { area }, Pointer::Hand);
        ui.describe(me, Role::Button, &format!("{name}: {}", now.name()), area, String::new(), false);
        if is_recording {
            if let Some(Event::Raw(key, with)) = ui.event() {
                const ESCAPE: u16 = 0x1B;
                let pressed = Shortcut { key, with };
                match key {
                    ESCAPE if with == 0 => self.stop_recording(ui),
                    _ if Shortcut::is_unfinished(key) || !Shortcut::is_real(key) => {}
                    _ if pressed.is_impossible() => {
                        self.stop_recording(ui);
                        self.say(format!("Windows never shares {}. Pick something else.", pressed.name()), false);
                    }
                    _ => {
                        new = Some(pressed);
                        self.stop_recording(ui);
                        if pressed.is_for_typing() {
                            self.say(format!("{} only takes screenshots now, so you can't type with it.", pressed.name()), true);
                        }
                    }
                }
            } else if over_cross.as_ref().is_some_and(|touch| touch.is_clicked) {
                new = Some(Shortcut::NONE);
                self.stop_recording(ui);
            } else if !ui.state.is_in_front || matches!(ui.event(), Some(Event::Press(..))) && !touch.is_over && !is_on_cross {
                self.stop_recording(ui);
            }
        } else if touch.is_clicked {
            self.recording = Some(number);
            self.note = None;
            ui.state.records_keys = true;
            ui.wish(Wish::RecordKeys(true));
        }

        let is_recording = self.recording == Some(number);
        let has_failed = self.failed.get()[number] && !is_recording;
        ui.surface(me, area, 6.0, &touch);
        if is_recording {
            ui.paint.outline(area, 6.0, 1.5, Ink::corner_to_corner(area, &ACCENT));
        } else if has_failed {
            ui.paint.outline(area, 6.0, 1.0, BAD.with(0.8));
        }
        if is_recording {
            ui.paint.text("\u{E8BB}", cross, Font::icons(9.0), Align::Center, if is_on_cross { TEXT } else { SOFT });
        }
        let (words, color) = if is_recording { ("Press the keys".to_string(), SOFT) } else { (now.name(), if has_failed { BAD } else { TEXT }) };
        ui.paint.text(&words, area.inset_by(8.0, 0.0), NORMAL, Align::Center, color);
        if touch.has_focus && !is_recording {
            ui.focus_ring(area, 6.0);
        }
        new
    }

    fn stop_recording(&mut self, ui: &mut Ui) {
        self.recording = None;
        ui.state.records_keys = false;
        ui.wish(Wish::RecordKeys(false));
    }

    fn status(&self) -> (String, Color) {
        if self.recording.is_some() {
            return ("Press any keys you like. Esc keeps the old ones.".into(), GOOD);
        }
        if let Some((words, is_good)) = &self.note {
            return (words.clone(), if *is_good { GOOD } else { BAD });
        }
        let settings = self.settings.borrow();
        for (failed, shortcut) in self.failed.get().into_iter().zip([settings.shortcut, settings.whole_screen_shortcut]) {
            if failed {
                return (format!("Windows doesn't give us {}. Click it to pick other keys.", shortcut.name()), BAD);
            }
        }
        match settings.shortcut.is_none() {
            true => ("Ready".into(), GOOD),
            false => (format!("Ready. Press {} anywhere.", settings.shortcut.name()), GOOD),
        }
    }

    fn draw_footer(&mut self, ui: &mut Ui, area: Rect) {
        ui.paint.fill(area, 0.0, black(0.15));
        ui.paint.fill(rect(area.x, area.y, area.w, 1.0), 0.0, HAIRLINE);
        let new = rect(area.right() - EDGE - 148.0, area.middle() - 17.0, 148.0, 34.0);
        if ui.main_button("New screenshot", new) {
            self.note = None;
            ui.wish(Wish::New);
        }
        let folder = ui.button_width("Open folder");
        let folder = rect(new.x - 10.0 - folder, new.y, folder, 34.0);
        if ui.button("Open folder", folder) {
            let path = self.settings.borrow().folder();
            let _ = std::fs::create_dir_all(&path);
            system::open(&path);
        }
        let (words, dot) = self.status();
        ui.paint.dot(area.x + EDGE + 4.0, area.middle(), 8.0, dot);
        ui.paint.text(&words, rect(area.x + EDGE + 17.0, area.y, folder.x - area.x - EDGE - 29.0, area.h), NORMAL, Align::Left, TEXT);
        ui.state.status = words;
    }
}

impl View for MainView {
    fn draw(&mut self, ui: &mut Ui) {
        dark_layer(ui, &self.settings.borrow());
        if self.settings.borrow().ambient_glow {
            light(ui.paint, rect(-320.0, -330.0, 900.0, 620.0), VIOLET, 0.3);
            light(ui.paint, rect(ui.width - 480.0, ui.height - 260.0, 820.0, 560.0), BLUE, 0.26);
        }
        self.draw_title(ui);
        let middle = rect(EDGE, TITLE + 8.0, ui.width - 2.0 * EDGE, ui.height - TITLE - FOOTER - 26.0);
        if self.viewer.is_some() {
            self.draw_viewer(ui, middle);
        } else {
            self.draw_gallery(ui, rect(middle.x, middle.y, middle.w - RIGHT_SIDE - EDGE, middle.h));
            self.draw_right(ui, rect(middle.right() - RIGHT_SIDE, middle.y, RIGHT_SIDE, middle.h));
        }
        self.draw_footer(ui, rect(0.0, ui.height - FOOTER, ui.width, FOOTER));
    }

    fn uses_glass(&self) -> bool {
        uses_glass(&self.settings.borrow())
    }

    fn came_to_front(&mut self) {
        self.look_again();
        let to_view = self.to_view.take();
        if let Some(path) = to_view {
            self.view(path, From::Side(0.0));
        }
    }

    fn went_away(&mut self) {
        self.pictures.clear();
        self.viewer = None;
        self.note = None;
    }

    fn message(&mut self, message: u32, _: usize, _: isize) {
        match message {
            REFRESH => self.look_again(),
            THUMB => {
                while let Some((path, size, picture)) = self.thumbs.next() {
                    if size == REAL_SIZE {
                        if let Some(viewer) = self.viewer.as_mut().filter(|viewer| viewer.path == path) {
                            viewer.show(picture);
                        }
                    } else if let Some(((_, _), thumb)) = self.pictures.iter_mut().find(|((p, _), thumb)| *p == path && matches!(thumb, Thumb::Asked)) {
                        *thumb = picture.map_or(Thumb::Broken, Thumb::Ready);
                    }
                }
            }
            _ => {}
        }
    }

    fn closing(&mut self) -> Option<Wish> {
        Some(if self.settings.borrow().keep_running_when_closed { Wish::Hide } else { Wish::Quit })
    }
}

/// The last two parts of a path, which say the most.
fn shorten(path: &Path) -> String {
    let parts: Vec<_> = path.components().map(|c| c.as_os_str().to_string_lossy().trim_end_matches('\\').to_string()).filter(|c| !c.is_empty()).collect();
    match parts.len() {
        0..=2 => path.display().to_string(),
        n => parts[n - 2..].join("\\"),
    }
}

/// A tiny screen that shows what a mode picks.
fn draw_mode(paint: &Painter, mode: Mode, area: Rect) {
    paint.fill(area, 8.0, Ink::corner_to_corner(area, &[(0.0, rgb(0x3A1F57)), (0.55, rgb(0x2A1C55)), (1.0, rgb(0x16264F))]));
    let accent = Ink::corner_to_corner(area, &ACCENT);
    let at = |x: f32, y: f32, w: f32, h: f32| rect(area.x + area.w * x, area.y + (area.h - 18.0) * y, area.w * w, (area.h - 18.0) * h);
    let window = |place: Rect, strength: f32| {
        paint.fill(place, 3.0, white(0.16 * strength));
        paint.fill(rect(place.x, place.y, place.w, 5.0), 2.0, white(0.22 * strength));
    };
    match mode {
        Mode::Area => {
            window(at(0.1, 0.22, 0.5, 0.62), 0.8);
            let picked = at(0.3, 0.26, 0.54, 0.62);
            paint.fill(picked, 2.0, white(0.1));
            let (l, t, r, b) = (picked.x, picked.y, picked.right(), picked.bottom());
            for (x, y, sx, sy) in [(l, t, 1.0, 1.0), (r, t, -1.0, 1.0), (l, b, 1.0, -1.0), (r, b, -1.0, -1.0)] {
                paint.line(&[(x, y + sy * 7.0), (x, y), (x + sx * 7.0, y)], 2.0, white(0.95));
            }
        }
        Mode::Window => {
            window(at(0.1, 0.18, 0.5, 0.6), 0.6);
            let front = at(0.32, 0.32, 0.54, 0.6);
            paint.fill(front, 3.0, rgb(0x2E2350));
            window(front, 1.2);
            paint.outline(front.inset(-2.0), 5.0, 2.0, accent);
        }
        Mode::Screen => {
            window(at(0.14, 0.26, 0.4, 0.55), 0.8);
            window(at(0.6, 0.26, 0.26, 0.34), 0.8);
            paint.outline(at(0.05, 0.1, 0.9, 0.92), 4.0, 2.0, accent);
        }
        Mode::Freehand => {
            window(at(0.1, 0.22, 0.5, 0.6), 0.8);
            let (x, y, w, h) = (area.x + area.w * 0.54, area.y + (area.h - 18.0) * 0.54, area.w * 0.3, (area.h - 18.0) * 0.34);
            let points: Vec<_> = (0..=48)
                .map(|i| i as f32 / 48.0 * std::f32::consts::TAU)
                .map(|a| {
                    let far = 1.0 + 0.16 * (a * 3.0 + 0.6).sin();
                    (x + a.cos() * w * far, y + a.sin() * h * far)
                })
                .collect();
            paint.polygon(&points, white(0.1));
            paint.stroke(&points, 2.0, true, true, white(0.95));
        }
    }
}
