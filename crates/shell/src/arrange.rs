use crate::app::{App, Tick};
use crate::glide::Glide;
use crate::views::topic;
use smooth_core::arrange::Layout;
use smooth_core::config::Edge;
use smooth_core::layout::Zone;
use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Motion};
use smooth_platform::{
    util,
    wins::{self, Landing, Movable, Tile},
};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}
fn pressed() -> bool {
    down(if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON })
}

#[derive(Default)]
pub struct Room {
    members: Vec<(isize, u32)>,
    order: Vec<Movable>,
    work: Option<Rect>,
}

impl Room {
    pub(crate) fn layout(&mut self, windows: &[wins::Win], m: &util::Monitor, work: Rect) -> Vec<(Tile, Rect)> {
        let mut members: Vec<_> = windows.iter().filter(|w| w.monitor == m.id && !w.minimized && Tile::candidate(w.hwnd)).map(|w| (w.hwnd, w.pid)).collect();
        members.sort_unstable();
        if self.members == members && self.work == Some(work) {
            return vec![];
        }
        let unchanged_work = self.work == Some(work);
        self.members = members;
        self.work = Some(work);
        let mut ids: Vec<_> = windows.iter().filter(|w| self.members.binary_search(&(w.hwnd, w.pid)).is_ok()).map(|w| w.hwnd).collect();
        ids.sort_by_key(|h| self.order.iter().position(|w| w.h == *h).unwrap_or(usize::MAX));
        let mut tiles: Vec<_> = ids.into_iter().filter_map(|h| Tile::capture(h, m.id, m.scale)).take(9).collect();
        let order: Vec<_> = tiles.iter().map(|t| t.window).collect();
        let same = order == self.order;
        self.order = order;
        if same && unchanged_work {
            return vec![];
        }
        let gap = (8. * m.scale).round();
        while !tiles.is_empty() {
            let first = match tiles.len() {
                3 if work.w > work.h => Layout::Main,
                2 if work.w < work.h => Layout::Rows,
                _ => Layout::Grid,
            };
            for kind in std::iter::once(first).chain(Layout::ALL.into_iter().filter(|v| *v != first)) {
                let dest = kind.slots(work, gap, tiles.len());
                if let Some(batch) = tiles.iter().zip(dest).map(|(&t, r)| Some((t, t.destination(r)?))).collect::<Option<Vec<_>>>() {
                    return batch;
                }
            }
            tiles.pop();
        }
        vec![]
    }
}

#[derive(Default)]
pub struct Sizes(std::collections::HashMap<isize, (Movable, (f32, f32))>);

impl Sizes {
    pub fn current(&self, h: isize) -> Option<(f32, f32)> {
        let (w, size) = self.0.get(&h)?;
        w.current().map(|_| *size)
    }
    pub fn retain(&mut self, windows: &[wins::Win]) {
        self.0.retain(|h, _| windows.iter().any(|w| w.hwnd == *h));
    }
    pub fn save(&mut self, w: Movable, original: (f32, f32)) {
        let size = self.get(w).unwrap_or(original);
        self.0.insert(w.h, (w, size));
    }
    pub fn get(&self, w: Movable) -> Option<(f32, f32)> {
        self.0.get(&w.h).filter(|(old, _)| old.same_app(w)).map(|v| v.1)
    }
    pub fn forget(&mut self, h: isize) {
        self.0.remove(&h);
    }
}

pub struct Pull {
    caption: bool,
    h: isize,
    at: (i32, i32),
    start: Instant,
    normal: Option<(f32, f32)>,
}

fn seam(m: &util::Monitor, at: (i32, i32)) -> Option<(i32, i32)> {
    let margin = (32. * m.scale).round() as i32;
    let right = m.x + m.w - 1;
    let bottom = m.y + m.h - 1;
    let (x, y) = at;
    (x >= m.x - margin && x <= right + margin && y >= m.y - margin && y <= bottom + margin).then(|| (x.clamp(m.x, right), y.clamp(m.y, bottom)))
}

struct Adaptive {
    monitor: isize,
    zone: Zone,
    peers: Vec<Tile>,
    count: usize,
}

fn adaptive_slots(zone: Zone, work: Rect, gap: f32, count: usize) -> Vec<Rect> {
    use Zone::*;
    let mut slots = vec![zone.bounds(work, gap)];
    if count == 0 || zone == Fill {
        return slots;
    }
    let (rest, quarter) = match zone {
        Left => (Right, None),
        Right => (Left, None),
        Top => (Bottom, None),
        Bottom => (Top, None),
        TopLeft => (Right, Some(BottomLeft)),
        TopRight => (Left, Some(BottomRight)),
        BottomLeft => (Right, Some(TopLeft)),
        BottomRight => (Left, Some(TopRight)),
        Fill => unreachable!(),
    };
    let extra = quarter.filter(|_| count > 1);
    let area = rest.bounds(work, gap);
    slots.extend(Layout::Grid.slots(area.inset(-gap, -gap), gap, count - usize::from(extra.is_some())));
    if let Some(z) = extra {
        slots.push(z.bounds(work, gap));
    }
    slots
}

#[test]
fn adaptive_targets_keep_the_dragged_slot_and_separate_every_peer() {
    for (w, h) in [(3440., 1440.), (1080., 1920.)] {
        let r = rect(-w, -300., w, h);
        for zone in [Zone::Top, Zone::Bottom, Zone::Left, Zone::Right, Zone::TopLeft, Zone::BottomRight] {
            for count in 0..=8 {
                let slots = adaptive_slots(zone, r, 8., count);
                assert_eq!(slots.len(), count + 1);
                assert_eq!(slots[0], zone.bounds(r, 8.));
                for (i, a) in slots.iter().enumerate() {
                    assert!(a.x >= r.x && a.y >= r.y && a.right() <= r.right() && a.bottom() <= r.bottom());
                    assert!(slots[..i].iter().all(|b| a.right() + 8. <= b.x || b.right() + 8. <= a.x || a.bottom() + 8. <= b.y || b.bottom() + 8. <= a.y));
                }
            }
        }
    }
}

pub struct Drag {
    tile: Tile,
    adaptive: Option<Adaptive>,
    restore: (f32, f32),
    screen: isize,
    released: Option<((i32, i32), Instant)>,
    hold: (f32, f32),
    shrink: Animated,
    pending: Option<(Rect, Instant)>,
    owned: bool,
}

impl Drag {
    fn new(tile: Tile, at: (i32, i32), motion: Motion, now: Instant) -> Self {
        let r = tile.original;
        let hold = (((at.0 as f32 - r.x) / r.w).clamp(0., 1.), (at.1 as f32 - r.y).clamp(0., r.h));
        let mut shrink = Animated::new(1.);
        if tile.window.live_resize() {
            shrink.go(now, 0.78, motion.follow());
        }
        Self { tile, adaptive: None, restore: (r.w, r.h), screen: tile.window.monitor(), released: None, hold, shrink, pending: None, owned: false }
    }
    fn frame(&self, at: (i32, i32), factor: f32) -> Rect {
        let (w, h) = self.tile.compact(factor);
        rect((at.0 as f32 - w * self.hold.0).round(), at.1 as f32 - self.hold.1, w, h)
    }
    fn free(&self, at: (i32, i32), work: Rect) -> Rect {
        let (width, height) = self.restore;
        let mut r = rect((at.0 as f32 - width * self.hold.0).round(), at.1 as f32 - self.hold.1, width, height);
        r.x = r.x.clamp(work.x - r.w + 80., work.right() - 80.);
        r.y = r.y.clamp(work.y, work.bottom() - 48.);
        r
    }
    fn move_frame(&mut self, window: Movable, current: Rect, at: (i32, i32), now: Instant) {
        if self.pending.is_some_and(|(before, t)| before == current && now.duration_since(t) < Duration::from_millis(60)) {
            return;
        }
        let next = self.frame(at, self.shrink.value(now));
        self.pending = if current != next && window.step(current, next) { Some((current, now)) } else { None };
    }
}

impl App {
    pub fn schedule_tiles(&mut self) {
        if !self.st.spaces.busy() && self.st.cfg.bar.auto_tile && !self.run.trial && !self.run.hands_off {
            self.after(Tick::AutoTile, 135);
        }
    }
    pub fn tile_maximized(&mut self, monitor: isize) {
        if self.st.spaces.busy()
            || !self.st.cfg.bar.auto_tile
            || self.run.trial
            || self.run.hands_off
            || self.game
            || self.drag_window.is_some()
            || self.covered.contains(&monitor)
            || self.screen(monitor).is_none()
        {
            return;
        }
        let list = self.lister.list();
        let local = list.iter().filter(|w| w.monitor == monitor && !w.minimized);
        let occupied = local.clone().filter(|w| Tile::candidate(w.hwnd)).count();
        let room = 9usize.saturating_sub(occupied);
        let restored = local.filter(|w| Tile::restore_maximized(w.hwnd, w.pid)).take(room).count();
        if restored > 0 {
            self.rooms.remove(&monitor);
            self.schedule_tiles();
        } else {
            self.say(smooth_core::i18n::tr("Automatic tiling"), smooth_core::i18n::tr("No eligible windows to restore"));
        }
    }

    pub fn auto_tile(&mut self) {
        if self.st.spaces.busy() || !self.st.cfg.bar.auto_tile || self.run.trial || self.run.hands_off || self.game {
            return;
        }
        if self.drag_window.is_some() || pressed() || !matches!(self.grab, crate::input::Grab::None) || !self.glides.is_empty() {
            self.schedule_tiles();
            return;
        }
        let list = self.lister.list();
        let mut motion = self.motion;
        motion.reduced |= !self.st.cfg.bar.spring_snap;
        let mut batch = vec![];
        for s in &self.screens {
            if s.overview_only || self.covered.contains(&s.m.id) {
                continue;
            }
            let Some(work) = wins::work_area(&s.m, self.st.cfg.bar.edge == Edge::Top, s.band_height()) else { continue };
            batch.extend(self.rooms.entry(s.m.id).or_default().layout(&list, &s.m, work));
        }
        let now = Instant::now();
        for (t, to) in batch {
            if t.original != to && t.window.bounds() == Some(t.original) && t.window.native_loop() == Some(false) && Glide::place(&mut self.glides, t.window, t.original, to, motion, now) {
                self.snap_sizes.save(t.window, (t.original.w, t.original.h));
            }
        }
        if !self.glides.is_empty() {
            self.after(Tick::Glide, 8);
        }
    }

    pub fn drag_display(&mut self, id: isize) {
        if self.screen(id).is_some() || self.run.trial || self.run.screens != 0 {
            return;
        }
        let Some(m) = util::monitors().into_iter().find(|m| m.id == id) else { return };
        if let Ok(mut s) = crate::overlay::Overlay::new(&self.gfx, &self.st, &m) {
            s.overview_only = true;
            self.screens.push(s);
            self.dirty |= topic::VIEW;
            self.later(Tick::RetireOverview, 700);
        }
    }

    pub fn begin_title_drag(&mut self, h: isize, at: (i32, i32)) {
        self.glides.retain(|g| g.window.h != h);
        if self.run.trial
            || self.run.hands_off
            || !self.st.cfg.bar.title_snap
            || self.game
            || self.drag_window.is_some()
            || self.shown.cargo.is_some()
            || !pressed()
            || down(VK_SHIFT)
            || wins::foreground() != h
        {
            return;
        }
        let normal = Tile::maximized_size(h);
        self.pulling = Some(Pull { h, at, start: Instant::now(), normal, caption: normal.is_some() && Movable::caption_at(h, at) });
        self.pull_caption();
    }

    fn pull_caption(&mut self) {
        let Some(p) = self.pulling.take() else { return };
        if !pressed() || down(VK_ESCAPE) || down(VK_SHIFT) || wins::foreground() != p.h || p.start.elapsed() > Duration::from_millis(650) {
            return;
        }
        let at = util::cursor();
        let display = util::monitor_at(at.0, at.1);
        self.drag_display(display);
        let Some(s) = self.screen(display) else { return };
        if Tile::maximized_size(p.h).is_some() {
            self.pulling = Some(p);
            self.after(Tick::TitleDrag, 8);
            return;
        }
        let Some(tile) = Tile::capture(p.h, s.m.id, s.m.scale) else {
            if p.caption || p.start.elapsed() < Duration::from_millis(100) {
                self.pulling = Some(p);
                self.after(Tick::TitleDrag, 12);
            }
            return;
        };
        let w = tile.window;
        let grip = if w.caption(at) {
            at
        } else if p.caption || (p.at != at && w.caption(p.at)) {
            p.at
        } else {
            return;
        };
        if !pressed() {
            return;
        }
        if !w.handoff() && !(p.caption && w.native_loop() == Some(false)) {
            if p.start.elapsed() < Duration::from_millis(100) {
                self.pulling = Some(p);
                self.after(Tick::TitleDrag, 8);
            }
            return;
        }
        let mut drag = Drag::new(tile, grip, self.motion, Instant::now());
        if let Some(size) = self.snap_sizes.get(w).or(p.normal) {
            drag.restore = size;
        }
        self.drag_window = Some(drag);
        self.after(Tick::TitleDrag, 1);
    }

    fn outline(&mut self, landing: Option<Landing>) {
        if self.shown.destination != landing {
            self.shown.destination = landing;
            self.dirty |= topic::VIEW;
        }
    }

    fn rollback_layout(&mut self, d: &mut Drag) {
        let Some(plan) = d.adaptive.take() else { return };
        self.glides.retain(|g| g.window.h != d.tile.window.h);
        let now = Instant::now();
        for t in plan.peers.iter().take(plan.count) {
            if let Some(from) = t.window.bounds() {
                Glide::place(&mut self.glides, t.window, from, t.original, self.motion, now);
            }
        }
        if !self.glides.is_empty() {
            self.after(Tick::Glide, 8);
        }
    }

    fn adapt_drag(&mut self, d: &mut Drag, m: &util::Monitor, work: Rect, zone: Zone, moving: (Movable, Rect)) -> bool {
        if d.adaptive.as_ref().is_some_and(|a| a.monitor != m.id) {
            self.rollback_layout(d);
        }
        if d.adaptive.as_ref().is_some_and(|a| a.zone == zone) {
            return true;
        }
        let mut plan = d.adaptive.take().unwrap_or_else(|| Adaptive { monitor: m.id, zone, peers: wins::exposed_tiles(m, moving.0.h), count: 0 });
        let gap = (8. * m.scale).round();
        let mut motion = self.motion;
        motion.reduced |= !self.st.cfg.bar.spring_snap;
        for count in (0..=plan.peers.len()).rev() {
            let slots = adaptive_slots(zone, work, gap, count);
            let Some(goal) = d.tile.destination(slots[0]) else { break };
            let Some(targets) = plan.peers.iter().zip(&slots[1..]).map(|(t, r)| t.destination(*r)).collect::<Option<Vec<_>>>() else { continue };
            let now = Instant::now();
            for (i, t) in plan.peers.iter().take(plan.count.max(count)).enumerate() {
                if let Some(from) = t.window.bounds() {
                    Glide::place(&mut self.glides, t.window, from, targets.get(i).copied().unwrap_or(t.original), motion, now);
                }
            }
            Glide::place(&mut self.glides, moving.0, moving.1, goal, motion, now);
            if !self.glides.is_empty() {
                self.after(Tick::Glide, 8);
            }
            plan.count = count;
            plan.zone = zone;
            d.adaptive = Some(plan);
            d.pending = None;
            return true;
        }
        d.adaptive = Some(plan);
        self.rollback_layout(d);
        false
    }

    pub fn stop_drag(&mut self) {
        self.pulling = None;
        self.cancel(Tick::TitleDrag);
        self.outline(None);
        if let Some(mut d) = self.drag_window.take().filter(|d| d.owned) {
            self.rollback_layout(&mut d);
            if let Some((w, r)) = d.tile.window.current().filter(|_| util::monitors().iter().any(|m| m.id == d.tile.window.monitor())) {
                w.step(r, d.tile.original);
            }
        }
    }

    pub fn title_drag(&mut self) {
        if self.pulling.is_some() {
            return self.pull_caption();
        }
        let Some(mut d) = self.drag_window.take() else { return };
        let now = Instant::now();
        let Some((w, current)) = d.tile.window.current() else {
            self.rollback_layout(&mut d);
            return self.outline(None);
        };
        let held = pressed() && d.released.is_none();
        let at = if held { util::cursor() } else { d.released.get_or_insert_with(|| (util::cursor(), now)).0 };
        let cancel = down(VK_ESCAPE) || wins::foreground() != w.h || self.game;
        let native = w.native_loop() != Some(false);
        if cancel {
            self.rollback_layout(&mut d);
            self.outline(None);
            if d.owned {
                w.step(current, d.tile.original);
            }
            return;
        }
        if !native && held {
            d.owned = true;
        }
        let near = self.screen(d.screen).and_then(|s| seam(&s.m, at));
        if near.is_none() {
            d.screen = util::monitor_at(at.0, at.1);
        }
        self.drag_display(d.screen);
        let s = self.screen(d.screen);
        let work = s.and_then(|s| wins::work_area(&s.m, self.st.cfg.bar.edge == Edge::Top, s.band_height()));
        let landing = s.zip(work).filter(|_| !down(VK_SHIFT)).and_then(|(s, r)| d.tile.target(&s.m, r, near.unwrap_or(at)));
        if !held {
            if let Some(plan) = d.adaptive.take() {
                self.snap_sizes.save(w, d.restore);
                for t in plan.peers.iter().take(plan.count) {
                    self.snap_sizes.save(t.window, (t.original.w, t.original.h));
                }
                self.after(Tick::Windows, 120);
                return self.outline(None);
            }
        }
        let active = if held && d.owned && !native && down(VK_MENU) && !down(VK_SHIFT) { s.zip(work).map(|(s, work)| (s.m.clone(), work)) } else { None };
        if let Some((monitor, work)) = active {
            let zone = landing.and_then(|l| l.zone).filter(|z| *z != Zone::Fill).unwrap_or_else(|| {
                if work.w < work.h {
                    if (at.1 as f32) < work.cy() {
                        Zone::Top
                    } else {
                        Zone::Bottom
                    }
                } else if (at.0 as f32) < work.cx() {
                    Zone::Left
                } else {
                    Zone::Right
                }
            });
            if self.adapt_drag(&mut d, &monitor, work, zone, (w, current)) {
                self.outline(None);
                self.drag_window = Some(d);
                self.after(Tick::TitleDrag, 8);
                return;
            }
        }
        self.rollback_layout(&mut d);
        if held {
            if d.owned && !native {
                d.move_frame(w, current, at, now);
            }
            self.outline(landing);
        } else if native && d.released.is_some_and(|(_, t)| now.duration_since(t) > Duration::from_millis(300)) {
            return self.outline(None);
        } else if !native && !d.pending.is_some_and(|(before, t)| before == current && now.duration_since(t) < Duration::from_millis(80)) {
            self.outline(None);
            let goal = landing.and_then(|l| d.tile.destination(l.seen)).or_else(|| {
                d.owned.then(|| {
                    let work = work.or_else(|| util::monitors().into_iter().find(|m| m.id == d.screen).and_then(|m| wins::work_area(&m, false, 0)));
                    work.map_or_else(|| d.frame(at, 1.), |a| d.free(at, a))
                })
            });
            if let Some(goal) = goal {
                let mut motion = self.motion;
                motion.reduced |= !self.st.cfg.bar.spring_snap;
                if Glide::place(&mut self.glides, w, current, goal, motion, now) {
                    if landing.is_some() {
                        self.snap_sizes.save(w, d.restore);
                    } else {
                        self.snap_sizes.forget(w.h);
                    }
                    if !self.glides.is_empty() {
                        self.after(Tick::Glide, 8);
                    }
                }
            }
            self.after(Tick::Windows, 120);
            return;
        }
        self.drag_window = Some(d);
        self.after(Tick::TitleDrag, 8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a signed-in Windows desktop"]
    fn native_open_close_and_drag() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "win::arrange_test_pair", "--nocapture"])
            .env("SMOOTH_TEST_PAIR", "1")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let lister = wins::Lister::default();
        let list = |n| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let v: Vec<_> = lister.list().into_iter().filter(|w| w.pid == pid && w.title.starts_with("Smooth layout fixture")).collect();
                if v.len() == n {
                    break v;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        let mut pair = list(2);
        let m = util::monitors().remove(0);
        let work = wins::work_area(&m, false, 70).unwrap();
        let mut room = Room::default();
        let batch = room.layout(&pair, &m, work);
        assert_eq!(batch.len(), 2);
        let (tile, _) = batch[0];
        let at = (tile.original.cx() as i32, tile.original.y as i32 + (18. * m.scale) as i32);
        assert!(tile.window.caption(at));
        assert!(tile.window.caption((at.0, tile.original.y as i32 + 54)));
        assert!(!Tile::restore_maximized(tile.window.h, pid));
        assert!(!tile.window.caption((at.0, tile.original.cy() as i32)));
        let start = Instant::now();
        let mut drag = Drag::new(tile, at, Motion::default(), start);
        let mut count = 0;
        let mut last = tile.original;
        while start.elapsed() < Duration::from_millis(430) {
            let r = tile.window.bounds().unwrap();
            count += usize::from(last.w != r.w);
            last = r;
            drag.move_frame(tile.window, r, at, Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(count >= 3 && last.w < tile.original.w && last.h < tile.original.h);
        println!("{count} distinct shrink frames");
        let mut frames = 0;
        let mut apply = |targets: &[(Tile, Rect)]| {
            let mut active = vec![];
            let now = Instant::now();
            for (t, goal) in targets {
                assert!(Glide::place(&mut active, t.window, t.window.bounds().unwrap(), *goal, Motion::default(), now));
            }
            let mut previous = targets[0].0.window.bounds();
            while !active.is_empty() {
                let time = Instant::now();
                assert!(now.elapsed() < Duration::from_secs(3));
                active.retain_mut(|g| g.advance(time, false));
                let actual = targets[0].0.window.bounds();
                frames += usize::from(actual != previous);
                previous = actual;
                std::thread::sleep(Duration::from_millis(9));
            }
            for (t, goal) in targets {
                assert_eq!(t.window.bounds(), Some(*goal));
            }
        };
        let edge = (m.x + 1, m.y + m.h / 2);
        let landing = tile.target(&m, work, edge).unwrap();
        assert_eq!(landing.zone, Some(if m.h > m.w { smooth_core::layout::Zone::Bottom } else { smooth_core::layout::Zone::Left }));
        assert!(tile.target(&m, work, (m.x + m.w / 2, m.y + m.h / 2)).is_none());
        apply(&[(tile, tile.destination(landing.seen).unwrap())]);
        let mut sizes = Sizes::default();
        sizes.save(tile.window, (tile.original.w, tile.original.h));
        let y = m.y + m.h / 2;
        assert_eq!(seam(&m, (m.x - 12, y)), Some((m.x, y)));
        assert!(seam(&m, (m.x - 200, y)).is_none());
        for at in [(m.x + m.w - 1, y), (m.x + m.w / 2, m.y)] {
            let r = tile.window.bounds().unwrap();
            sizes.save(tile.window, (r.w, r.h));
            let l = tile.target(&m, work, at).unwrap();
            apply(&[(tile, tile.destination(l.seen).unwrap())]);
        }
        assert_eq!(sizes.current(tile.window.h), Some((tile.original.w, tile.original.h)));
        let free = wins::landing_with_size(tile.window.h, m.x + m.w / 2, y, Some((false, 60)), sizes.current(tile.window.h)).unwrap();
        let (_, _, restored) = Movable::begin(tile.window.h, &free).unwrap();
        assert_eq!((restored.w, restored.h), (tile.original.w, tile.original.h));
        apply(&[(tile, restored)]);
        sizes.forget(tile.window.h);
        assert!(sizes.current(tile.window.h).is_none());
        apply(&batch);
        pair.reverse();
        apply(&crate::spaces::fixture_recall(&pair, work, &batch));
        assert!(room.layout(&pair, &m, work).is_empty());
        let mut changed = work;
        changed.w -= 61.;
        assert_eq!(room.layout(&pair, &m, changed).len(), 2);
        for scale in [1., 1.25, 1.5, 2.] {
            let simulated = util::Monitor { scale, x: -1350, w: 1350, y: -125, h: 2400, id: 9, primary: false, name: String::new() };
            let threshold = (scale * 32.).round() as i32;
            assert_eq!(seam(&simulated, (-1350 - threshold, 300)), Some((-1350, 300)));
            assert!(seam(&simulated, (-1351 - threshold, 300)).is_none());
        }
        wins::close(batch[1].0.window.h);
        let one = room.layout(&list(1), &m, work);
        assert_eq!(one.len(), 1);
        assert!(one[0].1.w > batch[0].1.w);
        apply(&one);
        assert!(frames > 4);
        println!("{frames} distinct native placement frames");
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
    }
}
