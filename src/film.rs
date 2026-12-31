//! Draws the windows into pictures, without showing them or touching the real taskbar. For tests and videos.
//!
//! Glowcrop.exe --film script.txt, with one step on each line:
//!   window main 1000 760 1.5     which one, how big, and the screen's scale
//!   move 100 200                 the mouse. A place can also be the name of a control, such as "click Ocean".
//!   press / release / click / wheel -1 / key Tab / type #FF0000
//!   hold Shift / hold Control / hold
//!   letter p                     one key, also when it's not for typing
//!   wait 0.5                     time passes, 60 frames for every second
//!   record folder                from now on, saves every frame
//!   shot file.png
//!   list                         writes down every control
//!   copy                         copies finished.png, but only on a hidden desktop, never over your own clipboard

use crate::{
    app::{Failed, REFRESH, Shared, THUMB},
    capture::{files, screen::Shot, thumbs::Thumbs},
    settings::Settings,
    ui::{Event, Key, State, paint::*, window::{View, draw_on}},
    views::{
        main_view::MainView,
        message_view::{Message, MessageView},
        options_view::OptionsView,
        overlay_view::{Job, OverlayView},
        setup_view::SetupView,
    },
};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::Imaging::*,
        System::{Com::*, StationsAndDesktops::*},
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP},
    },
    core::*,
};

fn copy_finished() {
    let mut name = [0u16; 64];
    let size = size_of_val(&name) as u32;
    let place = unsafe { GetProcessWindowStation() }.expect("no window station");
    unsafe { GetUserObjectInformationW(HANDLE(place.0), UOI_NAME, Some(name.as_mut_ptr() as _), size, None) }.expect("no name");
    assert!(!String::from_utf16_lossy(&name).starts_with("WinSta0"), "this is your own clipboard");
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.expect("no pictures");
    let pixels = files::decode(&wic, Path::new("finished.png"), None).expect("no picture");
    let png = std::fs::read("finished.png").expect("no picture");
    let owner = unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) }.expect("no window");
    println!("copied: {}", crate::system::copy_picture(owner, &png, &pixels));
    unsafe { _ = DestroyWindow(owner) };
}

struct Film {
    view: Box<dyn View>,
    state: State,
    paint: Painter,
    picture: Picture,
    size: (u32, u32),
    mouse: (f32, f32),
    folder: Option<PathBuf>,
    frames: u32,
    outbox: Shared<Option<Job>>,
}

/// A picture instead of the real screen, with a few windows on it: GLOWCROP_PICTURE=file, GLOWCROP_WINDOWS="x y w h,x y w h"
fn pretend_screen(scale: f32) -> Shot {
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.expect("no pictures");
    let file = std::env::var("GLOWCROP_PICTURE").expect("set GLOWCROP_PICTURE");
    let windows = std::env::var("GLOWCROP_WINDOWS").unwrap_or_default();
    let windows = windows.split(',').filter_map(|w| {
        let n: Vec<f32> = w.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        (n.len() == 4).then(|| rect(n[0], n[1], n[2], n[3]))
    });
    Shot::pretend(files::decode(&wic, Path::new(&file), None).expect("no picture"), scale, windows.collect())
}

const STEP: f32 = 1.0 / 60.0;

pub fn run(words: &[String]) {
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let script = std::fs::read_to_string(&words[0]).expect("no script");
    let mut film: Option<Film> = None;
    for line in script.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let rest = line.split_once(' ').map_or("", |(_, rest)| rest);
        if parts[0] == "window" {
            let number = |i: usize, usual: f32| parts.get(i).and_then(|n| n.parse().ok()).unwrap_or(usual);
            film = Some(Film::open(parts[1], number(2, 1000.0), number(3, 760.0), number(4, 1.0)));
            continue;
        }
        film.as_mut().expect("start with: window main").step(parts[0], rest).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
}

impl Film {
    fn open(which: &str, w: f32, h: f32, scale: f32) -> Self {
        let settings = Rc::new(RefCell::new(Settings::load()));
        let outbox = Shared::default();
        let (mut w, mut h) = (w, h);
        let view: Box<dyn View> = match which {
            "main" => Box::new(MainView::new(settings, Rc::new(Failed::default()), Thumbs::start(|| {}), Shared::default())),
            "overlay" => {
                let shot = pretend_screen(scale);
                (w, h) = (shot.pixels.width as f32 / scale, shot.pixels.height as f32 / scale);
                Box::new(OverlayView::new(settings, Rc::new(shot), outbox.clone()))
            }
            "message" => {
                let message = Message { title: "Copied".into(), words: "Also saved in Glowcrop".into(), is_good: true, picture: Some(pretend_screen(1.0).pixels), can_be_viewed: true };
                Box::new(MessageView::new(settings, message))
            }
            "countdown" => Box::new(MessageView::countdown(settings, 5)),
            "options" => Box::new(OptionsView::new(settings)),
            other => Box::new(SetupView::new(other == "remove")),
        };
        let gpu = Gpu::new().expect("no graphics");
        let paint = Painter::new(gpu, scale).expect("no painter");
        let size = ((w * scale) as u32, (h * scale) as u32);
        let picture = paint.blank(size.0, size.1).expect("no picture");
        let mut state = State::default();
        (state.step, state.is_in_front) = (Some(STEP), true);
        let mut film = Self { view, state, paint, picture, size, mouse: (-1e6, -1e6), folder: None, frames: 0, outbox };
        film.view.came_to_front();
        film.draw(None).expect("can't draw");
        film
    }

    /// Time only passes in "wait", so what the mouse does takes no time.
    fn draw(&mut self, event: Option<Event>) -> Result<()> {
        self.state.step = Some(if event.is_some() { 0.0 } else { STEP });
        draw_on(&self.paint, &self.picture, &mut *self.view, &mut self.state, &mut event.clone(), self.size)?;
        for wish in std::mem::take(&mut self.state.wishes) {
            println!("wish {wish:?}");
            match self.outbox.borrow_mut().take() {
                Some(Job::Picture { pixels, .. }) => std::fs::write("finished.png", files::encode(&pixels, false)?).expect("can't save"),
                Some(Job::Words(pixels)) => println!("{:?}", std::thread::spawn(move || crate::capture::words::read(&pixels)).join()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Numbers, or the name of a control.
    fn place(&self, text: &str) -> (f32, f32) {
        if let Some((x, y)) = text.split_once(' ').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) {
            return (x, y);
        }
        let node = self.state.nodes.iter().find(|n| n.name == text).unwrap_or_else(|| panic!("there's no {text}"));
        (node.area.x + node.area.w / 2.0, node.area.middle())
    }

    fn step(&mut self, what: &str, rest: &str) -> Result<()> {
        match what {
            "move" => {
                self.mouse = self.place(rest);
                self.draw(Some(Event::Move(self.mouse.0, self.mouse.1)))
            }
            "leave" => self.draw(Some(Event::Leave)),
            "press" => self.draw(Some(Event::Press(self.mouse.0, self.mouse.1))),
            "release" => self.draw(Some(Event::Release(self.mouse.0, self.mouse.1))),
            "click" => {
                self.step("move", rest)?;
                self.step("press", "")?;
                self.step("release", "")
            }
            "wheel" => self.draw(Some(Event::Wheel(rest.parse().unwrap_or(0.0)))),
            "type" => rest.chars().try_for_each(|c| self.draw(Some(Event::Letter(c)))),
            "key" => {
                let (key, shift) = rest.strip_prefix("Shift+").map_or((rest, false), |key| (key, true));
                let all = [Key::Tab, Key::Enter, Key::Space, Key::Escape, Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::Backspace, Key::Delete];
                let key = all.into_iter().find(|k| format!("{k:?}") == key).unwrap_or_else(|| Key::Command(key.chars().last().unwrap_or('A')));
                self.draw(Some(Event::Key(key, shift)))
            }
            "hold" => {
                (self.state.has_shift, self.state.has_control) = (rest == "Shift", rest == "Control");
                Ok(())
            }
            "copy" => {
                copy_finished();
                Ok(())
            }
            "letter" => rest.chars().try_for_each(|c| self.draw(Some(Event::Letter(c)))),
            "back" => self.draw(Some(Event::Back(self.mouse.0, self.mouse.1))),
            // Waits for the small pictures from the other thread
            "thumbs" => {
                std::thread::sleep(std::time::Duration::from_millis(900));
                self.view.message(THUMB, 0, 0);
                self.draw(None)
            }
            // Looks in the folder again
            "refresh" => {
                self.view.message(REFRESH, 0, 0);
                self.draw(None)
            }
            "wait" => {
                let frames = (rest.parse::<f32>().unwrap_or(0.0) / STEP).round() as u32;
                (0..frames).try_for_each(|_| {
                    self.draw(None)?;
                    self.frames += 1;
                    match &self.folder {
                        Some(folder) => self.save(&folder.join(format!("{:05}.png", self.frames))),
                        None => Ok(()),
                    }
                })
            }
            "record" => {
                self.folder = (!rest.is_empty()).then(|| rest.into());
                self.frames = 0;
                Ok(())
            }
            "shot" => self.save(Path::new(rest)),
            "speed" => {
                let clock = std::time::Instant::now();
                (0..200).try_for_each(|_| self.draw(None))?;
                println!("{:.2} ms for a frame", clock.elapsed().as_secs_f64() * 5.0);
                Ok(())
            }
            "list" => {
                for n in &self.state.nodes {
                    println!("{:?} {:?} {:?} on={} enabled={} {:.0},{:.0} {:.0}x{:.0}", n.role, n.name, n.value, n.is_on, n.is_enabled, n.area.x, n.area.y, n.area.w, n.area.h);
                }
                Ok(())
            }
            _ => panic!("I don't know {what}"),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let file = files::encode(&self.paint.to_pixels(&self.picture)?, false)?;
        std::fs::write(path, file).map_err(|_| Error::empty())
    }
}
