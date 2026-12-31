//! One screenshot, as big as the window allows. You can zoom in, move around and go to the next one.

use super::DARK;
use crate::ui::{Event, Id, Key, Pointer, Ui, id, paint::*, widgets::*};
use std::path::PathBuf;

/// What you want to do with the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Asked {
    Back,
    /// Toward newer ones
    Previous,
    /// Toward older ones
    Next,
    Copy,
    Folder,
    /// In the app you normally use for pictures
    Open,
    Delete,
}

enum Look {
    Loading,
    Ready(Pixels),
    Broken,
}

pub struct Viewer {
    pub path: PathBuf,
    look: Look,
    came: From,
    /// 1 shows the whole picture
    zoom: f32,
    /// What the zoom is on its way to, and the place that stays where it is, from the middle of the panel
    goal: f32,
    anchor: (f32, f32),
    /// The place in the picture that's in the middle, in its own pixels
    middle: (f32, f32),
    /// Where the mouse was the last time, while its button is down, and if it moved since then
    held: Option<((f32, f32), bool)>,
}

/// Where a picture comes from when it opens.
#[derive(Clone, Copy)]
pub enum From {
    /// The small one that was clicked
    Small(Rect),
    /// -1 for the left, 1 for the right, 0 if it's just there
    Side(f32),
}

const PICTURE: Id = id("the big picture");
/// One pixel never gets bigger than this many on the screen.
const CLOSEST: f32 = 12.0;

impl Viewer {
    pub fn new(path: PathBuf, came: From) -> Self {
        Self { path, look: Look::Loading, came, zoom: 1.0, goal: 1.0, anchor: (0.0, 0.0), middle: (0.0, 0.0), held: None }
    }

    /// The picture is loaded now, or it can't be.
    pub fn show(&mut self, picture: Option<Pixels>) {
        self.look = picture.map_or(Look::Broken, |pixels| {
            self.middle = (pixels.width as f32 / 2.0, pixels.height as f32 / 2.0);
            Look::Ready(pixels)
        });
    }

    /// Draws everything. `label` says when it was taken.
    pub fn draw(&mut self, ui: &mut Ui, area: Rect, label: &str, (has_previous, has_next): (bool, bool)) -> Option<Asked> {
        let mut asked = None;
        let row = rect(area.x, area.y - 4.0, area.w, 32.0);
        let panel = rect(area.x, row.bottom() + 12.0, area.w, area.bottom() - row.bottom() - 12.0);
        let (part, size) = self.draw_picture(ui, panel, has_previous, has_next, &mut asked);

        if Self::small_button(ui, "Back (Esc)", rect(row.x, row.y, 32.0, 32.0), "\u{E72B}") {
            asked = Some(Asked::Back);
        }
        let wide = ui.paint.measure(label, HEADING).0.ceil();
        ui.paint.text(label, rect(row.x + 44.0, row.y, wide + 4.0, row.h), HEADING, Align::Left, TEXT);
        if let Some((w, h)) = size {
            let words = format!("{w} × {h}   {:.0}%", part * 100.0);
            ui.paint.text(&words, rect(row.x + 44.0 + wide + 14.0, row.y + 1.0, 260.0, row.h), NORMAL, Align::Left, SOFT);
        }
        let buttons = [("Copy (Ctrl + C)", "\u{E8C8}", Asked::Copy), ("Show in folder", "\u{E838}", Asked::Folder), ("Open in another app", "\u{E8A7}", Asked::Open), ("Delete (Del)", "\u{E74D}", Asked::Delete)];
        for (i, (name, icon, what)) in buttons.into_iter().enumerate() {
            let place = rect(row.right() - (4 - i) as f32 * 40.0 + 8.0, row.y, 32.0, 32.0);
            if Self::small_button(ui, name, place, icon) {
                asked = Some(what);
            }
        }

        match ui.event() {
            Some(Event::Key(Key::Escape | Key::Backspace, _) | Event::Back(..)) => asked = Some(Asked::Back),
            Some(Event::Key(Key::Left, _)) => asked = Some(Asked::Previous),
            Some(Event::Key(Key::Right, _)) => asked = Some(Asked::Next),
            Some(Event::Key(Key::Delete, _)) => asked = Some(Asked::Delete),
            Some(Event::Key(Key::Command('C'), _)) => asked = Some(Asked::Copy),
            _ => {}
        }
        asked.filter(|what| (*what != Asked::Previous || has_previous) && (*what != Asked::Next || has_next))
    }

    fn small_button(ui: &mut Ui, name: &'static str, area: Rect, icon: &str) -> bool {
        let me = id(name);
        let touch = ui.touch(me, area, Pointer::Hand);
        ui.describe(me, crate::ui::Role::Button, name, area, String::new(), false);
        ui.surface(me, area, 7.0, &touch);
        ui.paint.text(icon, area, Font::icons(14.0), Align::Center, TEXT);
        if touch.has_focus {
            ui.focus_ring(area, 7.0);
        }
        ui.tip(me, area, name, &touch);
        touch.is_clicked
    }

    /// Returns how big it's shown, where 1 is its real size, and the size of the picture.
    fn draw_picture(&mut self, ui: &mut Ui, panel: Rect, has_previous: bool, has_next: bool, asked: &mut Option<Asked>) -> (f32, Option<(u32, u32)>) {
        ui.paint.fill(panel, 12.0, black(0.3));

        // The arrows come first, because they're on top of the picture.
        let mut arrows = Vec::new();
        for (name, icon, what, x, is_there) in [("Newer", "\u{E76B}", Asked::Previous, panel.x + 12.0, has_previous), ("Older", "\u{E76C}", Asked::Next, panel.right() - 52.0, has_next)] {
            if is_there {
                let place = rect(x, (panel.middle() - 20.0).round(), 40.0, 40.0);
                let touch = ui.touch(id(name), place, Pointer::Hand);
                ui.describe(id(name), crate::ui::Role::Button, name, place, String::new(), false);
                if touch.is_clicked {
                    *asked = Some(what);
                }
                arrows.push((place, icon, touch));
            }
        }
        let is_on_arrow = arrows.iter().any(|(.., touch)| touch.is_over || touch.is_down);

        let mut shown = (1.0, None);
        match &self.look {
            Look::Loading => {}
            Look::Broken => ui.paint.text("This picture can't be opened", panel, NORMAL, Align::Center, SOFT),
            Look::Ready(pixels) => {
                let size = (pixels.width, pixels.height);
                let picture = ui.paint.keep((&self.path, "big"), || ui.paint.picture_of(pixels));
                let part = self.move_around(ui, panel, size, is_on_arrow);
                shown = (part, Some(size));
                match picture {
                    Some(picture) => {
                        let (from, to) = Self::places(panel, ui.paint.scale, part, self.middle, size);
                        let open = ui.appear(id(&self.path.to_string_lossy()) ^ 128, 15.0);
                        let to = self.on_its_way(to, open);
                        ui.paint.inside(panel, 12.0, (open * 1.6).min(1.0), || ui.paint.part(&picture, from, to, part < 2.0));
                    }
                    None => ui.paint.text("This picture is too big to show here", panel, NORMAL, Align::Center, SOFT),
                }
            }
        }
        ui.paint.outline(panel, 12.0, 1.0, white(0.1));

        for (place, icon, touch) in arrows {
            let over = ui.glide(id(icon) ^ 2, touch.is_over as u8 as f32, 24.0);
            ui.paint.fill(place, 20.0, DARK.with(0.78));
            ui.paint.fill(place, 20.0, rgb(0x4A4150).with(over));
            ui.paint.outline(place, 20.0, 1.0, white(0.16));
            ui.paint.text(icon, place, Font::icons(14.0), Align::Center, TEXT);
            if touch.has_focus {
                ui.focus_ring(place, 20.0);
            }
        }
        shown
    }

    /// Where the picture is while it's opening. `part` goes from 0 to 1.
    fn on_its_way(&self, to: Rect, part: f32) -> Rect {
        let start = match self.came {
            From::Side(side) => to.shift(side * 48.0, 0.0),
            // As big as the small one, in the same place
            From::Small(small) => {
                let size = (small.w / to.w).max(small.h / to.h);
                rect(small.x + (small.w - to.w * size) / 2.0, small.middle() - to.h * size / 2.0, to.w * size, to.h * size)
            }
        };
        let mix = |a: f32, b: f32| a + (b - a) * part;
        rect(mix(start.x, to.x), mix(start.y, to.y), mix(start.w, to.w), mix(start.h, to.h))
    }

    /// Lets the mouse zoom and move the picture. Returns how big one pixel is on the screen.
    fn move_around(&mut self, ui: &mut Ui, panel: Rect, size: (u32, u32), is_on_arrow: bool) -> f32 {
        let scale = ui.paint.scale;
        let whole = (panel.w * scale / size.0 as f32).min(panel.h * scale / size.1 as f32).min(1.0);
        let most = (CLOSEST / whole).max(1.0);
        let mouse = ui.mouse();
        // From the middle of the panel, in real pixels
        let away = ((mouse.0 - panel.x - panel.w / 2.0) * scale, (mouse.1 - panel.middle()) * scale);

        let can_move = self.goal > 1.001;
        let pointer = if can_move { Pointer::Move } else if whole < 1.0 { Pointer::Hand } else { Pointer::Arrow };
        let touch = ui.touch(PICTURE, if is_on_arrow { rect(0.0, 0.0, 0.0, 0.0) } else { panel }, pointer);
        ui.skip_with_tab();
        if touch.is_down {
            let (before, has_moved) = self.held.unwrap_or((mouse, false));
            let by = (mouse.0 - before.0, mouse.1 - before.1);
            if has_moved || by.0.abs() + by.1.abs() > 3.0 {
                let part = whole * self.zoom;
                self.middle = (self.middle.0 - by.0 * scale / part, self.middle.1 - by.1 * scale / part);
                self.held = Some((mouse, true));
            } else {
                self.held = Some((before, false));
            }
        }
        if touch.is_clicked && !self.held.is_some_and(|(_, has_moved)| has_moved) && whole < 1.0 {
            // A click goes from the whole picture to its real size, and back.
            (self.goal, self.anchor) = (if can_move { 1.0 } else { 1.0 / whole }, away);
        }
        if !touch.is_down || touch.is_clicked {
            self.held = None;
        }
        if let Some(Event::Wheel(turns)) = ui.event()
            && panel.has(mouse)
        {
            (self.goal, self.anchor) = (self.goal * 1.2f32.powf(turns), away);
        }
        self.goal = self.goal.clamp(1.0, most);
        let zoom = ui.glide(id("zoom"), self.goal, 22.0);
        if zoom != self.zoom {
            // What's under the mouse stays there.
            let (old, new, away) = (whole * self.zoom, whole * zoom, self.anchor);
            self.middle = (self.middle.0 + away.0 / old - away.0 / new, self.middle.1 + away.1 / old - away.1 / new);
            self.zoom = zoom;
        }
        let part = whole * self.zoom;
        let keep = |at: f32, length: u32, room: f32| {
            let (length, half) = (length as f32, room * scale / part / 2.0);
            if half * 2.0 >= length { length / 2.0 } else { at.clamp(half, length - half) }
        };
        self.middle = (keep(self.middle.0, size.0, panel.w), keep(self.middle.1, size.1, panel.h));
        part
    }

    /// Which part of the picture is visible, and where that goes.
    fn places(panel: Rect, scale: f32, part: f32, middle: (f32, f32), size: (u32, u32)) -> (Rect, Rect) {
        let half = (panel.w * scale / part / 2.0, panel.h * scale / part / 2.0);
        let (left, top) = ((middle.0 - half.0).max(0.0), (middle.1 - half.1).max(0.0));
        let from = rect(left, top, (middle.0 + half.0).min(size.0 as f32) - left, (middle.1 + half.1).min(size.1 as f32) - top);
        // On whole pixels, so a picture in its real size stays sharp
        let place = |at: f32| (at * scale).round() / scale;
        let to = rect(place(panel.x + panel.w / 2.0 + (left - middle.0) * part / scale), place(panel.middle() + (top - middle.1) * part / scale), from.w * part / scale, from.h * part / scale);
        (from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_right_part() {
        let panel = rect(100.0, 50.0, 400.0, 300.0);
        // The whole picture, in the middle
        let (from, to) = Viewer::places(panel, 1.0, 0.5, (400.0, 200.0), (800, 400));
        assert_eq!((from.x, from.y, from.w, from.h), (0.0, 0.0, 800.0, 400.0));
        assert_eq!((to.x, to.y, to.w, to.h), (100.0, 100.0, 400.0, 200.0));
        // Zoomed in, on a screen with bigger letters
        let (from, to) = Viewer::places(panel, 2.0, 4.0, (400.0, 200.0), (800, 400));
        assert_eq!((from.x, from.y, from.w, from.h), (300.0, 125.0, 200.0, 150.0));
        assert_eq!((to.x, to.y, to.w, to.h), (100.0, 50.0, 400.0, 300.0));
    }
}
