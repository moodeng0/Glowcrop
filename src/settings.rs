//! Your choices, saved in %AppData%\Glowcrop\settings.json. Nothing leaves this PC.

use crate::{
    shortcut::Shortcut,
    system::{self, Folder, Value},
    ui::paint::{Color, rgb},
    updates::Updates,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

/// How you pick what's in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Area,
    Window,
    Screen,
    Freehand,
}

impl Mode {
    pub const ALL: [(Self, &str); 4] = [(Self::Area, "Area"), (Self::Window, "Window"), (Self::Screen, "Screen"), (Self::Freehand, "Freehand")];
}

pub const DELAYS: [u32; 4] = [0, 3, 5, 10];

/// How thick lines are.
pub const THICKNESS: (f64, f64) = (1.0, 20.0);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub start_hidden: bool,
    pub keep_running_when_closed: bool,
    pub use_glass: bool,
    pub transparency: f64,
    pub ambient_glow: bool,
    pub has_shown_tray_tip: bool,
    pub updates: Updates,
    /// The new version you already got a message about
    pub told_about: String,

    pub mode: Mode,
    /// Seconds to wait after you click "New screenshot"
    pub delay: u32,
    pub shortcut: Shortcut,
    pub whole_screen_shortcut: Shortcut,

    pub saves_copies: bool,
    pub shows_message: bool,
    pub shows_pointer: bool,
    pub is_jpg: bool,
    folder: Option<PathBuf>,

    /// What you drew with last
    color: String,
    thickness: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_hidden: true,
            keep_running_when_closed: true,
            use_glass: true,
            transparency: 50.0,
            ambient_glow: true,
            has_shown_tray_tip: false,
            updates: Updates::Ask,
            told_about: String::new(),
            mode: Mode::Area,
            delay: 0,
            shortcut: Shortcut::PRINT_SCREEN,
            whole_screen_shortcut: Shortcut::WHOLE_SCREEN,
            saves_copies: true,
            shows_message: true,
            shows_pointer: false,
            is_jpg: false,
            folder: None,
            color: "#FF2D55".into(),
            thickness: 4.0,
        }
    }
}

impl Settings {
    /// Where screenshots are saved.
    pub fn folder(&self) -> PathBuf {
        self.folder.clone().filter(|f| f.is_absolute()).unwrap_or_else(|| system::folder(Folder::Pictures).join("Glowcrop"))
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    pub fn color(&self) -> Color {
        read_hex(&self.color).unwrap_or(rgb(0xFF2D55))
    }

    pub fn set_color(&mut self, color: Color) {
        self.color = to_hex(color);
    }

    pub fn thickness(&self) -> f64 {
        if self.thickness.is_finite() { self.thickness.clamp(THICKNESS.0, THICKNESS.1) } else { 4.0 }
    }

    pub fn set_thickness(&mut self, thickness: f64) {
        self.thickness = thickness;
    }

    /// Puts the options for the window back to how they came.
    pub fn reset(&mut self) {
        let fresh = Self::default();
        self.start_hidden = fresh.start_hidden;
        self.keep_running_when_closed = fresh.keep_running_when_closed;
        self.use_glass = fresh.use_glass;
        self.transparency = fresh.transparency;
        self.ambient_glow = fresh.ambient_glow;
        self.updates = fresh.updates;
    }

    // ---- Saving and loading ----

    fn path() -> PathBuf {
        system::folder(Folder::Roaming).join("Glowcrop").join("settings.json")
    }

    pub fn load() -> Self {
        // On the first run there's no file, and a damaged one is no use to anyone.
        fs::read_to_string(Self::path()).ok().and_then(|text| serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        // Not being able to save shouldn't stop you from taking screenshots.
        if let (Some(folder), Ok(text)) = (path.parent(), serde_json::to_string_pretty(self)) {
            let _ = fs::create_dir_all(folder);
            let _ = fs::write(&path, text);
        }
    }

    /// Forgets everything. Only used when Glowcrop is being removed. Your screenshots always stay.
    pub fn delete_all() {
        let path = Self::path();
        let _ = fs::remove_file(&path); // the only file Glowcrop keeps there
        if let Some(folder) = path.parent() {
            let _ = fs::remove_dir(folder); // only works if it's empty
        }
    }
}

// ---- Color codes ----

pub fn to_hex(color: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

/// Reads a code such as #FF6FCB, with or without the #.
pub fn read_hex(text: &str) -> Option<Color> {
    let code = text.trim().trim_start_matches('#');
    let is_code = code.len() == 6 && code.bytes().all(|b| b.is_ascii_hexdigit());
    if is_code { u32::from_str_radix(code, 16).ok().map(rgb) } else { None }
}

// ---- Start with Windows. Windows keeps this list, so we ask it instead of saving our own copy. ----

fn startup_list() -> String {
    format!(r"{}\Run", system::WINDOWS)
}

/// Passed by Windows at sign-in, so we know we weren't opened by hand.
pub const STARTED_BY_WINDOWS: &str = "--startup";

pub fn starts_with_windows() -> bool {
    matches!(system::read(&startup_list(), "Glowcrop"), Some(Value::Text(_)))
}

pub fn set_starts_with_windows(on: bool, app: &std::path::Path) {
    if on {
        system::write(&startup_list(), "Glowcrop", Value::Text(format!("\"{}\" {STARTED_BY_WINDOWS}", app.display())));
    } else {
        system::remove(&startup_list(), "Glowcrop");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_nonsense() {
        for text in [r##"{ "Mode": "Banana" }"##, r##"{ "Color": "é" }"##, r##"{ "Thickness": 9000 }"##, r##"{ "Folder": "nowhere" }"##, "{}"] {
            let settings: Settings = serde_json::from_str(text).unwrap_or_default();
            assert_eq!(settings.mode, Mode::Area);
            assert_eq!(settings.color(), rgb(0xFF2D55));
            assert!(settings.thickness() <= THICKNESS.1);
            assert!(settings.folder().ends_with("Glowcrop"));
        }
    }

    #[test]
    fn keeps_everything() {
        let mut settings = Settings { mode: Mode::Freehand, delay: 5, shortcut: Shortcut { key: 83, with: 6 }, ..Default::default() };
        settings.set_color(rgb(0x3B5BFF));
        settings.set_folder(r"C:\Somewhere".into());
        let again: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!((again.mode, again.delay, again.shortcut, again.color()), (Mode::Freehand, 5, settings.shortcut, rgb(0x3B5BFF)));
        assert_eq!(again.folder(), PathBuf::from(r"C:\Somewhere"));
    }

    #[test]
    fn reads_color_codes() {
        assert_eq!(read_hex("#ff6fcb"), Some(rgb(0xFF6FCB)));
        assert_eq!(read_hex(" 3B5BFF "), Some(rgb(0x3B5BFF)));
        assert_eq!(read_hex("#12345"), None);
        assert_eq!(read_hex("+12345"), None);
        assert_eq!(to_hex(rgb(0x0A0B0C)), "#0A0B0C");
    }
}
