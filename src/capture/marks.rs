//! What you draw on a screenshot.

use super::screen::Shot;
use crate::ui::paint::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Marker,
    Line,
    Arrow,
    Box,
    Oval,
    Text,
    Number,
    Hide,
}

impl Tool {
    /// With the key that picks it
    pub const ALL: [(Self, &str, char); 9] = [
        (Self::Pen, "Pen (P)", 'P'),
        (Self::Marker, "Marker (M)", 'M'),
        (Self::Line, "Line (L)", 'L'),
        (Self::Arrow, "Arrow (A)", 'A'),
        (Self::Box, "Box (B)", 'B'),
        (Self::Oval, "Circle (O)", 'O'),
        (Self::Text, "Text (T)", 'T'),
        (Self::Number, "Numbers (N)", 'N'),
        (Self::Hide, "Hide something (H)", 'H'),
    ];
}

/// One thing you drew. Everything is in real pixels of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub tool: Tool,
    pub color: Color,
    pub thickness: f32,
    /// All of them for a pen, the start and the end for a shape, and one for words
    pub points: Vec<(f32, f32)>,
    pub words: String,
}

/// The box between two points.
pub fn between(a: (f32, f32), b: (f32, f32)) -> Rect {
    rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

/// Moves the end of a line to the nearest of eight directions, or makes a box a square.
pub fn straighten(tool: Tool, from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    match tool {
        Tool::Line | Tool::Arrow => {
            let step = std::f32::consts::FRAC_PI_4;
            let angle = (y.atan2(x) / step).round() * step;
            let length = x.hypot(y);
            (from.0 + angle.cos() * length, from.1 + angle.sin() * length)
        }
        Tool::Box | Tool::Oval | Tool::Hide => {
            let side = x.abs().max(y.abs());
            (from.0 + side.copysign(x), from.1 + side.copysign(y))
        }
        _ => to,
    }
}

impl Mark {
    pub fn new(tool: Tool, color: Color, thickness: f32, at: (f32, f32)) -> Self {
        let is_shape = matches!(tool, Tool::Line | Tool::Arrow | Tool::Box | Tool::Oval | Tool::Hide);
        Self { tool, color, thickness, points: vec![at; 1 + is_shape as usize], words: String::new() }
    }

    /// The mouse moved while the button was down.
    pub fn stretch(&mut self, to: (f32, f32), is_straight: bool) {
        match self.tool {
            Tool::Pen | Tool::Marker if is_straight => {
                // One straight line from where it started
                self.points.truncate(1);
                self.points.push(straighten(Tool::Line, self.points[0], to));
            }
            Tool::Pen | Tool::Marker => {
                if self.points.last() != Some(&to) {
                    self.points.push(to);
                }
            }
            Tool::Text | Tool::Number => self.points[0] = to,
            _ => self.points[1] = if is_straight { straighten(self.tool, self.points[0], to) } else { to },
        }
    }

    /// False if it was only a click, so there's nothing to see.
    pub fn is_something(&self) -> bool {
        match self.tool {
            Tool::Pen | Tool::Marker | Tool::Number => true,
            Tool::Text => !self.words.trim().is_empty(),
            _ => {
                let area = between(self.points[0], self.points[1]);
                area.w.hypot(area.h) >= 3.0
            }
        }
    }

    pub fn font(&self) -> Font {
        Font::semibold((9.0 + self.thickness * 2.6).round())
    }

    pub fn draw(&self, paint: &Painter, shot: &Shot) {
        let (color, thick, at) = (self.color, self.thickness, self.points[0]);
        match self.tool {
            Tool::Pen => match self.points.len() {
                1 => paint.dot(at.0, at.1, thick.max(2.0), color),
                _ => paint.stroke(&self.points, thick, true, false, color),
            },
            Tool::Marker => {
                let thick = 8.0 + thick * 3.0;
                match self.points.len() {
                    1 => paint.dot(at.0, at.1, thick, color.with(0.42)),
                    _ => paint.stroke(&self.points, thick, true, false, color.with(0.42)),
                }
            }
            Tool::Line => paint.stroke(&self.points, thick, false, false, color),
            Tool::Arrow => arrow(paint, at, self.points[1], thick, color),
            Tool::Box => {
                let area = between(at, self.points[1]).inset(-thick / 2.0);
                paint.outline(area, 2.0 + thick, thick, color);
            }
            Tool::Oval => paint.oval_line(between(at, self.points[1]), thick, color),
            Tool::Text => paint.paragraph(&self.words, at.0, at.1, self.font(), color),
            Tool::Number => {
                let size = 18.0 + thick * 3.0;
                let is_light = color.r as f32 * 0.3 + color.g as f32 * 0.59 + color.b as f32 * 0.11 > 165.0;
                let on_top = if is_light { black(0.9) } else { white(1.0) };
                paint.dot(at.0, at.1, size + 3.0, on_top.with(0.9));
                paint.dot(at.0, at.1, size, color);
                paint.text(&self.words, rect(at.0 - size, at.1 - size, size * 2.0, size * 2.0), Font::semibold((size * 0.56).round()), Align::Center, on_top);
            }
            Tool::Hide => self.hide(paint, shot),
        }
    }

    fn hide(&self, paint: &Painter, shot: &Shot) {
        let area = between(self.points[0], self.points[1]).overlap(&shot.area());
        if area.w < 1.0 || area.h < 1.0 {
            return;
        }
        // The squares stay where they are while the box grows, so they don't dance around.
        let side = (10.0 + self.thickness * 1.6).round();
        let (left, top) = ((area.x / side).floor(), (area.y / side).floor());
        let (columns, rows) = ((area.right() / side).ceil() - left, (area.bottom() / side).ceil() - top);
        let name = ("hide", left as i32, top as i32, columns as u32, rows as u32, side as i32);
        let squares = paint.keep(name, || paint.picture_of(&shot.squares(name.1, name.2, name.3, name.4, name.5)));
        if let Some(squares) = squares {
            paint.inside(area, 0.0, 1.0, || {
                paint.part(&squares, rect(0.0, 0.0, columns, rows), rect(left * side, top * side, columns * side, rows * side), false);
            });
        }
    }
}

fn arrow(paint: &Painter, from: (f32, f32), to: (f32, f32), thick: f32, color: Color) {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let length = x.hypot(y);
    if length < 1.0 {
        return;
    }
    let (x, y) = (x / length, y / length);
    let head = (9.0 + thick * 3.2).min(length);
    let half = head * 0.52;
    let back = (to.0 - x * head, to.1 - y * head);
    // The line stops inside the head, so its round end doesn't stick out.
    let end = (to.0 - x * head * 0.8, to.1 - y * head * 0.8);
    if length > head {
        paint.stroke(&[from, end], thick, false, false, color);
    }
    paint.polygon(&[to, (back.0 - y * half, back.1 + x * half), end, (back.0 + y * half, back.1 - x * half)], color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_makes_things_straight() {
        let (x, y) = straighten(Tool::Arrow, (0.0, 0.0), (100.0, 8.0));
        assert!((x - 100.0).abs() < 1.0 && y.abs() < 0.01);
        assert_eq!(straighten(Tool::Box, (10.0, 10.0), (4.0, 30.0)), (-10.0, 30.0));
        let mut line = Mark::new(Tool::Pen, white(1.0), 3.0, (0.0, 0.0));
        [(5.0, 9.0), (50.0, 2.0)].into_iter().for_each(|p| line.stretch(p, true));
        assert_eq!(line.points.len(), 2);
    }

    #[test]
    fn a_click_isnt_a_shape() {
        let mut mark = Mark::new(Tool::Box, white(1.0), 3.0, (5.0, 5.0));
        assert!(!mark.is_something());
        mark.stretch((50.0, 5.0), false);
        assert!(mark.is_something());
        assert!(!Mark::new(Tool::Text, white(1.0), 3.0, (5.0, 5.0)).is_something());
        assert!(Mark::new(Tool::Pen, white(1.0), 3.0, (5.0, 5.0)).is_something());
    }
}
