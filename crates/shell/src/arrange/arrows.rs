use super::*;
use smooth_core::layout::Zone;

pub(crate) type Zones = std::collections::HashMap<isize, Vec<Rect>>;

pub(super) fn same(a: Rect, b: Rect) -> bool {
    [(a.x - b.x), (a.y - b.y), (a.w - b.w), (a.h - b.h)].iter().all(|v| v.abs() <= 3.)
}

pub(super) fn next(slots: &[Rect], from: Rect, key: VIRTUAL_KEY, min: (f32, f32)) -> Option<Rect> {
    let vertical = matches!(key, VK_UP | VK_DOWN);
    let sign = if matches!(key, VK_LEFT | VK_UP) { -1. } else { 1. };
    let axes = |r: Rect| if vertical { (r.cy() * sign, r.cx(), r.w) } else { (r.cx() * sign, r.cy(), r.h) };
    let (x, y, width) = axes(from);
    let score = |r: Rect| {
        let (a, b, w) = axes(r);
        let cross = (b - y).abs();
        let outside = cross >= (w + width) / 2.;
        (outside, ((a - x).hypot(cross) * 10.) as i64)
    };
    slots.iter().copied().filter(|&r| r.w >= min.0 && r.h >= min.1 && axes(r).0 > x + 2. && (!slots.iter().any(|&s| same(s, from)) || !score(r).0) && !same(from, r)).min_by_key(|&r| score(r))
}

impl App {
    pub(super) fn remember_slots(&mut self, id: isize, slots: Vec<Rect>) {
        if slots.len() < 2 {
            return;
        }
        if self.zones.insert(id, slots).is_none() {
            self.take_keys();
        }
    }
    pub(super) fn remember_snap(&mut self, m: &util::Monitor, area: Rect, zone: Zone) {
        use Zone::*;
        let set: &[Zone] = match zone {
            Top | Bottom => &[Top, Bottom],
            Left | Right => &[Left, Right],
            Fill => return,
            _ => &[TopLeft, TopRight, BottomLeft, BottomRight],
        };
        self.remember_slots(m.id, set.iter().map(|z| z.bounds(area, (8. * m.scale).round())).collect());
    }
    pub fn snap_arrow(&mut self, key: VIRTUAL_KEY, h: isize) {
        if self.game || self.run.hands_off || self.run.trial || self.drag_window.is_some() || wins::foreground() != h {
            return;
        }
        let windows = self.lister.list();
        let Some(focus) = windows.iter().find(|w| w.hwnd == h && !w.minimized) else { return };
        let Some(m) = util::monitors().into_iter().find(|m| m.id == focus.monitor) else { return };
        let Some(slots) = self.zones.get(&m.id) else { return };
        let Some(tile) = Tile::capture(h, m.id, m.scale) else {
            if let Some(size) = Tile::maximized_size(h) {
                let Some(work) = wins::work_area(&m, false, 0) else { return };
                if let Some(r) = next(slots, work, key, (0., 0.)) {
                    if Tile::restore_maximized(h, focus.pid) {
                        self.arrow_restore = Some((h, focus.pid, m.id, r, size, Instant::now()));
                        self.after(Tick::SnapRestore, 8);
                    }
                }
            }
            return;
        };
        let from = tile.visible();
        let Some(slot) = next(slots, from, key, tile.minimum()) else { return };
        let swap = slots.iter().any(|&r| same(r, from));
        let neighbour = if swap {
            windows.iter().filter(|w| w.hwnd != h && w.monitor == m.id && !w.minimized).filter_map(|w| Tile::capture(w.hwnd, m.id, m.scale)).find(|t| same(t.visible(), slot))
        } else {
            None
        };
        if neighbour.is_some_and(|t| t.destination(from).is_none() || t.window.native_loop() != Some(false)) {
            return;
        }
        if self.place_arrow(tile, slot) {
            if let Some(other) = neighbour {
                self.place_arrow(other, from);
            }
        }
    }
    pub fn restored_arrow(&mut self) {
        let Some((h, pid, id, slot, size, start)) = self.arrow_restore else { return };
        self.arrow_restore = None;
        if wins::foreground() != h || self.drag_window.is_some() || self.game || start.elapsed() > Duration::from_millis(300) {
            return;
        }
        if !self.lister.list().iter().any(|w| w.hwnd == h && w.pid == pid && !w.minimized) {
            return;
        }
        let Some(m) = util::monitors().into_iter().find(|m| m.id == id) else { return };
        if let Some(t) = Tile::capture(h, id, m.scale) {
            self.snap_sizes.save(t.window, size);
            self.place_arrow(t, slot);
        } else {
            self.arrow_restore = Some((h, pid, id, slot, size, start));
            self.after(Tick::SnapRestore, 12);
        }
    }
    fn place_arrow(&mut self, t: Tile, slot: Rect) -> bool {
        let Some(goal) = t.destination(slot) else { return false };
        let mut motion = self.motion;
        motion.reduced |= !self.st.cfg.bar.spring_snap;
        if t.window.native_loop() != Some(false) || !Glide::place(&mut self.glides, t.window, t.original, goal, motion, Instant::now()) {
            return false;
        }
        self.snap_sizes.save(t.window, (t.original.w, t.original.h));
        self.after(Tick::Glide, 8);
        self.after(Tick::Windows, 120);
        true
    }
}

#[test]
fn arrows_follow_unequal_rails_and_negative_portrait_coordinates() {
    let a = rect(-1072., -315., 1064., 920.);
    let b = rect(-1072., 613., 530., 950.);
    let c = rect(-534., 613., 526., 950.);
    let slots = [a, b, c];
    assert_eq!(next(&slots, b, VK_UP, (0., 0.)), Some(a));
    assert_eq!(next(&slots, b, VK_RIGHT, (0., 0.)), Some(c));
    assert_eq!(next(&slots, c, VK_LEFT, (0., 0.)), Some(b));
    assert_eq!(next(&slots, a, VK_DOWN, (0., 0.)), Some(b));
    assert_eq!(next(&slots, c, VK_DOWN, (0., 0.)), None);
    assert_eq!(next(&slots, b, VK_RIGHT, (600., 0.)), None);
}
