use super::{Animated, Instant, Motion, Rect, Tile};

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

pub(super) struct Divider {
    tiles: Vec<(Tile, bool, Option<Rect>)>,
    vertical: bool,
    origin: f32,
    low: f32,
    high: f32,
    spring: Animated,
}

impl Divider {
    pub fn find(tiles: &[Tile], at: (i32, i32), gap: f32) -> Option<Self> {
        let frames: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        for (vertical, origin) in [(true, at.0 as f32), (false, at.1 as f32)] {
            if let Some(Joint { edges, low, high }) = joint(&frames, vertical, origin, gap) {
                let tiles = edges.into_iter().map(|e| (tiles[e.index], e.leading, None)).collect();
                return Some(Self { tiles, vertical, origin, low, high, spring: Animated::new(0.) });
            }
        }
        None
    }

    pub fn rollback(&self) {
        for (tile, _, _) in &self.tiles {
            if let Some(r) = tile.window.bounds() {
                tile.window.step(r, tile.original);
            }
        }
    }

    pub fn advance(&mut self, at: (i32, i32), now: Instant, motion: Motion, released: bool) -> bool {
        let pos = if self.vertical { at.0 } else { at.1 };
        let to = (pos as f32 - self.origin).clamp(self.low, self.high);
        if to != self.spring.target() {
            self.spring.go(now, to, motion.follow());
        }
        let done = released && self.spring.settled(now);
        let delta = if done { to } else { self.spring.value(now).round().clamp(self.low, self.high) };
        for (t, leading, pending) in &mut self.tiles {
            if !done && !t.window.live_resize() {
                continue;
            }
            let Some(current) = t.window.bounds() else { continue };
            if !done && *pending == Some(current) {
                continue;
            }
            let next = resize(t.original, self.vertical, *leading, delta);
            *pending = (current != next && t.window.step(current, next)).then_some(current);
        }
        !done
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
