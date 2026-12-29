use crate::app::{App, Tick};
use crate::state::What;
use crate::ui::Sprite;
use smooth_core::Rect;
use smooth_platform::{
    util,
    wins::{self, DockWindow},
};
use std::time::{Duration, Instant};

struct Origin {
    monitor: isize,
    icon: Sprite,
    until: Instant,
}

enum Response {
    Open(Vec<isize>),
    Close(DockWindow),
}

pub(crate) struct Pending {
    origin: Origin,
    response: Response,
}

enum Outcome {
    Waiting,
    Cancelled,
    Ready(Rect),
}

#[cfg(test)]
pub(crate) fn verify_prompt(window: &DockWindow) {
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    let w = util::hwnd(window.h);
    assert!(matches!(closed(window), Outcome::Waiting));
    unsafe {
        let _ = EnableWindow(w, false);
    }
    assert!(matches!(closed(window), Outcome::Cancelled));
    unsafe {
        let _ = EnableWindow(w, true);
    }
    assert!(matches!(closed(window), Outcome::Waiting));
}

#[cfg(test)]
pub(crate) fn verify_destroyed(window: &DockWindow) {
    assert!(matches!(closed(window), Outcome::Ready(r) if r==window.frame));
}

fn closed(window: &DockWindow) -> Outcome {
    if !wins::exists(window.h) {
        Outcome::Ready(window.frame)
    } else if window.interrupted() {
        Outcome::Cancelled
    } else {
        Outcome::Waiting
    }
}

impl App {
    fn motion_origin(&self, id: &str, monitor: isize, timeout: Duration) -> Option<Origin> {
        if self.motion.reduced || self.game {
            return None;
        }
        let icon = self.screens.iter().find(|s| s.m.id == monitor)?.app_icon(id)?;
        Some(Origin { monitor, icon, until: Instant::now() + timeout })
    }

    pub(crate) fn launching(&mut self, id: &str, monitor: isize) {
        let Some(origin) = self.motion_origin(id, monitor, Duration::from_secs(6)) else { return };
        let known = self.st.wins.iter().map(|w| w.hwnd).collect();
        self.responses.retain(|p| !matches!(p.response, Response::Open(_)) || p.origin.icon.key != id);
        self.at(Tick::AppMotion, origin.until);
        self.responses.push(Pending { origin, response: Response::Open(known) });
    }

    pub(crate) fn request_close(&mut self, h: isize) {
        let Some(w) = self.st.wins.iter().find(|w| w.hwnd == h && wins::pid(util::hwnd(h)) == w.pid) else { return };
        if self.responses.iter().any(|p| matches!(&p.response, Response::Close(c) if c.h==h && c.same_window())) {
            return;
        }
        if !w.minimized {
            if let Some(origin) = self.st.owner.get(&h).and_then(|id| self.motion_origin(id, w.monitor, Duration::from_millis(1250))) {
                if let Some(window) = DockWindow::capture(h, false).filter(|w| !w.interrupted()) {
                    self.responses.push(Pending { origin, response: Response::Close(window) });
                    self.after(Tick::AppMotion, 60);
                }
            }
        }
        wins::close(h);
        self.after(Tick::Windows, 160);
    }

    pub(crate) fn motion_responses(&mut self) {
        if self.responses.is_empty() {
            return;
        }
        self.cancel(Tick::AppMotion);
        let now = Instant::now();
        if self.motion.reduced || self.game || self.panel() == Some(&What::Overview) {
            self.responses.clear();
            return;
        }
        let mut next = None;
        self.responses.retain(|p| {
            if now >= p.origin.until {
                return false;
            }
            let id = &p.origin.icon.key;
            let opening = matches!(p.response, Response::Open(_));
            let result = match &p.response {
                Response::Close(w) => closed(w),
                Response::Open(known) => {
                    let mut new = self.st.wins.iter().filter(|w| !known.contains(&w.hwnd) && self.st.owner.get(&w.hwnd) == Some(id));
                    match new.next() {
                        None => Outcome::Waiting,
                        Some(w) if w.minimized || w.monitor != p.origin.monitor || new.next().is_some() => Outcome::Cancelled,
                        Some(w) => DockWindow::capture(w.hwnd, false).filter(|v| !v.interrupted()).map_or(Outcome::Cancelled, |v| Outcome::Ready(v.frame)),
                    }
                }
            };
            match result {
                Outcome::Waiting => {
                    let check = if opening { p.origin.until } else { p.origin.until.min(now + Duration::from_millis(100)) };
                    next = Some(next.map_or(check, |n: Instant| n.min(check)));
                    true
                }
                Outcome::Cancelled => false,
                Outcome::Ready(frame) => {
                    if let Some(screen) = self.screens.iter_mut().find(|s| s.m.id == p.origin.monitor) {
                        let icon = screen.app_icon(id).unwrap_or_else(|| p.origin.icon.clone());
                        let _ = screen.app_feedback(&self.st, self.motion, &icon, frame, opening);
                    }
                    false
                }
            }
        });
        if let Some(at) = next {
            self.at(Tick::AppMotion, at)
        }
    }
}
