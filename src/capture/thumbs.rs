//! Opens the pictures in your folder and makes them small, on another thread, so the window never has to wait.

use super::files;
use crate::ui::paint::Pixels;
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};
use windows::Win32::{
    Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory},
    System::Com::*,
};

/// Asks for a picture in its real size.
pub const REAL_SIZE: (u32, u32) = (u32::MAX, u32::MAX);

/// Which file, how big it should be, and the picture. That's nothing for a file that isn't really a picture.
pub type Answer = (PathBuf, (u32, u32), Option<Pixels>);

pub struct Thumbs {
    wanted: Sender<(PathBuf, (u32, u32))>,
    done: Receiver<Answer>,
}

impl Thumbs {
    /// `tell` is called every time one is ready.
    pub fn start(tell: impl Fn() + Send + 'static) -> Self {
        let (wanted, list) = channel::<(PathBuf, (u32, u32))>();
        let (sender, done) = channel();
        thread::spawn(move || {
            unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
            let wic: windows::core::Result<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) };
            while let Ok((path, size)) = list.recv() {
                let picture = wic.as_ref().ok().and_then(|wic| files::decode(wic, &path, Some(size)).ok());
                if sender.send((path, size, picture)).is_err() {
                    return;
                }
                tell();
            }
        });
        Self { wanted, done }
    }

    pub fn want(&self, path: PathBuf, size: (u32, u32)) {
        let _ = self.wanted.send((path, size));
    }

    pub fn next(&self) -> Option<Answer> {
        self.done.try_recv().ok()
    }
}
