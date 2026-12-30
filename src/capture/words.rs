//! Reads the words in a picture. Windows does this itself, on this PC, without the internet.

use crate::ui::paint::Pixels;
use windows::{
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    core::Result,
};

/// All the words, with one line of text for every line in the picture.
pub fn read(pixels: &Pixels) -> std::result::Result<String, String> {
    let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() else {
        return Err("Windows can't read text in your language yet. Add its \"Basic typing\" pack in Windows Settings.".into());
    };
    let most = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let big = prepare(pixels, most);
    let work = || -> Result<Vec<String>> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&big.bytes)?;
        let picture = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, big.width as i32, big.height as i32)?;
        let result = engine.RecognizeAsync(&picture)?.join()?;
        result.Lines()?.into_iter().map(|line| Ok(line.Text()?.to_string_lossy())).collect()
    };
    match work() {
        Ok(lines) if lines.is_empty() => Err("There's no text in this part.".into()),
        Ok(lines) => Ok(lines.join("\r\n")),
        Err(problem) => Err(format!("Windows couldn't read it: {}", problem.message())),
    }
}

/// Small letters are easier to read when they're bigger, and with some space around them.
fn prepare(pixels: &Pixels, most: u32) -> Pixels {
    const ROOM: u32 = 24;
    let (w, h) = (pixels.width, pixels.height);
    let longest = w.max(h) + 2 * ROOM;
    let times = if longest * 3 <= most && w * h < 700_000 { 3 } else if longest * 2 <= most && w * h < 4_000_000 { 2 } else { 1 };
    // Too big for Windows: leave out pixels
    let skip = longest.div_ceil(most).max(1);
    let (wide, tall) = ((w / skip + 2 * ROOM) * times, (h / skip + 2 * ROOM) * times);
    let mut bytes = Vec::with_capacity((wide * tall * 4) as usize);
    let dot = |x: i64, y: i64| {
        let (x, y) = (x.clamp(0, w as i64 - 1) as usize, y.clamp(0, h as i64 - 1) as usize);
        &pixels.bytes[(y * w as usize + x) * 4..][..4]
    };
    // The place of a new pixel in the old picture, in parts of 256
    let place = |at: u32| ((2 * at as i64 + 1) * 128 / times as i64 - 128 - ROOM as i64 * 256) * skip as i64;
    for y in 0..tall {
        let y = place(y);
        for x in 0..wide {
            let x = place(x);
            let (fx, fy) = (x.rem_euclid(256), y.rem_euclid(256));
            let (x, y) = (x.div_euclid(256), y.div_euclid(256));
            let (a, b, c, d) = (dot(x, y), dot(x + 1, y), dot(x, y + 1), dot(x + 1, y + 1));
            for i in 0..3 {
                let top = a[i] as i64 * (256 - fx) + b[i] as i64 * fx;
                let low = c[i] as i64 * (256 - fx) + d[i] as i64 * fx;
                bytes.push(((top * (256 - fy) + low * fy) >> 16) as u8);
            }
            bytes.push(255);
        }
    }
    Pixels { width: wide, height: tall, bytes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_small_pictures_bigger_and_huge_ones_smaller() {
        let picture = |w: u32, h: u32| Pixels { width: w, height: h, bytes: [9, 60, 200, 255].repeat((w * h) as usize) };
        let big = prepare(&picture(100, 30), 10000);
        assert_eq!((big.width, big.height), (148 * 3, 78 * 3));
        assert!(big.bytes.as_chunks::<4>().0.iter().all(|d| *d == [9, 60, 200, 255]));
        let small = prepare(&picture(3000, 20), 1000);
        assert!(small.width <= 1000, "{}", small.width);
    }
}
