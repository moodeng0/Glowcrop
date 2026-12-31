//! What you see after pressing Print Screen: the frozen screen, where you pick a part and draw on it.

use super::{DARK, color_picker::ColorPicker};
use crate::{
    app::{Shared, Wish},
    capture::{
        marks::{Mark, Tool, between},
        screen::Shot,
    },
    settings::{Mode, Settings, THICKNESS, to_hex},
    ui::{Event, Id, Key, Pointer, Role, Tips, Ui, id, paint::*, widgets::*, window::View},
};
use std::{path::PathBuf, rc::Rc};
use windows_numerics::Matrix3x2;

/// What should happen to a finished screenshot.
pub enum Job {
    Picture { pixels: Pixels, copies: bool, saves: Saves },
    /// Copy the words in it
    Words(Pixels),
    Color(Color),
}

pub enum Saves {
    /// Only if you want to keep every copy
    IfWanted,
    InFolder,
    /// Somewhere you still have to pick
    Ask,
    As(PathBuf),
}

/// What the mouse is doing while its button is down.
enum Drag {
    /// Picking a new area
    New { from: (f32, f32) },
    Freehand,
    /// Clicking a window or screen
    Pick,
    Move { last: (f32, f32) },
    /// Moving one or two sides. The numbers are the sides across from those, which stay.
    Side { x: Option<f32>, y: Option<f32> },
    Mark(Mark),
    /// Putting new words in place
    Words,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Copy,
    Save,
    SaveAs,
    Read,
}

pub struct OverlayView {
    settings: Shared<Settings>,
    shot: Rc<Shot>,
    outbox: Shared<Option<Job>>,
    mode: Mode,
    /// An area is picked, and the tools are there
    is_editing: bool,
    /// In real pixels, like everything that belongs to the picture
    area: Rect,
    /// The shape you drew around something. Empty for a normal box.
    path: Vec<(f32, f32)>,
    drag: Option<Drag>,
    tool: Option<Tool>,
    color: Color,
    thickness: f64,
    marks: Vec<Mark>,
    undone: Vec<Mark>,
    typing: Option<Mark>,
    shows_colors: bool,
    picker: ColorPicker,
    time: f32,
    is_changed: bool,
}

/// Where the bars are. They're only there when you're not dragging.
#[derive(Clone, Copy, Default)]
struct Bars {
    modes: Option<Rect>,
    tools: Option<Rect>,
    actions: Option<Rect>,
    colors: Option<Rect>,
}

const CANVAS: Id = id("the picture");
const CELL: f32 = 32.0;
const PAD: f32 = 5.0;
const SPLIT: f32 = 9.0;
const BAR: f32 = CELL + 2.0 * PAD;
const COPY: f32 = 80.0;
const MODE: f32 = 98.0;
const COLORS: (f32, f32) = (256.0, ColorPicker::HEIGHT + 68.0);

impl OverlayView {
    pub fn new(settings: Shared<Settings>, shot: Rc<Shot>, outbox: Shared<Option<Job>>) -> Self {
        let (mode, color, thickness) = {
            let settings = settings.borrow();
            (settings.mode, settings.color(), settings.thickness())
        };
        let mut view = Self {
            settings,
            outbox,
            mode,
            is_editing: false,
            area: Rect::default(),
            path: Vec::new(),
            drag: None,
            tool: None,
            color,
            thickness,
            marks: Vec::new(),
            undone: Vec::new(),
            typing: None,
            shows_colors: false,
            picker: ColorPicker::new(color),
            time: 0.0,
            is_changed: false,
            shot,
        };
        view.use_only_screen();
        view
    }

    /// With one screen there's nothing to choose, so it's picked right away.
    fn use_only_screen(&mut self) {
        if self.mode == Mode::Screen && self.shot.monitors.len() == 1 {
            self.pick(self.shot.monitors[0].area);
        }
    }

    fn pick(&mut self, area: Rect) {
        self.area = area.overlap(&self.shot.area());
        self.path.clear();
        self.is_editing = true;
    }

    /// Back to picking an area. What you drew is gone.
    fn start_over(&mut self) {
        (self.is_editing, self.tool, self.typing, self.shows_colors) = (false, None, None, false);
        self.marks.clear();
        self.undone.clear();
        self.path.clear();
    }

    /// Lines are as thick as they look, also on a screen with bigger letters.
    fn real_thickness(&self, scale: f32) -> f32 {
        self.thickness as f32 * scale
    }

    // ---- The mouse on the picture ----

    /// Which sides are under the mouse: -1 for left or top, 1 for right or bottom.
    fn side_at(&self, at: (f32, f32), scale: f32) -> (i32, i32) {
        let outside = 8.0 * scale;
        let inside = if self.tool.is_some() { 2.0 * scale } else { outside.min(self.area.w / 3.0).min(self.area.h / 3.0) };
        if !self.is_editing || !self.path.is_empty() || !self.area.inset(-outside).has(at) {
            return (0, 0);
        }
        let near = |at: f32, least: f32, most: f32| {
            if at < least + inside {
                -1
            } else if at > most - inside {
                1
            } else {
                0
            }
        };
        (near(at.0, self.area.x, self.area.right()), near(at.1, self.area.y, self.area.bottom()))
    }

    fn pointer_at(&self, at: (f32, f32), scale: f32) -> Pointer {
        match &self.drag {
            Some(Drag::Side { x, y }) => {
                // Where the mouse is compared to the corner that stays
                return match (x, y) {
                    (Some(x), Some(y)) if (at.0 < *x) == (at.1 < *y) => Pointer::Falling,
                    (Some(_), Some(_)) => Pointer::Rising,
                    (Some(_), None) => Pointer::Across,
                    _ => Pointer::UpDown,
                };
            }
            Some(Drag::Move { .. } | Drag::Words) => return Pointer::Move,
            Some(_) => return Pointer::Cross,
            None => {}
        }
        if !self.is_editing {
            return if matches!(self.mode, Mode::Window | Mode::Screen) { Pointer::Hand } else { Pointer::Cross };
        }
        match self.side_at(at, scale) {
            (0, 0) => {}
            (0, _) => return Pointer::UpDown,
            (_, 0) => return Pointer::Across,
            (x, y) => return if x == y { Pointer::Falling } else { Pointer::Rising },
        }
        match self.tool {
            Some(_) if !self.area.has(at) => Pointer::Arrow,
            Some(Tool::Text) => Pointer::Letters,
            None if self.area.has(at) => Pointer::Move,
            _ => Pointer::Cross,
        }
    }

    fn press(&mut self, at: (f32, f32), scale: f32) {
        self.finish_typing();
        self.shows_colors = false;
        if !self.is_editing {
            self.drag = Some(match self.mode {
                Mode::Area => {
                    self.area = Rect::default();
                    Drag::New { from: at }
                }
                Mode::Window | Mode::Screen => Drag::Pick,
                Mode::Freehand => {
                    self.path = vec![at];
                    Drag::Freehand
                }
            });
            return;
        }
        let (x, y) = self.side_at(at, scale);
        if (x, y) != (0, 0) {
            let across = |side: i32, least: f32, most: f32| [Some(most), None, Some(least)][(side + 1) as usize];
            self.drag = Some(Drag::Side { x: across(x, self.area.x, self.area.right()), y: across(y, self.area.y, self.area.bottom()) });
            return;
        }
        let is_inside = self.area.has(at);
        self.drag = match self.tool {
            Some(_) if !is_inside => None,
            Some(tool) => {
                let mut mark = Mark::new(tool, self.color, self.real_thickness(scale), at);
                match tool {
                    Tool::Text => {
                        self.typing = Some(mark);
                        self.move_words(at);
                        self.time = 0.0;
                        Some(Drag::Words)
                    }
                    Tool::Number => {
                        let used = self.marks.iter().filter(|m| m.tool == Tool::Number).count();
                        mark.words = (used + 1).to_string();
                        Some(Drag::Mark(mark))
                    }
                    _ => Some(Drag::Mark(mark)),
                }
            }
            None if is_inside => Some(Drag::Move { last: at }),
            None => Some(Drag::New { from: at }),
        };
    }

    /// The mouse points at the middle of the first line.
    fn move_words(&mut self, at: (f32, f32)) {
        if let Some(words) = &mut self.typing {
            let half = words.font().size * 0.67;
            words.points[0] = (at.0, at.1 - half);
        }
    }

    fn drag_to(&mut self, at: (f32, f32), is_straight: bool) {
        let whole = self.shot.area();
        // The mouse never gets past the last pixel, but the area should include it.
        let reach = |at: f32, most: f32| if at >= most - 1.0 { most } else { at.max(0.0) };
        let end = (reach(at.0, whole.w), reach(at.1, whole.h));
        match &mut self.drag {
            Some(Drag::New { from }) => {
                // A click on its own isn't a new area yet.
                let from = *from;
                let area = between(from, end);
                if area.w.max(area.h) >= 4.0 {
                    let to = if is_straight { crate::capture::marks::straighten(Tool::Box, from, end) } else { end };
                    self.area = between(from, to).overlap(&whole);
                    self.path.clear();
                } else if !self.is_editing {
                    self.area = Rect::default();
                }
            }
            Some(Drag::Freehand) => {
                if self.path.last().is_none_or(|last| (last.0 - end.0).hypot(last.1 - end.1) >= 2.0) {
                    self.path.push(end);
                }
            }
            Some(Drag::Move { last }) => {
                let x = (at.0 - last.0).clamp(-self.area.x, whole.w - self.area.right());
                let y = (at.1 - last.1).clamp(-self.area.y, whole.h - self.area.bottom());
                *last = (last.0 + x, last.1 + y);
                self.move_area(x, y);
            }
            Some(Drag::Side { x, y }) => {
                let (x1, x2) = x.map_or((self.area.x, self.area.right()), |stays| (stays, end.0));
                let (y1, y2) = y.map_or((self.area.y, self.area.bottom()), |stays| (stays, end.1));
                let new = between((x1, y1), (x2, y2));
                self.area = rect(new.x.min(whole.w - 1.0), new.y.min(whole.h - 1.0), new.w.max(1.0), new.h.max(1.0));
            }
            Some(Drag::Mark(mark)) => mark.stretch(at, is_straight),
            Some(Drag::Words) => self.move_words(at),
            Some(Drag::Pick) | None => {}
        }
    }

    fn move_area(&mut self, x: f32, y: f32) {
        self.area = self.area.shift(x, y);
        self.path.iter_mut().for_each(|p| *p = (p.0 + x, p.1 + y));
    }

    /// True if a new area was picked just now.
    fn release(&mut self, at: (f32, f32)) -> bool {
        match self.drag.take() {
            Some(Drag::New { from }) => {
                if between(from, at).w.max(between(from, at).h) < 4.0 {
                    if self.is_editing {
                        return false; // only a click next to the area
                    }
                    self.pick(self.shot.window_at(at));
                }
                self.is_editing = true;
                return true;
            }
            Some(Drag::Pick) => {
                let area = if self.mode == Mode::Window { self.shot.window_at(at) } else { self.shot.monitor_at(at).area };
                self.pick(area);
                return true;
            }
            Some(Drag::Freehand) => {
                let (mut least, mut most) = (at, at);
                for &(x, y) in &self.path {
                    (least, most) = ((least.0.min(x), least.1.min(y)), (most.0.max(x), most.1.max(y)));
                }
                let area = between((least.0.floor(), least.1.floor()), (most.0.ceil(), most.1.ceil())).overlap(&self.shot.area());
                if self.path.len() < 3 || area.w < 4.0 || area.h < 4.0 {
                    self.path.clear();
                    return false;
                }
                (self.area, self.is_editing) = (area, true);
                return true;
            }
            Some(Drag::Mark(mark)) if mark.is_something() => self.add(mark),
            _ => {}
        }
        false
    }

    fn add(&mut self, mark: Mark) {
        self.marks.push(mark);
        self.undone.clear();
    }

    fn finish_typing(&mut self) {
        if let Some(words) = self.typing.take().filter(Mark::is_something) {
            self.add(words);
        }
    }

    fn undo(&mut self) {
        if self.typing.take().is_none() {
            self.undone.extend(self.marks.pop());
        }
    }

    fn redo(&mut self) {
        self.finish_typing();
        self.marks.extend(self.undone.pop());
    }

    // ---- The keyboard ----

    fn react_to_keys(&mut self, ui: &mut Ui, picture: &Picture) {
        let Some(event) = ui.event() else { return };
        if let (Some(words), Event::Letter(_) | Event::Key(..)) = (&mut self.typing, event) {
            ui.focus(CANVAS);
            self.time = 0.0;
            match event {
                Event::Letter(letter) if !letter.is_control() => return words.words.push(letter),
                Event::Key(Key::Enter, _) => return words.words.push('\n'),
                Event::Key(Key::Backspace, _) => {
                    words.words.pop();
                    return;
                }
                Event::Key(Key::Command('V'), _) => return words.words.push_str(&crate::system::paste().replace('\r', "")),
                Event::Key(Key::Escape, _) => return self.finish_typing(),
                Event::Key(Key::Command(_), _) => {}
                _ => return,
            }
        }
        // Someone who's typing a color code needs all keys there, a slider or a button only some.
        let is_here = match event {
            Event::Letter(_) | Event::Key(Key::Command(_), _) => ui.state.focus() != ColorPicker::CODE,
            _ => ui.state.focus() == 0 || ui.state.focus() == CANVAS,
        };
        match event {
            Event::Key(Key::Escape, _) if self.shows_colors => {
                self.shows_colors = false;
                ui.focus(CANVAS);
            }
            Event::Key(Key::Escape, _) => ui.wish(Wish::Close),
            Event::Back(..) if self.drag.is_none() => match self.is_editing && self.mode != Mode::Screen {
                true => self.start_over(),
                false => ui.wish(Wish::Close),
            },
            _ if !is_here => {}
            Event::Key(Key::Command('X'), _) => ui.wish(Wish::Close),
            Event::Key(Key::Command('A'), _) if self.drag.is_none() => {
                let middle = if self.is_editing { (self.area.x + self.area.w / 2.0, self.area.middle()) } else { self.mouse(ui) };
                self.pick(self.shot.monitor_at(middle).area);
            }
            Event::Letter('c' | 'C') if !self.is_editing => {
                *self.outbox.borrow_mut() = Some(Job::Color(self.shot.color_at(self.mouse(ui))));
                ui.wish(Wish::Finish);
            }
            _ if !self.is_editing || self.drag.is_some() => {}
            Event::Key(Key::Enter | Key::Command('C'), _) => self.finish(ui, picture, End::Copy),
            Event::Key(Key::Command('S'), shift) => self.finish(ui, picture, if shift { End::SaveAs } else { End::Save }),
            Event::Key(Key::Command('T'), _) => self.finish(ui, picture, End::Read),
            Event::Key(Key::Command('Z'), false) => self.undo(),
            Event::Key(Key::Command('Z' | 'Y'), _) => self.redo(),
            Event::Key(key @ (Key::Left | Key::Right | Key::Up | Key::Down), shift) => self.nudge(key, shift),
            Event::Letter(letter) => {
                if let Some((tool, ..)) = Tool::ALL.iter().find(|(.., key)| letter.eq_ignore_ascii_case(key)) {
                    self.tool = (self.tool != Some(*tool)).then_some(*tool);
                }
            }
            Event::Wheel(turns) if self.tool.is_some() => self.set_thickness(self.thickness + turns as f64),
            _ => {}
        }
    }

    /// One pixel at a time. With Shift, the right and bottom sides move instead of the whole area.
    fn nudge(&mut self, key: Key, is_growing: bool) {
        let whole = self.shot.area();
        let (x, y): (f32, f32) = match key {
            Key::Left => (-1.0, 0.0),
            Key::Right => (1.0, 0.0),
            Key::Up => (0.0, -1.0),
            _ => (0.0, 1.0),
        };
        if !is_growing {
            self.move_area(x.clamp(-self.area.x, whole.w - self.area.right()), y.clamp(-self.area.y, whole.h - self.area.bottom()));
        } else if self.path.is_empty() {
            self.area.w = (self.area.w + x).clamp(1.0, whole.w - self.area.x);
            self.area.h = (self.area.h + y).clamp(1.0, whole.h - self.area.y);
        }
    }

    fn set_thickness(&mut self, thickness: f64) {
        let before = self.thickness;
        self.thickness = thickness.clamp(THICKNESS.0, THICKNESS.1);
        self.is_changed = true;
        if let Some(words) = &mut self.typing {
            words.thickness *= (self.thickness / before) as f32;
        }
    }

    // ---- The finished picture ----

    /// The area with everything you drew on it, exactly as big as it is on the screen.
    fn finished(&self, paint: &Painter, picture: &Picture) -> Option<Pixels> {
        let area = self.area;
        let done = paint.make(area.w as u32, area.h as u32, |on| {
            on.moved(Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: -area.x, m32: -area.y }, || {
                let draw = || {
                    on.picture(picture, self.shot.area(), 1.0);
                    self.marks.iter().for_each(|mark| mark.draw(on, &self.shot));
                };
                if self.path.is_empty() { draw() } else { on.cut_out(&self.path, area, draw) }
            });
        });
        done.and_then(|picture| paint.to_pixels(&picture)).ok()
    }

    fn finish(&mut self, ui: &mut Ui, picture: &Picture, end: End) {
        self.finish_typing();
        let Some(pixels) = self.finished(ui.paint, picture) else { return };
        *self.outbox.borrow_mut() = Some(match end {
            End::Copy => Job::Picture { pixels, copies: true, saves: Saves::IfWanted },
            End::Save => Job::Picture { pixels, copies: true, saves: Saves::InFolder },
            End::SaveAs => Job::Picture { pixels, copies: false, saves: Saves::Ask },
            End::Read => Job::Words(pixels),
        });
        ui.wish(Wish::Finish);
    }

    // ---- Drawing the screen ----

    /// Where the mouse is, in real pixels.
    fn mouse(&self, ui: &Ui) -> (f32, f32) {
        let (x, y) = ui.mouse();
        ((x * ui.paint.scale).round(), (y * ui.paint.scale).round())
    }

    /// Draws in the picture's own pixels.
    fn in_pixels(paint: &Painter, draw: impl FnOnce()) {
        let scale = 1.0 / paint.scale;
        paint.moved(Matrix3x2 { m11: scale, m12: 0.0, m21: 0.0, m22: scale, m31: 0.0, m32: 0.0 }, draw);
    }

    fn draw_screen(&mut self, ui: &mut Ui, picture: &Picture) {
        let paint = ui.paint;
        let scale = paint.scale;
        let whole = self.shot.area();
        let at = self.mouse(ui);
        Self::in_pixels(paint, || paint.picture(picture, whole, 1.0));

        let is_new = matches!(self.drag, Some(Drag::New { .. })) && !self.area_is_empty();
        let dark = ui.glide(id("dark"), if self.is_editing || is_new { 0.55 } else { 0.4 }, 16.0) * ui.appear(id("getting dark"), 16.0);
        let shows_area = self.is_editing || is_new;
        if shows_area && self.path.is_empty() {
            Self::in_pixels(paint, || paint.inside(self.area, 0.0, 1.0, || self.draw_marks(ui)));
            self.darken_around(paint, self.area, dark);
            self.draw_edge(ui, self.design(self.area, scale));
        } else if self.is_editing {
            paint.fill(rect(0.0, 0.0, ui.width, ui.height), 0.0, black(dark));
            Self::in_pixels(paint, || {
                paint.cut_out(&self.path, self.area, || {
                    paint.picture(picture, whole, 1.0);
                    self.draw_marks(ui);
                });
                paint.stroke(&self.path, 2.0 * scale, false, true, Ink::corner_to_corner(self.area, &ACCENT));
            });
        } else if self.drag_allows_hover(ui) && (matches!(self.mode, Mode::Window | Mode::Screen) || self.mode == Mode::Area && self.drag.is_none()) {
            // Shows what a click would pick
            let under = if self.mode == Mode::Screen { self.shot.monitor_at(at).area } else { self.shot.window_at(at) };
            let mut glide = |name: &str, to: f32| ui.glide(id(name), to, 26.0).round();
            let (x, y) = (glide("left", under.x), glide("top", under.y));
            let under = rect(x, y, glide("right", under.right()) - x, glide("bottom", under.bottom()) - y);
            self.darken_around(paint, under, dark);
            let area = self.design(under, scale);
            if self.mode == Mode::Area {
                // Only a hint, because most of the time you'll drag.
                paint.fill(area, 0.0, black(dark * 0.55));
                paint.outline(area, 2.0, 1.5, white(0.5));
            } else {
                paint.glow(area, 2.0, 16.0, &ACCENT, 0.4);
                paint.outline(area, 2.0, 3.0, Ink::corner_to_corner(area, &ACCENT));
            }
        } else {
            paint.fill(rect(0.0, 0.0, ui.width, ui.height), 0.0, black(dark));
            if self.path.len() > 1 {
                Self::in_pixels(paint, || paint.stroke(&self.path, 2.5 * scale, false, false, Ink::corner_to_corner(whole, &ACCENT)));
            }
        }
    }

    fn area_is_empty(&self) -> bool {
        self.area.w < 1.0 || self.area.h < 1.0
    }

    fn drag_allows_hover(&self, ui: &Ui) -> bool {
        self.shot.area().has(self.mouse(ui))
    }

    fn design(&self, area: Rect, scale: f32) -> Rect {
        rect(area.x / scale, area.y / scale, area.w / scale, area.h / scale)
    }

    fn darken_around(&self, paint: &Painter, area: Rect, dark: f32) {
        let whole = self.shot.area();
        let parts = [
            rect(0.0, 0.0, whole.w, area.y),
            rect(0.0, area.bottom(), whole.w, whole.h - area.bottom()),
            rect(0.0, area.y, area.x, area.h),
            rect(area.right(), area.y, whole.w - area.right(), area.h),
        ];
        Self::in_pixels(paint, || parts.into_iter().filter(|p| p.w > 0.0 && p.h > 0.0).for_each(|part| paint.fill(part, 0.0, black(dark))));
    }

    fn draw_marks(&self, ui: &Ui) {
        let paint = ui.paint;
        self.marks.iter().for_each(|mark| mark.draw(paint, &self.shot));
        if let Some(Drag::Mark(mark)) = &self.drag {
            mark.draw(paint, &self.shot);
        }
        if let Some(words) = &self.typing {
            words.draw(paint, &self.shot);
            let font = words.font();
            let (wide, tall) = paint.measure(if words.words.is_empty() { " " } else { &words.words }, font);
            // An empty last line counts too.
            let lines = words.words.split('\n').count() as f32;
            let line = paint.measure("A", font).1;
            let tall = tall.max(line * lines);
            let last = paint.measure(words.words.rsplit('\n').next().unwrap_or_default(), font).0;
            let (x, y) = words.points[0];
            let room = 6.0 * paint.scale;
            let wide = wide.max(font.size * 2.0);
            paint.outline(rect(x - room, y - room / 2.0, wide + 2.0 * room, tall + room), 6.0 * paint.scale, paint.scale, white(0.55));
            if self.time % (2.0 * BLINK) < BLINK {
                paint.fill(rect(x + last + paint.scale, y + line * (lines - 1.0) + line * 0.12, 2.0 * paint.scale, line * 0.76), 0.0, words.color);
            }
        }
    }

    /// The glowing line, the round grips and the size.
    fn draw_edge(&self, ui: &Ui, area: Rect) {
        let paint = ui.paint;
        let line = area.inset(-1.5);
        paint.glow(line, 1.0, 14.0, &ACCENT, 0.32);
        paint.outline(line, 1.0, 1.5, Ink::corner_to_corner(line, &ACCENT));
        if self.is_editing && !matches!(self.drag, Some(Drag::New { .. } | Drag::Mark(_))) {
            let (left, middle, right) = (line.x + 0.75, line.x + line.w / 2.0, line.right() - 0.75);
            let (top, center, bottom) = (line.y + 0.75, line.middle(), line.bottom() - 0.75);
            let mut grips = vec![(left, top), (right, top), (left, bottom), (right, bottom)];
            if area.w > 60.0 {
                grips.extend([(middle, top), (middle, bottom)]);
            }
            if area.h > 60.0 {
                grips.extend([(left, center), (right, center)]);
            }
            for (x, y) in grips {
                let across = ((x - line.x) / line.w.max(1.0) + (y - line.y) / line.h.max(1.0)) / 2.0;
                paint.dot(x, y, 10.0, black(0.3));
                paint.dot(x, y, 9.0, white(1.0));
                paint.dot(x, y, 5.0, mix(across));
            }
        }
        let words = format!("{:.0} × {:.0}", self.area.w, self.area.h);
        let (wide, _) = paint.measure(&words, STRONG);
        let y = if area.y >= 36.0 { area.y - 34.0 } else { area.y + 10.0 };
        let label = rect(if area.y >= 36.0 { area.x } else { area.x + 10.0 }, y, wide.ceil() + 20.0, 24.0);
        paint.fill(label, 12.0, DARK.with(0.86));
        paint.outline(label, 12.0, 1.0, white(0.14));
        paint.text(&words, label, STRONG, Align::Center, TEXT);
    }

    /// Shows the pixels around the mouse, so you can start in exactly the right place.
    fn draw_magnifier(&self, ui: &Ui, picture: &Picture) {
        const DOTS: f32 = 15.0;
        const SIZE: f32 = 120.0;
        const WORDS: f32 = 46.0;
        let (paint, at) = (ui.paint, self.mouse(ui));
        let screen = self.design(self.shot.monitor_at(at).area, paint.scale);
        let (x, y) = ui.mouse();
        let x = if x + 24.0 + SIZE > screen.right() { x - 24.0 - SIZE } else { x + 24.0 };
        let y = if y + 24.0 + SIZE + WORDS > screen.bottom() { y - 24.0 - SIZE - WORDS } else { y + 24.0 };
        let all = rect(x, y, SIZE, SIZE + WORDS);
        let view = rect(x, y, SIZE, SIZE);
        paint.shadow(all, 12.0);
        paint.inside(all, 12.0, 1.0, || {
            paint.fill(all, 0.0, DARK);
            // Near the edge of the screen a part of the view stays empty.
            let from = rect(at.0 - (DOTS - 1.0) / 2.0, at.1 - (DOTS - 1.0) / 2.0, DOTS, DOTS);
            let there = from.overlap(&self.shot.area());
            let dot = SIZE / DOTS;
            let to = rect(x + (there.x - from.x) * dot, y + (there.y - from.y) * dot, there.w * dot, there.h * dot);
            paint.part(picture, there, to, false);
            let middle = (DOTS - 1.0) / 2.0 * dot;
            for lane in [rect(view.x, view.y + middle, SIZE, dot), rect(view.x + middle, view.y, dot, SIZE)] {
                paint.fill(lane, 0.0, ACCENT[1].1.with(0.22));
            }
            let here = rect(view.x + middle, view.y + middle, dot, dot);
            paint.outline(here.inset(-1.5), 1.0, 1.5, black(0.6));
            paint.outline(here.inset(-0.5), 0.5, 1.5, white(1.0));
        });
        paint.outline(all, 12.0, 1.0, white(0.22));
        let color = self.shot.color_at(at);
        let row = rect(x + 10.0, y + SIZE + 6.0, SIZE - 20.0, 18.0);
        paint.fill(rect(row.x, row.y + 2.0, 14.0, 14.0), 4.0, color);
        paint.outline(rect(row.x, row.y + 2.0, 14.0, 14.0), 4.0, 1.0, white(0.3));
        paint.text(&to_hex(color), rect(row.x + 21.0, row.y, 80.0, 18.0), Font::semibold(12.0), Align::Left, TEXT);
        paint.text(&format!("{:.0}, {:.0}", at.0 + self.shot.start.0 as f32, at.1 + self.shot.start.1 as f32), rect(row.x, row.y + 17.0, row.w, 16.0), Font::new(11.0), Align::Left, SOFT);
    }

    // ---- The bars ----

    fn place_bars(&self, scale: f32) -> Bars {
        let mut bars = Bars::default();
        if self.drag.as_ref().is_some_and(|drag| !matches!(drag, Drag::Words)) {
            return bars;
        }
        if !self.is_editing {
            let screen = self.design(self.shot.monitors[self.shot.current].area, scale);
            let wide = 4.0 * MODE + SPLIT + CELL + 2.0 * PAD;
            bars.modes = Some(rect(screen.x + ((screen.w - wide) / 2.0).round(), screen.y + 18.0, wide, BAR));
            return bars;
        }
        let area = self.design(self.area, scale);
        let middle = (self.area.x + self.area.w / 2.0, self.area.middle());
        let room = self.design(self.shot.monitor_at(middle).area, scale).inset(10.0);
        let keep = |at: f32, least: f32, most: f32| at.min(most).max(least).round();
        const GAP: f32 = 12.0;

        // Below the area, or in it if it goes down to the bottom of the screen
        let wide = 4.0 * CELL + SPLIT + COPY + PAD + 2.0 * PAD;
        let below = area.bottom() + GAP;
        let above = area.y - GAP - BAR;
        let y = if below + BAR <= room.bottom() {
            below
        } else if area.h < 180.0 && above >= room.y {
            above
        } else {
            area.bottom() - GAP - BAR
        };
        let actions = rect(keep(area.right() - wide, room.x, room.right() - wide), keep(y, room.y, room.bottom() - BAR), wide, BAR);

        // Next to the area, or in it if it goes from left to right
        let tall = 12.0 * CELL + 2.0 * SPLIT + 2.0 * PAD;
        let x = if area.right() + GAP + BAR <= room.right() {
            area.right() + GAP
        } else if area.x - GAP - BAR >= room.x {
            area.x - GAP - BAR
        } else {
            area.right() - GAP - BAR
        };
        let mut tools = rect(keep(x, room.x, room.right() - BAR), keep(area.bottom() - tall, room.y, room.bottom() - tall), BAR, tall);
        if touches(&tools, &actions) {
            if actions.y - 8.0 - tall >= room.y {
                tools.y = (actions.y - 8.0 - tall).round();
            } else {
                let left = actions.x - 8.0 - BAR;
                tools.x = if left >= room.x { left } else { keep(actions.right() + 8.0, room.x, room.right() - BAR) };
            }
        }
        (bars.actions, bars.tools) = (Some(actions), Some(tools));

        if self.shows_colors {
            let (w, h) = COLORS;
            // Next to the button if that's free, and otherwise the first place where it covers nothing
            let middle = keep(self.color_cell(tools).middle() - h / 2.0, room.y, room.bottom() - h);
            let columns = [tools.x - 8.0 - w, tools.right() + 8.0, actions.x - 8.0 - w, actions.right() + 8.0];
            let spots = columns.into_iter().flat_map(|x| [middle, actions.y - 8.0 - h, actions.bottom() + 8.0].map(|y| rect(x.round(), y.round(), w, h)));
            let is_free = |spot: &Rect| spot.overlap(&room) == *spot && !touches(spot, &tools) && !touches(spot, &actions);
            bars.colors = spots.clone().find(is_free).or(Some(rect(keep(columns[0], room.x, room.right() - w), middle, w, h)));
        }
        bars
    }

    fn color_cell(&self, tools: Rect) -> Rect {
        rect(tools.x + PAD, tools.y + PAD + 9.0 * CELL + SPLIT, CELL, CELL)
    }

    /// Blurred glass with a shadow, made from the frozen screen behind it. It's drawn once for every place.
    fn glass(&self, ui: &Ui, picture: &Picture, area: Rect) {
        /// For the shadow
        const ROOM: f32 = 14.0;
        let (paint, scale) = (ui.paint, ui.paint.scale);
        let real = rect(area.x * scale, area.y * scale, area.w * scale, area.h * scale);
        // On whole pixels, or it would get blurry when it's copied to the screen.
        let (x, y) = ((real.x - ROOM * scale).floor(), (real.y - ROOM * scale).floor());
        let (w, h) = ((real.w + 2.0 * ROOM * scale).ceil() + 1.0, (real.h + 2.0 * ROOM * scale).ceil() + 1.0);
        let all = paint.keep(("glass", x as i32, y as i32, w as i32, h as i32), || {
            // Something this blurry looks the same at a quarter of the size.
            let (wide, tall) = ((real.w / 4.0).ceil(), (real.h / 4.0).ceil());
            let small = paint.make(wide as u32, tall as u32, |on| on.part(picture, real, rect(0.0, 0.0, wide, tall), true))?;
            let back = paint.make(wide as u32, tall as u32, |on| on.blurred(&small, 5.0))?;
            paint.make(w as u32, h as u32, |on| {
                on.moved(Matrix3x2 { m11: scale, m12: 0.0, m21: 0.0, m22: scale, m31: -x, m32: -y }, || {
                    on.shadow(area, 12.0);
                    on.inside(area, 12.0, 1.0, || {
                        on.picture(&back, area, 1.0);
                        on.fill(area, 0.0, DARK.with(0.82));
                    });
                    // A bit more light from above
                    on.outline(area, 12.0, 1.0, Ink::down(area, &[(0.0, white(0.26)), (0.5, white(0.12)), (1.0, white(0.12))]));
                });
            })
        });
        if let Some(all) = all {
            paint.picture(&all, rect(x / scale, y / scale, w / scale, h / scale), 1.0);
        }
    }

    /// A square button with a little drawing on it.
    fn cell(ui: &mut Ui, name: &'static str, area: Rect, is_on: bool, draw: impl FnOnce(&Painter, Rect, Color)) -> bool {
        let me = id(name);
        let touch = ui.touch(me, area, Pointer::Hand);
        if touch.is_down {
            ui.focus(CANVAS); // so Enter still copies
        }
        ui.describe(me, Role::Button, name, area, String::new(), is_on);
        let place = area.inset(1.5);
        let on = ui.glide(me ^ 2, is_on as u8 as f32, 24.0);
        let over = ui.glide(me ^ 4, (touch.is_over && !is_on) as u8 as f32, 28.0);
        ui.paint.fill(place, 8.0, CONTROL_OVER.with(CONTROL_OVER.a * over));
        if on > 0.0 {
            ui.paint.fill(place, 8.0, Ink::corner_to_corner(place, &ACCENT.map(|(at, c)| (at, c.with(on)))));
        }
        draw(ui.paint, area, TEXT.with(ui.strength()));
        if touch.has_focus {
            ui.focus_ring(place.inset(3.0), 6.0);
        }
        ui.tip(me, area, name, &touch);
        touch.is_clicked
    }

    fn draw_modes(&mut self, ui: &mut Ui, picture: &Picture, bar: Rect) {
        self.glass(ui, picture, bar);
        let icons = ["\u{F407}", "\u{F7ED}", "\u{E7F4}", "\u{F408}"];
        for (i, (mode, name)) in Mode::ALL.into_iter().enumerate() {
            let area = rect(bar.x + PAD + i as f32 * MODE, bar.y + PAD, MODE, CELL);
            let me = id(name);
            let touch = ui.touch(me, area, Pointer::Hand);
            ui.describe(me, Role::Choice, name, area, String::new(), self.mode == mode);
            let is_on = ui.glide(me ^ 2, (self.mode == mode) as u8 as f32, 24.0);
            let place = area.inset(1.5);
            let over = ui.glide(me ^ 4, (touch.is_over && self.mode != mode) as u8 as f32, 28.0);
            ui.paint.fill(place, 8.0, CONTROL_OVER.with(CONTROL_OVER.a * over));
            if is_on > 0.0 {
                ui.paint.fill(place, 8.0, Ink::corner_to_corner(place, &ACCENT.map(|(at, c)| (at, c.with(is_on)))));
            }
            let (wide, _) = ui.paint.measure(name, STRONG);
            let x = area.x + (area.w - wide - 23.0) / 2.0;
            ui.paint.text(icons[i], rect(x, area.y, 17.0, area.h), Font::icons(15.0), Align::Center, TEXT);
            ui.paint.text(name, rect(x + 23.0, area.y, wide + 4.0, area.h), STRONG, Align::Left, TEXT);
            if touch.has_focus {
                ui.focus_ring(place.inset(3.0), 6.0);
            }
            if touch.is_clicked {
                self.mode = mode;
                self.is_changed = true;
                ui.focus(CANVAS);
                self.use_only_screen();
                ui.again();
            }
        }
        let close = rect(bar.right() - PAD - CELL, bar.y + PAD, CELL, CELL);
        split(ui.paint, rect(close.x - SPLIT / 2.0 - 0.5, bar.y + 11.0, 1.0, BAR - 22.0));
        if Self::cell(ui, "Close (Esc)", close, false, |paint, area, color| paint.text("\u{E8BB}", area, Font::icons(11.0), Align::Center, color)) {
            ui.wish(Wish::Close);
        }
        let hint = match self.mode {
            Mode::Area => "Drag over a part of the screen, or click a window. Press C to copy a color.",
            Mode::Window => "Click a window.",
            Mode::Screen => "Click a screen.",
            Mode::Freehand => "Draw around something.",
        };
        let font = Font::new(12.0);
        let wide = ui.paint.measure(hint, font).0.ceil() + 24.0;
        let pill = rect(bar.x + ((bar.w - wide) / 2.0).round(), bar.bottom() + 8.0, wide, 24.0);
        ui.paint.fill(pill, 12.0, DARK.with(0.78));
        ui.paint.text(hint, pill, font, Align::Center, TEXT.with(0.85));
    }

    fn draw_tools(&mut self, ui: &mut Ui, picture: &Picture, bar: Rect) {
        self.glass(ui, picture, bar);
        ui.tips = if self.shows_colors { Tips::Hidden } else { Tips::Beside };
        let mut y = bar.y + PAD;
        for (tool, name, _) in Tool::ALL {
            if Self::cell(ui, name, rect(bar.x + PAD, y, CELL, CELL), self.tool == Some(tool), |paint, area, color| draw_tool(paint, tool, area, color)) {
                self.finish_typing();
                self.tool = (self.tool != Some(tool)).then_some(tool);
            }
            y += CELL;
        }
        split(ui.paint, rect(bar.x + 11.0, y + SPLIT / 2.0 - 0.5, BAR - 22.0, 1.0));
        y += SPLIT;
        let (color, size) = (self.color, 6.0 + self.thickness as f32 * 0.6);
        if Self::cell(ui, "Color and thickness", rect(bar.x + PAD, y, CELL, CELL), false, |paint, area, _| {
            let (x, y) = (area.x + CELL / 2.0, area.middle());
            paint.dot(x, y, 20.0, color);
            paint.ring(x, y, 20.0, 1.5, white(0.85));
            let is_light = color.r as f32 * 0.3 + color.g as f32 * 0.59 + color.b as f32 * 0.11 > 165.0;
            paint.dot(x, y, size * 0.55, if is_light { black(0.75) } else { white(0.9) });
        }) {
            self.shows_colors = !self.shows_colors;
        }
        y += CELL;
        split(ui.paint, rect(bar.x + 11.0, y + SPLIT / 2.0 - 0.5, BAR - 22.0, 1.0));
        y += SPLIT;
        let icon = |icon: &'static str| move |paint: &Painter, area: Rect, color: Color| paint.text(icon, area, Font::icons(14.0), Align::Center, color);
        let (can_undo, can_redo) = (!self.marks.is_empty() || self.typing.is_some(), !self.undone.is_empty());
        ui.enabled(can_undo, |ui| {
            if Self::cell(ui, "Undo (Ctrl + Z)", rect(bar.x + PAD, y, CELL, CELL), false, icon("\u{E7A7}")) {
                self.undo();
            }
        });
        ui.enabled(can_redo, |ui| {
            if Self::cell(ui, "Redo (Ctrl + Y)", rect(bar.x + PAD, y + CELL, CELL, CELL), false, icon("\u{E7A6}")) {
                self.redo();
            }
        });
        ui.tips = Tips::Below;
    }

    fn draw_actions(&mut self, ui: &mut Ui, picture: &Picture, bar: Rect) {
        self.glass(ui, picture, bar);
        let cell = |i: f32| rect(bar.x + PAD + i * CELL, bar.y + PAD, CELL, CELL);
        let icon = |icon: &'static str, size: f32| move |paint: &Painter, area: Rect, color: Color| paint.text(icon, area, Font::icons(size), Align::Center, color);
        let mut end = None;
        if Self::cell(ui, "Copy the text in it (Ctrl + T)", cell(0.0), false, draw_reader) {
            end = Some(End::Read);
        }
        if Self::cell(ui, "Save as… (Ctrl + Shift + S)", cell(1.0), false, icon("\u{E792}", 15.0)) {
            end = Some(End::SaveAs);
        }
        if Self::cell(ui, "Save and copy (Ctrl + S)", cell(2.0), false, icon("\u{E74E}", 15.0)) {
            end = Some(End::Save);
        }
        if ui.main_button("Copy", rect(cell(3.0).x + PAD, bar.y + PAD + 1.0, COPY, CELL - 2.0)) {
            end = Some(End::Copy);
        }
        let close = rect(bar.right() - PAD - CELL, bar.y + PAD, CELL, CELL);
        split(ui.paint, rect(close.x - SPLIT / 2.0 - 0.5, bar.y + 11.0, 1.0, BAR - 22.0));
        if Self::cell(ui, "Close (Esc)", close, false, icon("\u{E8BB}", 11.0)) {
            ui.wish(Wish::Close);
        }
        if let Some(end) = end {
            self.finish(ui, picture, end);
        }
    }

    fn draw_colors(&mut self, ui: &mut Ui, picture: &Picture, panel: Rect) {
        self.glass(ui, picture, panel);
        let inner = panel.inset(14.0);
        self.picker.set(self.color);
        if let Some(color) = self.picker.draw(ui, inner.x, inner.y, inner.w) {
            (self.color, self.is_changed) = (color, true);
            if let Some(words) = &mut self.typing {
                words.color = color;
            }
        }
        let y = inner.bottom() - 24.0;
        ui.label("Thickness", rect(inner.x, y, 70.0, 24.0), TEXT);
        let mut thickness = self.thickness;
        if ui.slider("Thickness", rect(inner.x + 72.0, y, inner.w - 72.0 - 28.0, 24.0), &mut thickness, THICKNESS, 1.0) {
            self.set_thickness(thickness);
        }
        ui.paint.text(&format!("{:.0}", self.thickness), rect(inner.right() - 26.0, y, 26.0, 24.0), NORMAL, Align::Right, TEXT);
    }
}

impl View for OverlayView {
    fn draw(&mut self, ui: &mut Ui) {
        let shot = self.shot.clone();
        let Some(picture) = ui.paint.keep("the frozen screen", || ui.paint.picture_of(&shot.pixels)) else { return ui.wish(Wish::Close) };
        let scale = ui.paint.scale;
        self.react_to_keys(ui, &picture);
        self.time += ui.waited();
        if self.typing.is_some() {
            ui.wake_in(BLINK - self.time % BLINK); // for the blinking line
        }

        // The mouse is for the bars if it's on one, and otherwise for the picture.
        let bars = self.place_bars(scale);
        let is_on_bar = [bars.modes, bars.tools, bars.actions, bars.colors].iter().flatten().any(|bar| bar.has(ui.mouse()));
        if self.drag.is_some() || !is_on_bar {
            let at = self.mouse(ui);
            let pointer = self.pointer_at(at, scale);
            let touch = ui.touch(CANVAS, rect(0.0, 0.0, ui.width, ui.height), pointer);
            ui.skip_with_tab();
            match ui.event() {
                Some(Event::Press(..)) if touch.is_down => {
                    self.press(at, scale);
                    self.drag_to(at, false);
                }
                Some(Event::Move(..)) if self.drag.is_some() => self.drag_to(at, ui.state.has_shift),
                Some(Event::Release(..)) if self.drag.is_some() => {
                    // Something else took the mouse, so it's not really somewhere.
                    let is_real = self.shot.area().inset(-2.0).has(at);
                    if is_real {
                        self.drag_to(at, ui.state.has_shift);
                    }
                    let is_new = self.release(if is_real { at } else { (self.area.x, self.area.y) });
                    if is_new && ui.state.has_control {
                        self.finish(ui, &picture, End::Copy);
                    }
                }
                _ => {}
            }
        }

        self.draw_screen(ui, &picture);
        let bars = if matches!(ui.event(), Some(Event::Press(..) | Event::Release(..))) { bars } else { self.place_bars(scale) };
        let is_picking = !self.is_editing && !is_on_bar && matches!(self.mode, Mode::Area | Mode::Freehand);
        if (is_picking || matches!(self.drag, Some(Drag::Side { .. }))) && self.drag_allows_hover(ui) {
            self.draw_magnifier(ui, &picture);
        }
        if let Some(bar) = bars.modes {
            ui.arrive(id("modes"), (0.0, -16.0), |ui| self.draw_modes(ui, &picture, bar));
        }
        if let Some(bar) = bars.tools {
            ui.arrive(id("tools"), (-10.0, 0.0), |ui| self.draw_tools(ui, &picture, bar));
        }
        if let Some(bar) = bars.actions {
            ui.arrive(id("actions"), (0.0, -10.0), |ui| self.draw_actions(ui, &picture, bar));
        }
        if let Some(panel) = bars.colors {
            ui.arrive(id("colors"), (10.0, 0.0), |ui| self.draw_colors(ui, &picture, panel));
        }
    }

    fn uses_glass(&self) -> bool {
        false
    }

    fn closing(&mut self) -> Option<Wish> {
        if self.is_changed {
            let mut settings = self.settings.borrow_mut();
            settings.mode = self.mode;
            settings.set_color(self.color);
            settings.set_thickness(self.thickness);
            settings.save();
        }
        None
    }
}

fn touches(a: &Rect, b: &Rect) -> bool {
    let shared = a.inset(-4.0).overlap(b);
    shared.w > 0.0 && shared.h > 0.0
}

fn split(paint: &Painter, line: Rect) {
    paint.fill(line, 0.0, white(0.16));
}

/// One of the logo's colors, from 0 (pink) to 1 (blue).
fn mix(at: f32) -> Color {
    let (a, b, part) = if at < 0.5 { (ACCENT[0].1, ACCENT[1].1, at * 2.0) } else { (ACCENT[1].1, ACCENT[2].1, at * 2.0 - 1.0) };
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * part) as u8;
    Color { r: mix(a.r, b.r), g: mix(a.g, b.g), b: mix(a.b, b.b), a: 1.0 }
}

fn draw_tool(paint: &Painter, tool: Tool, area: Rect, color: Color) {
    let (x, y) = (area.x + area.w / 2.0, area.middle());
    match tool {
        Tool::Pen => paint.text("\u{E70F}", area, Font::icons(14.0), Align::Center, color),
        Tool::Marker => paint.text("\u{E7E6}", area, Font::icons(15.0), Align::Center, color),
        Tool::Line => paint.line(&[(x - 6.0, y + 6.0), (x + 6.0, y - 6.0)], 1.6, color),
        Tool::Arrow => {
            paint.line(&[(x - 6.0, y + 6.0), (x + 6.0, y - 6.0)], 1.6, color);
            paint.line(&[(x - 1.5, y - 6.0), (x + 6.0, y - 6.0), (x + 6.0, y + 1.5)], 1.6, color);
        }
        Tool::Box => paint.outline(rect(x - 7.0, y - 6.0, 14.0, 12.0), 2.5, 1.5, color),
        Tool::Oval => paint.ring(x, y, 14.0, 1.5, color),
        Tool::Text => {
            paint.line(&[(x - 5.5, y - 3.8), (x - 5.5, y - 6.0), (x + 5.5, y - 6.0), (x + 5.5, y - 3.8)], 1.5, color);
            paint.line(&[(x, y - 6.0), (x, y + 6.0)], 1.5, color);
            paint.line(&[(x - 2.0, y + 6.0), (x + 2.0, y + 6.0)], 1.5, color);
        }
        Tool::Number => {
            paint.ring(x, y, 16.0, 1.5, color);
            paint.text("1", area, Font::semibold(10.5), Align::Center, color);
        }
        Tool::Hide => {
            for (i, strength) in [1.0, 0.35, 0.8, 0.45, 0.9, 0.3, 0.75, 0.4, 1.0].into_iter().enumerate() {
                let (column, row) = ((i % 3) as f32, (i / 3) as f32);
                paint.fill(rect(x - 7.0 + column * 5.0, y - 7.0 + row * 5.0, 4.0, 4.0), 1.0, color.with(color.a * strength));
            }
        }
    }
}

/// The corners of an area with a letter in it.
fn draw_reader(paint: &Painter, area: Rect, color: Color) {
    let (x, y) = (area.x + area.w / 2.0, area.middle());
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        paint.line(&[(x + sx * 8.0, y + sy * 4.5), (x + sx * 8.0, y + sy * 8.0), (x + sx * 4.5, y + sy * 8.0)], 1.4, color);
    }
    paint.line(&[(x - 3.5, y - 3.5), (x + 3.5, y - 3.5)], 1.5, color);
    paint.line(&[(x, y - 3.5), (x, y + 4.0)], 1.5, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn view(mode: Mode) -> OverlayView {
        let pixels = Pixels { width: 400, height: 300, bytes: vec![255; 400 * 300 * 4] };
        let shot = Shot::pretend(pixels, 1.0, vec![rect(50.0, 50.0, 100.0, 80.0)]);
        let mut settings = Settings::default();
        settings.mode = mode;
        OverlayView::new(Rc::new(RefCell::new(settings)), Rc::new(shot), Rc::new(RefCell::new(None)))
    }

    fn drag(view: &mut OverlayView, points: &[(f32, f32)]) -> bool {
        view.press(points[0], 1.0);
        points.iter().for_each(|&p| view.drag_to(p, false));
        view.release(points[points.len() - 1])
    }

    #[test]
    fn dragging_picks_an_area_and_a_click_picks_a_window() {
        let mut v = view(Mode::Area);
        assert!(drag(&mut v, &[(200.0, 100.0), (120.0, 40.0)]));
        assert_eq!((v.area, v.is_editing), (rect(120.0, 40.0, 80.0, 60.0), true));
        let mut v = view(Mode::Area);
        assert!(drag(&mut v, &[(60.0, 60.0)]));
        assert_eq!(v.area, rect(50.0, 50.0, 100.0, 80.0));
    }

    #[test]
    fn the_last_pixel_can_be_picked_too() {
        let mut v = view(Mode::Area);
        drag(&mut v, &[(0.0, 0.0), (399.0, 299.0)]);
        assert_eq!(v.area, rect(0.0, 0.0, 400.0, 300.0));
    }

    #[test]
    fn an_area_can_be_moved_and_resized_but_not_off_the_screen() {
        let mut v = view(Mode::Area);
        drag(&mut v, &[(100.0, 100.0), (200.0, 200.0)]);
        drag(&mut v, &[(150.0, 150.0), (900.0, 160.0)]);
        assert_eq!(v.area, rect(300.0, 110.0, 100.0, 100.0));
        // The left side, dragged past the right one
        drag(&mut v, &[(300.0, 160.0), (250.0, 160.0)]);
        assert_eq!(v.area, rect(250.0, 110.0, 150.0, 100.0));
        // A click next to it changes nothing
        assert!(!drag(&mut v, &[(20.0, 20.0)]));
        assert_eq!(v.area, rect(250.0, 110.0, 150.0, 100.0));
    }

    #[test]
    fn drawing_can_be_undone_and_numbers_count_up() {
        let mut v = view(Mode::Screen);
        assert!(v.is_editing, "one screen is picked right away");
        v.tool = Some(Tool::Number);
        drag(&mut v, &[(100.0, 100.0)]);
        drag(&mut v, &[(140.0, 100.0)]);
        assert_eq!(v.marks.iter().map(|m| m.words.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        v.undo();
        assert_eq!((v.marks.len(), v.undone.len()), (1, 1));
        v.redo();
        assert_eq!(v.marks.len(), 2);
        v.tool = Some(Tool::Box);
        drag(&mut v, &[(100.0, 100.0)]);
        assert_eq!(v.marks.len(), 2, "a click isn't a box");
    }

    #[test]
    fn the_bars_are_never_on_top_of_each_other() {
        for (width, height, scale) in [(1920, 1080, 1.0), (1366, 768, 1.25), (3840, 2160, 2.0)] {
            let mut v = view(Mode::Area);
            v.shot = Rc::new(Shot::pretend(Pixels { width, height, bytes: Vec::new() }, scale, Vec::new()));
            v.is_editing = true;
            for i in 0..20 * 20 * 4 {
                let (x, y) = ((i % 20) as f32 / 20.0 * width as f32, (i / 20 % 20) as f32 / 20.0 * height as f32);
                let size = [6.0, 90.0, 400.0, 900.0][i / 400];
                v.area = rect(x, y, size, size * 0.7).overlap(&v.shot.area());
                for shows_colors in [false, true] {
                    v.shows_colors = shows_colors;
                    let bars = v.place_bars(scale);
                    let all: Vec<_> = [bars.actions, bars.tools, bars.colors].into_iter().flatten().collect();
                    for (n, a) in all.iter().enumerate() {
                        assert!(a.x >= 0.0 && a.y >= 0.0 && a.right() <= width as f32 / scale && a.bottom() <= height as f32 / scale, "{:?} {a:?}", v.area);
                        assert!(all[..n].iter().all(|b| a.overlap(b).w * a.overlap(b).h == 0.0), "{:?} at {scale}: {all:?}", v.area);
                    }
                }
            }
        }
    }

    #[test]
    fn freehand_needs_a_real_shape() {
        let mut v = view(Mode::Freehand);
        assert!(!drag(&mut v, &[(100.0, 100.0)]));
        assert!(drag(&mut v, &[(100.0, 100.0), (200.0, 110.0), (150.0, 180.0)]));
        assert_eq!(v.area, rect(100.0, 100.0, 100.0, 80.0));
        assert_eq!(v.path.len(), 3);
    }
}
