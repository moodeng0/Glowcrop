//! The small message near the clock: what happened to your screenshot, or how long until the next one.

use super::{dark_layer, fill_with, light, uses_glass, BLUE, VIOLET};
use crate::{
    app::{Shared, Wish},
    settings::Settings,
    ui::{Pointer, Role, Ui, id, paint::*, widgets::*, window::View},
};

pub struct Message {
    pub title: String,
    pub words: String,
    pub picture: Option<Pixels>,
    /// There's a file to show when it's clicked
    pub can_be_viewed: bool,
}

enum About {
    Done(Message),
    Countdown { seconds: f32 },
}

pub struct MessageView {
    settings: Shared<Settings>,
    about: About,
    time: f32,
}

impl MessageView {
    pub const WIDTH: f32 = 340.0;
    pub const HEIGHT: f32 = 84.0;
    /// How long a message stays, unless the mouse is on it
    const STAYS: f32 = 4.0;

    pub fn new(settings: Shared<Settings>, message: Message) -> Self {
        Self { settings, about: About::Done(message), time: 0.0 }
    }

    pub fn countdown(settings: Shared<Settings>, seconds: u32) -> Self {
        Self { settings, about: About::Countdown { seconds: seconds as f32 }, time: 0.0 }
    }
}

impl View for MessageView {
    fn draw(&mut self, ui: &mut Ui) {
        const EDGE: f32 = 12.0;
        let all = rect(0.0, 0.0, ui.width, ui.height);
        dark_layer(ui, &self.settings.borrow());
        light(ui.paint, rect(-90.0, -110.0, 320.0, 220.0), VIOLET, 0.3);
        light(ui.paint, rect(ui.width - 200.0, ui.height - 90.0, 300.0, 200.0), BLUE, 0.24);

        let is_over = all.has(ui.mouse());
        ui.keep_moving();
        if !is_over || matches!(self.about, About::Countdown { .. }) {
            self.time += ui.seconds();
        }

        let close = rect(ui.width - 34.0, 6.0, 28.0, 28.0);
        let me = id("close the message");
        let touch = ui.touch(me, close, Pointer::Hand);
        ui.describe(me, Role::Button, "Close", close, String::new(), false);
        if touch.is_over {
            ui.paint.fill(close, 6.0, CONTROL_OVER);
        }
        if is_over || matches!(self.about, About::Countdown { .. }) {
            ui.paint.text("\u{E8BB}", close, Font::icons(9.0), Align::Center, TEXT);
        }

        let square = rect(EDGE, EDGE, ui.height - 2.0 * EDGE, ui.height - 2.0 * EDGE);
        match &self.about {
            About::Countdown { seconds } => {
                let left = (seconds - self.time).max(0.0);
                let (x, y) = (square.x + square.w / 2.0, square.middle());
                ui.paint.ring(x, y, 52.0, 4.0, white(0.14));
                let part = left / seconds;
                let points: Vec<_> = (0..=60).map(|i| (i as f32 / 60.0 * part * std::f32::consts::TAU).sin_cos()).map(|(across, up)| (x + across * 24.0, y - up * 24.0)).collect();
                ui.paint.stroke(&points, 4.0, false, false, Ink::corner_to_corner(square, &ACCENT));
                ui.paint.text(&format!("{:.0}", left.ceil()), square, TITLE_FONT, Align::Center, TEXT);
                let words = rect(square.right() + 14.0, 0.0, 200.0, ui.height);
                ui.paint.text("Get ready", rect(words.x, ui.height / 2.0 - 21.0, words.w, 20.0), HEADING, Align::Left, TEXT);
                ui.paint.text("Your screenshot is coming up", rect(words.x, ui.height / 2.0, words.w, 20.0), NORMAL, Align::Left, SOFT);
                if touch.is_clicked {
                    ui.wish(Wish::Cancel);
                } else if left <= 0.0 {
                    ui.wish(Wish::Now);
                }
            }
            About::Done(message) => {
                let mut start = EDGE + 4.0;
                if let Some(picture) = &message.picture
                    && let Some(picture) = ui.paint.keep("the picture", || ui.paint.picture_of(picture))
                {
                    let place = rect(EDGE, EDGE, 92.0, square.h);
                    ui.paint.fill(place, 7.0, black(0.35));
                    fill_with(ui.paint, &picture, place, 7.0);
                    ui.paint.outline(place, 7.0, 1.0, white(0.16));
                    start = place.right() + 14.0;
                }
                let wide = ui.width - start - 40.0;
                ui.paint.text(&message.title, rect(start, ui.height / 2.0 - 21.0, wide, 20.0), HEADING, Align::Left, TEXT);
                ui.paint.text(&message.words, rect(start, ui.height / 2.0, wide + 26.0, 20.0), NORMAL, Align::Left, SOFT);
                ui.state.status = format!("{}. {}", message.title, message.words);

                let open = id("open the screenshot");
                let is_clicked = !touch.is_over && ui.touch(open, all, if message.can_be_viewed { Pointer::Hand } else { Pointer::Arrow }).is_clicked;
                if is_clicked && message.can_be_viewed {
                    ui.wish(Wish::View);
                }
                if touch.is_clicked || is_clicked || self.time > Self::STAYS {
                    ui.wish(Wish::Close);
                }
            }
        }
    }

    fn title_height(&self) -> f32 {
        0.0
    }

    fn uses_glass(&self) -> bool {
        uses_glass(&self.settings.borrow())
    }
}
