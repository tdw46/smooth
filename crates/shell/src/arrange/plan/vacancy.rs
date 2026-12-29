use super::insert::{self, orient, Pane};
use super::{Plan, Rect};
use smooth_core::rect;

#[derive(Default)]
pub struct Space {
    gap: f32,
    home: Option<Rect>,
    growth: Vec<(usize, Rect)>,
    holes: Vec<Rect>,
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 2.
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

fn neighbors(a: Rect, b: Rect, gap: f32) -> bool {
    [true, false].into_iter().any(|v| {
        let (s, t) = (orient(a, v), orient(b, v));
        (near(s.right() + gap, t.x) || near(t.right() + gap, s.x)) && s.y < t.bottom() && s.bottom() > t.y
    })
}

fn stretch(panes: &[Pane], home: Rect, gap: f32, vertical: bool, before: bool) -> Option<Vec<(usize, Rect)>> {
    let slot = orient(home, vertical);
    let mut strip = Vec::new();
    for (i, &(r, _)) in panes.iter().enumerate().skip(1) {
        let r = orient(r, vertical);
        let touches = if before { near(r.right() + gap, slot.x) } else { near(slot.right() + gap, r.x) };
        if !touches || r.y < slot.y - 2. || r.bottom() > slot.bottom() + 2. || strip.iter().any(|&(_, s)| overlaps(s, r)) {
            continue;
        }
        strip.push((i, r));
    }
    strip.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    if !near(strip.first()?.1.y, slot.y) || !near(strip.last()?.1.bottom(), slot.bottom()) || strip.windows(2).any(|p| !near(p[0].1.bottom() + gap, p[1].1.y)) {
        return None;
    }
    for (_, r) in &mut strip {
        let (left, right) = if before { (r.x, slot.right()) } else { (slot.x, r.right()) };
        *r = orient(rect(left, r.y, right - left, r.h), vertical);
    }
    Some(strip)
}

fn openings(area: Rect, panes: &[Pane], gap: f32, vertical: bool, holes: &mut Vec<Rect>) {
    let area = orient(area, vertical);
    for &(pane, _) in panes {
        let r = orient(pane, vertical);
        let mut left = area.x;
        let mut right = area.right();
        for &(other, _) in panes {
            let s = orient(other, vertical);
            if s.y >= r.bottom() || s.bottom() <= r.y {
                continue;
            }
            if s.right() <= r.x {
                left = left.max(s.right() + gap);
            } else if s.x >= r.right() {
                right = right.min(s.x - gap);
            }
        }
        for (lo, hi) in [(left, r.x - gap), (r.right() + gap, right)] {
            if hi <= lo || r.y < area.y || r.bottom() > area.bottom() {
                continue;
            }
            let mut space = rect(lo, r.y, hi - lo, r.h);
            let mut top = area.y;
            let mut bottom = area.bottom();
            for &(other, _) in panes {
                let s = orient(other, vertical);
                if s.x >= hi || s.right() <= lo {
                    continue;
                }
                if s.bottom() <= r.y {
                    top = top.max(s.bottom() + gap);
                } else if s.y >= r.bottom() {
                    bottom = bottom.min(s.y - gap);
                }
            }
            if top <= r.y && bottom >= r.bottom() {
                space.y = top;
                space.h = bottom - top;
            }
            holes.push(orient(space, vertical));
        }
    }
}

impl Space {
    pub fn new(panes: &[Pane], area: Rect, gap: f32, remembered: &[Rect], source: bool, covered: bool) -> Self {
        let mut space = Self { gap, ..Default::default() };
        let (original, minimum) = panes[0];
        let others = &panes[1..];
        let fits = |r: Rect| r.w >= minimum.0 && r.h >= minimum.1;
        let clear = |r: Rect| others.iter().all(|&(s, _)| !overlaps(s, r));
        let adjacent = |r: Rect| others.iter().any(|&(s, _)| neighbors(r, s, gap));
        let mut candidates = Vec::new();
        for v in [true, false] {
            openings(area, others, gap, v, &mut candidates);
        }
        if source {
            let home = remembered
                .iter()
                .chain(&candidates)
                .copied()
                .filter(|&r| fits(r) && near(r.w, original.w) && near(r.h, original.h) && (r.x - original.x).hypot(r.y - original.y) <= 8. * gap && clear(r))
                .min_by(|a, b| (a.x - original.x).hypot(a.y - original.y).total_cmp(&(b.x - original.x).hypot(b.y - original.y)))
                .unwrap_or(original);
            if clear(home) && adjacent(home) {
                space.home = Some(home);
                space.growth = [(true, true), (true, false), (false, true), (false, false)]
                    .into_iter()
                    .filter_map(|(v, before)| stretch(panes, home, gap, v, before))
                    .min_by_key(|strip| (strip.len(), strip.iter().map(|&(i, r)| (r.w * r.h / (panes[i].0.w * panes[i].0.h) * 1000.) as usize).sum::<usize>()))
                    .unwrap_or_default();
            }
        }
        if covered {
            return space;
        }
        let empty = |r: Rect| r.x >= area.x && r.y >= area.y && r.right() <= area.right() && r.bottom() <= area.bottom() && clear(r) && space.home.is_none_or(|home| !overlaps(home, r));
        space.holes.extend(remembered.iter().copied().filter(|&r| empty(r) && fits(r) && adjacent(r)));
        candidates.retain(|&r| {
            empty(r)
                && others.iter().any(|&(s, _)| {
                    neighbors(r, s, gap) && (near(s.x, area.x) || near(s.y, area.y) || near(s.right(), area.right()) || near(s.bottom(), area.bottom()) || adjacent(s) || remembered.contains(&s))
                })
        });
        candidates.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
        for r in candidates {
            if !space.holes.contains(&r) {
                space.holes.push(r);
            }
        }
        space
    }

    pub fn zones(&self, plan: &Plan, panes: &[Pane], previous: &[Rect]) -> Vec<Rect> {
        let mut slots = plan.slots.clone();
        loop {
            let count = slots.len();
            for (i, &(r, _)) in panes.iter().enumerate().skip(1) {
                if !plan.order.contains(&i) && slots.iter().all(|&s| !overlaps(s, r)) && slots.iter().any(|&s| neighbors(s, r, self.gap)) {
                    slots.push(r);
                }
            }
            if count == slots.len() {
                break;
            }
        }
        for old in plan.preserving(previous).into_iter().skip(plan.slots.len()) {
            if slots.iter().all(|&r| !overlaps(old, r)) {
                slots.push(old);
            }
        }
        slots
    }

    pub fn departure(&self) -> Plan {
        let mut p = Plan::free();
        for &(i, r) in &self.growth {
            p.order.push(i);
            p.slots.push(r);
        }
        p
    }

    pub fn target(&self, panes: &[Pane], gap: f32, at: (f32, f32), released: bool) -> Option<Plan> {
        let inside = |r: Rect| r.contains(at.0, at.1);
        if let Some(home) = self.home.filter(|&r| inside(r)) {
            return Some(if released { Plan::single(home) } else { Plan::free() });
        }
        let min = panes[0].1;
        let vacant = self.holes.iter().copied().find(|&r| r.w >= min.0 && r.h >= min.1 && inside(r));
        let mut adjusted = panes.to_vec();
        let mut point = at;
        for &(i, next) in &self.growth {
            let old = panes[i].0;
            if inside(old) {
                point = (next.x + (at.0 - old.x) * next.w / old.w, next.y + (at.1 - old.y) * next.h / old.h);
            }
            adjusted[i].0 = next;
        }
        let mut plan = vacant.map(Plan::single).or_else(|| insert::over_with_space(&adjusted, gap, point, &self.holes));
        if self.growth.is_empty() {
            return plan;
        }
        let p = plan.get_or_insert_with(Plan::free);
        for &(i, r) in &self.growth {
            if !p.order.contains(&i) {
                p.order.push(i);
                p.slots.push(r);
            }
        }
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(x: f32, y: f32, w: f32, h: f32) -> Pane {
        (rect(x, y, w, h), (240., 160.))
    }

    fn desktop() -> [Pane; 4] {
        [(rect(1990., 304., 1277., 877.), (877., 627.)), (rect(955., 10., 1588., 1347.), (773., 200.)), pane(10., 549., 935., 808.), pane(10., 10., 935., 529.)]
    }

    fn check(p: &Plan, panes: &[Pane], gap: f32) {
        for (n, (&i, r)) in p.order.iter().zip(&p.slots).enumerate() {
            assert!(r.w >= panes[i].1 .0 && r.h >= panes[i].1 .1);
            assert!(!p.order[..n].contains(&i));
            for other in &p.slots[..n] {
                assert!(!overlaps(r.inset(-gap, -gap), *other));
            }
        }
    }

    #[test]
    fn recover_a_moving_tile_without_saved_zones_and_retire_the_closed_gap() {
        let area = rect(0., 0., 1500., 900.);
        let panes = [pane(819., 12., 700., 900.), pane(0., 0., 790., 900.)];
        let space = Space::new(&panes, area, 10., &[], true, false);
        let home = rect(800., 0., 700., 900.);
        assert_eq!(space.home, Some(home));
        assert_eq!(space.zones(&space.departure(), &panes, &[home, panes[1].0]), [area]);
        assert_eq!(space.zones(&Plan::single(home), &panes, &[]), [home, panes[1].0]);
    }

    #[test]
    fn desktop_pair_uses_the_vacant_column_in_both_directions() {
        let area = rect(10., 10., 3420., 1347.);
        let mut panes = desktop();
        let layout = Space::new(&panes, area, 10., &[], true, false);
        for x in [2350., 2490., 2600., 3300.] {
            let p = layout.target(&panes, 10., (x, 690.), true).unwrap();
            assert_eq!(p.slots, [rect(2553., 10., 877., 1347.)]);
            assert_eq!(p.order, [0]);
        }
        let left = layout.target(&panes, 10., (980., 690.), true).unwrap();
        check(&left, &panes, 10.);
        assert_eq!(left.order, [0, 1]);
        assert_eq!(left.slots[0].right() + 10., left.slots[1].x);
        assert_eq!(left.slots[1].right(), area.right());
        panes.swap(0, 1);
        let reverse = Space::new(&panes, area, 10., &[], true, false);
        for x in [2010., 3240.] {
            let p = reverse.target(&panes, 10., (x, 680.), true).unwrap();
            check(&p, &panes, 10.);
            assert!(p.slots[0].right() <= panes[1].0.x || p.slots[0].x > p.slots[1].x);
        }
    }

    #[test]
    fn removing_one_column_expands_the_whole_opposite_stack_and_returning_resets_it() {
        let area = rect(0., 0., 1500., 900.);
        let panes = [pane(800., 0., 700., 900.), pane(0., 0., 790., 310.), pane(0., 320., 790., 580.)];
        let space = Space::new(&panes, area, 10., &[], true, false);
        let p = space.departure();
        check(&p, &panes, 10.);
        assert_eq!(p.order, [1, 2]);
        assert_eq!(p.slots, [rect(0., 0., 1500., 310.), rect(0., 320., 1500., 580.)]);
        let back = space.target(&panes, 10., (850., 420.), true).unwrap();
        assert_eq!(back.order, [0]);
        assert_eq!(back.slots, [panes[0].0]);
        assert!(space.target(&panes, 10., (850., 420.), false).unwrap().order.is_empty());
        let retile = space.target(&panes, 10., (390., 280.), false).unwrap();
        check(&retile, &panes, 10.);
        assert_eq!(retile.order, [0, 1, 2]);
        assert_eq!(retile.slots[2], p.slots[1]);
    }

    #[test]
    fn moving_between_portrait_slots_combines_departure_and_arrival() {
        let area = rect(-1072., -308., 1064., 1904.);
        let panes = [pane(-1072., -308., 1064., 600.), pane(-1072., 300., 1064., 600.)];
        let hole = rect(-1072., 908., 1064., 688.);
        for remembered in [&[][..], &[panes[0].0, panes[1].0, hole][..]] {
            let layout = Space::new(&panes, area, 8., remembered, true, false);
            let p = layout.target(&panes, 8., (-550., 1400.), true).unwrap();
            check(&p, &panes, 8.);
            assert_eq!(p.order, [0, 1]);
            assert_eq!(p.slots, [hole, rect(-1072., -308., 1064., 1208.)]);
        }
    }

    #[test]
    fn prefer_the_single_neighbor_and_leave_other_columns_alone() {
        let panes = [pane(0., 0., 500., 500.), pane(0., 510., 500., 500.), pane(510., 0., 850., 1010.)];
        let layout = Space::new(&panes, rect(0., 0., 1360., 1010.), 10., &[], true, false);
        let p = layout.departure();
        assert_eq!(p.order, [1]);
        assert_eq!(p.slots, [rect(0., 0., 500., 1010.)]);
        let arrival = layout.target(&panes, 10., (905., 100.), false).unwrap();
        check(&arrival, &panes, 10.);
        assert_eq!(arrival.order, [0, 2, 1]);
    }

    #[test]
    fn do_not_claim_occupied_space_or_leave_the_display() {
        let mut panes = desktop().to_vec();
        let full = rect(10., 10., 3420., 1347.);
        let right = rect(2553., 10., 877., 1347.);
        panes.push((right, (300., 200.)));
        let layout = Space::new(&panes, full, 10., &[right], true, false);
        assert!(layout.holes.is_empty());
        assert!(layout.growth.is_empty());
        let p = layout.target(&panes, 10., (2350., 690.), true).unwrap();
        check(&p, &panes, 10.);
        assert_eq!(p.slots[0].w, panes[1].0.w);
        assert_eq!(p.slots[0].h + p.slots[1].h + 10., panes[1].0.h);
        let covered = Space::new(&panes[..4], full, 10., &[right], false, true);
        assert!(covered.holes.is_empty());
        assert!(covered.growth.is_empty());
    }
}
