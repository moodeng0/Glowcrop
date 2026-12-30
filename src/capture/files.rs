//! Screenshots as files: PNG or JPG, and what's in your folder.

use crate::ui::paint::Pixels;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Graphics::Imaging::*,
        System::Com::*,
        UI::Shell::SHCreateMemStream,
    },
    core::*,
};

/// Makes the contents of a PNG or JPG file.
pub fn encode(pixels: &Pixels, is_jpg: bool) -> Result<Vec<u8>> {
    let is_solid = pixels.bytes.iter().skip(3).step_by(4).all(|&a| a == 255);
    // A JPG can't be see-through, so that part turns white.
    let whitened: Vec<u8>;
    let bytes = if is_jpg && !is_solid {
        whitened = pixels.bytes.as_chunks::<4>().0.iter().flat_map(|d| [d[0].saturating_add(255 - d[3]), d[1].saturating_add(255 - d[3]), d[2].saturating_add(255 - d[3]), 255]).collect();
        &whitened
    } else {
        &pixels.bytes
    };
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(None).ok_or_else(Error::empty)?;
        let kind = if is_jpg { GUID_ContainerFormatJpeg } else { GUID_ContainerFormatPng };
        let encoder = wic.CreateEncoder(&kind, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(pixels.width, pixels.height)?;
        let source = wic.CreateBitmapFromMemory(pixels.width, pixels.height, &GUID_WICPixelFormat32bppPBGRA, pixels.width * 4, bytes)?;
        let mut format = if is_jpg || is_solid { GUID_WICPixelFormat24bppBGR } else { GUID_WICPixelFormat32bppBGRA };
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut about = STATSTG::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        let mut file = vec![0u8; about.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut read = 0;
        stream.Read(file.as_mut_ptr() as _, file.len() as u32, Some(&mut read)).ok()?;
        file.truncate(read as usize);
        Ok(file)
    }
}

/// Opens a picture file. If it's wider or taller than `most`, it's made smaller.
pub fn decode(wic: &IWICImagingFactory, path: &Path, most: Option<(u32, u32)>) -> Result<Pixels> {
    unsafe {
        let decoder = wic.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let mut source: IWICBitmapSource = frame.cast()?;
        if let Some((wide, tall)) = most {
            // Just big enough to fill the space, the rest is cut off later.
            let scale = (wide as f64 / w as f64).max(tall as f64 / h as f64);
            if scale < 1.0 {
                let scaler = wic.CreateBitmapScaler()?;
                (w, h) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
                scaler.Initialize(&source, w, h, WICBitmapInterpolationModeFant)?;
                source = scaler.cast()?;
            }
        }
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bytes = vec![0u8; w as usize * h as usize * 4];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut bytes)?;
        Ok(Pixels { width: w, height: h, bytes })
    }
}

/// A name like the ones from Windows itself.
pub fn name_for(moment: &SYSTEMTIME) -> String {
    let t = moment;
    format!("Screenshot {:04}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Saves a new screenshot in a folder, without ever replacing another file.
pub fn save_new(folder: &Path, name: &str, is_jpg: bool, file: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let ending = if is_jpg { "jpg" } else { "png" };
    for number in 1..1000 {
        let path = folder.join(if number == 1 { format!("{name}.{ending}") } else { format!("{name} ({number}).{ending}") });
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut to) => {
                let done = io::Write::write_all(&mut to, file);
                drop(to);
                if done.is_err() {
                    let _ = fs::remove_file(&path); // half a picture is no use to anyone
                }
                return done.map(|_| path);
            }
            Err(problem) if problem.kind() == io::ErrorKind::AlreadyExists => {}
            Err(problem) => return Err(problem),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn is_jpg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// The newest pictures in a folder.
pub fn newest(folder: &Path, most: usize) -> Vec<(PathBuf, SystemTime)> {
    let Ok(files) = fs::read_dir(folder) else { return Vec::new() };
    let is_picture = |path: &Path| is_jpg(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let mut list: Vec<_> = files
        .flatten()
        .filter(|file| is_picture(&file.path()))
        .filter_map(|file| Some((file.path(), file.metadata().ok().filter(|m| m.is_file())?.modified().ok()?)))
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    list.truncate(most);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_opens_again() {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = std::env::temp_dir().join(format!("glowcrop-files-{}", std::process::id()));
        let mut pixels = Pixels { width: 3, height: 2, bytes: [10, 20, 200, 255].repeat(6) };
        let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let png = encode(&pixels, false).unwrap();
        let first = save_new(&folder, "a", false, &png).unwrap();
        assert_eq!(decode(&wic, &first, None).unwrap().bytes, pixels.bytes);

        // See-through stays see-through in a PNG and turns white in a JPG.
        pixels.bytes[..4].fill(0);
        let second = save_new(&folder, "a", false, &encode(&pixels, false).unwrap()).unwrap();
        assert_ne!(first, second, "the first one was replaced");
        assert_eq!(decode(&wic, &second, None).unwrap().bytes[..4], [0; 4]);
        let clear = Pixels { width: 8, height: 8, bytes: vec![0; 256] };
        let third = save_new(&folder, "b", true, &encode(&clear, true).unwrap()).unwrap();
        assert!(decode(&wic, &third, None).unwrap().bytes.iter().all(|&b| b > 250));

        let small = decode(&wic, &third, Some((4, 2))).unwrap();
        assert_eq!((small.width, small.height), (4, 4));
        assert_eq!(newest(&folder, 10).len(), 3);
        assert_eq!(newest(&folder, 2).len(), 2);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_sort_by_time() {
        let moment = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 3, wHour: 9, wMinute: 5, wSecond: 7, ..Default::default() };
        assert_eq!(name_for(&moment), "Screenshot 2026-12-03 090507");
    }
}
