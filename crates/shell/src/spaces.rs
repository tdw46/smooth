use crate::app::{App, Tick};
use crate::glide::Glide;
use crate::state::Field;
use crate::views::topic;
#[cfg(test)]
use smooth_core::config::Place;
use smooth_core::config::{Edge, Space};
use smooth_core::edit::TextBox;
use smooth_core::{rect, Rect};
use smooth_platform::{
    apps, util,
    wins::{self, Movable, Tile, Win},
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Command {
    Slot(u8),
    Select(isize, u32),
    Primary(isize),
    Quiet,
    Resume,
    Add,
    Remove(usize),
    Save,
    Recall,
    RestoreSession,
    DismissSession,
    ForgetSession,
    Delete,
    Cancel,
}

#[derive(Default)]
pub struct Manager {
    pub session: crate::session::Session,
    pub index: u8,
    pub selected: Vec<(isize, u32)>,
    pub links: Vec<String>,
    pub quiet: bool,
    pub silenced: Option<u8>,
    pub confirm: bool,
    pub status: String,
    pub(crate) identities: HashMap<u8, Vec<Option<Movable>>>,
    pending: Option<Recall>,
}

struct Recall {
    space: Space,
    next: usize,
    wait: Option<Instant>,
    failed: usize,
    ambiguous: usize,
    unchanged: usize,
    expected: Vec<(usize, Movable, Rect)>,
    settling: Option<Instant>,
    focus: isize,
}

impl Manager {
    pub fn progress(&self) -> Option<String> {
        let r = self.pending.as_ref().filter(|r| r.space.slot == 0)?;
        Some(format!("{} / {}", (r.next + 1).min(r.space.items.len()), r.space.items.len()))
    }

    pub fn restoring_session(&self) -> bool {
        self.pending.as_ref().is_some_and(|r| r.space.slot == 0)
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn slot(&self) -> u8 {
        self.index + 1
    }
}

fn target(s: &str) -> bool {
    if s.is_empty() || s.len() > 2048 || s.chars().any(char::is_control) {
        return false;
    }
    if let Some(rest) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return !host.is_empty() && !host.contains('@') && !s.contains('\\') && !s.chars().any(char::is_whitespace);
    }
    matches!(s.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\' | b'/', ..]) && std::path::Path::new(s).is_dir()
}

pub(crate) fn relative(r: Rect, a: Rect) -> [f32; 4] {
    [(r.x - a.x) / a.w, (r.y - a.y) / a.h, r.w / a.w, r.h / a.h]
}
fn restore([x, y, w, h]: [f32; 4], a: Rect) -> Option<Rect> {
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0. || h <= 0. {
        return None;
    }
    let w = (w.min(1.) * a.w).round();
    let h = (h.min(1.) * a.h).round();
    Some(rect(a.x + (x * a.w).round().clamp(0., a.w - w), a.y + (y * a.h).round().clamp(0., a.h - h), w, h))
}

fn unique<T>(mut items: impl Iterator<Item = T>) -> Result<Option<T>, ()> {
    let first = items.next();
    if items.next().is_some() {
        Err(())
    } else {
        Ok(first)
    }
}

fn matches_exe<'a>(list: &'a [Win], exe: &'a str) -> impl Iterator<Item = &'a Win> {
    list.iter().filter(move |w| w.exe.eq_ignore_ascii_case(exe))
}

fn choose<'a>(list: &'a [Win], space: &'a Space, i: usize, ids: &[Option<Movable>]) -> Result<Option<&'a Win>, ()> {
    let exe = &space.items[i].exe;
    if let Some(Some(token)) = ids.get(i) {
        if let Some(w) = matches_exe(list, exe).find(|w| w.hwnd == token.h && token.current().is_some()) {
            return Ok(Some(w));
        }
    }
    if space.items.iter().filter(|p| p.exe.eq_ignore_ascii_case(exe)).count() > 1 {
        return Err(());
    }
    unique(matches_exe(list, exe))
}

impl App {
    pub(crate) fn space_work(&self, monitor: isize) -> Option<Rect> {
        let s = self.screen(monitor)?;
        if self.covered.contains(&monitor) {
            return None;
        }
        wins::work_area(&s.m, self.st.cfg.bar.edge == Edge::Top, s.band_height())
    }

    fn space_capture(&mut self) -> Result<(), String> {
        let m = &self.st.spaces;
        let name = self.st.draft(Field::SpaceName).trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("Enter a name of up to 64 characters.".into());
        }
        if !self.st.draft(Field::SpaceTarget).trim().is_empty() {
            return Err("Add or clear the folder or web address first.".into());
        }
        let space = Space { slot: m.slot(), name: name.into(), quiet: m.quiet, links: m.links.clone(), items: vec![] };
        self.save_layout(space, &m.selected.clone())
    }

    pub(crate) fn save_layout(&mut self, mut space: Space, selected: &[(isize, u32)]) -> Result<(), String> {
        let list = wins::Lister::default().list();
        let mut ids = vec![];
        for &(h, pid) in selected {
            let w = list.iter().find(|w| w.hwnd == h && w.pid == pid).ok_or("A window closed. Deselect it and try again.")?;
            let (item, token) = self.capture_item(w)?;
            ids.push(Some(token));
            space.items.push(item);
        }
        if space.items.is_empty() && space.links.is_empty() {
            return Err("Select a window or add a destination.".into());
        }
        let slot = space.slot;
        self.set(|c| {
            c.spaces.retain(|s| s.slot != slot);
            c.spaces.push(space)
        });
        self.st.spaces.identities.insert(slot, ids);
        Ok(())
    }

    pub fn space_action(&mut self, cmd: Command) {
        use Command::*;
        self.set_field(None);
        self.dirty |= topic::VIEW | topic::EDIT | topic::PILL;
        let m = &mut self.st.spaces;
        if m.busy() {
            if matches!(cmd, Cancel) {
                self.cancel_recall()
            }
            return;
        }
        let slot = m.slot();
        let confirm = std::mem::take(&mut m.confirm);
        m.status.clear();
        match cmd {
            Slot(i) => {
                if i >= 9 {
                    return;
                }
                m.index = i;
                m.selected.clear();
                m.links.clear();
                m.quiet = false;
                self.st.drafts.remove(&Field::SpaceName);
                self.st.drafts.remove(&Field::SpaceTarget);
            }
            Select(h, pid) => {
                if m.selected.contains(&(h, pid)) {
                    m.selected.retain(|v| *v != (h, pid))
                } else if m.selected.len() < 9 {
                    m.selected.push((h, pid))
                } else {
                    m.status = "Select up to nine windows.".into()
                }
            }
            Primary(h) => {
                if let Some(i) = m.selected.iter().position(|w| w.0 == h) {
                    m.selected.rotate_left(i)
                }
            }
            Quiet => m.quiet = !m.quiet,
            Resume => m.silenced = None,
            Add => {
                let value = self.st.drafts.entry(Field::SpaceTarget).or_default();
                let s = value.text.trim();
                if m.links.len() < 9 && target(s) && !m.links.iter().any(|x| x == s) {
                    m.links.push(s.into());
                    *value = TextBox::default();
                } else {
                    m.status = "Use up to nine distinct local folders or HTTP(S) addresses without credentials.".into()
                }
            }
            Remove(i) => {
                if i < m.links.len() {
                    m.links.remove(i);
                }
            }
            Save => match self.space_capture() {
                Ok(()) => self.space_action(Slot(slot - 1)),
                Err(e) => self.st.spaces.status = e,
            },
            Delete if confirm => {
                m.identities.remove(&slot);
                if m.silenced == Some(slot) {
                    m.silenced = None
                }
                self.set(|c| c.spaces.retain(|s| s.slot != slot));
                self.space_action(Slot(slot - 1));
            }
            Delete => m.confirm = true,
            Cancel => {}
            DismissSession => m.session.offer = None,
            ForgetSession => {
                m.session.forget();
                m.identities.remove(&0);
                self.dirty |= topic::PILL;
            }
            Recall | RestoreSession => {
                if self.run.trial || self.run.hands_off || self.game || self.drag_window.is_some() || !self.glides.is_empty() {
                    m.status = "Recall needs an active session with no window move in progress.".into();
                    return;
                }
                let from_session = matches!(cmd, RestoreSession);
                let space = if from_session {
                    let Some(space) = m.session.layout() else { return };
                    m.session.offer = None;
                    self.dirty |= topic::PILL;
                    space
                } else {
                    let Some(space) = self.st.cfg.spaces.iter().find(|s| s.slot == slot).cloned() else { return };
                    space
                };
                if !from_session {
                    m.silenced = space.quiet.then_some(slot);
                }
                m.status = "Opening space…".into();
                m.pending = Some(self::Recall { space, next: 0, wait: None, failed: 0, ambiguous: 0, unchanged: 0, expected: vec![], settling: None, focus: wins::foreground() });
                self.cancel_layout();
                if from_session && self.panel() == Some(&crate::state::What::Overview) {
                    self.close(false);
                }
                self.after(Tick::Recall, 1);
            }
        }
    }

    pub fn cancel_recall(&mut self) {
        if let Some(job) = self.st.spaces.pending.take() {
            self.cancel(Tick::Recall);
            self.glides.retain(|g| !job.expected.iter().any(|(_, t, _)| t.same_app(g.window)));
            self.st.spaces.status = "Recall stopped. Already opened apps stay open.".into();
            self.dirty |= topic::VIEW | topic::PILL;
        }
    }

    pub fn recall_step(&mut self) {
        if let Some(until) = self.screens.iter().filter_map(crate::overlay::Overlay::returning_until).max().filter(|t| *t > Instant::now()) {
            self.later(Tick::Recall, until.saturating_duration_since(Instant::now()).as_millis() as u64 + 1);
            return;
        }
        if self.game || self.drag_window.is_some() || self.run.hands_off {
            self.cancel_recall();
            return;
        }
        let Some(mut job) = self.st.spaces.pending.take() else { return };
        let now = Instant::now();
        let list = self.lister.list();
        let slot = job.space.slot;
        let items = &job.space.items;
        self.dirty |= topic::VIEW;
        if slot == 0 {
            self.dirty |= topic::PILL;
        }
        let delay = if let Some(start) = job.settling {
            if self.glides.is_empty() || start.elapsed() > Duration::from_secs(3) {
                let mut placed = job.unchanged;
                let mut ids = vec![None; items.len()];
                for (i, w, goal) in job.expected {
                    if w.current().is_some_and(|(_, r)| r == goal) {
                        placed += 1;
                        ids[i] = Some(w);
                        if i == 0 && wins::foreground() == job.focus {
                            wins::front(w.h)
                        }
                    } else {
                        job.failed += 1
                    }
                }
                self.st.spaces.identities.insert(slot, ids);
                self.st.spaces.status = format!("{} placed   ·   {} ambiguous   ·   {} missing or unavailable", placed, job.ambiguous, job.failed);
                if (slot == 0 || job.failed + job.ambiguous > 0) && self.panel() != Some(&crate::state::What::Settings(crate::state::Page::Spaces)) {
                    self.say(&job.space.name, &self.st.spaces.status.clone());
                }
                return;
            }
            50
        } else if let Some(p) = items.get(job.next) {
            let count = items.iter().filter(|q| q.exe.eq_ignore_ascii_case(&p.exe)).count();
            let found = matches_exe(&list, &p.exe).next();
            let mut ready = true;
            if let Some(t) = job.wait {
                ready = t.elapsed() > Duration::from_secs(6) || found.is_some_and(|w| Tile::candidate(w.hwnd) || (slot == 0 && Tile::maximized_size(w.hwnd).is_some()));
            } else if slot == 0 && self.st.apps.is_empty() && now < self.st.spaces.session.inventory_until.unwrap_or(now) {
                ready = false;
            } else if found.is_none() && count == 1 && self.screens.iter().any(|s| s.m.name == p.display) {
                let candidates = self.st.apps.iter().filter(|a| !a.target.is_empty() && a.target.eq_ignore_ascii_case(&p.exe));
                if let Ok(Some(app)) = unique(candidates) {
                    if apps::launch(&app.id, false) {
                        job.wait = Some(now);
                        ready = false
                    }
                }
            }
            if ready {
                job.wait = None;
                job.next += 1
            }
            if ready {
                10
            } else {
                180
            }
        } else if let Some(s) = job.space.links.get(job.next - items.len()) {
            if !target(s) || !util::open(s) {
                job.failed += 1
            }
            job.next += 1;
            350
        } else {
            let mut motion = self.motion;
            motion.reduced |= !self.st.cfg.bar.spring_snap;
            let list = wins::Lister::default().list();
            let ids = self.st.spaces.identities.get(&slot).map_or(&[][..], Vec::as_slice);
            for (i, p) in items.iter().enumerate() {
                let w = match choose(&list, &job.space, i, ids) {
                    Ok(Some(w)) => w,
                    Ok(None) => {
                        job.failed += 1;
                        continue;
                    }
                    Err(()) => {
                        job.ambiguous += 1;
                        continue;
                    }
                };
                if slot == 0
                    && p.bounds == [0., 0., 1., 1.]
                    && self.screen(w.monitor).is_some_and(|s| s.m.name == p.display)
                    && Tile::maximized_size(w.hwnd).is_some()
                    && self.space_work(w.monitor).is_some_and(|a| Tile::session_frame(w, a) == Some(a))
                {
                    job.unchanged += 1;
                    continue;
                }
                let place = || {
                    let s = self.screens.iter().find(|s| s.m.name == p.display)?;
                    let dest = restore(p.bounds, self.space_work(s.m.id)?)?;
                    let t = Tile::capture(w.hwnd, w.monitor, self.screen(w.monitor)?.m.scale)?;
                    if wins::pid(util::hwnd(w.hwnd)) != w.pid {
                        return None;
                    }
                    Some((t, t.destination(dest)?))
                };
                let Some((t, to)) = place() else {
                    job.failed += 1;
                    continue;
                };
                if t.window.bounds() == Some(t.original) && t.window.native_loop() == Some(false) && (t.original == to || Glide::place(&mut self.glides, t.window, t.original, to, motion, now)) {
                    job.expected.push((i, t.window, to));
                } else {
                    job.failed += 1
                }
            }
            if !self.glides.is_empty() {
                self.after(Tick::Glide, 8)
            }
            job.settling = Some(now);
            80
        };
        self.st.spaces.pending = Some(job);
        self.after(Tick::Recall, delay);
    }
}

pub fn label(exe: &str) -> &str {
    std::path::Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or(exe)
}

#[cfg(test)]
pub fn fixture_recall(list: &[Win], area: Rect, tiles: &[(Tile, Rect)]) -> Vec<(Tile, Rect)> {
    let mut space = Space::default();
    let mut ids = vec![];
    for (t, _) in tiles {
        let w = list.iter().find(|w| w.hwnd == t.window.h).unwrap();
        let item = Place { exe: w.exe.clone(), display: String::new(), bounds: relative(t.visible(), area) };
        crate::shelf::attach(&mut space, &mut ids, item.clone(), t.window).unwrap();
        crate::shelf::attach(&mut space, &mut ids, item, t.window).unwrap();
    }
    assert_eq!(space.items.len(), tiles.len());
    space
        .items
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let w = choose(list, &space, i, &ids).unwrap().unwrap();
            let t = Tile::capture(w.hwnd, w.monitor, 1.).unwrap();
            assert_eq!(Tile::session_frame(w, area), Some(t.visible()));
            let goal = t.destination(restore(p.bounds, area).unwrap()).unwrap();
            assert_eq!(goal, tiles[i].0.original);
            (t, goal)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_display_scale_and_bounds() {
        let a = rect(-1920., 30., 1920., 1050.);
        let r = rect(-1920., 30., 960., 1050.);
        let saved = relative(r, a);
        assert_eq!(restore(saved, a), Some(r));
        assert_eq!(restore(saved, rect(0., 0., 2560., 1400.)), Some(rect(0., 0., 1280., 1400.)));
        assert_eq!(restore([-1., 2., 3., 1.], a), Some(a));
        assert!(restore([f32::NAN; 4], a).is_none());
    }
    #[test]
    fn explicit_targets_only() {
        assert!(target("https://example.com/a"));
        for s in ["file:///a", "http://", "https://name:password@example.com", "http://a\nb", r"\\host\share", "cmd.exe", "shell:appsFolder", "javascript:void(0)"] {
            assert!(!target(s))
        }
    }
    #[test]
    fn do_not_guess_between_windows() {
        let place = Place { exe: "editor.exe".into(), display: "screen".into(), bounds: [0., 0., 1., 1.] };
        let mut space = Space { items: vec![place.clone()], ..Default::default() };
        let w = |hwnd| Win { hwnd, pid: 42, monitor: 2, minimized: false, exe: "Editor.exe".into(), title: "private".into(), aumid: String::new() };
        assert!(choose(&[], &space, 0, &[]).unwrap().is_none());
        assert_eq!(choose(&[w(3)], &space, 0, &[]).unwrap().unwrap().hwnd, 3);
        assert!(choose(&[w(4), w(5)], &space, 0, &[]).is_err());
        space.items.push(place);
        assert!(choose(&[w(3)], &space, 0, &[]).is_err());
    }
}
