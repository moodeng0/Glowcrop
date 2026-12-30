//! The square, rainbow strip, code box and quick colors.

use crate::{
    settings::{read_hex, to_hex},
    ui::{Id, Key, Pointer, Role, Ui, id, paint::*},
};

fn from_hsv(hue: f64, strength: f64, brightness: f64) -> Color {
    let channel = |offset: f64| {
        let k = (offset + hue.rem_euclid(360.0) / 60.0) % 6.0;
        ((brightness - brightness * strength * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    Color { r: channel(5.0), g: channel(3.0), b: channel(1.0), a: 1.0 }
}

fn to_hsv(c: Color) -> (f64, f64, f64) {
    let (r, g, b) = (c.r as f64, c.g as f64, c.b as f64);
    let most = r.max(g).max(b);
    let range = most - r.min(g).min(b);
    let hue = if range == 0.0 {
        0.0
    } else if most == r {
        (g - b) / range
    } else if most == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    ((hue * 60.0).rem_euclid(360.0), if most == 0.0 { 0.0 } else { range / most }, most / 255.0)
}

const QUICK: [(&str, u32); 8] = [
    ("Red", 0xFF2D55),
    ("Orange", 0xFF5A00),
    ("Yellow", 0xFFC800),
    ("Green", 0x00FF3C),
    ("Black", 0x111111),
    ("Blue", 0x0040FF),
    ("Purple", 0x9000FF),
    ("White", 0xFFFFFF),
];

/// A color stored as hue (0-360), strength (0-1) and brightness (0-1).
pub struct ColorPicker {
    hue: f64,
    strength: f64,
    brightness: f64,
}

impl ColorPicker {
    pub const HEIGHT: f32 = 230.0;
    /// The box for typing a color code.
    pub const CODE: Id = id("Color code");

    pub fn new(color: Color) -> Self {
        let mut picker = Self { hue: 0.0, strength: 1.0, brightness: 1.0 };
        picker.set(color);
        picker
    }

    fn color(&self) -> Color {
        from_hsv(self.hue, self.strength, self.brightness)
    }

    pub fn set(&mut self, color: Color) {
        if color == self.color() {
            return;
        }
        let (hue, strength, brightness) = to_hsv(color);
        if strength > 0.0 {
            self.hue = hue; // grays have no hue, so keep the last one
        }
        (self.strength, self.brightness) = (strength, brightness);
    }

    /// Returns the new color if you picked one.
    pub fn draw(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32) -> Option<Color> {
        let before = self.color();
        self.square(ui, rect(x, y, width, 116.0));
        self.strip(ui, rect(x, y + 128.0, width, 20.0));
        self.code(ui, x, y + 160.0, width);
        self.quick(ui, x, y + 208.0, width);
        (self.color() != before).then(|| self.color())
    }

    /// Left and right is how strong the color is, up and down is brightness.
    fn square(&mut self, ui: &mut Ui, area: Rect) {
        let me = id("color square");
        let touch = ui.touch(me, area, Pointer::Cross);
        if touch.is_down {
            let (x, y) = ui.mouse();
            self.strength = (((x - area.x) / area.w) as f64).clamp(0.0, 1.0);
            self.brightness = 1.0 - (((y - area.y) / area.h) as f64).clamp(0.0, 1.0);
        }
        match ui.key(me) {
            Some(Key::Left) => self.strength = (self.strength - 0.02).max(0.0),
            Some(Key::Right) => self.strength = (self.strength + 0.02).min(1.0),
            Some(Key::Up) => self.brightness = (self.brightness + 0.02).min(1.0),
            Some(Key::Down) => self.brightness = (self.brightness - 0.02).max(0.0),
            _ => {}
        }
        ui.describe(me, Role::Slider, "Color strength and brightness", area, to_hex(self.color()), false);
        ui.paint.fill(area, 8.0, from_hsv(self.hue, 1.0, 1.0));
        ui.paint.fill(area, 8.0, Ink::across(area, &[(0.0, white(1.0)), (1.0, white(0.0))]));
        ui.paint.fill(area, 8.0, Ink::down(area, &[(0.0, black(0.0)), (1.0, black(1.0))]));
        let (x, y) = (area.x + self.strength as f32 * area.w, area.y + (1.0 - self.brightness) as f32 * area.h);
        ui.paint.ring(x, y, 20.0, 4.0, black(0.25));
        ui.paint.ring(x, y, 18.0, 3.0, white(1.0));
        if touch.has_focus {
            ui.focus_ring(area, 8.0);
        }
    }

    /// Which color.
    fn strip(&mut self, ui: &mut Ui, area: Rect) {
        let me = id("hue");
        let touch = ui.touch(me, area, Pointer::Hand);
        if touch.is_down {
            self.hue = (((ui.mouse().0 - area.x) / area.w) as f64).clamp(0.0, 1.0) * 360.0;
        }
        match ui.key(me) {
            Some(Key::Left | Key::Down) => self.hue = (self.hue - 3.0).max(0.0),
            Some(Key::Right | Key::Up) => self.hue = (self.hue + 3.0).min(360.0),
            _ => {}
        }
        ui.describe(me, Role::Slider, "Hue", area, format!("{:.0}", self.hue), false);
        const RAINBOW: [u32; 7] = [0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000];
        let line = area.inset_by(0.0, 4.0);
        let stops: Vec<_> = RAINBOW.iter().enumerate().map(|(i, &color)| (i as f32 / 6.0, rgb(color))).collect();
        ui.paint.fill(line, 6.0, Ink::across(line, &stops));
        let x = area.x + (self.hue / 360.0) as f32 * area.w;
        ui.paint.dot(x, area.middle(), 22.0, black(0.25));
        ui.paint.dot(x, area.middle(), 20.0, white(1.0));
        if touch.has_focus {
            ui.focus_ring(area, 10.0);
        }
    }

    /// Shows the color and its code, and you can type another one.
    fn code(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32) {
        let color = self.color();
        let shown = rect(x, y, 36.0, 36.0);
        ui.paint.shadow(shown, 6.0);
        ui.paint.fill(shown, 6.0, color);
        if let Some(typed) = ui.text_box("Color code", rect(x + 46.0, y, width - 46.0, 36.0), &to_hex(color), 7).as_deref().and_then(read_hex) {
            self.set(typed);
        }
    }

    fn quick(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32) {
        const SIZE: f32 = 22.0;
        let step = (width - SIZE) / (QUICK.len() - 1) as f32;
        for (i, (name, color)) in QUICK.into_iter().enumerate() {
            let me = id(name) ^ id("quick color");
            let area = rect(x + i as f32 * step, y, SIZE, SIZE);
            let touch = ui.touch(me, area, Pointer::Hand);
            ui.describe(me, Role::Button, name, area, String::new(), false);
            let grow = ui.glide(me ^ 2, if touch.is_down { 0.0 } else { touch.is_over as u8 as f32 }, 22.0);
            let (cx, cy) = (area.x + SIZE / 2.0, area.middle());
            ui.paint.dot(cx, cy, SIZE + 3.0 * grow, rgb(color));
            ui.paint.ring(cx, cy, SIZE + 3.0 * grow, 1.0, white(0.25 + 0.5 * grow));
            if touch.has_focus {
                ui.focus_ring(area, SIZE / 2.0);
            }
            ui.tip(me, area, name, &touch);
            if touch.is_clicked {
                self.set(rgb(color));
            }
        }
    }
}
