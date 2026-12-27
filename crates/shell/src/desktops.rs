use crate::app::App;
use crate::jobs::{Link, Msg};
use crate::state::{Field, What};
use crate::views::topic;
use smooth_core::Rect;
use smooth_platform::{util, wins};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows_vd::core::GUID;
use windows_vd::Win32::Foundation::HWND;

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    pub desktops: Vec<(u128, String)>,
    pub current: u128,
    pub frames: Vec<(isize, Rect, u128)>,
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
    pub editing: Option<(u128, String)>,
    pub offset: usize,
    pub tx: Option<Sender<Request>>,
    pub error: bool,
}

pub enum Request {
    Watch(bool),
    Switch(u128),
    Create,
    Rename(u128, String, String),
    Move(isize, u32, u128),
}

pub struct Reply {
    pub data: Option<Snapshot>,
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
    Some(Snapshot { current, desktops, frames })
}

fn apply(command: Request) -> Option<()> {
    let by_id = |id| winvd::get_desktop(GUID::from_u128(id));
    match command {
        Request::Watch(_) => return Some(()),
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
                link.send(Msg::Desktops(Reply { data: None, action: false, failed: true }));
                return;
            }
            let mut watching = false;
            let mut command = Request::Watch(false);
            loop {
                let action = !matches!(command, Request::Watch(_));
                if let Request::Watch(show) = &command {
                    watching = *show;
                }
                let failed = apply(command).is_none();
                let data = snapshot(true);
                let retry = data.is_none();
                link.send(Msg::Desktops(Reply { data, action, failed }));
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
    pub fn leave_overview(&mut self) {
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
        if reply.failed && reply.action {
            self.say("Mission Control", "Windows could not apply that change");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(data.desktops.iter().filter(|d| d.0 == data.current).count(), 1);
        assert!(!data.frames.is_empty());
        for (id, name) in &data.desktops {
            assert!(winvd::get_desktop(GUID::from_u128(*id)).get_name().unwrap() == *name);
        }
    }
}
