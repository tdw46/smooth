//! Open windows: which there are, whose they are, and what can be done with them.
use crate::image::{self, Pixels};
use crate::util::{file_stem, hwnd, id, process_path, reg_keys, reg_text, text};
use crate::Post;
use smooth_core::layout::{land, Zone};
use smooth_core::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The app's own id if it has one.
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

#[derive(Clone)]
struct Owner {
    aumid: String,
    exe: String,
    pid: u32,
}

/// Remembers who owns which window, so listing them is cheap.
#[derive(Default)]
pub struct Lister {
    owners: RefCell<HashMap<isize, Owner>>,
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, 4);
    }
    v != 0
}
pub fn title(h: isize) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd(h), &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// A transparent window that lets clicks through.
fn click_through(ex: WINDOW_EX_STYLE) -> bool {
    ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED)
}
/// Overlays that never take focus or clicks do not count as full-screen apps.
fn overlay_style(ex: WINDOW_EX_STYLE) -> bool {
    click_through(ex) || ex.contains(WS_EX_NOACTIVATE)
}

/// Would the taskbar show it?
fn on_taskbar(h: HWND, other_desktops: bool) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if click_through(ex) {
            return false;
        }
        let forced = ex.contains(WS_EX_APPWINDOW);
        if !forced && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
            return false;
        }
        // Apps may ask the taskbar to leave a window out.
        if !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() || (!other_desktops && cloaked(h)) {
            return false;
        }
        !matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

pub fn overview_frames() -> Vec<(isize, Rect)> {
    unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
        let mut r = RECT::default();
        unsafe {
            if on_taskbar(h, true) {
                if IsIconic(h).as_bool() {
                    let mut pos = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    if GetWindowPlacement(h, &mut pos).is_ok() {
                        r = pos.rcNormalPosition;
                    }
                } else {
                    let _ = GetWindowRect(h, &mut r);
                }
                if r.right > r.left && r.bottom > r.top {
                    (*(l.0 as *mut Vec<(isize, Rect)>)).push((id(h), rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)));
                }
            }
        }
        true.into()
    }
    let mut frames = vec![];
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut frames as *mut _ as isize));
    }
    frames
}

fn window_aumid(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = s.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let t = v.to_string();
        (!t.is_empty()).then_some(t)
    }
}
pub(crate) fn process_aumid(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 256], 256u32);
        let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        r.is_ok().then(|| text(&b))
    }
}
fn owner_of(h: HWND) -> Owner {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Store apps live inside a frame that belongs to someone else.
        if class(h) == "ApplicationFrameWindow" {
            if let Ok(c) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                GetWindowThreadProcessId(c, Some(&mut pid));
            }
        }
        Owner { aumid: window_aumid(h).or_else(|| process_aumid(pid)).unwrap_or_default(), exe: process_path(pid).unwrap_or_default(), pid }
    }
}

impl Lister {
    /// Front to back.
    pub fn list(&self) -> Vec<Win> {
        unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
            true.into()
        }
        let mut all: Vec<HWND> = Vec::with_capacity(256);
        unsafe {
            let _ = EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize));
        }
        let mut owners = self.owners.borrow_mut();
        let out: Vec<Win> = all
            .into_iter()
            .filter(|h| on_taskbar(*h, false))
            .filter_map(|h| {
                let t = title(id(h));
                if t.is_empty() {
                    return None;
                }
                let o = owners.entry(id(h)).or_insert_with(|| owner_of(h)).clone();
                let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize };
                Some(Win { hwnd: id(h), title: t, aumid: o.aumid, exe: o.exe, pid: o.pid, minimized: unsafe { IsIconic(h).as_bool() }, monitor })
            })
            .collect();
        let live: std::collections::HashSet<isize> = out.iter().map(|w| w.hwnd).collect();
        owners.retain(|h, _| live.contains(h));
        out
    }
}

/// The icon a window shows for itself. It may have to answer first, so not for the thread of the interface.
pub fn icon(h: isize) -> Option<Pixels> {
    let w = hwnd(h);
    let asked = |kind: u32| unsafe {
        let mut out = 0usize;
        SendMessageTimeoutW(w, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG, 300, Some(&mut out));
        out
    };
    let of_class = |i| unsafe { GetClassLongPtrW(w, i) };
    // These belong to the window and are not ours to destroy.
    let read = |i: usize| (i != 0).then(|| image::from_hicon(HICON(i as _))).flatten();
    let own = [ICON_BIG, ICON_SMALL2, ICON_SMALL].into_iter().find_map(|k| read(asked(k)));
    own.or_else(|| [GCLP_HICON, GCLP_HICONSM].into_iter().find_map(|i| read(of_class(i)))).map(image::trim)
}

pub fn foreground() -> isize {
    unsafe { id(GetForegroundWindow()) }
}
/// Does the program in front show a menu? `known` are the windows on the taskbar, which are none.
pub fn menu_of(process: u32, known: impl Fn(isize) -> bool) -> bool {
    let h = foreground();
    if process == 0 || pid(hwnd(h)) != process {
        return false;
    }
    unsafe {
        // An ordinary menu belongs to a window that stays hidden, others are a window themselves.
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let open = GetGUIThreadInfo(GetWindowThreadProcessId(hwnd(h), None), &mut i).is_ok() && (i.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 != 0;
        open || !known(h) && IsWindowVisible(hwnd(h)).as_bool() && !IsIconic(hwnd(h)).as_bool()
    }
}
/// The window itself, or the main one if it is a dialog of it.
pub fn root_owner(h: isize) -> isize {
    unsafe { id(GetAncestor(hwnd(h), GA_ROOTOWNER)) }
}
pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
pub fn exists(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}
pub fn activate(h: isize) {
    unsafe {
        let w = hwnd(h);
        // Windows refuses this for programs that run as administrator, but lets us switch to them,
        // which brings them back as well.
        if IsIconic(w).as_bool() && !ShowWindowAsync(w, SW_RESTORE).as_bool() {
            crate::util::foreground(w);
            SwitchToThisWindow(w, true);
        }
    }
    front(h);
}
/// Give it the keyboard, whatever state it is in.
pub fn front(h: isize) {
    // Bring its open dialog, if there is one.
    crate::util::foreground(unsafe { GetLastActivePopup(hwnd(h)) });
}

/// Let whoever wants to come to the front, as far as this is ours to give.
pub fn let_forward() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Where a window ends up when it is dropped somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    pub zone: Option<Zone>,
    /// What will be seen of it, on the desktop.
    pub seen: Rect,
    /// Its real place, which includes the invisible edges that are there to be grabbed.
    place: Rect,
    maximized: bool,
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// Where window `h` goes when it is dropped at that point of the desktop. A maximised one stays
/// maximised and a full-screen one full-screen, so on the screen they are on they go nowhere.
/// Others keep their size.
pub fn landing(h: isize, x: i32, y: i32, snap: Option<(bool, i32)>) -> Option<Landing> {
    landing_with_size(h, x, y, snap, None)
}

pub fn landing_with_size(h: isize, x: i32, y: i32, snap: Option<(bool, i32)>, size: Option<(f32, f32)>) -> Option<Landing> {
    unsafe {
        let w = hwnd(h);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let info = |m: HMONITOR| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(m, &mut i).as_bool().then_some(i)
        };
        let dpi = |m: HMONITOR| {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            x as f32
        };
        let (was, to) = (MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST));
        let (old, new) = (info(was)?, info(to)?);
        let hidden = IsIconic(w).as_bool();
        let maximized = IsZoomed(w).as_bool() || hidden && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        if maximized && !hidden && was == to && snap.is_none() {
            return None;
        }
        let mut place = from(p.rcNormalPosition);
        let mut edges = [0.0; 4];
        if !hidden && !maximized {
            let mut r = RECT::default();
            GetWindowRect(w, &mut r).ok()?;
            place = from(r);
            if r == old.rcMonitor {
                let all = from(new.rcMonitor);
                return (was != to).then_some(Landing { monitor: id_of(to), seen: all, place: all, maximized, zone: None });
            }
            let mut q = RECT::default();
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0) as f32);
            }
        }
        let scale = dpi(to) / 96.0;
        let k = scale * 96.0 / dpi(was);
        let [l, t, r, b] = edges;
        let (width, height) = size.unwrap_or((place.w, place.h));
        let mut seen = land(((width - l - r) * k, (height - t - b) * k), (x as f32, y as f32), from(new.rcWork));
        let mut zone = None;
        if let Some((top, band)) = snap.filter(|_| GetWindowLongW(w, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0) {
            let mut work = new.rcWork;
            if top {
                work.top = work.top.max(new.rcMonitor.top + band);
            } else {
                work.bottom = work.bottom.min(new.rcMonitor.bottom - band);
            }
            if let Some(z) = Zone::hit(from(new.rcMonitor), x as f32, y as f32, scale) {
                let tile = z.bounds(from(work), (8.0 * scale).round());
                if tile.w >= 240.0 * scale && tile.h >= 160.0 * scale {
                    zone = Some(z);
                    seen = tile;
                }
            }
        }
        if maximized && !hidden && was == to && zone.is_none() {
            return None;
        }
        let maximized = maximized && zone.is_none();
        let place = rect(seen.x - l * k, seen.y - t * k, seen.w + (l + r) * k, seen.h + (t + b) * k);
        Some(Landing { monitor: id_of(to), seen: if maximized { from(new.rcWork) } else { seen }, place, maximized, zone })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movable {
    pub h: isize,
    owner: (u32, u64),
    monitor: isize,
}

fn identity(w: HWND) -> Option<(u32, u64)> {
    unsafe {
        let id = pid(w);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let (mut a, mut b, mut k, mut u) = Default::default();
        let ok = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok();
        let _ = CloseHandle(p);
        ok.then_some((id, crate::stats::ft(a)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub window: Movable,
    pub original: Rect,
    frame: Rect,
    minimum: (f32, f32),
}

pub fn work_area(m: &crate::util::Monitor, top: bool, band: i32) -> Option<Rect> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        GetMonitorInfoW(HMONITOR(m.id as *mut _), &mut info).ok().ok()?;
    }
    Some(reserved_work(m, info.rcWork, top, band))
}

fn reserved_work(m: &crate::util::Monitor, mut work: RECT, top: bool, band: i32) -> Rect {
    if top {
        work.top = work.top.max(m.y + band)
    } else {
        work.bottom = work.bottom.min(m.y + m.h - band)
    }
    from(work)
}

#[test]
fn unequal_minimums_reject_only_the_undersized_destination() {
    let t = Tile { window: Movable { h: 0, owner: (0, 0), monitor: 0 }, original: rect(-8., 0., 616., 409.), frame: rect(8., 0., 16., 9.), minimum: (600., 400.) };
    let small = Tile { minimum: (250., 180.), ..t };
    let left = rect(-900., 40., 600., 400.);
    let right = rect(-292., 40., 292., 400.);
    assert!(t.destination(left).is_some() && t.destination(right).is_none());
    assert!(small.destination(right).is_some());
    assert_eq!(t.destination(t.visible()), Some(t.original));
}
#[test]
fn reserve_bar_once_across_display_scales() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.] {
        let m = crate::util::Monitor { id: 1, name: String::new(), x: -1351, y: -199, w: 1351, h: 2401, scale, primary: false };
        let bounds = RECT { left: m.x, top: m.y, right: 0, bottom: m.y + m.h };
        let band = (52. * scale).round() as i32;
        for top in [false, true] {
            assert_eq!(reserved_work(&m, bounds, top, 0), from(bounds));
            let mut already = bounds;
            if top {
                already.top += band;
            } else {
                already.bottom -= band;
            }
            assert_eq!(reserved_work(&m, bounds, top, band), from(already));
            assert_eq!(reserved_work(&m, already, top, band), from(already));
        }
    }
}

impl Tile {
    pub fn maximized_size(h: isize) -> Option<(f32, f32)> {
        let w = hwnd(h);
        unsafe {
            if !IsZoomed(w).as_bool() {
                return None;
            }
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(w, &mut p).ok()?;
            let r = from(p.rcNormalPosition);
            (r.w > 0. && r.h > 0.).then_some((r.w, r.h))
        }
    }

    pub fn session_frame(app: &Win, work: Rect) -> Option<Rect> {
        let w = hwnd(app.hwnd);
        if app.minimized || app.pid == std::process::id() || !Self::eligible(app.hwnd) || !on_taskbar(w, false) || pid(w) != app.pid || elevated(app.pid) {
            return None;
        }
        unsafe {
            if IsZoomed(w).as_bool() {
                return Some(work);
            }
            let mut r = RECT::default();
            DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
            (r.right > r.left && r.bottom > r.top && fullscreen(app.hwnd).is_none()).then(|| from(r))
        }
    }

    pub fn candidate(h: isize) -> bool {
        Self::eligible(h) && !unsafe { IsZoomed(hwnd(h)).as_bool() }
    }

    fn eligible(h: isize) -> bool {
        let w = hwnd(h);
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
            let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
            style.contains(WS_THICKFRAME)
                && (style & (WS_CHILD | WS_DISABLED | WS_MINIMIZE)).0 == 0
                && (ex & (WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE)).0 == 0
                && !GetWindow(w, GW_OWNER).is_ok_and(|o| !o.is_invalid())
                && w != GetShellWindow()
        }
    }

    pub fn restore_maximized(h: isize, expected_pid: u32) -> bool {
        let w = hwnd(h);
        unsafe {
            if !IsZoomed(w).as_bool() || !Self::eligible(h) || !on_taskbar(w, false) || hung(h) || fullscreen(h).is_some() {
                return false;
            }
            let Some(owner) = identity(w) else { return false };
            if owner.0 != expected_pid || owner.0 == std::process::id() || elevated(owner.0) {
                return false;
            }
            let window = Movable { h, owner, monitor: id_of(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST)) };
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if window.native_loop() != Some(false) || GetWindowPlacement(w, &mut p).is_err() || p.showCmd != SW_SHOWMAXIMIZED.0 as u32 || identity(w) != Some(owner) {
                return false;
            }
            p.showCmd = SW_SHOWNOACTIVATE.0 as u32;
            p.flags = WPF_ASYNCWINDOWPLACEMENT;
            SetWindowPlacement(w, &p).is_ok()
        }
    }

    pub fn compact(self, factor: f32) -> (f32, f32) {
        let size = |d: f32, min: f32| (d * factor).round().max(min).min(d);
        (size(self.original.w, self.minimum.0 + self.frame.w), size(self.original.h, self.minimum.1 + self.frame.h))
    }

    pub fn target(self, m: &crate::util::Monitor, work: Rect, at: (i32, i32)) -> Option<Landing> {
        let zone = Zone::hit(rect(m.x as f32, m.y as f32, m.w as f32, m.h as f32), at.0 as f32, at.1 as f32, m.scale)?;
        let seen = zone.bounds(work, (8. * m.scale).round());
        Some(Landing { monitor: m.id, zone: Some(zone), seen, place: self.destination(seen)?, maximized: false })
    }

    pub fn capture(h: isize, monitor: isize, scale: f32) -> Option<Self> {
        let w = hwnd(h);
        unsafe {
            if !Self::candidate(h) || !on_taskbar(w, false) || fullscreen(h).is_some() {
                return None;
            }
            let owner = identity(w)?;
            if owner.0 == std::process::id() || elevated(owner.0) {
                return None;
            }
            let window = Movable { h, owner, monitor };
            let original = window.bounds()?;
            let mut q = RECT::default();
            DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).ok()?;
            let seen = from(q);
            let frame = rect(seen.x - original.x, seen.y - original.y, original.w - seen.w, original.h - seen.h);
            let mut size = MINMAXINFO::default();
            if SendMessageTimeoutW(w, WM_GETMINMAXINFO, WPARAM(0), LPARAM(&mut size as *mut _ as isize), SMTO_ABORTIFHUNG | SMTO_BLOCK, 20, None).0 == 0 {
                return None;
            }
            let minimum = ((size.ptMinTrackSize.x as f32 - frame.w).max(240. * scale), (size.ptMinTrackSize.y as f32 - frame.h).max(160. * scale));
            Some(Self { window, original, frame, minimum })
        }
    }
    pub fn minimum(self) -> (f32, f32) {
        self.minimum
    }
    pub fn visible(self) -> Rect {
        rect(self.original.x + self.frame.x, self.original.y + self.frame.y, self.original.w - self.frame.w, self.original.h - self.frame.h)
    }
    pub fn destination(self, r: Rect) -> Option<Rect> {
        (r.w >= self.minimum.0 && r.h >= self.minimum.1).then(|| rect(r.x - self.frame.x, r.y - self.frame.y, r.w + self.frame.w, r.h + self.frame.h))
    }
}

fn live_resize_class(name: &str) -> bool {
    !name.eq_ignore_ascii_case("LarpLauncherWindow")
}

#[test]
fn defer_expensive_launcher_resizes_only() {
    assert!(!live_resize_class("LarpLauncherWindow"));
    assert!(live_resize_class("sgaWindowClass"));
    assert!(live_resize_class("GPUI::Window"));
}

impl Movable {
    pub fn live_resize(self) -> bool {
        live_resize_class(&class(hwnd(self.h)))
    }

    pub fn same_app(self, other: Self) -> bool {
        self.h == other.h && self.owner == other.owner
    }

    pub fn monitor(self) -> isize {
        self.monitor
    }

    pub fn current(mut self) -> Option<(Self, Rect)> {
        self.monitor = unsafe { id_of(MonitorFromWindow(hwnd(self.h), MONITOR_DEFAULTTONEAREST)) };
        Some((self, self.bounds()?))
    }

    pub fn native_loop(self) -> Option<bool> {
        unsafe {
            let thread = GetWindowThreadProcessId(hwnd(self.h), None);
            if thread == 0 {
                return None;
            }
            let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            GetGUIThreadInfo(thread, &mut info).ok()?;
            Some(info.flags.contains(GUI_INMOVESIZE))
        }
    }

    pub fn caption(self, at: (i32, i32)) -> bool {
        Self::caption_at(self.h, at)
    }

    pub fn caption_at(h: isize, at: (i32, i32)) -> bool {
        Self::hit_at(h, at) == Some(HTCAPTION)
    }

    pub fn hit_at(h: isize, (x, y): (i32, i32)) -> Option<u32> {
        let mut hit = 0;
        let point = LPARAM(((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize);
        let ok = unsafe { SendMessageTimeoutW(hwnd(h), WM_NCHITTEST, WPARAM(0), point, SMTO_BLOCK | SMTO_ABORTIFHUNG, 20, Some(&mut hit)).0 != 0 };
        ok.then_some(hit as u32)
    }

    pub fn handoff(self) -> bool {
        self.native_loop() == Some(true) && self.bounds().is_some() && unsafe { PostMessageW(Some(hwnd(self.h)), WM_CANCELMODE, WPARAM(0), LPARAM(0)).is_ok() }
    }

    pub fn begin(h: isize, to: &Landing) -> Option<(Self, Rect, Rect)> {
        let owner = identity(hwnd(h))?;
        if to.maximized || elevated(owner.0) || fullscreen(h).is_some() {
            return None;
        }
        let handle = Self { h, owner, monitor: to.monitor };
        let start = handle.bounds()?;
        Some((handle, start, to.place))
    }

    pub fn bounds(self) -> Option<Rect> {
        unsafe {
            let w = hwnd(self.h);
            if identity(w)? != self.owner
                || IsIconic(w).as_bool()
                || IsZoomed(w).as_bool()
                || !IsWindowVisible(w).as_bool()
                || hung(self.h)
                || cloaked(w)
                || id_of(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST)) != self.monitor
            {
                return None;
            }
            let mut r = RECT::default();
            GetWindowRect(w, &mut r).ok()?;
            Some(from(r))
        }
    }

    pub fn step(self, current: Rect, next: Rect) -> bool {
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOOWNERZORDER;
        if current.w == next.w && current.h == next.h {
            flags |= SWP_NOSIZE;
        }
        unsafe { SetWindowPos(hwnd(self.h), None, next.x as i32, next.y as i32, next.w as i32, next.h as i32, flags).is_ok() }
    }
}
/// Move it there. `false` when Windows does not allow it, because the program
/// runs as administrator. A program that hangs moves when it is back.
pub fn move_to(h: isize, l: &Landing) -> bool {
    unsafe {
        let (w, r) = (hwnd(h), l.place);
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WPF_ASYNCWINDOWPLACEMENT,
                showCmd: SW_SHOWNOACTIVATE.0 as u32,
                rcNormalPosition: RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 },
                ..Default::default()
            };
            if SetWindowPlacement(w, &p).is_err() {
                return false;
            }
        }
        // On a screen with another scale it changes its size by itself, so it is told twice.
        for _ in 0..2 {
            if SetWindowPos(w, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_err() {
                return false;
            }
        }
        if l.maximized {
            let _ = ShowWindowAsync(w, SW_MAXIMIZE);
        }
        true
    }
}
fn id_of(m: HMONITOR) -> isize {
    m.0 as isize
}
pub struct Restored {
    pub window: Movable,
    placement: WINDOWPLACEMENT,
}

impl Restored {
    pub fn begin(h: isize, pid: u32, monitor: isize) -> Option<Self> {
        let w = hwnd(h);
        let owner = identity(w)?;
        let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { GetWindowPlacement(w, &mut placement).ok()? };
        if owner.0 != pid || placement.showCmd != SW_SHOWMAXIMIZED.0 as u32 || !Tile::restore_maximized(h, pid) {
            return None;
        }
        Some(Self { window: Movable { h, monitor, owner }, placement })
    }

    pub fn undo(mut self) {
        let w = hwnd(self.window.h);
        if identity(w) == Some(self.window.owner) && on_taskbar(w, false) && !unsafe { IsIconic(w).as_bool() } {
            self.placement.flags |= WPF_ASYNCWINDOWPLACEMENT;
            unsafe {
                let _ = SetWindowPlacement(w, &self.placement);
            }
        }
    }
}

struct DockFrame {
    h: isize,
    owner: (u32, u64),
    outer: Rect,
    visible: Rect,
}

thread_local! {
    static DOCK_FRAMES: RefCell<Vec<DockFrame>> = const { RefCell::new(Vec::new()) };
}

pub struct DockWindow {
    pub h: isize,
    pub frame: Rect,
    owner: (u32, u64),
    front: isize,
    maximized: bool,
    suppressed: bool,
}

impl Drop for DockWindow {
    fn drop(&mut self) {
        self.resume();
    }
}

impl DockWindow {
    pub fn capture(h: isize, restore: bool) -> Option<Self> {
        unsafe {
            let w = hwnd(h);
            if IsIconic(w).as_bool() != restore || !on_taskbar(w, false) {
                return None;
            }
            let owner = identity(w)?;
            let mut r = RECT::default();
            let mut maximized = false;
            let frame = if restore {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                GetWindowPlacement(w, &mut p).ok()?;
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut info).ok().ok()?;
                maximized = p.flags.contains(WPF_RESTORETOMAXIMIZED);
                if maximized {
                    from(info.rcWork)
                } else {
                    from(p.rcNormalPosition).offset((info.rcWork.left - info.rcMonitor.left) as f32, (info.rcWork.top - info.rcMonitor.top) as f32)
                }
            } else {
                DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
                from(r)
            };
            let frame = DOCK_FRAMES.with_borrow_mut(|frames| {
                if restore {
                    frames.iter().find(|f| f.h == h && f.owner == owner && f.outer == frame).map_or(frame, |f| f.visible)
                } else {
                    frames.retain(|f| f.h != h);
                    frames.truncate(63);
                    if GetWindowRect(w, &mut r).is_ok() {
                        frames.insert(0, DockFrame { h, owner, outer: from(r), visible: frame });
                    }
                    frame
                }
            });
            (frame.w > 0. && frame.h > 0.).then_some(Self { h, frame, owner, front: foreground(), maximized, suppressed: false })
        }
    }

    pub fn same_window(&self) -> bool {
        identity(hwnd(self.h)) == Some(self.owner)
    }

    pub fn interrupted(&self) -> bool {
        let w = hwnd(self.h);
        unsafe {
            let popup = GetLastActivePopup(w);
            !self.same_window() || !on_taskbar(w, false) || GetWindowLongW(w, GWL_STYLE) as u32 & WS_DISABLED.0 != 0 || (popup != w && IsWindowVisible(popup).as_bool())
        }
    }

    pub fn rearm(&mut self) -> bool {
        let Some(next) = Self::capture(self.h, true).filter(|next| next.owner == self.owner) else { return false };
        self.front = next.front;
        self.maximized = next.maximized;
        true
    }

    fn transitions(&self, disabled: bool) -> bool {
        let w = hwnd(self.h);
        let value = BOOL::from(disabled);
        identity(w) == Some(self.owner) && unsafe { DwmSetWindowAttribute(w, DWMWA_TRANSITIONS_FORCEDISABLED, &value as *const _ as _, size_of::<BOOL>() as u32) }.is_ok()
    }

    pub fn suppress(&mut self) -> bool {
        self.suppressed = self.transitions(true);
        self.suppressed
    }

    fn resume(&mut self) {
        if self.suppressed && self.transitions(false) {
            self.suppressed = false;
        }
    }

    pub fn restored_frame(&self) -> Option<Rect> {
        let w = hwnd(self.h);
        unsafe {
            if identity(w)? != self.owner || IsIconic(w).as_bool() || !IsWindowVisible(w).as_bool() || cloaked(w) || windows::Win32::Graphics::Gdi::GetUpdateRect(w, None, false).as_bool() {
                return None;
            }
            let mut r = RECT::default();
            DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).ok()?;
            (r.right > r.left && r.bottom > r.top).then(|| from(r))
        }
    }

    pub fn restore(&mut self) -> bool {
        let w = hwnd(self.h);
        if foreground() != self.front || !unsafe { IsIconic(w) }.as_bool() || !on_taskbar(w, false) || identity(w) != Some(self.owner) {
            return false;
        }
        self.suppress();
        if self.maximized {
            unsafe {
                if !ShowWindowAsync(w, SW_SHOWMAXIMIZED).as_bool() {
                    let _ = PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(SC_MAXIMIZE as usize), LPARAM(0));
                }
                let _ = SetForegroundWindow(w);
            }
        } else {
            activate(self.h);
        }
        true
    }
}

pub fn minimize(h: isize) {
    unsafe {
        // A program that runs as administrator does not take this from us, but it does take the command of its own menu.
        if !ShowWindowAsync(hwnd(h), SW_MINIMIZE).as_bool() {
            let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
        }
    }
}
/// Win+Up and Win+Down, for a window that has the buttons for it.
pub fn resize(h: isize, up: bool) {
    unsafe {
        let w = hwnd(h);
        let style = GetWindowLongW(w, GWL_STYLE) as u32;
        let (needs, to) = match (up, IsZoomed(w).as_bool()) {
            (true, _) => (WS_MAXIMIZEBOX, SW_MAXIMIZE),
            (false, true) => (WS_MAXIMIZEBOX, SW_RESTORE),
            (false, false) => (WS_MINIMIZEBOX, SW_MINIMIZE),
        };
        if style & needs.0 != 0 {
            let _ = ShowWindowAsync(w, to);
        }
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}
pub fn hung(h: isize) -> bool {
    unsafe { IsHungAppWindow(hwnd(h)).as_bool() }
}
/// The process that draws the desktop.
pub fn is_shell(pid: u32) -> bool {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut p)) };
    pid == 0 || pid == p
}
/// End a program, but never the desktop.
pub fn end_task(pid: u32) -> bool {
    pid != std::process::id() && !is_shell(pid) && end(pid)
}
pub fn end_sample(pid: u32, started: u64) -> bool {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    if started == 0 || pid <= 4 || pid == std::process::id() || is_shell(pid) {
        return false;
    }
    unsafe {
        let (mut session, mut current) = (0, 0);
        if ProcessIdToSessionId(pid, &mut session).is_err() || ProcessIdToSessionId(std::process::id(), &mut current).is_err() || session == 0 || session != current {
            return false;
        }
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid) else { return false };
        let (mut a, mut b, mut k, mut u) = Default::default();
        let ok = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok() && crate::stats::ft(a) == started && TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        ok
    }
}
pub fn end(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let r = TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        r
    }
}
pub fn elevated(pid: u32) -> bool {
    use windows::Win32::Security::*;
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let mut t = HANDLE::default();
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok() && GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        let _ = CloseHandle(p);
        !ok || e.TokenIsElevated != 0
    }
}

fn is_fullscreen_window(class: &str, style: WINDOW_STYLE, zoomed: bool, r: RECT, q: RECT) -> bool {
    if matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow" | "IslandWindow" | "Windows.UI.Core.CoreWindow" | "ForegroundStaging" | "MultitaskingViewFrame") {
        return false;
    }
    // Programs that draw their own title bar clear `WS_CAPTION`, or resize to `rcWork` without
    // `WS_MAXIMIZE`, and while the taskbar is hidden `rcWork` is the whole screen.
    // Being maximised alone says nothing: a browser that was maximised still is while it plays a video in full
    // screen, but it has taken its frame off.
    let resizable = style.contains(WS_THICKFRAME);
    let maximised = zoomed || style.contains(WS_MAXIMIZE);
    if maximised && (resizable || style.contains(WS_CAPTION)) || resizable && !style.contains(WS_POPUP) {
        return false;
    }
    r.left <= q.left && r.top <= q.top && r.right >= q.right && r.bottom >= q.bottom
}

/// The monitor a window covers completely, taskbar area included.
pub fn fullscreen(h: isize) -> Option<isize> {
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindowVisible(w).as_bool() || cloaked(w) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() {
            return None;
        }
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        is_fullscreen_window(&class(w), style, IsZoomed(w).as_bool(), r, i.rcMonitor).then_some(m.0 as isize)
    }
}
/// Does what is visible of a window reach into this part of a monitor (`left, top, right, bottom`)?
pub fn reaches(h: isize, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> bool {
    unsafe {
        let w = hwnd(h);
        // A maximised window hangs a little over the edges, into the next monitor.
        if IsZoomed(w).as_bool() && MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != monitor {
            return false;
        }
        let mut q = RECT::default();
        // Without the invisible edges that are there to be grabbed.
        if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(w, &mut q).is_err() {
            return false;
        }
        q.left < r && q.right > l && q.top < b && q.bottom > t
    }
}
fn is_shell_overlay(class: &str, exe: &str) -> bool {
    if matches!(class, "MultitaskingViewFrame" | "XamlExplorerHostIslandWindow" | "ForegroundStaging") {
        return true;
    }
    let name = file_stem(exe);
    name.eq_ignore_ascii_case("StartMenuExperienceHost")
        || name.eq_ignore_ascii_case("SearchHost")
        || name.eq_ignore_ascii_case("SearchApp")
        || name.eq_ignore_ascii_case("SearchUI")
        || name.eq_ignore_ascii_case("ShellExperienceHost")
}

/// Whether `h` belongs to a native Windows shell overlay (Start menu, Search, Task View, etc.).
pub fn shell_overlay(h: isize) -> bool {
    if h == 0 {
        return false;
    }
    unsafe {
        let w = hwnd(h);
        let mut p = 0;
        GetWindowThreadProcessId(w, Some(&mut p));
        if p == 0 || p == GetCurrentProcessId() {
            return false;
        }
        let c = class(w);
        if c == "ApplicationFrameWindow" {
            if let Ok(inner) = FindWindowExW(Some(w), None, w!("Windows.UI.Core.CoreWindow"), None) {
                GetWindowThreadProcessId(inner, Some(&mut p));
            }
        }
        let exe = process_path(p).unwrap_or_default();
        is_shell_overlay(&c, &exe)
    }
}

/// Windows itself says a full-screen game is running.
pub fn game_running() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}
/// Windows keeps a list of the games it has seen, for its Game Bar and Game Mode. It knows those that come from no shop
/// and those that fill the screen with an ordinary window. `exe` is a full path in small letters.
pub fn listed_game(exe: &str) -> bool {
    const LIST: &str = r"System\GameConfigStore\Children";
    /// A game started for the first time may join the list a moment later, so a no is asked about again.
    const AGAIN: Duration = Duration::from_secs(5);
    thread_local!(static LAST: RefCell<(String, bool, Option<Instant>)> = const { RefCell::new((String::new(), false, None)) });
    if exe.is_empty() {
        return false;
    }
    LAST.with_borrow_mut(|last| {
        if last.0 != exe || !last.1 && last.2.is_none_or(|t| t.elapsed() > AGAIN) {
            let yes = reg_keys(HKEY_CURRENT_USER, LIST).iter().any(|k| reg_text(HKEY_CURRENT_USER, &format!("{LIST}\\{k}"), "MatchedExeFullPath").is_some_and(|p| p.to_lowercase() == exe));
            *last = (exe.into(), yes, Some(Instant::now()));
        }
        last.1
    })
}

/// What Explorer puts its own surfaces in: the bubbles for volume and brightness, but also Alt+Tab and Task View.
const ISLAND: &str = "XamlExplorerHostIslandWindow";
/// Small enough for a bubble. The others cover the screen, or most of it.
fn bubble_size(r: RECT, screen: RECT) -> bool {
    let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
    let ((w, h), (sw, sh)) = (size(r), size(screen));
    w > 0 && h > 0 && w * 3 < sw && h * 6 < sh
}
fn is_bubble(h: HWND) -> bool {
    unsafe {
        let mut r = RECT::default();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetWindowRect(h, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() && bubble_size(r, m.rcMonitor)
    }
}
/// Hide it, if it is still what it was. Explorer shows it again by itself the next time, whether we are there or not.
pub fn hide_bubble(h: isize) {
    let h = hwnd(h);
    unsafe {
        if IsWindowVisible(h).as_bool() && class(h) == ISLAND && is_bubble(h) {
            // Not waiting: if Explorer hangs, the bar must not hang with it.
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Moving(isize, (i32, i32)),
    /// Something appeared, disappeared, moved between desktops, was dropped somewhere or minimised.
    List,
    /// Another process took the foreground.
    Foreground,
    /// The window in front moved or changed size; only with `FOLLOW`.
    Moved,
    /// A taskbar window of Explorer was shown.
    Taskbar,
    /// A window like the one Windows shows the volume in; which one.
    Bubble(isize),
}

/// Report `Change::Moved` as well.
pub static FOLLOW: AtomicBool = AtomicBool::new(false);
/// While a window is dragged it moves with every step of the mouse; this often is enough.
const MOVES: Duration = Duration::from_millis(50);

thread_local! {
    static POST: RefCell<Option<Post<Change>>> = const { RefCell::new(None) };
    static FOLLOWED: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    static MOVED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Watch for what the shell hook does not report. Runs on its own thread; costs nothing while nothing happens.
pub fn watch(post: Post<Change>) {
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
            return;
        }
        let what = match ev {
            EVENT_SYSTEM_FOREGROUND => {
                follow(h);
                Change::Foreground
            }
            // It may be on another screen now, which changes the list.
            EVENT_SYSTEM_MOVESIZESTART => Change::Moving(id(h), crate::util::cursor()),
            EVENT_SYSTEM_MOVESIZEEND => Change::List,
            EVENT_OBJECT_LOCATIONCHANGE => {
                let now = Instant::now();
                if unsafe { GetAncestor(h, GA_ROOT) } != h || MOVED.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                MOVED.set(Some(now));
                Change::Moved
            }
            EVENT_OBJECT_SHOW => {
                match class(h).as_str() {
                    "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => {}
                    ISLAND if is_bubble(h) => return tell(Change::Bubble(id(h))),
                    _ => return,
                }
                // Explorer may show it as often as we hide it. Whoever hears of it looks again a little later.
                let now = Instant::now();
                if SHOWN.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                SHOWN.set(Some(now));
                Change::Taskbar
            }
            _ => Change::List,
        };
        tell(what);
    }
    fn tell(what: Change) {
        POST.with_borrow(|p| {
            if let Some(p) = p {
                p(what)
            }
        });
    }
    /// Places are reported for everything that moves, the pointer included, so listen to one thread only.
    fn follow(h: HWND) {
        unsafe {
            if let Some(old) = FOLLOWED.take() {
                let _ = UnhookWinEvent(old);
            }
            if FOLLOW.load(Relaxed) {
                let thread = GetWindowThreadProcessId(h, None);
                if thread != 0 {
                    let e = EVENT_OBJECT_LOCATIONCHANGE;
                    FOLLOWED.set(Some(SetWinEventHook(e, e, None, Some(hook), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)));
                }
            }
        }
    }
    crate::util::thread("windows", move || unsafe {
        POST.set(Some(post));
        for (a, b) in [
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        ] {
            SetWinEventHook(a, b, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        follow(GetForegroundWindow());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

/// A readable name for a program without one: its file description, else the file name.
pub fn describe(exe: &str) -> String {
    use windows::Win32::Storage::FileSystem::*;
    let read = || unsafe {
        let p = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut q, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut q, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(q as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut q, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = text(std::slice::from_raw_parts(q as *const u16, len as usize));
        (!s.trim().is_empty()).then(|| s.trim().to_string())
    };
    read().unwrap_or_else(|| file_stem(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_the_icon_it_was_given() {
        unsafe {
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("icon"), WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
            assert!(icon(id(w)).is_none());
            let i = LoadIconW(None, IDI_WARNING).unwrap();
            SendMessageW(w, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(i.0 as isize)));
            assert!(icon(id(w)).is_some_and(|p| p.w > 0 && p.bgra.iter().any(|b| *b != 0)));
            DestroyWindow(w).unwrap();
            assert!(icon(id(w)).is_none(), "gone");
        }
    }
    #[test]
    fn a_program_windows_never_saw_as_a_game_is_not_listed() {
        assert!(!listed_game(""));
        assert!(!listed_game(r"c:\windows\explorer.exe"));
    }
    #[test]
    #[ignore = "needs a computer that has played something"]
    fn games_windows_has_seen_are_listed() {
        let list = r"System\GameConfigStore\Children";
        let all: Vec<_> = reg_keys(HKEY_CURRENT_USER, list).iter().filter_map(|k| reg_text(HKEY_CURRENT_USER, &format!("{list}\\{k}"), "MatchedExeFullPath")).collect();
        assert!(!all.is_empty());
        for p in all {
            assert!(listed_game(&p.to_lowercase()), "{p}");
        }
    }
    #[test]
    fn borderless_maximised_windows_are_not_full_screen() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let over = RECT { left: -7, top: -7, right: 2567, bottom: 1607 };
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP, false, screen, screen));
        assert!(is_fullscreen_window("UnityWndClass", WINDOW_STYLE(0), false, screen, screen));
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_MAXIMIZE | WS_SYSMENU, true, screen, screen), "a video in a browser that was maximised");
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, over, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP | WS_THICKFRAME | WS_MAXIMIZE, true, screen, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_THICKFRAME, false, screen, screen));
        assert!(!is_fullscreen_window("IslandWindow", WS_POPUP, false, screen, screen));
        assert!(!is_fullscreen_window("Windows.UI.Core.CoreWindow", WS_POPUP, false, screen, screen));
    }
    #[test]
    fn a_bubble_is_small() {
        let screen = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        assert!(bubble_size(RECT { left: 2734, top: 960, right: 3026, bottom: 1037 }, screen));
        assert!(!bubble_size(screen, screen), "Task View");
        assert!(!bubble_size(RECT { left: 2200, top: 300, right: 3500, bottom: 700 }, screen), "Alt+Tab");
        assert!(!bubble_size(RECT::default(), screen));
    }
    #[test]
    fn click_through_and_overlay_styles() {
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST));
        assert!(!click_through(WS_EX_TRANSPARENT));
        assert!(!click_through(WS_EX_LAYERED));
        assert!(!click_through(WINDOW_EX_STYLE(0)));
        assert!(overlay_style(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(overlay_style(WS_EX_NOACTIVATE));
        assert!(!overlay_style(WS_EX_TOOLWINDOW));
        assert!(!overlay_style(WS_EX_TOPMOST));
    }
    #[test]
    fn shell_overlay_identifies_windows_start_and_excludes_desktop_and_apps() {
        assert!(is_shell_overlay("Windows.UI.Core.CoreWindow", r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"));
        assert!(is_shell_overlay("Windows.UI.Core.CoreWindow", r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"));
        assert!(is_shell_overlay("Windows.UI.Core.CoreWindow", r"C:\Windows\SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe"));
        assert!(is_shell_overlay("MultitaskingViewFrame", r"C:\Windows\explorer.exe"));
        assert!(is_shell_overlay("XamlExplorerHostIslandWindow", r"C:\Windows\explorer.exe"));
        assert!(!is_shell_overlay("Progman", r"C:\Windows\explorer.exe"));
        assert!(!is_shell_overlay("WorkerW", r"C:\Windows\explorer.exe"));
        assert!(!is_shell_overlay("CabinetWClass", r"C:\Windows\explorer.exe"));
        assert!(!is_shell_overlay("Chrome_WidgetWin_1", r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(!is_shell_overlay("GLFW30", r"C:\Program Files\Java\bin\javaw.exe"));
    }
}
