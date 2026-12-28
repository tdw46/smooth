use crate::app::{App, Tick};
use crate::spaces::{self, Command};
use crate::state::{Field, What};
use crate::views::topic;
use smooth_core::config::{Place, Space};
use smooth_core::edit::TextBox;
use smooth_motion::Animated;
use smooth_platform::wins::{self, Movable, Tile, Win};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Toggle,
    New,
    Open(u8),
    Options(u8),
    Rename(u8),
    Update(u8),
    Duplicate(u8),
    Delete(u8),
    Confirm(u8),
    Back,
    Commit,
    Pick(isize, u32),
    First(isize, u32),
    Quiet,
    Page(i8),
    Resume,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Browse,
    Options(u8),
    Delete(u8),
    Rename(u8),
    Capture(u8),
}

#[derive(Default)]
pub struct Shelf {
    pub mode: Mode,
    pub expanded: bool,
    pub amount: f32,
    pub hold: Option<f32>,
    pub page: usize,
    pub status: String,
    pub selected: Vec<(isize, u32)>,
    pub quiet: bool,
    pub target: Option<u8>,
    pub glass: crate::views::spaces::Cache,
    spring: Option<Animated>,
    clock: Option<std::sync::mpsc::SyncSender<()>>,
    zoom: Option<Animated>,
}

impl Shelf {
    pub fn released(&mut self, motion: smooth_motion::Motion) {
        if self.hold.take().is_some_and(|n| n < 0.001) && self.expanded {
            self.animate(false, motion, Instant::now());
            self.hold = Some(0.);
        }
    }
    fn animate(&mut self, open: bool, motion: smooth_motion::Motion, now: Instant) {
        self.expanded = open;
        self.spring.get_or_insert_with(|| Animated::new(self.amount)).go(now, if open { 1. } else { 0. }, motion.overview());
    }
    pub(crate) fn drag_over(&mut self, over: Option<Action>, motion: smooth_motion::Motion, now: Instant) -> bool {
        if over == Some(Action::Toggle) && !self.expanded {
            self.animate(true, motion, now);
            return true;
        }
        false
    }

    fn request_frame(&mut self, link: &crate::jobs::Link) -> bool {
        use std::sync::mpsc::{sync_channel, TrySendError};
        use std::time::Duration;
        if self.clock.is_none() {
            let (tx, rx) = sync_channel(1);
            let link = link.clone();
            let run = move || {
                while rx.recv().is_ok() {
                    let start = Instant::now();
                    if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() || start.elapsed() < Duration::from_millis(1) {
                        std::thread::sleep(Duration::from_millis(8));
                    }
                    link.send(crate::jobs::Msg::ShelfFrame);
                }
            };
            if std::thread::Builder::new().name("Spaces frames".into()).spawn(run).is_err() {
                return false;
            }
            self.clock = Some(tx);
        }
        !matches!(self.clock.as_ref().unwrap().try_send(()), Err(TrySendError::Disconnected(_)))
    }
    pub(crate) fn moving(&self) -> bool {
        self.spring.is_some()
    }
    pub(crate) fn advance(&mut self, now: Instant) -> bool {
        let Some(s) = &self.spring else { return false };
        if s.settled(now) {
            self.amount = s.target();
            if !self.expanded {
                self.hold = None;
            }
            self.spring = None;
            false
        } else {
            self.amount = s.value(now).clamp(0., 1.06);
            true
        }
    }
}

fn free(list: &[Space]) -> Result<u8, String> {
    (1..=9).find(|slot| !list.iter().any(|s| s.slot == *slot)).ok_or_else(|| "All nine spaces are in use. Delete one to free a slot.".into())
}

pub(crate) fn attach(space: &mut Space, ids: &mut Vec<Option<Movable>>, item: Place, token: Movable) -> Result<(), String> {
    ids.resize(space.items.len(), None);
    if let Some(i) = ids.iter().position(|id| id.is_some_and(|w| w.same_app(token))) {
        space.items[i] = item;
        ids[i] = Some(token);
    } else {
        if space.items.len() >= 9 {
            return Err("This space already has nine windows.".into());
        }
        space.items.push(item);
        ids.push(Some(token));
    }
    Ok(())
}

impl App {
    pub fn reset_shelf(&mut self) {
        self.cancel(Tick::Shelf);
        self.st.shelf = Shelf::default();
        self.st.drafts.remove(&Field::LayoutName);
        if self.st.field == Some(Field::LayoutName) {
            self.set_field(None)
        }
    }

    fn next_frame(&mut self) {
        if self.st.shelf.moving() || self.st.shelf.zoom.is_some() {
            if !self.waiting(Tick::Shelf) {
                let paced = self.st.shelf.request_frame(&self.link);
                self.after(Tick::Shelf, if paced { 40 } else { 8 });
            }
        } else {
            self.st.shelf.clock = None;
        }
    }

    pub fn follow_preview(&mut self, mut c: crate::overlay::Cargo) {
        let now = Instant::now();
        let tile = self.screen(smooth_platform::util::monitor_at(c.at.0, c.at.1)).and_then(|s| s.desktop_tile(None));
        let target = tile.map_or(1., |r| c.target_zoom(r));
        let zoom = self.st.shelf.zoom.get_or_insert_with(|| Animated::new(c.zoom));
        if zoom.target() != target {
            zoom.go(now, target, self.motion.follow());
        }
        c.zoom = zoom.value(now).clamp(0.01, 1.);
        if zoom.settled(now) {
            self.st.shelf.zoom = None;
        }
        for screen in &mut self.screens {
            let _ = screen.drag_preview(&self.st, c);
        }
        self.shown.cargo = Some(c);
        self.next_frame();
    }

    pub fn shelf_frame(&mut self) {
        self.cancel(Tick::Shelf);
        let redraw = self.st.shelf.moving();
        self.st.shelf.advance(Instant::now());
        if redraw {
            self.dirty |= topic::SHELF;
        }
        if let Some(c) = self.shown.cargo.filter(|_| self.panel() == Some(&What::Overview)) {
            self.follow_preview(c);
        } else {
            self.st.shelf.zoom = None;
            self.next_frame();
        }
    }

    pub fn shelf_hover(&mut self, over: Option<Action>) {
        if !self.st.spaces.busy() && self.st.shelf.drag_over(over, self.motion, Instant::now()) {
            self.st.mission.editing = None;
            self.set_field(None);
            self.shelf_frame();
        }
        let target = match over {
            Some(Action::Open(slot)) => Some(slot),
            Some(Action::New) => Some(0),
            _ => None,
        };
        if self.st.shelf.target != target {
            self.st.shelf.target = target;
            self.dirty |= topic::VIEW
        }
    }

    fn saved(&self, slot: u8) -> Result<Space, String> {
        self.st.cfg.spaces.iter().find(|s| s.slot == slot).cloned().ok_or_else(|| "This space is no longer available.".into())
    }

    fn editor(&mut self, mode: Mode, name: &str) {
        self.st.shelf.mode = mode;
        let mut draft = TextBox::new(name);
        draft.select_all();
        self.st.drafts.insert(Field::LayoutName, draft);
        self.set_field(Some(Field::LayoutName));
    }

    fn capture_editor(&mut self, slot: u8, only: Option<(isize, u32)>) -> Result<(), String> {
        let previous = self.saved(slot).ok();
        let selected = if let Some(w) = only {
            vec![w]
        } else {
            let mut selected = vec![];
            for w in self.st.wins.iter().filter(|w| !w.exe.is_empty() && !w.minimized && Tile::candidate(w.hwnd)) {
                if let Some(s) = self.screen(w.monitor) {
                    if self.space_work(w.monitor).is_some() && Tile::capture(w.hwnd, w.monitor, s.m.scale).is_some() {
                        selected.push((w.hwnd, w.pid));
                        if selected.len() == 9 {
                            break;
                        }
                    }
                }
            }
            selected
        };
        self.st.shelf.selected = selected;
        self.st.shelf.quiet = previous.as_ref().is_some_and(|p| p.quiet);
        let name = previous.map_or_else(|| format!("Space {slot}"), |p| p.name);
        self.editor(Mode::Capture(slot), &name);
        Ok(())
    }

    pub fn shelf_drop(&mut self, h: isize, pid: u32, slot: u8) {
        self.dirty |= topic::VIEW;
        if self.st.spaces.busy() || !self.st.shelf.expanded || self.st.shelf.mode != Mode::Browse {
            return;
        }
        let result = self.assign_space(h, pid, slot);
        self.st.shelf.status = result.unwrap_or_else(|msg| msg);
    }

    fn assign_space(&mut self, h: isize, pid: u32, slot: u8) -> Result<String, String> {
        let list = wins::Lister::default().list();
        let w = list.iter().find(|w| w.hwnd == h && w.pid == pid && !w.exe.is_empty()).ok_or("This window has closed.")?;
        let (item, token) = self.capture_item(w)?;
        if slot == 0 {
            self.capture_editor(free(&self.st.cfg.spaces)?, Some((h, pid)))?;
            return Ok(String::new());
        }
        let mut space = self.saved(slot)?;
        let mut ids = self.st.spaces.identities.get(&slot).cloned().unwrap_or_default();
        let msg = format!("{} saved to {}", spaces::label(&w.exe), space.name);
        attach(&mut space, &mut ids, item, token)?;
        self.set(|c| {
            if let Some(s) = c.spaces.iter_mut().find(|s| s.slot == slot) {
                *s = space
            }
        });
        self.st.spaces.identities.insert(slot, ids);
        Ok(msg)
    }

    pub(crate) fn capture_item(&self, w: &Win) -> Result<(Place, Movable), String> {
        let s = self.screen(w.monitor).ok_or("Display unavailable.")?;
        let a = self.space_work(w.monitor).ok_or("Display unavailable.")?;
        let t = Tile::capture(w.hwnd, w.monitor, s.m.scale).ok_or_else(|| format!("Restore {} to a resizable window or remove it from the selection.", spaces::label(&w.exe)))?;
        if wins::pid(smooth_platform::util::hwnd(w.hwnd)) != w.pid {
            return Err("Window changed. Try again.".into());
        }
        Ok((Place { exe: w.exe.clone(), display: s.m.name.clone(), bounds: spaces::relative(t.visible(), a) }, t.window))
    }

    pub fn shelf_action(&mut self, action: Action) {
        if self.panel() != Some(&What::Overview) || self.st.mission.flight.is_some() {
            return;
        }
        self.dirty |= topic::VIEW | topic::EDIT;
        if self.st.spaces.busy() {
            self.say("Spaces", "Wait for the current layout to finish.");
            return;
        }
        self.st.mission.editing = None;
        self.focus = None;
        self.st.shelf.status.clear();
        if let Err(e) = self.apply_shelf(action) {
            self.st.shelf.status = e
        }
    }

    fn apply_shelf(&mut self, action: Action) -> Result<(), String> {
        use Action::*;
        let mode = self.st.shelf.mode;
        match action {
            Toggle => {
                self.set_field(None);
                let m = &mut self.st.shelf;
                m.mode = Mode::Browse;
                m.selected.clear();
                m.animate(!m.expanded, self.motion, Instant::now());
                self.shelf_frame();
                return Ok(());
            }
            New => return self.capture_editor(free(&self.st.cfg.spaces)?, None),
            Options(slot) => {
                self.saved(slot)?;
                self.st.shelf.mode = Mode::Options(slot);
                self.set_field(None);
                return Ok(());
            }
            Update(slot) => {
                self.saved(slot)?;
                return self.capture_editor(slot, None);
            }
            Rename(slot) => {
                let name = self.saved(slot)?.name;
                self.editor(Mode::Rename(slot), &name);
                return Ok(());
            }
            Quiet => {
                self.st.shelf.quiet = !self.st.shelf.quiet;
                return Ok(());
            }
            Pick(h, pid) | First(h, pid) => {
                let sel = &mut self.st.shelf.selected;
                if let Some(i) = sel.iter().position(|v| *v == (h, pid)) {
                    sel.remove(i);
                    if matches!(action, First(..)) {
                        sel.insert(0, (h, pid))
                    }
                } else if sel.len() >= 9 {
                    return Err("Select up to nine windows.".into());
                } else if matches!(action, First(..)) {
                    sel.insert(0, (h, pid))
                } else {
                    sel.push((h, pid))
                }
                return Ok(());
            }
            Duplicate(slot) => {
                let mut s = self.saved(slot)?;
                s.slot = free(&self.st.cfg.spaces)?;
                s.name = format!("{} copy", s.name.chars().take(59).collect::<String>());
                if let Some(ids) = self.st.spaces.identities.get(&slot).cloned() {
                    self.st.spaces.identities.insert(s.slot, ids);
                }
                self.st.shelf.status = format!("Created {}", s.name);
                self.set(|c| c.spaces.push(s));
                self.st.shelf.page = 0;
            }
            Delete(slot) => {
                self.saved(slot)?;
                self.st.shelf.mode = Mode::Delete(slot);
                return Ok(());
            }
            Confirm(slot) if mode == Mode::Delete(slot) => {
                self.saved(slot)?;
                self.set(|c| c.spaces.retain(|s| s.slot != slot));
                self.st.spaces.identities.remove(&slot);
                if self.st.spaces.silenced == Some(slot) {
                    self.st.spaces.silenced = None
                }
                self.st.shelf.page = 0;
            }
            Commit => {
                let name = self.st.draft(Field::LayoutName).trim().to_string();
                if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                    return Err("Enter a name of up to 64 characters.".into());
                }
                match mode {
                    Mode::Rename(slot) => {
                        self.set(|c| {
                            if let Some(s) = c.spaces.iter_mut().find(|s| s.slot == slot) {
                                s.name = name
                            }
                        });
                    }
                    Mode::Capture(slot) => {
                        let space = Space { slot, name, links: self.saved(slot).map(|s| s.links).unwrap_or_default(), quiet: self.st.shelf.quiet, items: vec![] };
                        self.save_layout(space, &self.st.shelf.selected.clone())?;
                        self.st.shelf.page = 0;
                    }
                    _ => return Ok(()),
                }
            }
            Open(slot) => {
                self.saved(slot)?;
                self.st.spaces.index = slot - 1;
                self.space_action(Command::Recall);
                if self.st.spaces.busy() {
                    self.close(false);
                    self.later(Tick::Recall, 16);
                    return Ok(());
                }
                return Err(self.st.spaces.status.clone());
            }
            Page(delta) => {
                self.st.shelf.page = self.st.shelf.page.saturating_add_signed(delta as isize).min(self.st.cfg.spaces.len().saturating_sub(1));
            }
            Resume => self.st.spaces.silenced = None,
            Back => {}
            Confirm(_) => return Ok(()),
        }
        self.st.shelf.mode = Mode::Browse;
        self.st.shelf.selected.clear();
        self.st.drafts.remove(&Field::LayoutName);
        self.set_field(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hover_reveals_once_and_cancels_smoothly() {
        let now = Instant::now();
        let motion = smooth_motion::Motion::default();
        let mut shelf = Shelf::default();
        assert!(!shelf.expanded && shelf.amount == 0.);
        assert!(!shelf.drag_over(None, motion, now));
        assert!(shelf.drag_over(Some(Action::Toggle), motion, now));
        let midway = now + std::time::Duration::from_millis(63);
        assert!(shelf.advance(midway));
        let progress = shelf.amount;
        assert!(progress > 0. && progress < 1.);
        assert!(!shelf.drag_over(Some(Action::Toggle), motion, midway));
        assert!(!shelf.drag_over(Some(Action::Open(1)), motion, midway));
        assert!(shelf.expanded);
        shelf.animate(false, motion, midway);
        assert!(shelf.advance(midway));
        assert!((shelf.amount - progress).abs() < 0.001);
        assert!(!shelf.advance(now + std::time::Duration::from_secs(2)));
        assert_eq!(shelf.amount, 0.);
        let reduced = smooth_motion::Motion { reduced: true, ..motion };
        assert!(shelf.drag_over(Some(Action::Toggle), reduced, now));
        assert!(!shelf.advance(now));
        assert_eq!(shelf.amount, 1.);
    }
    #[test]
    fn free_slot_does_not_overwrite_saved_layouts() {
        let mut all: Vec<_> = (1..=9).rev().map(|slot| Space { slot, ..Default::default() }).collect();
        assert!(free(&all).is_err());
        all.retain(|s| s.slot != 6);
        assert_eq!(free(&all).unwrap(), 6);
    }
}
