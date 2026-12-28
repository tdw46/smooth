use super::{Instant, Movable, Rect};
use crate::win;
use smooth_compose::Thumbs;
use smooth_platform::util::hwnd;
use std::cell::RefCell;
use std::time::Duration;
use windows::core::Interface;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
use windows::UI::Composition::{Compositor, Desktop::DesktopWindowTarget};

thread_local! {
    static SLOW: RefCell<Vec<(Movable, Instant)>> = const { RefCell::new(Vec::new()) };
}

pub fn known(w: Movable) -> bool {
    !w.live_resize() || SLOW.with_borrow(|list| list.iter().any(|(other, t)| w.same_app(*other) && t.elapsed() < Duration::from_secs(300)))
}

pub fn remember(w: Movable, now: Instant) {
    SLOW.with_borrow_mut(|list| {
        list.retain(|(other, t)| !w.same_app(*other) && now.saturating_duration_since(*t) < Duration::from_secs(300));
        list.truncate(31);
        list.insert(0, (w, now));
    });
}

struct Host(isize);

impl Drop for Host {
    fn drop(&mut self) {
        win::destroy(self.0);
    }
}

pub struct Preview {
    thumbs: Thumbs,
    _surface: DesktopWindowTarget,
    host: Host,
    x: f32,
    y: f32,
    shown: bool,
}

impl Preview {
    pub fn new(c: &Compositor, frames: &[(isize, Rect)], gap: f32) -> Option<Self> {
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut boxes = Vec::new();
        let pad = (gap * 0.5).ceil() as i32;
        for &(h, r) in frames {
            let mut flags = 0;
            if unsafe { GetWindowDisplayAffinity(hwnd(h), &mut flags) }.is_ok() && flags != 0 {
                return None;
            }
            let (l, t, x, y) = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32);
            left = left.min(l);
            top = top.min(t);
            right = right.max(x);
            bottom = bottom.max(y);
            boxes.push((l - pad, t - pad, x + pad, y + pad, 0));
        }
        let (w, h) = (right - left, bottom - top);
        let host = Host(win::tooltip_host(0, left, top, w, h).ok()?);
        win::region(host.0, (left, top), &boxes);
        let surface = unsafe { c.cast::<ICompositorDesktopInterop>().ok()?.CreateDesktopWindowTarget(hwnd(host.0), false).ok()? };
        let back = c.CreateSpriteVisual().ok()?;
        back.SetSize(windows_numerics::Vector2 { X: w as f32, Y: h as f32 }).ok()?;
        back.SetBrush(&c.CreateColorBrushWithColor(windows::UI::Color { A: 255, R: 22, G: 21, B: 29 }).ok()?).ok()?;
        surface.SetRoot(&back).ok()?;
        Some(Self { thumbs: Thumbs::new(host.0), _surface: surface, host, x: left as f32, y: top as f32, shown: false })
    }

    pub fn paint(&mut self, frames: &mut [(isize, Rect)]) -> bool {
        for (_, r) in &mut *frames {
            *r = r.offset(-self.x, -self.y);
        }
        if !self.thumbs.stretch(frames) {
            return false;
        }
        if !self.shown {
            win::visible(self.host.0, true);
            self.shown = true;
        }
        true
    }
}
