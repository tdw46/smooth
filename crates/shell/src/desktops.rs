use crate::app::{App, Tick};
use crate::jobs::{Link, Msg};
use crate::state::{Field, What};
use crate::views::{mission::Picker, topic};
use smooth_compose::Bitmap;
use smooth_core::{rect, Rect};
use smooth_platform::{image::Pixels, wallpaper};
use smooth_platform::{util, wins};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use std::{collections::HashMap, rc::Rc};
use windows_vd::core::GUID;
use windows_vd::Win32::Foundation::HWND;

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    pub desktops: Vec<(u128, String)>,
    pub current: u128,
    pub frames: Vec<(isize, Rect, u128)>,
    pub apps: HashMap<isize, String>,
}

impl Snapshot {
    pub fn label(&self, index: usize) -> String {
        let name = &self.desktops[index].1;
        if name.is_empty() {
            format!("Desktop {}", index + 1)
        } else {
            name.clone()
        }
    }
    pub fn removable(&self, id: u128) -> bool {
        id != 0 && id != self.current && self.desktops.len() > 1 && self.desktops.iter().any(|(k, _)| *k == id) && !self.frames.iter().any(|(_, _, d)| *d == id)
    }
    pub fn active_index(&self) -> usize {
        self.desktops.iter().position(|d| d.0 == self.current).unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Model {
    pub data: Snapshot,
    pub walls: HashMap<(u128, isize), Rc<Bitmap>>,
    pub frost: HashMap<(u128, isize), Rc<Bitmap>>,
    pub flight: Option<Transfer>,
    pub pending: isize,
    dropping: Option<(isize, u32, u128)>,
    pub removing: Option<u128>,
    pub editing: Option<(u128, String)>,
    pub offset: usize,
    pub tx: Option<Provider>,
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Transfer {
    pub from: u128,
    pub to: u128,
    pub direction: f32,
    pub sent: bool,
    pub direct: bool,
}

type Pictures = HashMap<(u128, isize), Pixels>;

pub fn frost_top(p: &mut Pixels, (edge, clear): (f32, f32)) {
    let height = (p.h as f32 * clear).ceil().min(p.h as f32) as u32;
    let edge = p.h as f32 * edge;
    let falloff = (height as f32 - edge).max(1.);
    let stride = p.w as usize * 4;
    if stride == 0 || height == 0 {
        return;
    }
    let radius = (p.w as usize / 96).clamp(4, 26);
    let light = radius.div_ceil(4);
    let start = (edge as usize).min(height as usize);
    let end = (height as usize + 3 * (light + radius)).min(p.h as usize);
    let mut band = Pixels { w: p.w, h: end as u32, bgra: p.bgra[..end * stride].to_vec() };
    band.blur(light);
    let soft = band.bgra[start * stride..height as usize * stride].to_vec();
    band.blur(((radius * radius - light * light) as f32).sqrt().round() as usize);
    let fog = band.bgra;
    p.bgra[..start * stride].copy_from_slice(&fog[..start * stride]);
    for y in start..height as usize {
        let t = ((height as f32 - y as f32) / falloff).min(1.);
        let k = (256. * t * t * (3. - 2. * t)).round() as u32;
        let (a, b, c) = ((256 - k).pow(2), 2 * k * (256 - k), k * k);
        let row = &mut p.bgra[y * stride..(y + 1) * stride];
        let mid = &soft[(y - start) * stride..(y - start + 1) * stride];
        let full = &fog[y * stride..(y + 1) * stride];
        for ((v, &m), &f) in row.iter_mut().zip(mid).zip(full) {
            *v = ((*v as u32 * a + m as u32 * b + f as u32 * c + 32768) >> 16) as u8;
        }
    }
}

type Slot = (u128, isize);

pub struct Backgrounds {
    slots: HashMap<Slot, String>,
    changed: Pictures,
    bands: Pictures,
}

impl Model {
    pub fn wall(&self, monitor: isize) -> Option<&Rc<Bitmap>> {
        let id = self.flight.filter(|f| f.to != 0).map_or(self.data.current, |f| f.to);
        self.walls.get(&(id, monitor)).or_else(|| self.walls.get(&(0, monitor)))
    }

    pub fn update_walls(&mut self, update: Backgrounds) {
        self.walls.retain(|slot, _| update.slots.contains_key(slot));
        self.frost.retain(|slot, _| update.slots.contains_key(slot) && !update.changed.contains_key(slot));
        for (slot, p) in update.bands {
            self.frost.insert(slot, Bitmap::new(p.w, p.h, p.bgra));
        }
        for (slot, p) in update.changed {
            self.walls.insert(slot, Bitmap::new(p.w, p.h, p.bgra));
        }
    }
}

pub fn set_picture(path: &str) -> bool {
    let file = std::path::Path::new(path);
    if !file.is_absolute() || !file.is_file() {
        return false;
    }
    if !supported() {
        return wallpaper::set(path);
    }
    let Ok(id) = winvd::get_current_desktop().and_then(|d| d.get_id()) else {
        return false;
    };
    winvd::get_desktop(id).set_wallpaper(path).is_ok()
}

fn assigned_wallpaper(id: u128) -> Option<String> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{{{:?}}}", GUID::from_u128(id));
    util::reg_text(HKEY_CURRENT_USER, &key, "Wallpaper").map(|p| p.trim().to_owned()).filter(|p| std::path::Path::new(p).is_file())
}

fn desktop_picture(id: u128) -> Option<String> {
    assigned_wallpaper(id).or_else(|| {
        let path = winvd::get_desktop(GUID::from_u128(id)).get_wallpaper().ok()?;
        std::path::Path::new(&path).is_file().then_some(path)
    })
}

fn backgrounds(ids: &[u128], size_factor: f32, previous: &mut HashMap<Slot, String>) -> Option<Backgrounds> {
    use wallpaper::Picture;
    let monitors = util::monitors();
    let mut sources = Vec::new();
    let mut displays = HashMap::new();
    let paths: Vec<_> = ids.iter().filter_map(|&id| desktop_picture(id).map(|p| (id, p))).collect();
    let area = monitors.iter().map(|m| m.w as f32 * m.h as f32).sum::<f32>() * paths.len() as f32;
    let budget = (12_000_000. / area.max(1.)).sqrt().min(1.);
    for m in monitors {
        let scale = m.scale * size_factor;
        let screen = rect(0., 0., m.w as f32 / scale, m.h as f32 / scale);
        displays.insert(m.id, ((m.w as u32, m.h as u32), Picker::new(screen, ids.len()).fade));
        let source = wallpaper::current(m.x + m.w / 2, m.y + m.h / 2);
        let k = (2048. / m.w.max(m.h) as f32).min(1.);
        let size = |scale: f32| ((m.w as f32 * scale).round().max(1.) as u32, (m.h as f32 * scale).round().max(1.) as u32);
        sources.push(((0, m.id), source, size(k)));
        for (id, path) in &paths {
            sources.push(((*id, m.id), Picture::File(path.clone()), size(k.min(budget))));
        }
    }
    for (id, path) in paths {
        sources.push(((id, 0), Picture::File(path), (400, 225)));
    }
    let mut slots = HashMap::new();
    let mut changed = Pictures::new();
    let mut bands = Pictures::new();
    let mut files = HashMap::<String, Vec<(Slot, u32, u32)>>::new();
    for (slot, src, (w, h)) in sources {
        let key = match &src {
            Picture::File(path) => format!("{w}/{h}/{path}/{:?}/{:?}", std::fs::metadata(path).and_then(|m| m.modified()).ok(), displays.get(&slot.1)),
            Picture::Colour(r, g, b) => format!("{w}/{h}/{r}/{g}/{b}"),
        };
        if previous.get(&slot) != Some(&key) {
            match src {
                Picture::File(path) => files.entry(path).or_default().push((slot, w, h)),
                Picture::Colour(..) => {
                    changed.insert(slot, wallpaper::pixels(&src, w, h));
                }
            }
        }
        slots.insert(slot, key);
    }
    if slots == *previous {
        return None;
    }
    for (path, jobs) in files {
        let edge = jobs.iter().map(|(_, w, h)| w.max(h)).max().copied().unwrap_or(1);
        let Ok((image, original)) = smooth_platform::image::load_with_size(&path, edge * 2) else {
            for (slot, _, _) in jobs {
                slots.remove(&slot);
            }
            continue;
        };
        for (slot, w, h) in jobs {
            let display = displays.get(&slot.1);
            let screen = display.map_or((w, h), |d| d.0);
            let p = wallpaper::fill(&image, original, screen, (w, h));
            if let Some(&(_, band)) = display {
                let mut fog = p.clone();
                frost_top(&mut fog, band);
                fog.h = ((h as f32 * band.1).ceil() as u32).clamp(1, h);
                fog.bgra.truncate((fog.w * fog.h * 4) as usize);
                fog.bgra.shrink_to_fit();
                bands.insert(slot, fog);
            }
            changed.insert(slot, p);
        }
    }
    previous.clone_from(&slots);
    Some(Backgrounds { slots, changed, bands })
}

fn wallpaper_worker(link: Link) -> Sender<(Vec<u128>, f32)> {
    let (tx, rx) = channel::<(Vec<u128>, f32)>();
    util::thread("desktop-backgrounds", move || {
        let mut previous = HashMap::new();
        while let Ok(job) = rx.recv() {
            let (ids, size) = rx.try_iter().last().unwrap_or(job);
            if let Some(update) = backgrounds(&ids, size, &mut previous) {
                link.send(Msg::DesktopBackgrounds(update));
            }
        }
    });
    tx
}

pub struct Provider(Sender<Request>);

impl Drop for Provider {
    fn drop(&mut self) {
        let _ = self.0.send(Request::Stop);
    }
}

impl From<winvd::DesktopEvent> for Request {
    fn from(e: winvd::DesktopEvent) -> Self {
        if matches!(e, winvd::DesktopEvent::WindowChanged(_)) {
            Self::Frames
        } else {
            Self::Refresh
        }
    }
}

fn verified_snapshot<T: PartialEq>(owner: Option<T>, read: impl FnOnce() -> Option<Snapshot>, current: impl FnOnce() -> Option<T>) -> Option<Snapshot> {
    owner.as_ref()?;
    read().filter(|_| current() == owner)
}

fn shell_pid() -> Option<u32> {
    let hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let pid = wins::pid(hwnd);
    (pid != 0 && desktop_host(&util::process_path(pid)?)).then_some(pid)
}

fn desktop_host(path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or_default();
    name.eq_ignore_ascii_case("explorer.exe") || name.eq_ignore_ascii_case("ShellAppRuntime.exe")
}

fn next_request(rx: &std::sync::mpsc::Receiver<Request>, watching: bool, available: bool, owner: Option<u32>) -> Request {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Instant;
    let period = if !available {
        1200
    } else if watching {
        850
    } else {
        3000
    };
    let mut until = Instant::now() + Duration::from_millis(period);
    let mut update = false;
    loop {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Request::Frames) if !watching => {}
            Ok(Request::Refresh | Request::Frames) => {
                update = true;
                until = until.min(Instant::now() + Duration::from_millis(75));
            }
            Ok(other) => return other,
            Err(RecvTimeoutError::Disconnected) => return Request::Stop,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() >= until {
            if shell_pid() != owner {
                return Request::Reconnect;
            }
            if update || watching || !available {
                return Request::Refresh;
            }
            until = Instant::now() + Duration::from_secs(3);
        }
    }
}

#[derive(Clone)]
pub enum Request {
    Refresh,
    Frames,
    Reconnect,
    Stop,
    Watch(bool, f32),
    Step(isize),
    Switch(u128),
    Create,
    Rename(u128, String, String),
    Remove(u128, u128),
    Move(isize, u32, u128),
}

pub struct Reply {
    pub data: Option<Snapshot>,
    pub switched: bool,
    pub step: Option<isize>,
    pub action: bool,
    pub failed: bool,
}

fn supported() -> bool {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let path = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = util::reg_text(HKEY_LOCAL_MACHINE, path, "CurrentBuildNumber").and_then(|s| s.parse::<u32>().ok()).unwrap_or_default();
    let revision = util::reg_bytes(HKEY_LOCAL_MACHINE, path, "UBR").and_then(|b| b.try_into().ok()).map(u32::from_le_bytes).unwrap_or_default();
    (build, revision) >= (26100, 2605)
}

fn snapshot(windows: bool) -> Option<Snapshot> {
    let current = winvd::get_current_desktop().ok()?.get_id().ok()?.to_u128();
    let mut desktops = Vec::new();
    for d in winvd::get_desktops().ok()? {
        desktops.push((d.get_id().ok()?.to_u128(), d.get_name().ok()?));
    }
    if !desktops.iter().any(|d| d.0 == current) {
        return None;
    }
    let frames = if windows {
        wins::overview_frames()
            .into_iter()
            .map(|(h, r)| {
                let id = winvd::get_desktop_by_window(HWND(h as _)).and_then(|d| d.get_id()).map(|id| id.to_u128()).unwrap_or_default();
                (h, r, id)
            })
            .collect()
    } else {
        vec![]
    };
    let apps = frames.iter().filter_map(|(h, _, _)| util::process_path(wins::pid(util::hwnd(*h))).map(|p| (*h, p))).collect();
    Some(Snapshot { current, desktops, frames, apps })
}

fn apply(command: Request) -> Option<()> {
    let by_id = |id| winvd::get_desktop(GUID::from_u128(id));
    match command {
        Request::Refresh | Request::Frames | Request::Reconnect | Request::Stop | Request::Watch(..) | Request::Step(_) => return Some(()),
        Request::Switch(id) => winvd::switch_desktop(by_id(id)).ok()?,
        Request::Create => {
            let d = winvd::create_desktop().ok()?;
            winvd::switch_desktop(d).ok()?;
        }
        Request::Rename(id, before, name) => {
            let desk = by_id(id);
            if name.chars().any(char::is_control) || name.encode_utf16().count() > 255 || desk.get_name().ok()? != before {
                return None;
            }
            desk.set_name(&name).ok()?;
            if desk.get_name().ok()? != name {
                return None;
            }
        }
        Request::Remove(id, fallback) => {
            let state = snapshot(true)?;
            if state.current != fallback || !state.removable(id) {
                return None;
            }
            winvd::remove_desktop(by_id(id), by_id(fallback)).ok()?;
        }
        Request::Move(h, pid, id) => {
            if pid == 0 || wins::pid(util::hwnd(h)) != pid {
                return None;
            }
            let h = HWND(h as _);
            if winvd::get_desktop_by_window(h).ok()?.get_id().ok()? != winvd::get_current_desktop().ok()?.get_id().ok()? {
                return None;
            }
            if winvd::is_pinned_window(h).ok()? || winvd::is_pinned_app(h).ok()? || !snapshot(false)?.desktops.iter().any(|d| d.0 == id) {
                return None;
            }
            winvd::move_window_to_desktop(by_id(id), &h).ok()?;
        }
    }
    Some(())
}

pub fn start(link: Link, size_factor: f32) -> Option<Provider> {
    let (tx, rx) = channel();
    let events = tx.clone();
    std::thread::Builder::new()
        .name("desktop-overview".into())
        .spawn(move || {
            if !supported() {
                link.send(Msg::Desktops(Reply { data: None, switched: false, step: None, action: false, failed: true }));
                return;
            }
            let images = wallpaper_worker(link.clone());
            let mut watching = false;
            let mut size = size_factor;
            let mut command = Request::Watch(false, size);
            let mut listener = None;
            let mut owner = None;
            loop {
                if matches!(command, Request::Stop) {
                    break;
                }
                let pid = shell_pid();
                let stale = pid != owner;
                if stale || matches!(command, Request::Reconnect) {
                    listener = None;
                    owner = pid;
                }
                if owner.is_some() && listener.is_none() {
                    listener = winvd::listen_desktop_events::<Request, _>(events.clone()).ok();
                }
                let step = if let Request::Step(n) = command { Some(n) } else { None };
                let action = matches!(command, Request::Remove(..) | Request::Rename(..) | Request::Move(..) | Request::Switch(_) | Request::Create);
                if let Request::Watch(show, factor) = &command {
                    size = *factor;
                    watching = *show;
                }
                let switched = matches!(command, Request::Switch(_) | Request::Create);
                let failed = owner.is_none() || (action && stale) || apply(command).is_none();
                if switched && !failed {
                    let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
                }
                let data = verified_snapshot(owner, || snapshot(true), shell_pid);
                let available = data.is_some();
                if let Some(s) = data.as_ref().filter(|_| step.is_none() && !switched) {
                    let _ = images.send((s.desktops.iter().map(|d| d.0).collect(), size));
                }
                link.send(Msg::Desktops(Reply { data, action, failed, switched, step }));
                command = next_request(&rx, watching, available, owner);
            }
        })
        .ok()?;
    Some(Provider(tx))
}

impl App {
    pub fn move_desktop(&mut self, delta: isize) {
        self.request_desktop(Request::Step(delta));
    }
    fn step_desktop(&mut self, delta: isize) {
        let m = &mut self.st.mission;
        if m.flight.is_some() {
            m.pending = (m.pending + delta).clamp(-12, 12);
            return;
        }
        let data = &m.data;
        let i = data.active_index().saturating_add_signed(delta).min(data.desktops.len().saturating_sub(1));
        if i == data.active_index() {
            return;
        }
        let Some(&(id, _)) = data.desktops.get(i) else { return };
        let direct = self.panel() != Some(&What::Overview);
        if direct {
            self.open(What::Overview, Some(self.here()), None);
        }
        self.visit_desktop(id, direct);
    }
    pub fn visit_desktop(&mut self, to: u128, direct: bool) {
        self.finish_desktop_drop();
        let m = &mut self.st.mission;
        if m.flight.is_some() {
            return;
        }
        let from = m.data.current;
        if to == from {
            self.close(true);
            return;
        }
        let index = m.data.desktops.iter().position(|d| d.0 == to).unwrap_or(m.data.desktops.len());
        let direction = if index > m.data.active_index() { 1. } else { -1. };
        m.flight = Some(Transfer { from, to, direction, direct, sent: false });
        self.dirty |= topic::VIEW;
        let delay = self.motion.overview().map_or(0, |s| (s.period().as_millis() * 3) as u64);
        self.later(Tick::DesktopFlight, delay);
    }
    pub fn fly_desktop(&mut self) {
        let Some(f) = self.st.mission.flight.as_mut() else { return };
        if !f.sent {
            f.sent = true;
            let req = if f.to == 0 { Request::Create } else { Request::Switch(f.to) };
            self.request_desktop(req);
            self.later(Tick::DesktopFlight, 2400);
            return;
        }
        let back = self.st.mission.data.current == f.from;
        self.windows();
        let delta = std::mem::take(&mut self.st.mission.pending);
        self.close(back);
        if delta != 0 && !back {
            self.move_desktop(delta);
        }
    }
    pub fn drop_on_desktop(&mut self, h: isize, pid: u32, id: u128, monitor: isize) {
        self.finish_desktop_drop();
        let tile = self.screen(monitor).and_then(|s| s.drop_tile(&self.st, id, h));
        if let Some((r, spring)) = tile.zip(self.motion.overview()) {
            let mut animated = false;
            for screen in &mut self.screens {
                animated |= screen.sent_preview(r, spring);
            }
            if animated {
                self.st.mission.dropping = Some((h, pid, id));
                self.later(Tick::DesktopDrop, (spring.settle(0.025) * 1000.).ceil() as u64);
                return;
            }
        }
        self.request_desktop(Request::Move(h, pid, id));
    }
    pub fn finish_desktop_drop(&mut self) {
        self.cancel(Tick::DesktopDrop);
        if let Some((h, pid, id)) = self.st.mission.dropping.take() {
            self.request_desktop(Request::Move(h, pid, id));
        }
    }
    pub fn leave_overview(&mut self) {
        self.finish_desktop_drop();
        self.reset_shelf();
        self.cancel(Tick::DesktopFlight);
        if self.screens.iter().any(|s| s.overview_only) {
            let period = self.motion.overview().map_or(0, |s| (s.period().as_millis() * 7) as u64);
            self.later(Tick::RetireOverview, period.max(300));
        }
        self.st.mission.flight = None;
        self.st.mission.pending = 0;
        self.shown.cargo = None;
        self.st.mission.removing = None;
        self.st.mission.editing = None;
        self.st.drafts.remove(&Field::Desktop);
        self.request_desktop(Request::Watch(false, self.st.cfg.general.size.factor()));
    }
    pub fn request_desktop(&mut self, action: Request) {
        if self.st.mission.tx.as_ref().is_none_or(|tx| tx.0.send(action).is_err()) {
            self.st.mission.data = Snapshot::default();
            self.st.mission.error = true;
            self.take_keys();
        }
    }
    pub fn name_desktop(&mut self, id: u128) {
        self.reset_shelf();
        if let Some((_, name)) = self.st.mission.data.desktops.iter().find(|v| v.0 == id).cloned() {
            self.st.mission.editing = Some((id, name.clone()));
            self.focus = None;
            self.set_field(Some(Field::Desktop));
            let text = self.st.drafts.entry(Field::Desktop).or_default();
            text.select_all();
            text.insert(&name);
            text.select_all();
            self.dirty |= topic::VIEW | topic::EDIT;
        }
    }
    pub fn desktop_reply(&mut self, reply: Reply) {
        if !self.st.cfg.general.mission_control {
            return;
        }
        let open = self.panel() == Some(&What::Overview);
        let data = reply.data.unwrap_or_default();
        let m = &mut self.st.mission;
        let ready = !data.desktops.is_empty();
        let changed = ready == m.data.desktops.is_empty();
        if m.removing.is_some_and(|id| !data.removable(id) || data.current != m.data.current) {
            m.removing = None;
        }
        let conflict = m.editing.as_ref().is_some_and(|entry| !data.desktops.contains(entry));
        if conflict {
            m.editing = None;
            m.error = true;
        }
        if reply.action || !ready || changed {
            m.error = reply.failed || !ready;
        }
        if reply.action || m.data != data {
            m.data = data;
            if open {
                self.dirty |= topic::VIEW;
            }
        }
        if conflict {
            self.set_field(None);
            self.st.drafts.remove(&Field::Desktop);
            self.dirty |= topic::VIEW | topic::EDIT;
        }
        if changed {
            self.take_keys();
        }
        if !ready && open {
            self.close(true);
        }
        if open && ready && self.st.mission.flight.is_some_and(|f| f.sent && (reply.switched || self.st.mission.data.current != f.from)) {
            if reply.failed {
                self.st.mission.flight = None;
                self.st.mission.pending = 0;
                self.cancel(Tick::DesktopFlight);
                self.dirty |= topic::VIEW;
            } else if self.st.mission.flight.is_some_and(|f| self.st.mission.data.current != f.from) {
                self.fly_desktop();
            }
        }
        if let Some(delta) = reply.step.filter(|_| ready) {
            self.step_desktop(delta);
        }
        if reply.failed && reply.action {
            self.say("Mission Control", "Windows could not apply that change");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_wallpaper_before_contacting_service() {
        assert!(!set_picture(""));
        assert!(!set_picture("missing.jpg"));
    }
    #[test]
    fn desktop_hosts_with_and_without_explorer() {
        assert!(desktop_host(r"C:\Windows\explorer.exe"));
        assert!(desktop_host(r"C:\Windows\System32\ShellAppRuntime.EXE"));
        assert!(!desktop_host(r"C:\Windows\OtherShellAppRuntime.exe"));
        assert!(!desktop_host(""));
    }
    #[test]
    fn target_wall_precedes_native_switch_and_keeps_monitor_crop() {
        let mut m = Model::default();
        m.data.current = 1;
        let source = Bitmap::new(1, 1, vec![0, 0, 0, 255]);
        let target = Bitmap::new(1, 1, vec![0, 0, 255, 255]);
        m.walls.insert((0, 7), source.clone());
        m.walls.insert((1, 8), source.clone());
        m.walls.insert((2, 8), target.clone());
        assert!(Rc::ptr_eq(m.wall(8).unwrap(), &source));
        m.flight = Some(Transfer { from: 1, to: 2, direction: 1., sent: false, direct: true });
        assert!(Rc::ptr_eq(m.wall(8).unwrap(), &target));
        assert!(Rc::ptr_eq(m.wall(7).unwrap(), &source));
        assert!(m.wall(9).is_none());
        m.flight = None;
        assert!(Rc::ptr_eq(m.wall(8).unwrap(), &source));
        m.data.current = 2;
        assert!(Rc::ptr_eq(m.wall(8).unwrap(), &target));
    }

    #[test]
    fn only_the_picker_band_is_frosted() {
        for (w, h, scale, count) in [(3440, 1440, 1.25, 3), (1350, 2400, 1.5, 3), (1280, 720, 1., 7)] {
            let picker = Picker::new(rect(0., 0., w as f32 / scale, h as f32 / scale), count);
            let mut p = Pixels { w: 96, h, bgra: [0, 0, 0, 255, 255, 255, 255, 255].repeat(48 * h as usize) };
            let before = p.clone();
            frost_top(&mut p, picker.fade);
            let edge = (picker.fade.0 * h as f32).floor() as usize;
            let end = (picker.fade.1 * h as f32).ceil() as usize;
            assert_ne!(p.bgra[0], 0);
            assert_eq!(p.bgra[edge * 384], p.bgra[0]);
            let at = |i: usize| p.bgra[(edge + (end - edge) * i / 4) * 384];
            assert!(at(0) > at(1) && at(1) > at(2) && at(2) > at(3) && at(3) > 0, "{:?}", [at(0), at(1), at(2), at(3)]);
            assert!(p.bgra.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
            assert_eq!(p.bgra[end * 384..], before.bgra[end * 384..]);
        }
    }
    #[test]
    fn shell_loss_and_restart() {
        let read = || Some(Snapshot { current: 1, desktops: vec![(1, "Work".into())], ..Default::default() });
        assert!(verified_snapshot(None, || panic!(), || Some(4)).is_none());
        assert!(verified_snapshot(Some(4), read, || None).is_none());
        assert!(verified_snapshot(Some(4), read, || Some(5)).is_none());
        assert!(verified_snapshot(Some(5), || None, || Some(5)).is_none());
        assert_eq!(verified_snapshot(Some(5), read, || Some(5)).unwrap().current, 1);
    }
    #[test]
    fn coalesce_preserves_explicit_commands_and_shutdown() {
        let (tx, rx) = channel();
        let provider = Provider(tx.clone());
        for _ in 0..100 {
            tx.send(Request::Refresh).unwrap();
        }
        tx.send(Request::Step(1)).unwrap();
        assert!(matches!(next_request(&rx, true, true, None), Request::Step(1)));
        drop(provider);
        assert!(matches!(next_request(&rx, true, true, None), Request::Stop));
    }
    #[test]
    fn protect_windows_current_and_last_desktop() {
        let mut s = Snapshot { current: 1, desktops: vec![(1, String::new())], ..Default::default() };
        assert!(!s.removable(1) && !s.removable(2));
        s.desktops.push((2, String::new()));
        assert!(!s.removable(1) && s.removable(2));
        s.frames.push((55, rect(0., 0., 100., 100.), 2));
        assert!(!s.removable(2));
    }
    #[test]
    fn ids_survive_reordering() {
        let mut s = Snapshot { desktops: vec![(1, "".into()), (2, "草稿".into())], current: 2, ..Default::default() };
        assert_eq!(s.active_index(), 1);
        assert_eq!(s.label(0), "Desktop 1");
        s.desktops.reverse();
        assert_eq!(s.active_index(), 0);
        assert_eq!(s.label(0), "草稿");
    }
    #[test]
    #[ignore = "creates, renames and removes one temporary empty Windows desktop"]
    fn native_temporary_desktop_round_trip() {
        assert!(supported());
        let (tx, rx) = channel::<winvd::DesktopEvent>();
        let _listener = winvd::listen_desktop_events::<winvd::DesktopEvent, _>(tx).unwrap();
        let original = snapshot(false).unwrap();
        assert!(shell_pid().is_some());
        let d = winvd::create_desktop().unwrap();
        let guid = d.get_id().unwrap();
        let id = guid.to_u128();
        assert!(!original.desktops.iter().any(|x| x.0 == id));
        let new_name = format!("Smooth QA 草稿 · {}", std::process::id());
        let renamed = d.get_name().ok().and_then(|old| apply(Request::Rename(id, old, new_name.clone()))).is_some();
        let observed = std::thread::spawn(move || snapshot(false)).join().ok().flatten();
        let unchanged = observed.as_ref().is_some_and(|s| s.desktops.iter().any(|x| x.0 == id && x.1 == new_name));
        let reset = apply(Request::Rename(id, new_name.clone(), String::new())).is_some() && d.get_name().is_ok_and(|s| s.is_empty());
        let empty = snapshot(true).is_some_and(|s| s.current == original.current && !s.frames.iter().any(|f| f.2 == id));
        assert!(empty, "Desktop in use or session changed; leave it intact");
        apply(Request::Remove(id, original.current)).expect("Test desktop changed or occupied");
        let after = snapshot(false).unwrap();
        assert!(after.current == original.current && after.desktops == original.desktops);
        let mut signals = [false; 3];
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while let Ok(event) = rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
            use winvd::DesktopEvent::*;
            match event {
                DesktopCreated(ref desk) if *desk == d => signals[0] = true,
                DesktopNameChanged(ref desk, ref text) if *desk == d && text == &new_name => signals[1] = true,
                DesktopDestroyed { ref destroyed, .. } if *destroyed == d => signals[2] = true,
                _ => continue,
            }
            assert!(matches!(Request::from(event), Request::Refresh));
            if signals.iter().all(|b| *b) {
                break;
            }
        }
        eprintln!("Native notifications {signals:?}, renamed {renamed}, independent read {unchanged}, reset {reset}");
        assert_eq!(signals, [true; 3]);
        assert!(renamed && unchanged && reset);
    }
    #[test]
    #[ignore = "requires Windows virtual desktops"]
    fn native_desktop_snapshot() {
        assert!(supported());
        let data = verified_snapshot(shell_pid(), || snapshot(true), shell_pid).unwrap();
        let ids: Vec<_> = data.desktops.iter().map(|d| d.0).collect();
        let mut key = HashMap::new();
        let walls = backgrounds(&ids, 1., &mut key).unwrap();
        let monitors = util::monitors();
        assert!(monitors.iter().all(|m| walls.changed.contains_key(&(0, m.id))));
        for &id in &ids {
            if let Some(path) = assigned_wallpaper(id) {
                let native = winvd::get_desktop(GUID::from_u128(id)).get_wallpaper();
                eprintln!("Assigned desktop image present, service agrees: {}", native.as_deref().is_ok_and(|p| p.eq_ignore_ascii_case(&path)));
                assert!(desktop_picture(id).is_some_and(|p| p == path));
                assert!(walls.changed.contains_key(&(id, 0)));
                for m in &monitors {
                    assert!(key[&(id, m.id)].contains(&path));
                }
            }
            if walls.changed.contains_key(&(id, 0)) {
                assert!(monitors.iter().all(|m| walls.changed.contains_key(&(id, m.id))));
            }
        }
        for (slot, fog) in &walls.bands {
            let clear = &walls.changed[slot];
            assert_eq!(clear.w, fog.w);
            assert!(fog.h > 0 && fog.h < clear.h);
            assert_eq!(fog.bgra.len(), (fog.w * fog.h * 4) as usize);
        }
        assert!(backgrounds(&ids, 1., &mut key).is_none());
        assert_eq!(data.desktops.iter().filter(|d| d.0 == data.current).count(), 1);
        assert!(!data.frames.is_empty());
        for (id, name) in &data.desktops {
            assert!(winvd::get_desktop(GUID::from_u128(*id)).get_name().unwrap() == *name);
        }
    }
}
