//! The controls, in the same style as Glowpane and Glowbar.

use super::{Event, Id, Key, Pointer, Response, Role, Ui, id, paint::*};

pub const TEXT: Color = rgb(0xF4F0F3);
pub const SOFT: Color = rgb(0xABA3AA);
pub const HAIRLINE: Color = white(0.15);
pub const CONTROL: Color = white(0.11);
pub const CONTROL_OVER: Color = white(0.18);
/// The logo's colors
pub const ACCENT: [(f32, Color); 3] = [(0.0, rgb(0xFF6FCB)), (0.5, rgb(0x9A4DFF)), (1.0, rgb(0x3B5BFF))];

pub const NORMAL: Font = Font::new(13.0);
pub const STRONG: Font = Font::semibold(13.0);
pub const HEADING: Font = Font::semibold(15.0);
pub const TITLE_FONT: Font = Font::semibold(18.0);

impl Ui<'_> {
    pub fn focus_ring(&self, area: Rect, corner: f32) {
        self.paint.outline(area.inset(-4.0), corner + 4.0, 2.0, white(1.0));
    }

    pub fn label(&self, words: &str, area: Rect, color: Color) {
        self.paint.text(words, area, NORMAL, Align::Left, color.with(color.a * self.strength()));
    }

    /// The name of a part of the window, with a thin line after it.
    pub fn heading(&self, words: &str, hint: &str, x: f32, y: f32, width: f32) {
        let (mut used, height) = self.paint.measure(words, HEADING);
        self.paint.text(words, rect(x, y, width, height), HEADING, Align::Left, TEXT);
        if !hint.is_empty() {
            let (wide, _) = self.paint.measure(hint, NORMAL);
            self.paint.text(hint, rect(x + used + 10.0, y + 1.0, width, height), NORMAL, Align::Left, SOFT);
            used += 10.0 + wide;
        }
        let start = x + used + 12.0;
        if start < x + width {
            self.paint.fill(rect(start, (y + height / 2.0).round(), x + width - start, 1.0), 0.0, HAIRLINE);
        }
    }

    pub fn button_width(&self, words: &str) -> f32 {
        self.paint.measure(words, NORMAL).0.ceil() + 32.0
    }

    /// What most buttons look like, without the words. It gets lighter under the mouse and darker when you press it.
    pub fn surface(&mut self, me: Id, area: Rect, corner: f32, touch: &Response) {
        let over = self.glide(me ^ 2, if touch.is_down { -0.6 } else { touch.is_over as u8 as f32 }, 24.0);
        self.paint.fill(area, corner, white(CONTROL.a + (CONTROL_OVER.a - CONTROL.a) * over));
        self.paint.outline(area, corner, 1.0, white(0.06 + 0.05 * over.max(0.0)));
    }

    pub fn button(&mut self, name: &str, area: Rect) -> bool {
        let me = id(name);
        let touch = self.touch(me, area, Pointer::Arrow);
        self.describe(me, Role::Button, name, area, String::new(), false);
        self.surface(me, area, 6.0, &touch);
        self.paint.text(name, area, NORMAL, Align::Center, TEXT.with(self.strength()));
        if touch.has_focus {
            self.focus_ring(area, 6.0);
        }
        touch.is_clicked
    }

    /// The one bright button in a window.
    pub fn main_button(&mut self, name: &str, area: Rect) -> bool {
        let me = id("main button");
        let touch = self.touch(me, area, Pointer::Arrow);
        self.describe(me, Role::Button, name, area, String::new(), false);
        let light = self.glide(me ^ 2, if touch.is_down || !touch.is_over { 0.0 } else { 0.22 }, 22.0);
        if self.is_enabled() {
            let faded = if touch.is_down { 0.8 } else { 1.0 };
            if light > 0.0 {
                self.paint.glow(area, 7.0, 12.0, &ACCENT, light * 1.6);
            }
            self.paint.fill(area, 7.0, Ink::corner_to_corner(area, &ACCENT.map(|(at, c)| (at, c.with(faded)))));
            self.paint.fill(area, 7.0, white(light));
            self.paint.outline(area, 7.0, 1.0, white(0.16));
            self.paint.text(name, area, STRONG, Align::Center, white(1.0));
        } else {
            self.paint.fill(area, 7.0, CONTROL);
            self.paint.text(name, area, STRONG, Align::Center, TEXT.with(0.5));
        }
        if touch.has_focus {
            self.focus_ring(area, 7.0);
        }
        touch.is_clicked
    }

    /// Minimize, maximize, close and settings.
    pub fn window_button(&mut self, name: &'static str, area: Rect, draw: impl FnOnce(&Painter, Rect, Color)) -> bool {
        let me = id(name);
        let touch = self.touch(me, area, Pointer::Arrow);
        self.skip_with_tab();
        self.describe(me, Role::Button, name, area, String::new(), false);
        self.state.busy_places.push(area);
        let over = self.glide(me ^ 2, touch.is_over as u8 as f32, 28.0);
        self.paint.fill(area, 0.0, CONTROL_OVER.with(CONTROL_OVER.a * over));
        draw(self.paint, area, TEXT.with(self.strength()));
        self.tip(me, area, name, &touch);
        touch.is_clicked
    }

    pub fn icon_button(&mut self, name: &'static str, area: Rect, icon: &str) -> bool {
        self.window_button(name, area, |paint, area, color| paint.text(icon, area, Font::icons(10.0), Align::Center, color))
    }

    /// A row with two or more choices, such as Glass / Solid. Returns the one that was just picked.
    pub fn choices(&mut self, name: &str, area: Rect, words: &[&str], chosen: usize) -> Option<usize> {
        let group = id(name);
        self.paint.fill(area, 7.0, black(0.25 * self.strength()));
        let inner = area.inset(2.0);
        let wide = inner.w / words.len() as f32;
        let mut picked = None;

        // The arrow keys move between the choices, so Tab only stops here once.
        let count = words.len();
        picked = match self.key(group) {
            Some(Key::Left | Key::Up) => Some((chosen + count - 1) % count),
            Some(Key::Right | Key::Down) => Some((chosen + 1) % count),
            _ => picked,
        };
        let slide = self.glide(group ^ 4, chosen as f32, 26.0);
        self.paint.fill(rect(inner.x + slide * wide, inner.y, wide, inner.h), 5.0, white(0.18 * self.strength()));
        let mut has_focus = false;
        for (i, word) in words.iter().enumerate() {
            let place = rect(inner.x + i as f32 * wide, inner.y, wide, inner.h);
            let me = group.wrapping_add(16 * (i as u64 + 1));
            let touch = self.touch(me, place, Pointer::Hand);
            self.skip_with_tab();
            if touch.is_down {
                self.focus(group);
            }
            if touch.is_clicked && i != chosen {
                picked = Some(i);
            }
            self.describe(me, Role::Choice, &format!("{name}: {word}"), place, String::new(), i == chosen);
            if let Some(node) = self.state.nodes.last_mut() {
                node.group = group;
            }
            let color = if i == chosen || touch.is_over { TEXT } else { SOFT };
            self.paint.text(word, place, if i == chosen { STRONG } else { NORMAL }, Align::Center, color.with(self.strength()));
            has_focus |= i == chosen;
        }
        let touch = self.touch(group, rect(0.0, 0.0, 0.0, 0.0), Pointer::Arrow);
        if has_focus && touch.has_focus {
            self.focus_ring(area, 7.0);
        }
        picked
    }

    /// A white knob on a thin line. You can grab it anywhere. Returns true if the value changed.
    pub fn slider(&mut self, name: &str, area: Rect, value: &mut f64, (least, most): (f64, f64), step: f64) -> bool {
        const KNOB: f32 = 14.0;
        let me = id(name);
        let touch = self.touch(me, area, Pointer::Hand);
        let before = *value;
        // Screen readers talk about parts of a hundred.
        let shown = if most <= 1.0 { 100.0 } else { 1.0 };
        if let Some((_, asked)) = self.state.asked_value.filter(|(id, _)| *id == me && self.is_enabled()) {
            *value = asked / shown;
        }
        if touch.is_down {
            let amount = ((self.mouse().0 - area.x - KNOB / 2.0) / (area.w - KNOB).max(1.0)).clamp(0.0, 1.0);
            *value = least + amount as f64 * (most - least);
        }
        match self.key(me) {
            Some(Key::Left | Key::Down) => *value -= step,
            Some(Key::Right | Key::Up) => *value += step,
            Some(Key::PageDown) => *value -= step * 5.0,
            Some(Key::PageUp) => *value += step * 5.0,
            Some(Key::Home) => *value = least,
            Some(Key::End) => *value = most,
            _ => {}
        }
        *value = value.clamp(least, most);
        self.describe(me, Role::Slider, name, area, format!("{:.0}", *value * shown), false);
        if let Some(node) = self.state.nodes.last_mut() {
            node.range = Some((least * shown, most * shown));
        }

        let amount = ((*value - least) / (most - least)) as f32;
        let (y, strength) = (area.middle(), self.strength());
        let knob = area.x + KNOB / 2.0 + amount * (area.w - KNOB);
        self.paint.fill(rect(area.x, y - 2.0, area.w, 4.0), 2.0, white(0.3 * strength));
        self.paint.fill(rect(area.x, y - 2.0, knob - area.x, 4.0), 2.0, TEXT.with(strength));
        let size = self.glide(me ^ 2, if touch.is_down { 16.0 } else { KNOB }, 24.0);
        self.paint.dot(knob, y, size, if self.is_enabled() { TEXT } else { rgb(0x6A656A) });
        if touch.has_focus {
            self.focus_ring(area.inset_by(-2.0, 2.0), 6.0);
        }
        (*value - before).abs() > f64::EPSILON
    }

    /// Returns true if it was just switched.
    pub fn check(&mut self, words: &str, x: f32, y: f32, is_on: &mut bool) -> bool {
        let me = id(words);
        let (wide, _) = self.paint.measure(words, NORMAL);
        let area = rect(x, y, wide.ceil() + 27.0, 20.0);
        let touch = self.touch(me, area, Pointer::Hand);
        if touch.is_clicked {
            *is_on = !*is_on;
        }
        self.describe(me, Role::Check, words, area, String::new(), *is_on);
        let (strength, square) = (self.strength(), rect(x, y + 2.0, 16.0, 16.0));
        let fill = self.glide(me ^ 2, *is_on as u8 as f32, 26.0);
        self.paint.outline(square, 4.0, 1.2, if touch.is_over || *is_on { TEXT.with(strength) } else { SOFT.with(strength) });
        if fill > 0.0 {
            self.paint.fill(square, 4.0, TEXT.with(strength * fill));
            let at = |dx: f32, dy: f32| (square.x + dx + 1.2, square.y + dy + 1.2);
            self.paint.line(&[at(3.2, 6.8), at(5.8, 9.4), at(10.4, 4.2)], 1.8, rgb(0x1A171B).with(fill));
        }
        self.paint.text(words, rect(x + 25.0, y, wide + 4.0, 20.0), NORMAL, Align::Left, TEXT.with(strength));
        if touch.has_focus {
            self.focus_ring(area, 6.0);
        }
        touch.is_clicked
    }

    /// A choice with a picture on it. `draw` gets the place for the picture.
    pub fn picture_choice(&mut self, name: &str, area: Rect, is_chosen: bool, draw: impl FnOnce(&mut Self, Rect)) -> bool {
        let me = id(name);
        let touch = self.touch(me, area, Pointer::Hand);
        self.describe(me, Role::Choice, name, area, String::new(), is_chosen);
        let picture = area.inset(3.0);
        draw(self, picture);
        let label = rect(picture.x + 7.0, picture.bottom() - 21.0, picture.w - 12.0, 18.0);
        self.paint.text(name, label, Font::semibold(12.0), Align::Left, TEXT.with(self.strength()));

        let over = self.glide(me ^ 2, (touch.is_over && !is_chosen) as u8 as f32, 20.0);
        let chosen = self.glide(me ^ 4, is_chosen as u8 as f32, 20.0);
        if over > 0.0 {
            self.paint.outline(area, 10.0, 2.0, white(0.4 * over));
        }
        if chosen > 0.0 {
            self.paint.glow(area, 10.0, 9.0, &ACCENT, 0.3 * chosen);
            self.paint.outline(area, 10.0, 2.0, Ink::corner_to_corner(area, &ACCENT.map(|(at, c)| (at, c.with(chosen)))));
        }
        if touch.has_focus {
            self.focus_ring(area, 10.0);
        }
        touch.is_clicked && !is_chosen
    }
}

/// How long the line where you type is there, and then how long it's gone.
pub const BLINK: f32 = 0.53;

/// What you're typing.
#[derive(Default)]
pub struct Editor {
    owner: Id,
    text: Vec<char>,
    at: usize,
    /// The other end of the part that's selected
    from: usize,
    blink: f32,
}

impl Editor {
    fn selected(&self) -> std::ops::Range<usize> {
        self.at.min(self.from)..self.at.max(self.from)
    }

    fn insert(&mut self, new: &str, most: usize) {
        let range = self.selected();
        self.at = range.start;
        self.text.drain(range);
        for c in new.chars().filter(|c| !c.is_control()) {
            if self.text.len() < most {
                self.text.insert(self.at, c);
                self.at += 1;
            }
        }
        self.from = self.at;
    }
}

impl Ui<'_> {
    /// A box to type in. Shows `text` until you click it. Returns what you typed, each time it changes.
    pub fn text_box(&mut self, name: &str, area: Rect, text: &str, most: usize) -> Option<String> {
        const FONT: Font = Font::new(14.0);
        let me = id(name);
        let touch = self.touch(me, area, Pointer::Letters);
        self.describe(me, Role::Box, name, area, text.to_string(), false);
        let has_keyboard = self.state.focus == me;
        let inner = area.inset_by(10.0, 0.0);
        let mut editor = std::mem::take(&mut self.state.editor);
        let mut changed = None;

        if has_keyboard && editor.owner != me {
            editor = Editor { owner: me, text: text.chars().collect(), ..Default::default() };
            editor.at = editor.text.len();
        } else if !has_keyboard && editor.owner == me {
            editor.owner = 0;
        }

        if has_keyboard {
            let words = |e: &Editor| e.text.iter().collect::<String>();
            let width = |e: &Editor, to: usize| self.paint.measure(&e.text[..to].iter().collect::<String>(), FONT).0;
            let before = words(&editor);
            let last = editor.text.len();
            let mut to = None;
            match self.state.event {
                Some(Event::Letter(c)) if !c.is_control() => editor.insert(&c.to_string(), most),
                Some(Event::Press(x, _)) | Some(Event::Move(x, _)) if touch.is_down => {
                    let near = (0..=last).min_by(|&a, &b| {
                        let far = |i| (inner.x + width(&editor, i) - x).abs();
                        far(a).total_cmp(&far(b))
                    });
                    editor.at = near.unwrap_or(last);
                    if matches!(self.state.event, Some(Event::Press(..))) {
                        editor.from = editor.at;
                    }
                }
                Some(Event::Key(key, shift)) => match key {
                    Key::Left => to = Some((editor.at.saturating_sub(1), shift)),
                    Key::Right => to = Some(((editor.at + 1).min(last), shift)),
                    Key::Home => to = Some((0, shift)),
                    Key::End => to = Some((last, shift)),
                    Key::Backspace | Key::Delete => {
                        if editor.selected().is_empty() {
                            editor.from = if key == Key::Delete { (editor.at + 1).min(last) } else { editor.at.saturating_sub(1) };
                        }
                        editor.insert("", most);
                    }
                    Key::Command('A') => (editor.from, editor.at) = (0, last),
                    Key::Command(c @ ('C' | 'X')) if !editor.selected().is_empty() => {
                        crate::system::copy(&editor.text[editor.selected()].iter().collect::<String>());
                        if c == 'X' {
                            editor.insert("", most);
                        }
                    }
                    Key::Command('V') => editor.insert(crate::system::paste().trim(), most),
                    // Done typing. If it wasn't something real, the box shows the old text again.
                    Key::Enter => editor.owner = 0,
                    _ => {}
                },
                _ => {}
            }
            if let Some((at, shift)) = to {
                editor.at = at;
                if !shift {
                    editor.from = at;
                }
            }
            if self.state.event.is_some() {
                editor.blink = 0.0;
            }
            if words(&editor) != before {
                changed = Some(words(&editor));
            }
        }

        let shown = if has_keyboard && editor.owner == me { editor.text.iter().collect() } else { text.to_string() };
        self.paint.fill(area, 6.0, CONTROL);
        if has_keyboard {
            self.paint.outline(area, 6.0, 1.0, white(0.7));
            let place = |i: usize| inner.x + self.paint.measure(&editor.text[..i.min(editor.text.len())].iter().collect::<String>(), FONT).0;
            let selected = editor.selected();
            if editor.owner == me && !selected.is_empty() {
                let (a, b) = (place(selected.start), place(selected.end));
                self.paint.fill(rect(a, area.y + 8.0, b - a, area.h - 16.0), 2.0, rgb(0x9A4DFF).with(0.7));
            }
        }
        self.paint.text(&shown, inner, FONT, Align::Left, TEXT.with(self.strength()));
        if has_keyboard && editor.owner == me {
            editor.blink += self.waited();
            if editor.blink % (2.0 * BLINK) < BLINK {
                let x = inner.x + self.paint.measure(&editor.text[..editor.at.min(editor.text.len())].iter().collect::<String>(), FONT).0;
                self.paint.fill(rect(x.round(), area.y + 9.0, 1.0, area.h - 18.0), 0.0, TEXT);
            }
            self.wake_in(BLINK - editor.blink % BLINK);
        }
        self.state.editor = editor;
        changed
    }
}
