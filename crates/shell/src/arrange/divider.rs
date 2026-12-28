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

fn joint(frames: &[(Rect, (f32, f32))], vertical: bool, pos: f32, gap: f32) -> Option<Joint> {
    let (a, b) = interval(frames[0].0, vertical);
    let leading = (pos - a).abs() < (pos - b).abs();
    if (pos - a).abs().min((pos - b).abs()) > 2. * gap + 2. {
        return None;
    }
    let cut = if leading { a - gap } else { b };
    let mut edges = vec![Edge { index: 0, leading }];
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
            if (other - cut).abs() <= 2. && lo.max(l) < hi.min(h) {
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

struct Member {
    tile: Tile,
    leading: bool,
    pending: Option<(Rect, Instant)>,
}

fn delayed(pending: Option<(Rect, Instant)>, current: Rect, now: Instant) -> bool {
    pending.is_some_and(|(before, sent)| current == before && now.saturating_duration_since(sent) >= Duration::from_millis(40))
}

pub(super) struct Divider {
    tiles: Vec<Member>,
    vertical: bool,
    origin: f32,
    low: f32,
    high: f32,
    spring: Animated,
    gap: f32,
    compositor: Option<Compositor>,
    preview: Option<Preview>,
    frames: Vec<(isize, Rect)>,
    last: Option<f32>,
    slow: bool,
    submitted: Option<Instant>,
    ready: Option<Instant>,
}

impl Divider {
    pub fn find(tiles: &[Tile], at: (i32, i32), gap: f32) -> Option<Self> {
        let frames: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        for (vertical, origin) in [(true, at.0 as f32), (false, at.1 as f32)] {
            if let Some(Joint { edges, low, high }) = joint(&frames, vertical, origin, gap) {
                let tiles = edges.into_iter().map(|e| Member { tile: tiles[e.index], leading: e.leading, pending: None }).collect();
                return Some(Self {
                    tiles,
                    vertical,
                    origin,
                    low,
                    high,
                    spring: Animated::new(0.),
                    gap,
                    compositor: None,
                    preview: None,
                    frames: Vec::new(),
                    last: None,
                    slow: false,
                    submitted: None,
                    ready: None,
                });
            }
        }
        None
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

    fn frames_at(&mut self, delta: f32) {
        self.frames.clear();
        self.frames.extend(self.tiles.iter().map(|m| (m.tile.window.h, resize(m.tile.visible(), self.vertical, m.leading, delta))));
    }

    pub fn advance(&mut self, at: (i32, i32), now: Instant, motion: Motion, released: bool) -> bool {
        let pos = if self.vertical { at.0 } else { at.1 };
        let to = (pos as f32 - self.origin).clamp(self.low, self.high);
        if self.slow && !released && to != 0. {
            if let Some(c) = self.compositor.take() {
                self.frames_at(0.);
                self.preview = Preview::new(&c, &self.frames, self.gap);
            }
        }
        if to != self.spring.target() {
            let follow = motion.follow().map(|s| if self.preview.is_some() { smooth_motion::Spring::new(s.omega * 0.90, 0.96) } else { s });
            self.spring.go(now, to, follow);
        }
        let done = released && self.spring.settled(now);
        let delta = if done { to } else { self.spring.value(now).round().clamp(self.low, self.high) };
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
                let next = resize(m.tile.original, self.vertical, m.leading, to);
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
            let next = resize(t.original, self.vertical, m.leading, delta);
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
fn shared_seams_cross_t_junctions_and_limit_the_entire_group() {
    use smooth_core::{config::Tiling, rect};
    for vertical in [true, false] {
        let work = if vertical { rect(0., 0., 1920., 1080.) } else { rect(-1080., -320., 1080., 1920.) };
        let mut frames: Vec<_> = Tiling::Desk.slots(work, 8., 5).into_iter().map(|r| (r, (240., 160.))).collect();
        let (_, cut) = interval(frames[0].0, vertical);
        let r = frames[3].0;
        frames[3].1 = (r.w - 17., r.h - 17.);
        let j = joint(&frames, vertical, cut, 8.).unwrap();
        assert_eq!(j.edges.len(), 4);
        assert_eq!(j.high, 17.);
        for e in j.edges {
            assert_ne!(e.index, 4);
            let (x, y) = interval(resize(frames[e.index].0, vertical, e.leading, j.high), vertical);
            assert_eq!(if e.leading { x - 8. } else { y }, cut + 17.);
        }
        assert!(joint(&frames, vertical, interval(frames[0].0, vertical).0, 8.).is_none());
        let (_, lower) = interval(frames[0].0, !vertical);
        assert_eq!(joint(&frames, !vertical, lower, 8.).unwrap().edges.len(), 2);
    }
}
