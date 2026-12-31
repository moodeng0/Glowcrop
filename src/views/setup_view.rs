//! The installer window. It installs, updates and removes Glowcrop.

use super::{BLUE, DARK, VIOLET, grain, light, logo};
use crate::{
    app::Wish,
    settings::starts_with_windows,
    setup,
    ui::{Ui, paint::*, widgets::*, window::View},
};
use std::{sync::mpsc::Receiver, sync::mpsc::channel, thread};

#[derive(PartialEq)]
enum Step {
    Ready,
    Working,
    Finished,
}

pub struct SetupView {
    is_removing: bool,
    step: Step,
    note: String,
    has_problem: bool,
    starts: bool,
    on_desktop: bool,
    also_settings: bool,
    result: Option<Receiver<Result<(), String>>>,
    /// From 0 to 1
    progress: f32,
    /// Seconds since the window opened, for the logo that floats around
    time: f32,
}

const MOST: f32 = 24.0;

impl SetupView {
    pub fn new(is_removing: bool) -> Self {
        Self {
            is_removing,
            step: Step::Ready,
            note: String::new(),
            has_problem: false,
            starts: setup::is_installed() && starts_with_windows(),
            on_desktop: setup::has_desktop_shortcut(),
            also_settings: false,
            result: None,
            progress: 0.0,
            time: 0.0,
        }
    }

    fn start(&mut self) {
        let (sender, result) = channel();
        let (is_removing, starts, on_desktop, also_settings) = (self.is_removing, self.starts, self.on_desktop, self.also_settings);
        thread::spawn(move || {
            let _ = sender.send(if is_removing { setup::remove(also_settings) } else { setup::install(starts, on_desktop) });
        });
        self.result = Some(result);
        self.step = Step::Working;
        (self.has_problem, self.progress) = (false, 0.0);
        self.note = if is_removing { "Removing Glowcrop…" } else { "Copying Glowcrop…" }.into();
    }

    fn check(&mut self) {
        let Some(result) = self.result.as_ref().and_then(|r| r.try_recv().ok()) else { return };
        self.result = None;
        match result {
            Ok(()) => {
                self.step = Step::Finished;
                self.note = if self.is_removing {
                    "Your screenshots are still in your folder."
                } else {
                    "Press Print Screen to take a screenshot. You can pick other keys in Glowcrop."
                }
                .into();
            }
            Err(problem) => {
                self.step = Step::Ready;
                self.has_problem = true;
                self.note = problem;
            }
        }
    }

    fn big_words(&self) -> &'static str {
        match (&self.step, self.is_removing) {
            (Step::Finished, true) => "Glowcrop is gone",
            (Step::Finished, false) => "You're all set",
            (_, true) => "Remove Glowcrop?",
            (_, false) => "Capture Any Part\nDraw and Point\nHide What's Private\nCopy Text From Pictures",
        }
    }

    fn main_words(&self) -> &'static str {
        match (&self.step, self.is_removing) {
            (Step::Finished, true) => "Close",
            (Step::Finished, false) => "Open Glowcrop",
            (Step::Working, true) => "Removing…",
            (Step::Working, false) => "Installing…",
            _ if self.has_problem => "Try Again",
            (Step::Ready, true) => "Remove",
            _ if !setup::is_installed() => "Install",
            _ if setup::installed_version().as_deref() == Some(setup::VERSION) => "Reinstall",
            _ => "Update",
        }
    }

    /// The logo, huge and out of focus.
    fn draw_background(&mut self, ui: &mut Ui) {
        let (paint, w, h) = (ui.paint, ui.width, ui.height);
        paint.fill(rect(0.0, 0.0, w, h), 0.0, DARK.with(0.71));
        grain(ui);
        light(paint, rect(-420.0, -330.0, 900.0, 700.0), VIOLET, 0.5);
        light(paint, rect(w - 480.0, h - 310.0, 900.0, 640.0), BLUE, 0.55);
        const SIZE: u32 = 520;
        const ROOM: f32 = 60.0;
        let big = paint.keep("big logo", || {
            let sharp = paint.make(SIZE + 2 * ROOM as u32, SIZE + 2 * ROOM as u32, |on| logo(on, rect(ROOM, ROOM, SIZE as f32, SIZE as f32)))?;
            paint.make(SIZE + 2 * ROOM as u32, SIZE + 2 * ROOM as u32, |on| on.blurred(&sharp, 13.0))
        });
        if let Some(big) = big {
            // It floats around slowly, unless Windows is set to show fewer animations.
            if !ui.state.is_calm && ui.state.is_in_front {
                self.time += ui.seconds();
                ui.keep_moving();
            }
            let (x, y) = ((self.time * 0.35).sin() * 22.0, (self.time * 0.45).cos() * 12.0);
            paint.picture(&big, rect(225.0 - ROOM + x, -30.0 - ROOM + y, SIZE as f32 + 2.0 * ROOM, SIZE as f32 + 2.0 * ROOM), 1.0);
        }
        // Darker behind the words, so they stay easy to read
        let shade = rgb(0x0E0A14);
        let all = rect(0.0, 0.0, w, h);
        paint.fill(all, 0.0, Ink::across(all, &[(0.0, shade.with(0.63)), (0.38, shade.with(0.31)), (0.6, shade.with(0.0))]));
        let low = rect(0.0, h - 190.0, w, 190.0);
        paint.fill(low, 0.0, Ink::down(low, &[(0.0, shade.with(0.0)), (0.75, shade.with(0.82))]));
    }
}

impl View for SetupView {
    fn draw(&mut self, ui: &mut Ui) {
        self.check();
        self.draw_background(ui);
        let button = |i: f32| rect(ui.width - 46.0 * i, 0.0, 46.0, 36.0);
        let (minimize, close) = (button(2.0), button(1.0));
        if ui.icon_button("Minimize", minimize, "\u{E921}") {
            ui.wish(Wish::Minimize);
        }
        ui.enabled(self.step != Step::Working, |ui| {
            if ui.icon_button("Close", close, "\u{E8BB}") {
                ui.wish(Wish::Close);
            }
        });

        for (i, line) in self.big_words().lines().enumerate() {
            ui.paint.text(line, rect(MOST, 48.0 + i as f32 * 34.0, 500.0, 34.0), Font::semibold(21.0), Align::Left, TEXT);
        }

        // Bottom row
        let row = rect(MOST, ui.height - 18.0 - 34.0, ui.width - 2.0 * MOST, 34.0);
        let (wide, _) = ui.paint.measure("Glowcrop", TITLE_FONT);
        ui.paint.text("Glowcrop", row, TITLE_FONT, Align::Left, TEXT);
        if self.step != Step::Finished && !self.is_removing {
            let size = format!("{:.1} MB", setup::size() as f64 / 1e6);
            ui.paint.text(&size, rect(row.x + wide + 16.0, row.y + 2.0, 100.0, row.h), NORMAL, Align::Left, rgb(0xC3BCCB));
        }
        let words = self.main_words();
        let wide = (ui.paint.measure(words, STRONG).0.ceil() + 44.0).max(104.0);
        let main = rect(row.right() - wide, row.y, wide, row.h);
        ui.enabled(self.step != Step::Working, |ui| {
            // Pressing Enter by accident shouldn't remove anything.
            let is_entered = !self.is_removing && ui.is_entered();
            if ui.main_button(words, main) || is_entered {
                match self.step {
                    Step::Ready => self.start(),
                    _ => {
                        if !self.is_removing {
                            setup::open_app();
                        }
                        ui.wish(Wish::Close);
                    }
                }
                ui.again();
            }
        });
        if self.step == Step::Ready {
            let y = row.y + 7.0;
            let check = |ui: &mut Ui, words: &str, end: f32, value: &mut bool| {
                let x = end - 20.0 - ui.paint.measure(words, NORMAL).0.ceil() - 27.0;
                ui.check(words, x, y, value);
                x
            };
            if self.is_removing {
                check(ui, "Delete My Settings Too", main.x, &mut self.also_settings);
            } else {
                let x = check(ui, "Desktop Shortcut", main.x, &mut self.on_desktop);
                check(ui, "Start With Windows", x, &mut self.starts);
            }
        }

        // What's going on, just above the bottom row
        ui.state.status = format!("{}. {}", self.big_words().lines().next().unwrap_or_default(), self.note);
        let mut note = row.y - 14.0;
        if self.step == Step::Working {
            ui.keep_moving(); // checks again with the next frame
            let line = rect(row.x, note - 3.0, row.w, 3.0);
            ui.paint.fill(line, 1.5, white(0.2));
            // Copying is quick, but closing the old one can take a few seconds. It never looks done before it is.
            self.progress += (0.94 - self.progress) * (1.0 - (-ui.seconds() * 2.4).exp());
            ui.paint.fill(Rect { w: line.w * self.progress, ..line }, 1.5, Ink::across(line, &ACCENT));
            note -= 17.0;
        }
        ui.paint.text(&self.note, rect(row.x, note - 20.0, row.w, 20.0), NORMAL, Align::Left, rgb(0xD8D2DE));
    }

    fn title_height(&self) -> f32 {
        40.0
    }

    fn closing(&mut self) -> Option<Wish> {
        if self.step == Step::Working {
            return Some(Wish::Minimize); // almost done, and stopping halfway helps nobody
        }
        None
    }
}
