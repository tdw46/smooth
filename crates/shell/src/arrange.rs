use crate::app::{App, Tick};
use crate::glide::Glide;
use crate::views::topic;
use smooth_core::arrange::Layout;
use smooth_core::config::Edge;
use smooth_core::config::Tiling;
mod arrows;
mod divider;
pub(crate) use arrows::Zones;
pub(crate) type ArrowRestore = (isize, u32, isize, Rect, (f32, f32), Instant);
mod plan;
mod preview;
use divider::Divider;
use plan::Plan;
use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Motion};
use smooth_platform::{
    util,
    wins::{self, Landing, Movable, Tile},
};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, HTCAPTION, HTSIZE, HTSIZEFIRST, HTSIZELAST, SM_SWAPBUTTON};

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}
fn drag_button() -> Option<VIRTUAL_KEY> {
    let mut buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        buttons.swap(0, 1);
    }
    buttons.into_iter().find(|&button| down(button))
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
    button: VIRTUAL_KEY,
    probe: Option<Tile>,
    alt: bool,
    h: isize,
    at: (i32, i32),
    start: Instant,
    normal: Option<(f32, f32)>,
}

fn resize_hit(hit: Option<u32>) -> bool {
    matches!(hit, Some(HTSIZE | HTSIZEFIRST..=HTSIZELAST))
}

#[derive(Debug, PartialEq)]
enum ClientDrag {
    Waiting,
    Moving,
    Resizing,
}

fn client_drag(start: Rect, now: Rect) -> ClientDrag {
    if start.w != now.w || start.h != now.h {
        ClientDrag::Resizing
    } else if start.x != now.x || start.y != now.y {
        ClientDrag::Moving
    } else {
        ClientDrag::Waiting
    }
}

fn seam(m: &util::Monitor, at: (i32, i32)) -> Option<(i32, i32)> {
    let margin = (32. * m.scale).round() as i32;
    let right = m.x + m.w - 1;
    let bottom = m.y + m.h - 1;
    let (x, y) = at;
    (x >= m.x - margin && x <= right + margin && y >= m.y - margin && y <= bottom + margin).then(|| (x.clamp(m.x, right), y.clamp(m.y, bottom)))
}

fn layout_zone(work: Rect, (x, y): (f32, f32), gap: f32, last: Option<Tiling>) -> Option<Tiling> {
    let radius = (work.w.min(work.h) * 0.05).clamp(4. * gap, 9. * gap);
    let (x, y) = (x - work.x, y - work.y);
    let edge = |pos: f32, length: f32| pos.min(length - pos).max(0.);
    let (dx, dy) = (edge(x, work.w), edge(y, work.h));
    if dx.min(dy) > radius {
        return None;
    }
    let mut best = None;
    let mut distance = f32::INFINITY;
    for (i, &kind) in Tiling::ALL.iter().enumerate() {
        let offset = |pos: f32, length: f32| {
            let third = length / 3.;
            let start = i as f32 * third;
            pos - pos.clamp(start, start + third)
        };
        let horizontal = dy.hypot(offset(x, work.w));
        let vertical = dx.hypot(offset(y, work.h));
        let d = horizontal.min(vertical);
        let score = if Some(kind) == last { d - gap * 0.65 } else { d };
        if d <= radius && score < distance {
            best = Some(kind);
            distance = score;
        }
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutShelf {
    pub monitor: isize,
    pub count: usize,
    pub portrait: bool,
    pub expanded: bool,
    pub choice: Option<Tiling>,
}

impl LayoutShelf {
    pub fn bounds(self, width: f32) -> Rect {
        let w = (if self.expanded { 452_f32 } else { 196_f32 }).min(width);
        rect(((width - w) / 2.).round(), 0., w, if self.expanded { 160. } else { 36. })
    }

    pub fn cards(area: Rect) -> Vec<Rect> {
        rect(area.x + 10., area.y + 38., area.w - 20., 112.).columns(3, 7.)
    }

    fn track(&mut self, width: f32, x: f32, y: f32) {
        let was_open = self.expanded;
        let hit = self.bounds(width);
        self.expanded = if was_open { hit.inset(-12., -12.) } else { hit }.contains(x, y);
        self.choice = if self.expanded && was_open { Self::cards(hit).iter().zip(Tiling::ALL).find(|(r, _)| r.contains(x, y)).map(|(_, &k)| k) } else { None };
    }
}

#[cfg(test)]
#[test]
fn layout_hover_reaches_all_cards_and_resets_outside() {
    for width in [360., 864., 2752.] {
        let mut shelf = LayoutShelf { monitor: 1, count: 5, portrait: width < 900., expanded: false, choice: None };
        shelf.track(width, width / 2., 80.);
        assert!(!shelf.expanded);
        shelf.track(width, width / 2., 0.);
        assert!(shelf.expanded);
        assert_eq!(shelf.choice, None);
        for (card, &k) in LayoutShelf::cards(shelf.bounds(width)).iter().zip(Tiling::ALL) {
            shelf.track(width, card.cx(), card.cy());
            assert_eq!(shelf.choice, Some(k));
        }
        shelf.track(width, width / 2., 190.);
        assert!(!shelf.expanded && shelf.choice.is_none());
    }
}

pub struct Adaptive {
    space: plan::vacancy::Space,
    shelf: Option<LayoutShelf>,
    zone: Option<Tiling>,
    local: bool,
    waiting: bool,
    pending: Vec<(isize, u32)>,
    maximized: Option<(usize, isize)>,
    monitor: isize,
    tiles: Vec<Tile>,
    plan: Option<Plan>,
    restored: Vec<wins::Restored>,
    priority: Vec<isize>,
    start: Instant,
}

impl Adaptive {
    fn begin(list: &[wins::Win], m: &util::Monitor, tile: Option<Tile>) -> Self {
        let mut restored = Vec::new();
        let mut pending = Vec::new();
        let mut maximized = None;
        let mut tiles: Vec<_> = tile.into_iter().collect();
        for w in list.iter().filter(|w| w.monitor == m.id && !w.minimized && tile.is_none_or(|t| w.hwnd != t.window.h)) {
            if let Some(t) = Tile::capture(w.hwnd, m.id, m.scale).filter(|t| t.window.native_loop() == Some(false)) {
                tiles.push(t);
            } else if tile.is_some() {
                if Tile::maximized_size(w.hwnd).is_some() && Tile::session_frame(w, Rect::default()).is_some() {
                    maximized.get_or_insert((tiles.len(), w.hwnd));
                    pending.push((w.hwnd, w.pid));
                }
            } else if let Some(old) = wins::Restored::begin(w.hwnd, w.pid, m.id) {
                restored.push(old);
            }
        }
        Self {
            space: Default::default(),
            shelf: None,
            zone: None,
            local: false,
            waiting: false,
            pending,
            maximized,
            monitor: m.id,
            tiles,
            plan: None,
            restored,
            priority: Vec::new(),
            start: Instant::now(),
        }
    }

    fn menu(list: &[wins::Win], m: &util::Monitor, before: isize, active: isize, history: &[(isize, u32)]) -> Self {
        let mut layout = Self::begin(list, m, None);
        let mut local: Vec<_> = list.iter().filter(|w| w.monitor == m.id && !w.minimized).collect();
        local.sort_by_key(|w| {
            if w.hwnd == before {
                0
            } else if w.hwnd == active {
                1
            } else {
                history.iter().position(|&id| id == (w.hwnd, w.pid)).map_or(usize::MAX, |i| i + 2)
            }
        });
        layout.priority = local.iter().map(|w| w.hwnd).collect();
        layout
    }

    fn ready(&mut self, scale: f32) -> bool {
        for old in &self.restored {
            if !self.tiles.iter().any(|t| t.window.same_app(old.window)) {
                if let Some(t) = Tile::capture(old.window.h, self.monitor, scale).filter(|t| t.window.same_app(old.window)) {
                    self.tiles.push(t);
                } else if self.start.elapsed() < Duration::from_millis(180) {
                    return false;
                }
            }
        }
        if !self.priority.is_empty() {
            self.tiles.sort_by_key(|t| self.priority.iter().position(|&h| h == t.window.h).unwrap_or(usize::MAX));
        }
        true
    }

    fn restore_for_drag(&mut self, all: bool, scale: f32) -> bool {
        let first = self.maximized.map(|(_, h)| h);
        self.pending.retain(|&(h, pid)| {
            if !all && Some(h) != first {
                return true;
            }
            if let Some(old) = wins::Restored::begin(h, pid, self.monitor) {
                self.start = Instant::now();
                self.restored.push(old);
            }
            false
        });
        self.ready(scale)
    }

    fn panes(&self) -> Vec<(Rect, (f32, f32))> {
        let count = self.maximized.map_or(self.tiles.len(), |(n, _)| n);
        self.tiles[..count].iter().map(|t| (t.visible(), t.minimum())).collect()
    }

    fn local_plan(&self, work: Rect, gap: f32, at: (i32, i32), released: bool) -> Option<Plan> {
        let at = (at.0 as f32, at.1 as f32);
        let panes = self.panes();
        self.space.target(&panes, gap, at, released).or_else(|| {
            if panes.iter().skip(1).any(|(r, _)| r.inset(-gap, -gap).contains(at.0, at.1)) {
                return Some(Plan::free());
            }
            let (_, h) = self.maximized?;
            let index = self.tiles.iter().position(|t| t.window.h == h)?;
            Some(plan::insert::split(panes[0].1, index, (work.inset(gap, gap), self.tiles[index].minimum()), gap, at).unwrap_or_else(Plan::free))
        })
    }

    fn finish(self, keep: bool) {
        for old in self.restored {
            if !keep || !self.plan.as_ref().is_some_and(|plan| plan.order.iter().any(|&i| self.tiles[i].window.same_app(old.window))) {
                old.undo();
            }
        }
    }
}

pub struct Drag {
    tile: Tile,
    button: VIRTUAL_KEY,
    adaptive: Option<Adaptive>,
    departure: Option<Adaptive>,
    divider: Option<Divider>,
    alt: bool,
    restore: (f32, f32),
    screen: isize,
    released: Option<((i32, i32), Instant)>,
    hold: (f32, f32),
    shrink: Animated,
    pending: Option<(Rect, Instant)>,
    owned: bool,
}

impl Drag {
    fn new(tile: Tile, at: (i32, i32), button: VIRTUAL_KEY, motion: Motion, now: Instant) -> Self {
        let r = tile.original;
        let hold = (((at.0 as f32 - r.x) / r.w).clamp(0., 1.), (at.1 as f32 - r.y).clamp(0., r.h));
        let mut shrink = Animated::new(1.);
        if tile.window.live_resize() {
            shrink.go(now, 0.78, motion.follow());
        }
        Self { tile, button, adaptive: None, departure: None, divider: None, alt: false, restore: (r.w, r.h), screen: tile.window.monitor(), released: None, hold, shrink, pending: None, owned: false }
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
    pub fn choose_layout(&mut self, monitor: isize, kind: Tiling) {
        if self.st.spaces.busy() || self.run.trial || self.run.hands_off || self.game || self.drag_window.is_some() {
            return;
        }
        let Some(m) = util::monitors().into_iter().find(|s| s.id == monitor) else { return };
        let before = wins::root_owner(self.before());
        let active = self.st.active;
        self.set(|c| c.bar.tiling = kind);
        self.close(false);
        self.cancel_layout();
        self.pending_layout = Some(Adaptive::menu(&self.lister.list(), &m, before, active, &self.focus_order));
        self.apply_layout();
    }

    pub fn cancel_layout(&mut self) {
        self.cancel(Tick::ApplyLayout);
        if let Some(a) = self.pending_layout.take() {
            a.finish(false);
        }
    }

    pub fn apply_layout(&mut self) {
        let Some(mut a) = self.pending_layout.take() else { return };
        let Some(m) = util::monitors().into_iter().find(|m| m.id == a.monitor) else { return a.finish(false) };
        let band = self.screen(m.id).map_or(0, |s| s.band_height());
        let Some(work) = wins::work_area(&m, self.st.cfg.bar.edge == Edge::Top, band) else { return a.finish(false) };
        if !a.ready(m.scale) {
            self.pending_layout = Some(a);
            self.after(Tick::ApplyLayout, 12);
            return;
        }
        let mut motion = self.motion;
        motion.reduced |= !self.st.cfg.bar.spring_snap;
        let now = Instant::now();
        a.plan = Plan::new(&a.tiles, work, (8. * m.scale).round(), self.st.cfg.bar.tiling, None);
        let Some(plan) = &a.plan else {
            self.say(smooth_core::i18n::tr("Window layouts"), smooth_core::i18n::tr("No resizable windows on this display"));
            return a.finish(false);
        };
        self.remember_slots(m.id, plan.slots.clone());
        for (t, to) in plan.targets(&a.tiles) {
            if let Some(from) = t.window.bounds().filter(|_| t.window.native_loop() == Some(false)) {
                if Glide::place(&mut self.glides, t.window, from, to, motion, now) {
                    self.snap_sizes.save(t.window, (t.original.w, t.original.h));
                }
            }
        }
        a.finish(true);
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
        if self.run.trial || self.run.hands_off || self.game || self.drag_window.is_some() || self.shown.cargo.is_some() || wins::foreground() != h {
            return;
        }
        let Some(button) = drag_button() else { return };
        self.cancel_layout();
        let normal = Tile::maximized_size(h);
        self.pulling = Some(Pull { h, at, button, start: Instant::now(), normal, caption: normal.is_some() && Movable::caption_at(h, at), probe: None, alt: down(VK_MENU) });
        self.pull_caption();
    }

    fn pull_caption(&mut self) {
        let Some(mut p) = self.pulling.take() else { return };
        if !down(p.button) || down(VK_ESCAPE) || wins::foreground() != p.h || self.game || (p.probe.is_none() && p.start.elapsed() > Duration::from_millis(650)) {
            return;
        }
        p.alt |= down(VK_MENU);
        if let Some(first) = p.probe {
            let Some((w, now)) = first.window.current() else { return };
            if w.native_loop() != Some(true) {
                return;
            }
            match client_drag(first.original, now) {
                ClientDrag::Resizing => return,
                ClientDrag::Waiting => {
                    self.pulling = Some(p);
                    self.after(Tick::TitleDrag, 8);
                    return;
                }
                ClientDrag::Moving => {}
            }
        }
        let at = util::cursor();
        let display = util::monitor_at(at.0, at.1);
        self.drag_display(display);
        let Some(m) = self.screen(display).map(|s| s.m.clone()).or_else(|| util::monitors().into_iter().find(|m| m.id == display)) else { return };
        if Tile::maximized_size(p.h).is_some() {
            self.pulling = Some(p);
            self.after(Tick::TitleDrag, 8);
            return;
        }
        let Some(tile) = Tile::capture(p.h, m.id, m.scale).or_else(|| {
            let id = p.probe.map_or_else(|| util::monitor_at(p.at.0, p.at.1), |t| t.window.monitor());
            if id == display {
                return None;
            }
            Tile::capture(p.h, id, m.scale)
        }) else {
            if p.probe.is_none() && (p.caption || p.start.elapsed() < Duration::from_millis(100)) {
                self.pulling = Some(p);
                self.after(Tick::TitleDrag, 12);
            }
            return;
        };
        let w = tile.window;
        let mut divider = None;
        let hit = if p.probe.is_none() { Movable::hit_at(p.h, at) } else { None };
        let grip = if let Some(first) = p.probe {
            if !first.window.same_app(w) || client_drag(first.original, tile.original) != ClientDrag::Moving {
                return;
            }
            at
        } else if hit == Some(HTCAPTION) {
            at
        } else if p.caption || (!resize_hit(hit) && p.at != at && w.caption(p.at)) {
            p.at
        } else if !resize_hit(hit) && w.native_loop() == Some(true) {
            p.probe = Some(tile);
            self.pulling = Some(p);
            self.after(Tick::TitleDrag, 8);
            return;
        } else {
            let gap = (8. * m.scale).round();
            let work = wins::work_area(&m, self.st.cfg.bar.edge == Edge::Top, self.screen(display).map_or(0, |s| s.band_height()));
            let tiled = |t: Tile| {
                self.snap_sizes.get(t.window).is_some()
                    || work.is_some_and(|area| {
                        let inner = area.inset(gap, gap);
                        let r = t.visible();
                        let margins = [r.x - inner.x, r.y - inner.y, inner.right() - r.right(), inner.bottom() - r.bottom()];
                        margins.iter().all(|&d| d >= -2.) && margins.iter().any(|d| d.abs() <= 2.)
                    })
            };
            if !tiled(tile) {
                return;
            }
            let mut tiles = vec![tile];
            tiles.extend(
                self.lister
                    .list()
                    .into_iter()
                    .filter(|x| x.hwnd != w.h && !x.minimized && x.monitor == display)
                    .filter_map(|x| Tile::capture(x.hwnd, display, m.scale))
                    .filter(|t| tiled(*t) && t.window.native_loop() == Some(false)),
            );
            divider = Divider::find(&tiles, p.at, gap);
            if let Some(d) = &mut divider {
                d.enable_preview(&self.gfx.compositor);
            }
            if divider.is_none() {
                return;
            }
            p.at
        };
        if divider.is_none() && !self.st.cfg.bar.title_snap && !p.alt {
            if w.native_loop() == Some(true) {
                self.pulling = Some(Pull { caption: true, start: Instant::now(), ..p });
                self.after(Tick::TitleDrag, 16);
            }
            return;
        }
        if !down(p.button) {
            return;
        }
        if !w.handoff() && !(p.caption && w.native_loop() == Some(false)) {
            if p.start.elapsed() < Duration::from_millis(100) {
                self.pulling = Some(p);
                self.after(Tick::TitleDrag, 8);
            }
            return;
        }
        let mut drag = Drag::new(tile, grip, p.button, self.motion, Instant::now());
        if let Some(first) = p.probe {
            drag.tile = first;
        }
        drag.divider = divider;
        drag.alt = p.alt;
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
        if let Some(divider) = d.divider.take() {
            divider.rollback();
        }
        for plan in d.adaptive.take().into_iter().chain(d.departure.take()) {
            self.restore_preview(plan);
        }
    }

    fn restore_preview(&mut self, plan: Adaptive) {
        self.glides.retain(|g| g.window.h != plan.tiles[0].window.h);
        let now = Instant::now();
        for t in plan.plan.iter().flat_map(|p| &p.order).filter(|&&i| i != 0).map(|&i| plan.tiles[i]) {
            if let Some(from) = t.window.bounds() {
                if plan.restored.iter().any(|old| old.window.same_app(t.window)) {
                    self.glides.retain(|g| g.window.h != t.window.h);
                } else if from != t.original || self.glides.iter().any(|g| g.window.h == t.window.h) {
                    Glide::place(&mut self.glides, t.window, from, t.original, self.motion, now);
                }
            }
        }
        plan.finish(false);
        if !self.glides.is_empty() {
            self.after(Tick::Glide, 8);
        }
    }

    fn capture_layout(&self, tile: Tile, m: &util::Monitor, work: Rect) -> Adaptive {
        let mut a = Adaptive::begin(&self.lister.list(), m, Some(tile));
        let gap = (8. * m.scale).round();
        let slots = self.zones.get(&m.id).map_or(&[][..], Vec::as_slice);
        a.space = plan::vacancy::Space::new(&a.panes(), work.inset(gap, gap), gap, slots, tile.window.monitor() == m.id, a.maximized.is_some());
        a
    }

    fn commit_layout(&mut self, a: Adaptive) {
        if let Some(plan) = &a.plan {
            if !plan.order.is_empty() {
                let slots = if a.local { a.space.zones(plan, &a.panes(), self.zones.get(&a.monitor).map_or(&[], Vec::as_slice)) } else { plan.slots.clone() };
                if slots.len() < 2 && self.zones.remove(&a.monitor).is_some() {
                    self.take_keys();
                } else {
                    self.remember_slots(a.monitor, slots);
                }
                for &i in &plan.order {
                    let t = a.tiles[i];
                    self.snap_sizes.save(t.window, (t.original.w, t.original.h));
                }
            }
        }
        a.finish(true);
    }

    fn adapt_drag(&mut self, d: &mut Drag, m: &util::Monitor, work: Rect, at: (i32, i32)) -> bool {
        let origin = d.tile.window.monitor();
        if d.adaptive.as_ref().is_some_and(|a| a.monitor != m.id) {
            if let Some(a) = d.adaptive.take() {
                if a.monitor == origin {
                    d.departure = Some(a);
                } else {
                    self.restore_preview(a);
                }
            }
        }
        if d.adaptive.is_none() {
            if m.id == origin {
                d.adaptive = d.departure.take();
            } else {
                if d.departure.is_none() {
                    if let Some(start) = util::monitors().into_iter().find(|s| s.id == origin) {
                        let band = self.screen(origin).map_or(0, |s| s.band_height());
                        if let Some(area) = wins::work_area(&start, self.st.cfg.bar.edge == Edge::Top, band) {
                            d.departure = Some(self.capture_layout(d.tile, &start, area));
                        }
                    }
                }
                if let Some(a) = &mut d.departure {
                    let old = a.plan.take().map(|p| p.order).unwrap_or_default();
                    a.shelf = None;
                    a.local = true;
                    a.plan = Some(a.space.departure());
                    self.animate_layout(a, old);
                }
            }
        }
        let a = d.adaptive.get_or_insert_with(|| self.capture_layout(d.tile, m, work));
        let gap = (8. * m.scale).round();
        let point = ((at.0 as f32).clamp(work.x + gap, work.right() - gap - 1.), (at.1 as f32).clamp(work.y + gap, work.bottom() - gap - 1.));
        let scale = m.scale * self.st.cfg.general.size.factor();
        let previous = a.shelf.and_then(|s| s.choice);
        let shelf = a.shelf.get_or_insert(LayoutShelf { monitor: m.id, count: a.tiles.len() + a.pending.len(), portrait: m.h > m.w, expanded: false, choice: None });
        shelf.track(m.w as f32 / scale, (at.0 - m.x) as f32 / scale, (at.1 - m.y) as f32 / scale);
        if shelf.expanded && shelf.choice.is_none() && a.plan.is_some() && !a.waiting {
            shelf.choice = previous;
            return true;
        }
        let choice = shelf.choice;
        let was_waiting = std::mem::take(&mut a.waiting);
        let mut local = choice.is_none().then(|| a.local_plan(work, gap, at, d.released.is_some())).flatten();
        if local.is_none() && (!a.pending.is_empty() || !a.restored.is_empty()) {
            if !a.restore_for_drag(choice.is_some(), m.scale) {
                a.waiting = true;
                return true;
            }
            if choice.is_none() {
                local = a.local_plan(work, gap, at, d.released.is_some());
            }
        }
        if choice.is_none() && local.is_none() && layout_zone(work, point, gap, None).is_none() {
            local = Some(Plan::free());
        }
        let old = a.plan.as_ref().map(|p| p.order.clone()).unwrap_or_default();
        if let Some(next) = local {
            if a.local && a.plan.as_ref().is_some_and(|p| p.order == next.order && p.slots == next.slots) {
                return true;
            }
            a.plan = Some(next);
            a.local = true;
        } else {
            let kind = a.zone.unwrap_or(self.st.cfg.bar.tiling);
            let zone = choice.or_else(|| layout_zone(work, point, gap, a.zone).filter(|_| a.tiles.len() >= 3));
            let switch = was_waiting || zone.is_some_and(|k| k != kind) || choice != previous;
            if let Some(k) = zone {
                a.zone = Some(k);
            }
            if a.local || a.plan.is_none() || switch {
                a.plan = Plan::new(&a.tiles, work, gap, a.zone.unwrap_or(kind), choice.is_none().then_some(point));
            } else if let Some(p) = &mut a.plan {
                if choice.is_some() || !p.follow(point) {
                    return true;
                }
            }
            a.local = false;
        }
        if a.plan.is_none() {
            self.rollback_layout(d);
            return false;
        }
        self.animate_layout(a, old);
        d.pending = None;
        true
    }

    fn animate_layout(&mut self, a: &Adaptive, old: Vec<usize>) {
        let Some(p) = &a.plan else { return };
        if !p.moves_active() && old.contains(&0) {
            self.glides.retain(|g| g.window.h != a.tiles[0].window.h);
        }
        let now = Instant::now();
        let mut motion = self.motion;
        motion.reduced |= !self.st.cfg.bar.spring_snap;
        let undo = old.into_iter().filter(|&i| i != 0 && !p.order.contains(&i)).map(|i| (a.tiles[i], a.tiles[i].original));
        for (t, goal) in p.targets(&a.tiles).into_iter().chain(undo) {
            if let Some((w, from)) = t.window.current() {
                if !self.glides.iter().any(|g| g.window.same_app(w) && g.aims_at(goal)) && (from != goal || self.glides.iter().any(|g| g.window.same_app(w))) {
                    Glide::place(&mut self.glides, w, from, goal, motion, now);
                }
            }
        }
        if !self.glides.is_empty() {
            self.after(Tick::Glide, 8);
        }
    }

    fn layout_shelf(&mut self, shelf: Option<LayoutShelf>) {
        if self.shown.layouts != shelf {
            self.shown.layouts = shelf;
            self.dirty |= topic::VIEW;
        }
    }

    pub fn stop_drag(&mut self) {
        self.layout_shelf(None);
        self.cancel_layout();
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
            self.layout_shelf(None);
            self.rollback_layout(&mut d);
            return self.outline(None);
        };
        let held = down(d.button) && d.released.is_none();
        let at = if held { util::cursor() } else { d.released.get_or_insert_with(|| (util::cursor(), now)).0 };
        let cancel = down(VK_ESCAPE) || wins::foreground() != w.h || self.game;
        let native = w.native_loop() != Some(false);
        if cancel {
            self.layout_shelf(None);
            self.rollback_layout(&mut d);
            self.outline(None);
            if d.owned {
                w.step(current, d.tile.original);
            }
            return;
        }
        if !native && (held || d.alt || d.divider.is_some()) {
            d.owned = true;
        }
        if let Some(divider) = &mut d.divider {
            let mut motion = self.motion;
            motion.reduced |= !self.st.cfg.bar.spring_snap;
            if native && !held && d.released.is_some_and(|(_, t)| now.duration_since(t) > Duration::from_millis(300)) {
                return;
            }
            if native || divider.advance(at, now, motion, !held) {
                self.drag_window = Some(d);
                self.after(Tick::TitleDrag, 8);
            } else {
                if let Some(slots) = self.zones.get_mut(&d.screen) {
                    let changes = divider.changes(at);
                    for slot in slots.iter_mut() {
                        if let Some((_, new)) = changes.iter().find(|(old, _)| arrows::same(*old, *slot)) {
                            *slot = *new;
                        }
                    }
                }
                self.after(Tick::Windows, 40);
            }
            return;
        }
        let id = util::monitor_at(at.0, at.1);
        let near = self.screen(d.screen).and_then(|s| seam(&s.m, at));
        if id != d.screen && (near.is_none() || d.alt || down(VK_MENU)) {
            d.screen = id;
        }
        self.drag_display(d.screen);
        let s = self.screen(d.screen);
        let m = s.map(|s| s.m.clone()).or_else(|| util::monitors().into_iter().find(|m| m.id == d.screen));
        let work = m.as_ref().and_then(|m| wins::work_area(m, self.st.cfg.bar.edge == Edge::Top, s.map_or(0, |s| s.band_height())));
        let landing = m.as_ref().zip(work).filter(|_| !down(VK_SHIFT)).and_then(|(m, r)| d.tile.target(m, r, seam(m, at).unwrap_or(at)));
        let active = if d.owned && !native && (d.alt || down(VK_MENU)) && !down(VK_SHIFT) {
            d.alt = true;
            m.clone().zip(work)
        } else {
            None
        };
        if let Some((monitor, work)) = active {
            if self.adapt_drag(&mut d, &monitor, work, at) {
                self.layout_shelf(d.adaptive.as_ref().and_then(|a| a.shelf).filter(|_| held));
                self.outline(None);
                let free = d.adaptive.as_ref().is_some_and(|a| !a.waiting && a.plan.as_ref().is_some_and(|p| !p.moves_active()));
                if free && held {
                    d.move_frame(w, current, at, now);
                }
                if held || d.adaptive.as_ref().is_some_and(|a| a.waiting || a.plan.is_none()) {
                    self.drag_window = Some(d);
                    self.after(Tick::TitleDrag, 8);
                } else if let Some(a) = d.adaptive.take() {
                    if free {
                        self.snap_sizes.forget(w.h);
                        if Glide::place(&mut self.glides, w, current, d.free(at, work), self.motion, now) {
                            self.after(Tick::Glide, 8);
                        }
                    } else {
                        self.snap_sizes.save(w, d.restore);
                    }
                    if let Some(source) = d.departure.take() {
                        self.commit_layout(source);
                    }
                    self.commit_layout(a);
                    self.after(Tick::Windows, 120);
                }
                return;
            }
        }
        self.layout_shelf(None);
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
                        if let (Some(m), Some(work), Some(z)) = (m.as_ref(), work, landing.and_then(|l| l.zone)) {
                            self.remember_snap(m, work, z);
                        }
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
    fn custom_grips_can_move_but_resize_edges_stay_dividers() {
        use windows::Win32::UI::WindowsAndMessaging::{HTCLIENT, HTNOWHERE};
        for hit in [None, Some(HTCLIENT), Some(HTNOWHERE), Some(HTCAPTION)] {
            assert!(!resize_hit(hit));
        }
        assert!(resize_hit(Some(HTSIZE)));
        for edge in HTSIZEFIRST..=HTSIZELAST {
            assert!(resize_hit(Some(edge)));
        }
    }
    #[test]
    fn client_move_requires_translation_without_resize() {
        let r = rect(-980., 80., 770., 490.);
        assert_eq!(client_drag(r, r), ClientDrag::Waiting);
        assert_eq!(client_drag(r, rect(-978., 80., 770., 490.)), ClientDrag::Moving);
        assert_eq!(client_drag(r, rect(-980., 77., 770., 490.)), ClientDrag::Moving);
        assert_eq!(client_drag(r, rect(-980., 80., 780., 490.)), ClientDrag::Resizing);
        assert_eq!(client_drag(r, rect(-970., 80., 760., 490.)), ClientDrag::Resizing);
        assert_eq!(client_drag(r, rect(-980., 90., 770., 480.)), ClientDrag::Resizing);
    }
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
        pair.sort_by(|a, b| a.title.cmp(&b.title));
        let m = util::monitors().remove(0);
        let work = wins::work_area(&m, false, 70).unwrap();
        let layout = |windows: &[wins::Win], work| {
            let tiles: Vec<_> = windows.iter().map(|w| Tile::capture(w.hwnd, m.id, m.scale).unwrap()).collect();
            Plan::new(&tiles, work, (8. * m.scale).round(), Tiling::Desk, None).unwrap().targets(&tiles)
        };
        let batch = layout(&pair, work);
        assert_eq!(batch.len(), 2);
        let (tile, _) = batch[0];
        let at = (tile.original.cx() as i32, tile.original.y as i32 + (18. * m.scale) as i32);
        assert!(tile.window.caption(at));
        assert!(tile.window.caption((at.0, tile.original.y as i32 + 54)));
        assert!(!Tile::restore_maximized(tile.window.h, pid));
        assert!(!tile.window.caption((at.0, tile.original.cy() as i32)));
        let start = Instant::now();
        let mut drag = Drag::new(tile, at, VK_LBUTTON, Motion::default(), start);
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
        let tiles = [batch[0].0, batch[1].0];
        let point = |fraction: f32| if work.w >= work.h { (work.x + fraction * work.w, work.cy()) } else { (work.cx(), work.y + fraction * work.h) };
        let mut split = Plan::new(&tiles, work, (8. * m.scale).round(), Tiling::Rails, Some(point(0.02))).unwrap();
        for (fraction, side, larger) in [(0.02, 0, false), (0.45, 0, true), (0.55, 1, true), (0.98, 1, false)] {
            split.follow(point(fraction));
            assert_eq!(split.order[side], 0);
            let r = split.slots[side];
            let other = split.slots[1 - side];
            assert_eq!(r.w * r.h > other.w * other.h, larger);
            apply(&split.targets(&tiles));
        }
        apply(&batch);
        let before = layout(&pair, work);
        let participants = [before[0].0, before[1].0];
        let gap = (8. * m.scale).round();
        let full = work.inset(gap, gap);
        let mut source = Adaptive::begin(&pair, &m, Some(participants[1]));
        let panes = source.panes();
        source.space = plan::vacancy::Space::new(&panes, full, gap, &[], true, false);
        let fill = source.space.departure();
        assert_eq!(fill.order, [1]);
        assert_eq!(fill.slots, [full]);
        apply(&fill.targets(&source.tiles));
        apply(&batch);
        let vacant = plan::vacancy::Space::new(&panes, full, gap, &[], false, false);
        let incoming = vacant.target(&panes, gap, panes[0].0.center_point(), true).unwrap();
        assert_eq!(incoming.order, [0]);
        assert_eq!(incoming.slots, [panes[0].0]);
        assert_eq!(incoming.targets(&source.tiles)[0].1, source.tiles[0].original);
        println!("Source expansion and vacant tile placement verified");
        let a = Adaptive::begin(&pair, &m, Some(participants[0]));
        let target = a.tiles[1].visible();
        let local = a.local_plan(work, (8. * m.scale).round(), (target.cx() as i32, target.y as i32 + 12), true).unwrap();
        assert_eq!(local.order, [0, 1]);
        assert_eq!(local.slots[0].y, target.y);
        assert_eq!(local.slots[1].bottom(), target.bottom());
        apply(&local.targets(&a.tiles));
        apply(&batch);
        let seen = participants[0].visible();
        let edge = (seen.right() as i32, seen.cy() as i32);
        let mut divider = Divider::find(&participants, edge, (8. * m.scale).round()).unwrap();
        let started = Instant::now();
        let mut samples = Vec::new();
        assert!(!participants[1].window.live_resize());
        let mut launcher_widths = Vec::new();
        while divider.advance((edge.0 + 90, edge.1), Instant::now(), Motion::default(), started.elapsed() >= Duration::from_millis(240)) {
            if started.elapsed() < Duration::from_millis(240) {
                launcher_widths.push(participants[1].window.bounds().unwrap().w);
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            samples.push(participants[0].window.bounds().unwrap().w);
            std::thread::sleep(Duration::from_millis(9));
        }
        launcher_widths.dedup();
        println!("{} launcher widths before release", launcher_widths.len());
        assert!(launcher_widths.len() > 3);
        samples.dedup();
        assert!(samples.len() > 3);
        for (i, t) in participants.iter().enumerate() {
            let mut expected = t.original;
            if i == 0 {
                expected.w += 90.;
            } else {
                expected.x += 90.;
                expected.w -= 90.;
            }
            assert_eq!(t.window.bounds(), Some(expected));
        }
        println!("{} distinct shared divider positions", samples.len());
        divider.rollback();
        let deadline = Instant::now() + Duration::from_secs(2);
        while participants.iter().any(|t| t.window.bounds() != Some(t.original)) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        let small = participants[1].window.h;
        let large = participants[0].window.h;
        let mut menu = Adaptive::menu(&pair, &m, small, large, &[]);
        assert!(menu.ready(m.scale));
        assert_eq!(menu.tiles[0].window.h, small);
        let swapped = Plan::new(&menu.tiles, work, (8. * m.scale).round(), Tiling::Desk, None).unwrap().targets(&menu.tiles);
        assert_eq!(swapped[0].0.window.h, small);
        assert_eq!(swapped[0].1, participants[0].original);
        apply(&swapped);
        pair.reverse();
        for (tile, expected) in layout(&pair, work) {
            assert_eq!(tile.original, expected, "tile {tile:?} in {work:?}");
        }
        apply(&crate::spaces::fixture_recall(&pair, work, &batch));
        for (t, _) in &batch {
            assert_eq!(t.window.bounds(), Some(t.original));
        }
        let mut changed = work;
        changed.w -= 61.;
        assert_eq!(layout(&pair, changed).len(), 2);
        for scale in [1., 1.25, 1.5, 2.] {
            let simulated = util::Monitor { scale, x: -1350, w: 1350, y: -125, h: 2400, id: 9, primary: false, name: String::new() };
            let threshold = (scale * 32.).round() as i32;
            assert_eq!(seam(&simulated, (-1350 - threshold, 300)), Some((-1350, 300)));
            assert!(seam(&simulated, (-1351 - threshold, 300)).is_none());
        }
        for side in util::monitors().into_iter().filter(|s| !s.primary) {
            let area = wins::work_area(&side, false, 0).unwrap();
            let (x, y) = (side.x + side.w / 2, side.y + 1);
            assert_eq!(util::monitor_at(x, y), side.id);
            let first = batch[0].0;
            let second = batch[1].0;
            let landing = first.target(&side, area, (x, y)).unwrap();
            let travel = |targets: &[(Tile, Rect)]| {
                let mut active = Vec::new();
                for (t, goal) in targets {
                    let (w, from) = t.window.current().unwrap();
                    Glide::place(&mut active, w, from, *goal, Motion::default(), Instant::now());
                }
                let start = Instant::now();
                loop {
                    let now = Instant::now();
                    active.retain_mut(|g| g.advance(now, false));
                    if active.is_empty() && targets.iter().all(|(t, r)| t.window.current().is_some_and(|(_, a)| a == *r)) {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(2), "cross-display glide missed: {:?}", targets.iter().map(|(t, r)| (t.window.current(), r)).collect::<Vec<_>>());
                    std::thread::sleep(Duration::from_millis(8));
                }
            };
            let other = second.target(&side, area, (side.x + side.w - 1, side.y + side.h - 1)).unwrap();
            travel(&[(first, first.destination(landing.seen).unwrap()), (second, second.destination(other.seen).unwrap())]);
            assert_eq!(first.window.current().unwrap().0.monitor(), side.id);
            travel(&[(first, first.original)]);
            let local: Vec<_> = list(2).into_iter().filter(|w| w.pid == pid).collect();
            let a = Adaptive::begin(&local, &side, Some(first));
            assert_eq!(a.tiles.len(), 2);
            let plan = Plan::new(&a.tiles, area, (8. * side.scale).round(), Tiling::Desk, Some((area.cx(), area.y + 5.))).unwrap();
            assert_eq!(plan.slots.len(), 2);
            travel(&plan.targets(&a.tiles));
            let windows: Vec<_> = a.tiles.iter().map(|t| Tile::capture(t.window.h, side.id, side.scale).unwrap()).collect();
            let key = if side.h > side.w { VK_DOWN } else { VK_RIGHT };
            let goal = arrows::next(&plan.slots, windows[0].visible(), key, windows[0].minimum()).unwrap();
            travel(&[(windows[0], windows[0].destination(goal).unwrap()), (windows[1], windows[1].destination(windows[0].visible()).unwrap())]);
            println!("Native snap, Alt layout and directional swap passed at {},{} {}x{}", side.x, side.y, side.w, side.h);
            travel(&[(first, first.original), (second, second.original)]);
        }
        wins::close(batch[1].0.window.h);
        let one = layout(&list(1), work);
        assert_eq!(one.len(), 1);
        assert!(one[0].1.w > batch[0].1.w);
        apply(&one);
        assert!(frames > 4);
        println!("{frames} distinct native placement frames");
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
    }
}
