use super::{Layout, Rect, Tile, Tiling};
pub(super) mod insert;
mod menu;
pub(super) mod vacancy;

pub(super) struct Plan {
    pub slots: Vec<Rect>,
    pub order: Vec<usize>,
    guide: Option<menu::Guide>,
}

fn nearest(r: Rect, (x, y): (f32, f32)) -> f32 {
    (x - x.clamp(r.x, r.right())).powi(2) + (y - y.clamp(r.y, r.bottom())).powi(2)
}

fn assign(bounds: &[(Rect, (f32, f32))], slots: &[Rect], point: Option<(f32, f32)>) -> Option<Vec<usize>> {
    fn fit(i: usize, options: &[Vec<usize>], order: &mut [usize], tried: &mut [bool], pinned: bool) -> bool {
        for occupied in [false, true] {
            for &s in &options[i] {
                let other = order[s];
                if tried[s] || (other != usize::MAX) != occupied || (pinned && other == 0) {
                    continue;
                }
                tried[s] = true;
                if !occupied || fit(other, options, order, tried, pinned) {
                    order[s] = i;
                    return true;
                }
            }
        }
        false
    }

    let options: Vec<_> = bounds
        .iter()
        .enumerate()
        .map(|(i, &(r, (w, h)))| {
            let mut choices: Vec<_> = (0..slots.len()).filter(|&j| slots[j].w >= w && slots[j].h >= h).collect();
            let score = |j: usize| {
                let s = slots[j];
                if let Some(p) = point.filter(|_| i == 0) {
                    nearest(s, p)
                } else {
                    (r.cx() - s.cx()).powi(2) + (r.cy() - s.cy()).powi(2)
                }
            };
            choices.sort_by(|&a, &b| score(a).total_cmp(&score(b)));
            choices
        })
        .collect();
    for pin in 0..if point.is_some() { options[0].len() } else { 1 } {
        let mut order = vec![usize::MAX; slots.len()];
        let mut used = 0;
        if point.is_some() {
            order[options[0][pin]] = 0;
            used = 1;
        }
        for i in usize::from(point.is_some())..options.len() {
            if fit(i, &options, &mut order, &mut vec![false; slots.len()], point.is_some()) {
                used += 1;
            }
            if used == slots.len() {
                break;
            }
        }
        if used == slots.len() {
            return Some(order);
        }
    }
    None
}

fn drag_slots(kind: Tiling, work: Rect, gap: f32, n: usize) -> Vec<Rect> {
    if n <= 6 || kind == Tiling::Rows {
        return kind.slots(work, gap, n);
    }
    let tall = work.h > work.w;
    let (w, h) = if tall { (work.h, work.w) } else { (work.w, work.h) };
    let cols = (n as f32).sqrt().ceil() as usize;
    let lead = if kind == Tiling::Desk { 0 } else { cols / 2 };
    let mut slots = Vec::with_capacity(n);
    let edge = |i: usize| ((w - gap) * (i as f32 + if i > lead { 0.45 } else { 0. }) / (cols as f32 + 0.45)).round();
    for i in 0..cols {
        let rows = n / cols + usize::from((i + cols - lead - 1) % cols < n % cols);
        let top = |j: usize| ((h - gap) * j as f32 / rows as f32).round();
        for j in 0..rows {
            let r = smooth_core::rect(gap + edge(i), gap + top(j), edge(i + 1) - edge(i) - gap, top(j + 1) - top(j) - gap);
            let s = if tall { smooth_core::rect(r.y, r.x, r.h, r.w) } else { r };
            slots.push(s.offset(work.x, work.y));
        }
    }
    slots
}

impl Plan {
    pub fn single(slot: Rect) -> Self {
        Self { slots: vec![slot], order: vec![0], guide: None }
    }

    pub fn moves_active(&self) -> bool {
        self.order.contains(&0)
    }

    pub fn free() -> Self {
        Self { slots: Vec::new(), order: Vec::new(), guide: None }
    }

    pub fn preserving(&self, previous: &[Rect]) -> Vec<Rect> {
        let mut slots = self.slots.clone();
        slots.extend(previous.iter().copied().filter(|r| self.slots.iter().all(|p| p.right() <= r.x || r.right() <= p.x || p.bottom() <= r.y || r.bottom() <= p.y)));
        slots
    }

    pub fn new(tiles: &[Tile], work: Rect, gap: f32, kind: Tiling, point: Option<(f32, f32)>) -> Option<Self> {
        let bounds: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        let max = ((work.w / 240.).floor() * (work.h / 160.).floor()) as usize;
        for n in (1..=tiles.len().min(max)).rev() {
            if let Some(p) = point.filter(|_| n == 2) {
                if let Some(plan) = menu::Guide::begin(&bounds, Tiling::Rows.slots(work, gap, 2), work, gap, p) {
                    return Some(plan);
                }
            }
            let first = if point.is_some() { drag_slots(kind, work, gap, n) } else { kind.slots(work, gap, n) };
            let layouts = std::iter::once(first)
                .chain((point.is_some() && n > 6 && kind != Tiling::Rows).then(|| Tiling::Rows.slots(work, gap, n)))
                .chain(Tiling::ALL.iter().filter(|&&k| k != kind && n <= 6).map(|k| k.slots(work, gap, n)))
                .chain(Layout::ALL.into_iter().filter(|_| n <= 9).map(|k| k.slots(work, gap, n)));
            let mut fallback = None;
            for slots in layouts {
                if point.is_none() {
                    if let Some(plan) = menu::focused(&bounds, &slots, work, gap) {
                        return Some(plan);
                    }
                    if fallback.is_some() {
                        continue;
                    }
                }
                if let Some(p) = point {
                    if let Some(plan) = menu::Guide::begin(&bounds, slots, work, gap, p) {
                        return Some(plan);
                    }
                } else if let Some(order) = assign(&bounds, &slots, None) {
                    fallback = Some(Self { slots, order, guide: None });
                }
            }
            if fallback.is_some() {
                return fallback;
            }
        }
        None
    }

    pub fn targets(&self, tiles: &[Tile]) -> Vec<(Tile, Rect)> {
        self.order.iter().zip(&self.slots).filter_map(|(&i, &s)| Some((tiles[i], tiles[i].destination(s)?))).collect()
    }

    pub fn follow(&mut self, point: (f32, f32)) -> bool {
        self.guide.as_mut().is_some_and(|g| g.follow(&mut self.order, &mut self.slots, point))
    }
}

#[test]
fn edge_distance_resizes_either_side_without_changing_the_guide() {
    use smooth_core::rect;
    for work in [rect(0., 0., 3440., 1360.), rect(-1080., -340., 1080., 1920.)] {
        let tall = work.h > work.w;
        let point = |t: f32| if tall { (work.cx(), work.y + work.h * t) } else { (work.x + work.w * t, work.cy()) };
        let mut plan = menu::Guide::begin(&[(work, (300., 300.)); 2], Tiling::Rows.slots(work, 10., 2), work, 10., point(0.01)).unwrap();
        for (t, idx, part) in [(0.01, 0, 0.333), (0.25, 0, 0.5), (0.49, 0, 0.666), (0.51, 1, 0.666), (0.75, 1, 0.5), (0.99, 1, 0.333), (0.92, 1, 0.38)] {
            plan.follow(point(t));
            let s = plan.slots[idx];
            assert_eq!(plan.order[idx], 0);
            let share = if tall { s.h / (work.h - 30.) } else { s.w / (work.w - 30.) };
            assert!((share - part).abs() < 0.012);
            assert!(!plan.follow(point(t)));
        }
    }
}

#[test]
fn hot_zones_and_panes_preserve_gaps_and_minima() {
    use smooth_core::rect;
    for work in [rect(0., 0., 3440., 1360.), rect(-1080., -340., 1080., 1920.)] {
        for (i, &kind) in Tiling::ALL.iter().enumerate() {
            let x = work.x + (i as f32 + 0.5) * work.w / 3.;
            assert_eq!(super::layout_zone(work, (x, work.y + 11.), 10., None), Some(kind));
            assert_eq!(super::layout_zone(work, (x, work.bottom() - 11.), 10., None), Some(kind));
            let y = work.y + (i as f32 + 0.5) * work.h / 3.;
            assert_eq!(super::layout_zone(work, (work.x + 11., y), 10., None), Some(kind));
            assert_eq!(super::layout_zone(work, (work.right() - 11., y), 10., None), Some(kind));
            assert_eq!(super::layout_zone(work, (x, work.cy()), 10., Some(kind)), None);
            for n in 3..=12 {
                let slots = drag_slots(kind, work, 10., n);
                let mut plan = menu::Guide::begin(&vec![(work, (180., 135.)); n], slots, work, 10., (x, work.cy())).unwrap();
                for j in 0..=30 {
                    plan.follow((work.x + work.w * j as f32 / 30., work.y + work.h * ((j * 11) % 31) as f32 / 30.));
                    assert_eq!(plan.slots.len(), n);
                    let mut covered = 0.;
                    for (i, s) in plan.slots.iter().enumerate() {
                        assert!(s.w >= 180. && s.h >= 135.);
                        assert!(s.x >= work.x + 10. && s.right() <= work.right() - 10. && s.y >= work.y + 10. && s.bottom() <= work.bottom() - 10.);
                        assert!(plan.slots[..i].iter().all(|r| r.right() + 10. <= s.x || s.right() + 10. <= r.x || r.bottom() + 10. <= s.y || s.bottom() + 10. <= r.y));
                        covered += (s.w + 10.) * (s.h + 10.);
                    }
                    assert_eq!(covered, (work.w - 10.) * (work.h - 10.));
                }
            }
        }
    }
}

#[test]
fn rounded_zone_boundaries_use_the_nearest_edge_and_hold_through_small_jitter() {
    let work = smooth_core::rect(0., 0., 3000., 1200.);
    let pick = |x, y, last| super::layout_zone(work, (x, y), 8., last);
    assert_eq!(pick(2980., 8., None), Some(Tiling::Rows));
    assert_eq!(pick(2992., 20., None), Some(Tiling::Desk));
    assert_eq!(pick(1001., 8., Some(Tiling::Desk)), Some(Tiling::Desk));
    assert_eq!(pick(1040., 8., Some(Tiling::Desk)), Some(Tiling::Rails));
    assert_eq!(pick(1250., 61., None), None);
    let mut plan = menu::Guide::begin(&[(work, (1380., 600.)), (work, (1170., 400.))], Tiling::Rows.slots(work, 8., 2), work, 8., (10., 600.)).unwrap();
    assert_eq!(plan.slots[0].w, 1380.);
    plan.follow((1600., 600.));
    assert_eq!(plan.order, [1, 0]);
    assert_eq!(plan.slots[0].w, 1170.);
}

#[test]
fn pointer_pins_every_slot_and_respects_minimums() {
    use smooth_core::rect;
    for work in [rect(0., 0., 3440., 1360.), rect(-1080., -320., 1080., 1920.)] {
        for k in Tiling::ALL {
            for n in 2..=12 {
                let slots = k.slots(work, 10., n);
                for (s, r) in slots.iter().enumerate() {
                    let mut order = assign(&vec![(work, (1., 1.)); n], &slots, Some((r.cx(), r.cy()))).unwrap();
                    assert_eq!(order[s], 0);
                    order.sort_unstable();
                    assert_eq!(order, (0..n).collect::<Vec<_>>());
                }
            }
        }
    }
    let work = rect(0., 0., 1600., 900.);
    let slots = Tiling::Desk.slots(work, 8., 3);
    let small = (work, (320., 220.));
    let big = (work, (800., 800.));
    assert_eq!(assign(&[small, big, small], &slots, Some((50., 50.))).unwrap()[0], 1);
    assert!(assign(&[small, big, big], &slots, None).is_none());
}
