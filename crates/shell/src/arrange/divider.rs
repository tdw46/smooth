use super::preview::{self, Preview};
use super::{Animated, Instant, Motion, Rect, Tile};
use std::time::Duration;
use windows::UI::Composition::Compositor;

#[derive(Clone, Copy)]
struct Edge {
    index: usize,
    leading: bool,
}

struct Joint {
    edges: Vec<Edge>,
    low: f32,
    high: f32,
}

fn interval(r: Rect, vertical: bool) -> (f32, f32) {
    if vertical {
        (r.x, r.right())
    } else {
        (r.y, r.bottom())
    }
}

fn joint(frames: &[(Rect, (f32, f32))], seed: usize, vertical: bool, pos: f32, gap: f32, cross: Option<f32>) -> Option<Joint> {
    let (a, b) = interval(frames.get(seed)?.0, vertical);
    let leading = (pos - a).abs() < (pos - b).abs();
    if (pos - a).abs().min((pos - b).abs()) > 2. * gap + 2. {
        return None;
    }
    let cut = if leading { a - gap } else { b };
    let mut edges = vec![Edge { index: seed, leading }];
    let mut i = 0;
    while i < edges.len() {
        let e = edges[i];
        let (lo, hi) = interval(frames[e.index].0, !vertical);
        for (j, &(r, _)) in frames.iter().enumerate() {
            if edges.iter().any(|entry| entry.index == j) {
                continue;
            }
            let (l, h) = interval(r, !vertical);
            let (x, y) = interval(r, vertical);
            let other = if e.leading { y } else { x - gap };
            let start = lo.max(l);
            let end = hi.min(h);
            let meets = cross.is_some_and(|p| (start - end - gap).abs() <= 2. && (p - (start + end) * 0.5).abs() <= 2. * gap + 2.);
            if (other - cut).abs() <= 2. && (start < end || meets) {
                edges.push(Edge { index: j, leading: !e.leading });
            }
        }
        i += 1;
    }
    if edges.len() < 2 {
        return None;
    }
    let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
    for e in &edges {
        let (r, (w, h)) = frames[e.index];
        let slack = if vertical { r.w - w } else { r.h - h };
        if e.leading {
            high = high.min(slack);
        } else {
            low = low.max(-slack);
        }
    }
    (low <= 0. && high >= 0.).then_some(Joint { edges, low, high })
}

fn resize(mut r: Rect, vertical: bool, leading: bool, delta: f32) -> Rect {
    let shift = if leading { delta } else { 0. };
    if vertical {
        r.x += shift;
        r.w += delta - 2. * shift;
    } else {
        r.y += shift;
        r.h += delta - 2. * shift;
    }
    r
}

fn rails(frames: &[(Rect, (f32, f32))], at: [f32; 2], gap: f32) -> [Option<Joint>; 2] {
    let mut axes = std::array::from_fn(|i| joint(frames, 0, i == 0, at[i], gap, None));
    for i in 0..2 {
        if axes[i].is_some() {
            continue;
        }
        if let Some(other) = &axes[1 - i] {
            axes[i] = other.edges.iter().skip(1).find_map(|edge| {
                let (lo, hi) = interval(frames[edge.index].0, i != 0);
                let reach = 2. * gap + 2.;
                if at[1 - i] < lo - reach || at[1 - i] > hi + reach {
                    return None;
                }
                joint(frames, edge.index, i == 0, at[i], gap, None)
            });
        }
    }
    if axes.iter().all(Option::is_some) {
        for (i, axis) in axes.iter_mut().enumerate() {
            let seed = axis.as_ref().unwrap().edges[0].index;
            *axis = joint(frames, seed, i == 0, at[i], gap, Some(at[1 - i]));
        }
    }
    axes
}

fn resized(mut r: Rect, sides: [Option<bool>; 2], delta: [f32; 2]) -> Rect {
    for i in 0..2 {
        if let Some(leading) = sides[i] {
            r = resize(r, i == 0, leading, delta[i]);
        }
    }
    r
}

struct Axis {
    origin: f32,
    low: f32,
    high: f32,
    spring: Animated,
}

struct Member {
    tile: Tile,
    sides: [Option<bool>; 2],
    pending: Option<(Rect, Instant)>,
}

fn delayed(pending: Option<(Rect, Instant)>, current: Rect, now: Instant) -> bool {
    pending.is_some_and(|(before, sent)| current == before && now.saturating_duration_since(sent) >= Duration::from_millis(40))
}

pub(super) struct Divider {
    tiles: Vec<Member>,
    axes: [Option<Axis>; 2],
    gap: f32,
    compositor: Option<Compositor>,
    preview: Option<Preview>,
    frames: Vec<(isize, Rect)>,
    last: Option<[f32; 2]>,
    slow: bool,
    submitted: Option<Instant>,
    ready: Option<Instant>,
}

impl Divider {
    pub fn find(tiles: &[Tile], at: (i32, i32), gap: f32) -> Option<Self> {
        let frames: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        let origin = [at.0 as f32, at.1 as f32];
        let mut sides = vec![[None; 2]; tiles.len()];
        let mut axes = [None, None];
        for (i, joint) in rails(&frames, origin, gap).into_iter().enumerate() {
            let Some(Joint { edges, low, high }) = joint else { continue };
            for e in edges {
                sides[e.index][i] = Some(e.leading);
            }
            axes[i] = Some(Axis { origin: origin[i], low, high, spring: Animated::new(0.) });
        }
        if axes.iter().all(Option::is_none) {
            return None;
        }
        let tiles = tiles.iter().copied().zip(sides).filter(|(_, sides)| sides != &[None; 2]).map(|(tile, sides)| Member { tile, sides, pending: None }).collect();
        Some(Self { tiles, axes, gap, compositor: None, preview: None, frames: Vec::new(), last: None, slow: false, submitted: None, ready: None })
    }

    pub fn enable_preview(&mut self, c: &Compositor) {
        self.compositor = Some(c.clone());
        self.slow = self.tiles.iter().any(|m| preview::known(m.tile.window));
    }

    pub fn rollback(&self) {
        for m in &self.tiles {
            let tile = m.tile;
            if let Some(r) = tile.window.bounds() {
                if r != tile.original || m.pending.is_some() || self.submitted.is_some() {
                    tile.window.step(r, tile.original);
                }
            }
        }
    }

    fn frames_at(&mut self, delta: [f32; 2]) {
        self.frames.clear();
        self.frames.extend(self.tiles.iter().map(|m| (m.tile.window.h, resized(m.tile.visible(), m.sides, delta))));
    }

    pub fn changes(&self, at: (i32, i32)) -> Vec<(Rect, Rect)> {
        let pos = [at.0 as f32, at.1 as f32];
        let delta = std::array::from_fn(|i| self.axes[i].as_ref().map_or(0., |a| (pos[i] - a.origin).clamp(a.low, a.high)));
        self.tiles
            .iter()
            .map(|m| {
                let r = m.tile.visible();
                (r, resized(r, m.sides, delta))
            })
            .collect()
    }
    pub fn advance(&mut self, at: (i32, i32), now: Instant, motion: Motion, released: bool) -> bool {
        let pos = [at.0 as f32, at.1 as f32];
        let to: [f32; 2] = std::array::from_fn(|i| self.axes[i].as_ref().map_or(0., |a| (pos[i] - a.origin).clamp(a.low, a.high)));
        if self.slow && !released && to != [0.; 2] {
            if let Some(c) = self.compositor.take() {
                self.frames_at([0.; 2]);
                self.preview = Preview::new(&c, &self.frames, self.gap);
            }
        }
        let mut delta = to;
        let mut done = released;
        for (i, axis) in self.axes.iter_mut().enumerate() {
            let Some(a) = axis else { continue };
            if to[i] != a.spring.target() {
                let follow = motion.follow().map(|s| if self.preview.is_some() { smooth_motion::Spring::new(s.omega * 0.90, 0.96) } else { s });
                a.spring.go(now, to[i], follow);
            }
            if !released || !a.spring.settled(now) {
                done = false;
                delta[i] = a.spring.value(now).round().clamp(a.low, a.high);
            }
        }
        if self.preview.is_some() && self.last != Some(delta) && self.submitted.is_none() {
            self.frames_at(delta);
            if self.preview.as_mut().is_some_and(|p| p.paint(&mut self.frames)) {
                self.last = Some(delta);
            } else {
                self.preview = None;
            }
        }
        if self.preview.is_some() {
            let commit = released && delta == to && self.submitted.is_none();
            let mut ready = true;
            for m in &self.tiles {
                let w = m.tile.window;
                let Some(current) = w.bounds() else {
                    self.rollback();
                    return false;
                };
                let next = resized(m.tile.original, m.sides, to);
                ready &= current == next;
                if commit && (current != next || m.pending.is_some()) && !w.step(current, next) {
                    self.rollback();
                    return false;
                }
            }
            if commit {
                self.submitted = Some(now);
            }
            if let Some(sent) = self.submitted {
                if ready {
                    if now.duration_since(*self.ready.get_or_insert(now)) >= Duration::from_millis(34) {
                        return false;
                    }
                } else {
                    self.ready = None;
                }
                return now.duration_since(sent) < Duration::from_millis(350);
            }
            return true;
        }
        for m in &mut self.tiles {
            let t = m.tile;
            let Some(current) = t.window.bounds() else { continue };
            if !done && m.pending.is_some_and(|(r, _)| r == current) {
                if self.compositor.is_some() && delayed(m.pending, current, now) {
                    preview::remember(t.window, now);
                    self.slow = true;
                }
                continue;
            }
            let next = resized(t.original, m.sides, delta);
            m.pending = ((current != next || (done && m.pending.is_some())) && t.window.step(current, next)).then_some((current, now));
        }
        !done
    }
}

#[test]
fn detect_stalled_resize_only_while_waiting_for_geometry() {
    let r = smooth_core::rect(0., 0., 400., 300.);
    let now = Instant::now();
    let pending = Some((r, now));
    let later = now + Duration::from_millis(45);
    assert!(!delayed(None, r, later));
    assert!(!delayed(pending, r, now + Duration::from_millis(16)));
    assert!(!delayed(pending, resize(r, true, false, 1.), later));
    assert!(delayed(pending, r, later));
}

#[test]
fn intersecting_rails_move_together_from_every_corner() {
    use smooth_core::rect;
    let bounds = [rect(-808., -208., 400., 300.), rect(-400., -208., 400., 300.), rect(-808., 100., 400., 300.), rect(-400., 100., 400., 300.)];
    let want = [rect(-808., -208., 435., 278.), rect(-365., -208., 365., 278.), rect(-808., 78., 435., 322.), rect(-365., 78., 365., 322.)];
    for seed in 0..4 {
        let mut frames = bounds.map(|r| (r, (365., 278.)));
        frames.rotate_left(seed);
        let joints = rails(&frames, [-404., 96.], 8.);
        let mut sides = [[None; 2]; 4];
        let mut delta = [0.; 2];
        for (i, joint) in joints.into_iter().enumerate() {
            let j = joint.unwrap();
            assert_eq!(j.edges.len(), 4);
            delta[i] = [130_f32, -70.][i].clamp(j.low, j.high);
            for e in j.edges {
                sides[e.index][i] = Some(e.leading);
            }
        }
        for (i, (r, _)) in frames.iter().enumerate() {
            assert_eq!(resized(*r, sides[i], delta), want[(seed + i) % 4]);
        }
    }
    let frames = bounds.map(|r| (r, (240., 160.)));
    let [v, h] = rails(&frames, [-408., -50.], 8.);
    assert!(h.is_none());
    assert_eq!(v.unwrap().edges.len(), 2);
    assert!(rails(&[frames[0], frames[3]], [-404., 96.], 8.).iter().all(Option::is_none));
}

#[test]
fn a_t_junction_works_from_the_unsplit_side_and_leaves_the_next_rail_alone() {
    use smooth_core::rect;
    for portrait in [false, true] {
        let frames = [rect(0., 0., 600., 900.), rect(608., 0., 500., 300.), rect(608., 308., 500., 300.), rect(608., 616., 500., 284.)]
            .map(|r| (if portrait { rect(r.y, r.x, r.h, r.w) } else { r }, (180., 180.)));
        let mut found = rails(&frames, if portrait { [304., 600.] } else { [600., 304.] }, 8.);
        if portrait {
            found.reverse();
        }
        let [main, branch] = found;
        assert_eq!(main.unwrap().edges.len(), 4);
        let branch = branch.unwrap();
        assert_eq!(branch.edges.len(), 2);
        assert!(branch.edges.iter().all(|edge| matches!(edge.index, 1 | 2)));
    }
}

#[test]
fn shared_seams_cross_t_junctions_and_limit_the_entire_group() {
    use smooth_core::{config::Tiling, rect};
    for vertical in [true, false] {
        let work = if vertical { rect(0., 0., 1920., 1080.) } else { rect(-1080., -320., 1080., 1920.) };
        let mut frames: Vec<_> = Tiling::Desk.slots(work, 8., 5).into_iter().map(|r| (r, (240., 160.))).collect();
        let (_, cut) = interval(frames[0].0, vertical);
        let r = frames[3].0;
        frames[3].1 = (r.w - 17., r.h - 17.);
        let j = joint(&frames, 0, vertical, cut, 8., None).unwrap();
        assert_eq!(j.edges.len(), 4);
        assert_eq!(j.high, 17.);
        for e in j.edges {
            assert_ne!(e.index, 4);
            let (x, y) = interval(resize(frames[e.index].0, vertical, e.leading, j.high), vertical);
            assert_eq!(if e.leading { x - 8. } else { y }, cut + 17.);
        }
        assert!(joint(&frames, 0, vertical, interval(frames[0].0, vertical).0, 8., None).is_none());
        let (_, lower) = interval(frames[0].0, !vertical);
        assert_eq!(joint(&frames, 0, !vertical, lower, 8., None).unwrap().edges.len(), 2);
    }
}
