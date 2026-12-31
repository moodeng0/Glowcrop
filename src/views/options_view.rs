//! The settings window. Every change is used and saved right away.

use super::{dark_layer, uses_glass};
use crate::{
    app::{Shared, Wish},
    settings::{Settings, set_starts_with_windows, starts_with_windows},
    ui::{Event, Key, Ui, paint::*, widgets::*, window::View},
    updates::Updates,
};

pub struct OptionsView {
    settings: Shared<Settings>,
    starts: bool,
    /// Dragging the slider would save the file a hundred times, so that waits until you let go.
    must_save: bool,
}

impl OptionsView {
    pub const HEIGHT: f32 = 430.0;

    pub fn new(settings: Shared<Settings>) -> Self {
        Self { settings, starts: starts_with_windows(), must_save: false }
    }
}

impl View for OptionsView {
    fn draw(&mut self, ui: &mut Ui) {
        const EDGE: f32 = 24.0;
        const SECOND: f32 = EDGE + 120.0;
        let shared = self.settings.clone();
        let mut settings = shared.borrow_mut();
        let settings = &mut *settings;
        let before = (settings.use_glass, settings.transparency, settings.ambient_glow);
        dark_layer(ui, settings);
        let wide = ui.width - EDGE - SECOND;
        ui.paint.text("Settings", rect(EDGE, 16.0, 200.0, 26.0), TITLE_FONT, Align::Left, TEXT);
        ui.paint.text(concat!("Glowcrop ", env!("CARGO_PKG_VERSION")), rect(SECOND, 17.0, wide, 26.0), NORMAL, Align::Right, SOFT);
        let label = |ui: &mut Ui, words, y| ui.label(words, rect(EDGE, y, 116.0, 20.0), SOFT);
        let mut is_changed = false;

        let mut y = 66.0;
        label(ui, "Startup", y);
        if ui.check("Start with Windows", SECOND, y, &mut self.starts)
            && let Ok(app) = std::env::current_exe()
        {
            set_starts_with_windows(self.starts, &app);
        }
        y += 30.0;
        ui.enabled(self.starts, |ui| is_changed |= ui.check("Start hidden in the tray", SECOND + 25.0, y, &mut settings.start_hidden));

        y += 38.0;
        label(ui, "Closing", y);
        is_changed |= ui.check("Minimize to the tray when closed", SECOND, y, &mut settings.keep_running_when_closed);
        y += 24.0;
        ui.paint.text("Shortcuts only work while Glowcrop is running.", rect(SECOND + 25.0, y, wide - 25.0, 18.0), Font::new(12.0), Align::Left, SOFT);

        y += 36.0;
        label(ui, "Look", y + 6.0);
        if let Some(i) = ui.choices("Look", rect(SECOND, y, wide, 32.0), &["Glass", "Solid"], !settings.use_glass as usize) {
            settings.use_glass = i == 0;
            is_changed = true;
        }
        y += 44.0;
        label(ui, "Transparency", y + 2.0);
        ui.enabled(settings.use_glass, |ui| {
            self.must_save |= ui.slider("Transparency", rect(SECOND, y, wide - 48.0, 24.0), &mut settings.transparency, (0.0, 100.0), 1.0);
            let words = format!("{:.0}%", settings.transparency);
            ui.paint.text(&words, rect(ui.width - EDGE - 44.0, y, 44.0, 24.0), NORMAL, Align::Right, TEXT.with(ui.strength()));
        });
        y += 36.0;
        is_changed |= ui.check("Ambient light behind the window", SECOND, y, &mut settings.ambient_glow);

        y += 34.0;
        label(ui, "New versions", y + 6.0);
        if let Some(i) = ui.choices("New versions", rect(SECOND, y, wide, 32.0), &Updates::NAMES, settings.updates.place()) {
            settings.updates = Updates::ALL[i];
            is_changed = true;
        }

        // Buttons
        let y = ui.height - 22.0 - 32.0;
        let reset = rect(EDGE, y, ui.button_width("Reset"), 32.0);
        if ui.button("Reset", reset) {
            settings.reset();
            self.starts = false;
            if let Ok(app) = std::env::current_exe() {
                set_starts_with_windows(false, &app);
            }
            is_changed = true;
        }
        if ui.button("Exit Glowcrop", rect(reset.right() + 8.0, y, ui.button_width("Exit Glowcrop"), 32.0)) {
            ui.wish(Wish::Quit);
        }
        let close = ui.button_width("Close");
        if ui.button("Close", rect(ui.width - EDGE - close, y, close, 32.0)) || matches!(ui.event(), Some(Event::Key(Key::Escape, _))) {
            ui.wish(Wish::Close);
        }

        if is_changed || self.must_save && !ui.state.has_mouse_down() {
            self.must_save = false;
            settings.save();
        }
        if before != (settings.use_glass, settings.transparency, settings.ambient_glow) {
            ui.again();
            ui.wish(Wish::Refresh); // the main window has the same glass
        }
    }

    fn uses_glass(&self) -> bool {
        uses_glass(&self.settings.borrow())
    }
}
