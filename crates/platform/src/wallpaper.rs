//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::take;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let here = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let p = if here { d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default() } else { String::new() };
                CoTaskMemFree(Some(m.0 as _));
                if here {
                    path = p;
                    break;
                }
            }
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load_with_size(f, w.max(h) * 2) {
            Ok((i, original)) => fill(&i, original, (w, h), (w, h)),
            Err(_) => plain(20, 22, 30),
        },
    }
}
pub fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    fill(i, (i.w, i.h), (w, h), (w, h))
}

fn placement((iw, ih): (u32, u32), (w, h): (u32, u32)) -> (u32, u32, u32, u32) {
    let scale = (w as f64 / iw as f64).max(h as f64 / ih as f64);
    let width = (iw as f64 * scale).round() as u32;
    let height = (ih as f64 * scale).round() as u32;
    ((width - w) / 2, (height - h) / 3, width, height)
}

fn samples(origin: u32, span: u32, scaled: u32, decoded: u32, count: u32) -> impl Iterator<Item = (usize, usize, u32)> {
    let ratio = decoded as f64 / scaled as f64;
    (0..count).map(move |n| {
        let pos = ((origin as f64 + (n as f64 + 0.5) * span as f64 / count as f64) * ratio - 0.5).clamp(0., (decoded - 1) as f64);
        let lo = pos as usize;
        (lo, (lo + 1).min(decoded as usize - 1), (pos.fract() * 256.).round() as u32)
    })
}

pub fn fill(i: &Pixels, original: (u32, u32), screen: (u32, u32), (w, h): (u32, u32)) -> Pixels {
    let (left, top, width, height) = placement(original, screen);
    let xs: Vec<_> = samples(left, screen.0, width, i.w, w).collect();
    let mut bgra = Vec::with_capacity(w as usize * h as usize * 4);
    let stride = i.w as usize * 4;
    for (y0, y1, dy) in samples(top, screen.1, height, i.h, h) {
        let row = |y: usize| &i.bgra[y * stride..(y + 1) * stride];
        let (a, b) = (row(y0), row(y1));
        for &(x0, x1, dx) in &xs {
            let mix = |line: &[u8], c: usize| line[x0 * 4 + c] as u32 * (256 - dx) + line[x1 * 4 + c] as u32 * dx;
            for c in 0..4 {
                bgra.push(((mix(a, c) * (256 - dy) + mix(b, c) * dy + 32768) >> 16) as u8);
            }
        }
    }
    Pixels { w, h, bgra }
}

pub fn set(path: &str) -> bool {
    unsafe { desktop().and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path))).is_ok() }
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fill_on_ultrawide_and_portrait() {
        assert_eq!(placement((6000, 4000), (3440, 1440)), (0, 284, 3440, 2293));
        assert_eq!(placement((6000, 4000), (1080, 1920)), (900, 0, 2880, 1920));
        assert_eq!(placement((3840, 2160), (1920, 1080)), (0, 0, 1920, 1080));
    }

    #[test]
    fn cache_sizes_share_the_physical_crop() {
        let source = Pixels { w: 7, h: 6, bgra: (0..6).flat_map(|y| [y * 40, 0, 0, 255].repeat(7)).collect() };
        let render = |size| fill(&source, (7, 6), (7, 3), size);
        let native = render((7, 3));
        assert_eq!(native.bgra, source.bgra[28..112]);
        assert_eq!(render((2, 1)).bgra, [80, 0, 0, 255].repeat(2));
        assert_eq!(render((1, 2)).bgra, [50, 0, 0, 255, 110, 0, 0, 255]);
        assert_eq!(fill(&source, (7, 7), (7, 7), (7, 6)).bgra, source.bgra);
    }
}
