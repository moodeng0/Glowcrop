#![windows_subsystem = "windows"]

mod app;
mod capture;
#[cfg(feature = "film")]
mod film;
mod hook;
mod settings;
mod setup;
mod shortcut;
mod system;
mod tray;
mod ui;
mod updates;
mod views;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "film")]
    if words.first().is_some_and(|word| word == "--film") {
        return film::run(&words[1..]);
    }
    app::run(&words);
}
