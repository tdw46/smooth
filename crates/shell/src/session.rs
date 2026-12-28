use crate::app::{file, App, Tick};
use crate::spaces::relative;
use crate::views::topic;
use smooth_core::config::{Place, Space};
use smooth_core::i18n::tr;
use smooth_core::store;
use smooth_platform::{util, wins::Tile};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "previous-session.json";
const LIMIT: usize = 9;
type Snapshot = (i64, Vec<Place>, Vec<Place>);

#[derive(Default)]
pub struct Session {
    path: PathBuf,
    snapshot: Snapshot,
    pub offer: Option<Instant>,
    pub inventory_until: Option<Instant>,
    pub issue: Option<&'static str>,
}

fn valid(p: &Place) -> bool {
    let path = Path::new(&p.exe);
    matches!(p.exe.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..])
        && p.exe.len() <= 4096
        && !p.exe.chars().any(char::is_control)
        && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && !p.display.is_empty()
        && p.display.len() <= 256
        && p.bounds.iter().all(|v| v.is_finite())
        && p.bounds[2] > 0.
        && p.bounds[3] > 0.
}

fn read(path: &Path) -> io::Result<Snapshot> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Snapshot::default()),
        result => result?,
    };
    let state: Snapshot = serde_json::from_slice(&bytes)?;
    if state.0 <= 0 || state.1.len() > LIMIT || state.2.len() > LIMIT || !state.1.iter().chain(&state.2).all(valid) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(state)
}

impl Session {
    fn start(path: PathBuf, logon: i64, now: Instant) -> Self {
        let mut s = Self { path, inventory_until: Some(now + Duration::from_secs(12)), ..Self::default() };
        let Ok(mut snapshot) = read(&s.path) else {
            s.issue = Some("Cannot read session data. Turn off session saving to clear it.");
            return s;
        };
        if snapshot.0 != logon {
            snapshot = (logon, snapshot.2, Vec::new());
            if !snapshot.1.is_empty() {
                s.offer = Some(now + Duration::from_secs(45));
            }
            s.replace(snapshot);
        } else {
            s.snapshot = snapshot;
        }
        s
    }

    fn replace(&mut self, snapshot: Snapshot) {
        if store::save(&self.path, &snapshot).is_err() {
            self.issue = Some("Cannot save the session on this PC.");
        } else {
            self.issue = None;
        }
        self.snapshot = snapshot;
    }

    fn record(&mut self, items: Vec<Place>) {
        if self.snapshot.0 != 0 && (self.snapshot.2 != items || self.issue.is_some()) {
            self.replace((self.snapshot.0, self.snapshot.1.clone(), items));
        }
    }

    pub fn previous(&self) -> &[Place] {
        &self.snapshot.1
    }

    pub fn names(&self) -> String {
        self.previous().iter().map(|p| crate::spaces::label(&p.exe)).collect::<Vec<_>>().join("  ·  ")
    }

    pub fn demo(&mut self, items: Vec<Place>) {
        self.snapshot = (1, items.clone(), items);
        self.offer = Some(Instant::now() + Duration::from_secs(45));
    }

    pub fn count(&self) -> usize {
        self.snapshot.2.len()
    }

    pub fn layout(&self) -> Option<Space> {
        (!self.previous().is_empty()).then(|| Space { name: tr("Previous session").into(), items: self.previous().to_vec(), ..Space::default() })
    }

    pub fn forget(&mut self) {
        self.offer = None;
        if !self.previous().is_empty() {
            self.replace((self.snapshot.0, Vec::new(), self.snapshot.2.clone()));
        }
    }

    fn clear(&mut self, path: &Path) {
        *self = Self::default();
        for file in [path.to_owned(), path.with_extension("tmp")] {
            if let Err(e) = std::fs::remove_file(file) {
                if e.kind() != io::ErrorKind::NotFound {
                    self.issue = Some("Session saving stopped. Local data could not be removed.");
                }
            }
        }
    }
}

impl App {
    pub fn session_setting(&mut self) {
        if self.run.trial || self.run.hands_off {
            return;
        }
        self.cancel(Tick::Session);
        let path = file(FILE);
        self.st.spaces.identities.remove(&0);
        if !self.st.cfg.general.resume_session {
            if self.st.spaces.restoring_session() {
                self.cancel_recall();
            }
            self.st.spaces.session.clear(&path);
        } else if let Some(logon) = util::logon_time() {
            self.st.spaces.session = Session::start(path, logon, Instant::now());
            self.after(Tick::Session, 2500);
        } else {
            self.st.spaces.session.issue = Some("Windows sign-in time is unavailable. Session saving is paused.");
        }
        self.dirty |= topic::VIEW | topic::PILL;
    }

    pub fn schedule_session(&mut self) {
        if self.st.cfg.general.resume_session && self.st.spaces.session.snapshot.0 != 0 {
            self.later(Tick::Session, 3000);
        }
    }

    pub fn record_session(&mut self) {
        if !self.st.cfg.general.resume_session
            || self.st.spaces.session.snapshot.0 == 0
            || self.game
            || unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_SHUTTINGDOWN) != 0 }
            || !self.visible
            || self.st.spaces.busy()
            || self.drag_window.is_some()
            || !self.glides.is_empty()
            || self.st.mission.flight.is_some()
            || self.screens.is_empty()
        {
            return;
        }
        let items: Vec<_> = self
            .st
            .wins
            .iter()
            .filter_map(|w| {
                let s = self.screen(w.monitor)?;
                let work = self.space_work(w.monitor)?;
                let bounds = relative(Tile::session_frame(w, work)?, work);
                let item = Place { exe: w.exe.clone(), display: s.m.name.clone(), bounds };
                valid(&item).then_some(item)
            })
            .take(LIMIT)
            .collect();
        let session = &mut self.st.spaces.session;
        let old = (session.count(), session.issue);
        session.record(items);
        if old != (session.count(), session.issue) {
            self.dirty |= topic::VIEW;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> Place {
        Place { exe: format!(r"C:\Apps\{name}.exe"), display: "DISPLAY1".into(), bounds: [0., 0., 0.5, 1.] }
    }

    fn fixture(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smooth-session-{label}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        dir.join(FILE)
    }

    #[test]
    fn sign_in_rotates_once_and_declining_leaves_manual_recall() {
        assert!(!smooth_core::config::Config::default().general.resume_session);
        let path = fixture("rolling");
        let now = Instant::now();
        let mut s = Session::start(path.clone(), 100, now);
        assert!(s.offer.is_none() && s.layout().is_none());
        s.record(vec![place("Editor")]);
        s.record(vec![place("Notes"), place("Studio")]);
        let bytes = std::fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for p in json[2].as_array().unwrap() {
            let fields = p.as_object().unwrap();
            assert_eq!(fields.len(), 3);
            assert!(["exe", "display", "bounds"].iter().all(|k| fields.contains_key(*k)));
        }
        let first = Session::start(path.clone(), 100, now);
        assert!(first.offer.is_none() && first.layout().is_none());
        let mut s = Session::start(path.clone(), 200, now);
        assert!(s.offer.unwrap() > now);
        assert_eq!(s.count(), 0);
        s.offer = None;
        let layout = s.layout().unwrap();
        assert!(layout.links.is_empty() && layout.slot == 0);
        assert_eq!(layout.items, vec![place("Notes"), place("Studio")]);
        s.record(vec![place("Music")]);
        let mut s = Session::start(path.clone(), 200, now);
        assert!(s.offer.is_none());
        assert_eq!(s.layout(), Some(layout));
        s.forget();
        assert_eq!(s.count(), 1);
        assert!(Session::start(path.clone(), 200, now).layout().is_none());
        let mut s = Session::start(path.clone(), 300, now);
        assert_eq!(s.previous(), &[place("Music")]);
        s.clear(&path);
        assert!(s.previous().is_empty() && s.offer.is_none() && !path.exists());
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn reject_invalid_or_overfull_snapshots_without_overwriting_them() {
        let path = fixture("invalid");
        for items in [vec![place("Studio"); LIMIT + 1], vec![Place { exe: "https://invalid.example/f.exe".into(), ..place("Tool") }], vec![Place { bounds: [0.; 4], ..place("Tool") }]] {
            store::save(&path, &(1, &items, &items)).unwrap();
            let before = std::fs::read(&path).unwrap();
            let mut s = Session::start(path.clone(), 2, Instant::now());
            assert!(s.issue.is_some() && s.layout().is_none());
            s.record(vec![place("New")]);
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    #[ignore = "requires an interactive Windows sign-in"]
    fn native_logon_is_stable() {
        let logon = util::logon_time().unwrap();
        assert!(logon > 0);
        assert_eq!(util::logon_time(), Some(logon));
    }
}
