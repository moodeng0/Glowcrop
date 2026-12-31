//! What's in each window.

pub mod color_picker;
pub mod main_view;
pub mod message_view;
pub mod options_view;
pub mod overlay_view;
pub mod setup_view;
pub mod viewer;

use crate::{
    settings::Settings,
    system,
    ui::{Ui, paint::*},
};
use std::sync::OnceLock;

pub const VIOLET: Color = rgb(0x9A4DFF);
pub const BLUE: Color = rgb(0x3B5BFF);
/// The dark layer on top of the glass
pub const DARK: Color = rgb(0x131014);

/// The logo, small enough for where it's shown.
pub fn logo(paint: &Painter, area: Rect) {
    let size = (area.w * paint.scale).ceil() as u32;
    if let Some(logo) = paint.keep(("logo", size), || paint.read_picture(include_bytes!("../../assets/logo.png"), size)) {
        paint.picture(&logo, area, 1.0);
    }
}

/// Real blurred glass needs Windows 11, version 22H2 or newer. Older ones get the solid look.
pub fn uses_glass(settings: &Settings) -> bool {
    static VERSION: OnceLock<u32> = OnceLock::new();
    settings.use_glass && *VERSION.get_or_init(system::windows_version) >= 22621
}

/// The dark layer on the glass. More transparency makes it thinner.
pub fn dark_layer(ui: &Ui, settings: &Settings) {
    let thickness = if uses_glass(settings) { 0.97 - settings.transparency / 100.0 * 0.52 } else { 1.0 };
    ui.paint.fill(rect(0.0, 0.0, ui.width, ui.height), 0.0, DARK.with(thickness as f32));
    grain(ui);
}

/// Dots you can hardly see, a little different from each other. Without them, soft light turns into rings.
pub fn grain(ui: &Ui) {
    const SIDE: u32 = 128;
    let make = || {
        let mut chance = 0x9E3779B9u32;
        let dots = (0..SIDE * SIDE).flat_map(|_| {
            chance ^= chance << 13;
            chance ^= chance >> 17;
            chance ^= chance << 5;
            [(chance % 6) as u8; 4]
        });
        ui.paint.picture_of(&Pixels { width: SIDE, height: SIDE, bytes: dots.collect() })
    };
    if let Some(dots) = ui.paint.keep("grain", make) {
        ui.paint.tiles(&dots, rect(0.0, 0.0, ui.width, ui.height));
    }
}

/// A soft round light.
pub fn light(paint: &Painter, area: Rect, color: Color, strength: f32) {
    paint.oval(
        area,
        Ink::Round {
            stops: vec![(0.0, color.with(strength)), (1.0, color.with(0.0))],
            middle: (area.x + area.w / 2.0, area.y + area.h / 2.0),
            size: (area.w / 2.0, area.h / 2.0),
        },
    );
}

/// Fills a box with a picture, and cuts off what's too much. A small picture stays small, in the middle.
/// `closer` makes it bigger in the same box, and `opacity` is for fading it in.
pub fn fill_with(paint: &Painter, picture: &Picture, area: Rect, corner: f32, closer: f32, opacity: f32) {
    let size = unsafe { picture.GetPixelSize() };
    let (w, h) = (size.width as f32, size.height as f32);
    let scale = (area.w * paint.scale / w).max(area.h * paint.scale / h).min(1.0) * closer;
    let (wide, tall) = ((area.w * paint.scale / scale).min(w), (area.h * paint.scale / scale).min(h));
    let from = rect((w - wide) / 2.0, (h - tall) / 2.0, wide, tall);
    let (wide, tall) = (wide * scale / paint.scale, tall * scale / paint.scale);
    let to = rect(area.x + (area.w - wide) / 2.0, area.y + (area.h - tall) / 2.0, wide, tall);
    if (to.w - area.w).abs() < 0.01 && (to.h - area.h).abs() < 0.01 {
        paint.rounded_part(picture, from, area, corner, opacity);
    } else {
        paint.inside(area, corner, opacity, || paint.part(picture, from, to, true));
    }
}
