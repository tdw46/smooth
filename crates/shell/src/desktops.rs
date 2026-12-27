use crate::app::{App, Tick};
use crate::jobs::{Link, Msg};
use crate::state::{Field, What};
use crate::views::topic;
use smooth_compose::Bitmap;
use smooth_core::Rect;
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
    pub fn active_index(&self) -> usize {
        self.desktops.iter().position(|d| d.0 == self.current).unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Model {
    pub data: Snapshot,
    pub walls: HashMap<(u128, isize), Rc<Bitmap>>,
    pub flight: Option<Transfer>,
    pub pending: isize,
    pub editing: Option<(u128, String)>,
    pub offset: usize,
    pub tx: Option<Sender<Request>>,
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

pub fn frost_top(p: &mut Pixels) {
    let height = p.h.div_ceil(5);
    let stride = p.w as usize * 4;
    if stride == 0 || height == 0 {
        return;
    }
    let mut fog = Pixels { w: p.w, h: height, bgra: p.bgra[..stride * height as usize].to_vec() };
    fog.blur((p.w as usize / 96).clamp(4, 26));
    for (y, row) in fog.bgra.chunks_exact(stride).enumerate() {
        let t = 1. - y as f32 / height as f32;
        let weight = (256. * t * t * (3. - 2. * t)) as u32;
        for (x, &v) in row.iter().enumerate() {
            let c = &mut p.bgra[y * stride + x];
            *c = ((*c as u32 * (256 - weight) + v as u32 * weight) >> 8) as u8;
        }
    }
}

fn backgrounds(s: &Snapshot, previous: &mut String) -> Option<Pictures> {
    use wallpaper::Picture;
    let mut key = String::new();
    let monitors = util::monitors();
    let mut sources = vec![];
    for m in monitors {
        let source = wallpaper::current(m.x + m.w / 2, m.y + m.h / 2);
        let k = (2048. / m.w.max(m.h) as f32).min(1.);
        sources.push(((0, m.id), source, (m.w as f32 * k).round() as u32, (m.h as f32 * k).round() as u32));
    }
    for &(id, _) in &s.desktops {
        let path = winvd::get_desktop(GUID::from_u128(id)).get_wallpaper().unwrap_or_default();
        if !path.is_empty() && std::path::Path::new(&path).is_file() {
            sources.push(((id, 0), Picture::File(path), 400, 225));
        }
    }
    for (id, src, w, h) in &sources {
        key.push_str(&format!("{id:?}/{w}/{h}/"));
        match src {
            Picture::File(path) => key.push_str(&format!("{path}/{:?}", std::fs::metadata(path).and_then(|m| m.modified()).ok())),
            Picture::Colour(r, g, b) => key.push_str(&format!("{r}/{g}/{b}")),
        }
    }
    if key == *previous {
        return None;
    }
    *previous = key;
    Some(
        sources
            .into_iter()
            .map(|(id, src, w, h)| {
                let mut p = wallpaper::pixels(&src, w.max(1), h.max(1));
                if id.0 == 0 {
                    frost_top(&mut p);
                }
                (id, p)
            })
            .collect(),
    )
}

pub enum Request {
    Watch(bool),
    Step(isize),
    Switch(u128),
    Create,
    Rename(u128, String, String),
    Move(isize, u32, u128),
}

pub struct Reply {
    pub data: Option<Snapshot>,
    pub walls: Option<Pictures>,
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
        Request::Watch(_) | Request::Step(_) => return Some(()),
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
        Request::Move(h, pid, id) => {
            if pid == 0 || wins::pid(util::hwnd(h)) != pid {
                return None;
            }
            let h = HWND(h as _);
            if winvd::get_desktop_by_window(h).ok()?.get_id().ok()? != winvd::get_current_desktop().ok()?.get_id().ok()? {
                return None;
            }
            winvd::move_window_to_desktop(by_id(id), &h).ok()?;
        }
    }
    Some(())
}

pub fn start(link: Link) -> Option<Sender<Request>> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("desktop-overview".into())
        .spawn(move || {
            if !supported() {
                link.send(Msg::Desktops(Reply { data: None, walls: None, switched: false, step: None, action: false, failed: true }));
                return;
            }
            let mut walls_key = String::new();
            let mut watching = false;
            let mut command = Request::Watch(false);
            loop {
                let step = if let Request::Step(n) = command { Some(n) } else { None };
                let action = !matches!(command, Request::Watch(_) | Request::Step(_));
                if let Request::Watch(show) = &command {
                    watching = *show;
                }
                let switched = matches!(command, Request::Switch(_) | Request::Create);
                let failed = apply(command).is_none();
                let data = snapshot(true);
                let retry = data.is_none();
                let walls = data.as_ref().filter(|_| step.is_none()).and_then(|s| backgrounds(s, &mut walls_key));
                link.send(Msg::Desktops(Reply { data, action, failed, walls, switched, step }));
                command = if watching || retry {
                    match rx.recv_timeout(if retry { Duration::from_secs(15) } else { Duration::from_millis(850) }) {
                        Ok(next) => next,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Request::Watch(watching),
                        Err(_) => break,
                    }
                } else {
                    let Ok(next) = rx.recv() else { break };
                    next
                };
            }
        })
        .ok()?;
    Some(tx)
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
    pub fn leave_overview(&mut self) {
        self.cancel(Tick::DesktopFlight);
        if self.screens.iter().any(|s| s.overview_only) {
            let period = self.motion.overview().map_or(0, |s| (s.period().as_millis() * 7) as u64);
            self.later(Tick::RetireOverview, period.max(300));
        }
        self.st.mission.flight = None;
        self.st.mission.pending = 0;
        self.shown.cargo = None;
        self.st.mission.editing = None;
        self.st.drafts.remove(&Field::Desktop);
        self.request_desktop(Request::Watch(false));
    }
    pub fn request_desktop(&mut self, action: Request) {
        if self.st.mission.tx.as_ref().is_none_or(|tx| tx.send(action).is_err()) {
            self.st.mission.data = Snapshot::default();
            self.st.mission.error = true;
            self.take_keys();
        }
    }
    pub fn name_desktop(&mut self, id: u128) {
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
        if let Some(walls) = reply.walls {
            m.walls = walls.into_iter().map(|(key, p)| (key, Bitmap::new(p.w, p.h, p.bgra))).collect();
            if open {
                self.dirty |= topic::VIEW;
            }
        }
        let ready = !data.desktops.is_empty();
        let changed = ready == m.data.desktops.is_empty();
        if reply.action || !ready {
            m.error = reply.failed || !ready;
        }
        if reply.action || m.data != data {
            m.data = data;
            if open {
                self.dirty |= topic::VIEW;
            }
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
                self.windows();
                self.later(Tick::DesktopFlight, if self.motion.overview().is_some() { 75 } else { 0 });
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
    fn only_the_picker_band_is_frosted() {
        let mut p = Pixels { w: 96, h: 100, bgra: [0, 0, 0, 255, 255, 255, 255, 255].repeat(4800) };
        let before = p.clone();
        frost_top(&mut p);
        assert_ne!(p.bgra[0], 0);
        assert!(p.bgra[19 * 384] < p.bgra[0]);
        assert_eq!(p.bgra[20 * 384..], before.bgra[20 * 384..]);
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
        let original = snapshot(false).unwrap();
        let active = winvd::get_current_desktop().unwrap();
        let d = winvd::create_desktop().unwrap();
        let guid = d.get_id().unwrap();
        let id = guid.to_u128();
        assert!(!original.desktops.iter().any(|x| x.0 == id));
        let new_name = format!("Smooth QA · {}", std::process::id());
        let renamed = d.get_name().ok().and_then(|old| apply(Request::Rename(id, old, new_name.clone()))).is_some();
        let observed = std::thread::spawn(move || snapshot(false)).join().ok().flatten();
        let unchanged = observed.as_ref().is_some_and(|s| s.desktops.iter().any(|x| x.0 == id && x.1 == new_name));
        let empty = snapshot(true).is_some_and(|s| s.current == original.current && !s.frames.iter().any(|f| f.2 == id));
        assert!(empty, "Desktop in use or session changed; leave it intact");
        winvd::remove_desktop(winvd::get_desktop(guid), active).unwrap();
        let after = snapshot(false).unwrap();
        assert!(after.current == original.current && after.desktops == original.desktops);
        assert!(renamed && unchanged);
    }
    #[test]
    #[ignore = "requires Windows virtual desktops"]
    fn native_desktop_snapshot() {
        assert!(supported());
        let data = snapshot(true).unwrap();
        let mut key = String::new();
        let walls = backgrounds(&data, &mut key).unwrap();
        assert!(util::monitors().iter().all(|m| walls.contains_key(&(0, m.id))));
        assert!(backgrounds(&data, &mut key).is_none());
        assert_eq!(data.desktops.iter().filter(|d| d.0 == data.current).count(), 1);
        assert!(!data.frames.is_empty());
        for (id, name) in &data.desktops {
            assert!(winvd::get_desktop(GUID::from_u128(*id)).get_name().unwrap() == *name);
        }
    }
}
