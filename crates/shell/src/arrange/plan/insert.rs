use super::{Plan, Rect};
use smooth_core::rect;

pub(super) type Pane = (Rect, (f32, f32));

pub(super) fn orient(r: Rect, vertical: bool) -> Rect {
    if vertical {
        r
    } else {
        rect(r.y, r.x, r.h, r.w)
    }
}

fn axes(pair: (f32, f32), vertical: bool) -> (f32, f32) {
    if vertical {
        pair
    } else {
        (pair.1, pair.0)
    }
}

pub fn split(active: (f32, f32), index: usize, (area, minimum): Pane, gap: f32, at: (f32, f32)) -> Option<Plan> {
    split_beside(active, index, (area, minimum), gap, at, &[])
}

fn split_beside(active: (f32, f32), index: usize, (area, minimum): Pane, gap: f32, at: (f32, f32), holes: &[Rect]) -> Option<Plan> {
    let x = (at.0 - area.cx()) / area.w;
    let y = (at.1 - area.cy()) / area.h;
    let across = x.abs() > y.abs() || (x.abs() == y.abs() && area.w >= area.h);
    for vertical in [across, !across] {
        let mut r = orient(area, vertical);
        let (a, h) = axes(active, vertical);
        let (b, k) = axes(minimum, vertical);
        let offset = if vertical { x } else { y };
        let needed = a + gap + b;
        for before in [offset < 0., offset >= 0.] {
            if r.w >= needed && (before != (offset < 0.) || offset.abs() < 0.38) {
                break;
            }
            let Some(space) = holes.iter().map(|&s| orient(s, vertical)).find(|s| {
                let distance = if before { r.x - s.right() } else { s.x - r.right() };
                (distance - gap).abs() <= 2. && s.y <= r.y && s.bottom() >= r.bottom()
            }) else {
                continue;
            };
            if before == (offset < 0.) && space.w >= a && space.h >= h {
                return Some(Plan::single(orient(space, vertical)));
            }
            if r.w < needed {
                let end = r.right().max(space.right());
                r.x = r.x.min(space.x);
                r.w = end - r.x;
            }
        }
        let total = r.w - gap;
        if r.h < h.max(k) || total < a + b {
            continue;
        }
        let size = (total * (1. - offset.abs().min(0.5)) * (2. / 3.)).round().clamp(a, total - b);
        let left = if offset < 0. { size } else { total - size };
        let mut slots = vec![orient(rect(r.x, r.y, left, r.h), vertical), orient(rect(r.x + left + gap, r.y, total - left, r.h), vertical)];
        if offset >= 0. {
            slots.reverse();
        }
        return Some(Plan { slots, order: vec![0, index], guide: None });
    }
    None
}

fn seam(panes: &[Pane], gap: f32, point: (f32, f32), vertical: bool, front: Option<usize>) -> Option<Plan> {
    let (x, y) = axes(point, vertical);
    let radius = 1.5 * gap;
    let mut edges = Vec::new();
    for (i, &(area, min)) in panes.iter().enumerate().skip(1) {
        let r = orient(area, vertical);
        let left = (r.right() - x).abs() < (r.x - x).abs();
        let edge = if left { r.right() } else { r.x };
        if (edge - x).abs() <= radius + gap * 0.5 {
            edges.push((i, r, left, axes(min, vertical).0));
        }
    }
    if edges.len() < 2 {
        return None;
    }
    let mut selected: Vec<(usize, Rect, bool, f32)> = Vec::new();
    let (mut top, mut bottom) = (y - radius, y + radius);
    loop {
        let before = selected.len();
        for &(i, r, left, min) in &edges {
            if r.bottom() <= top || r.y >= bottom || selected.iter().any(|&(_, s, side, _)| side == left && r.y < s.bottom() && s.y < r.bottom()) {
                continue;
            }
            selected.push((i, r, left, min));
            top = top.min(r.y);
            bottom = bottom.max(r.bottom());
        }
        if selected.len() == before {
            break;
        }
    }
    if front.is_some_and(|f| !selected.iter().any(|e| e.0 == f)) {
        return None;
    }
    selected.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let side = |left| {
        let mut row = selected.iter().filter(|e| e.2 == left);
        let (_, first, _, _) = row.next()?;
        let edge = |r: Rect| if left { r.right() } else { r.x };
        let mut end = first.bottom();
        for &(_, r, _, _) in row {
            if r.y - end > 2. * gap + 2. || (edge(r) - edge(*first)).abs() > 2. {
                return None;
            }
            end = r.bottom();
        }
        Some((first.y, end, edge(*first)))
    };
    let (start, end, l) = side(true)?;
    let (other, last, r) = side(false)?;
    if (start - other).abs() > 2. || (end - last).abs() > 2. || !(-2. ..=2. * gap + 2.).contains(&(r - l)) || (x - (l + r) * 0.5).abs() > radius {
        return None;
    }
    let (min, height) = axes(panes[0].1, vertical);
    let mut lo = f32::NEG_INFINITY;
    let mut hi = f32::INFINITY;
    let mut total = f32::INFINITY;
    for &(_, area, left, limit) in &selected {
        if left {
            lo = lo.max(area.x + limit + gap);
        } else {
            hi = hi.min(area.right() - limit - gap);
        }
        total = total.min(area.w);
    }
    if hi - lo < min || end - start < height {
        return None;
    }
    let width = ((2. * total - gap) / 3.).round().clamp(min, hi - lo);
    let pos = ((l + r - width) * 0.5).round().clamp(lo, hi - width);
    let mut slots = vec![orient(rect(pos, start, width, end - start), vertical)];
    let mut order = vec![0];
    for (i, area, left, _) in selected {
        let (x, right) = if left { (area.x, pos - gap) } else { (pos + width + gap, area.right()) };
        slots.push(orient(rect(x, area.y, right - x, area.h), vertical));
        order.push(i);
    }
    Some(Plan { slots, order, guide: None })
}

#[cfg(test)]
fn over(panes: &[Pane], gap: f32, point: (f32, f32)) -> Option<Plan> {
    over_with_space(panes, gap, point, &[])
}

pub(super) fn over_with_space(panes: &[Pane], gap: f32, point: (f32, f32), holes: &[Rect]) -> Option<Plan> {
    let front = panes.iter().enumerate().skip(1).find(|(_, (r, _))| r.contains(point.0, point.1)).map(|(i, _)| i);
    seam(panes, gap, point, true, front).or_else(|| seam(panes, gap, point, false, front)).or_else(|| front.and_then(|i| split_beside(panes[0].1, i, panes[i], gap, point, holes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(x: f32, y: f32, w: f32, h: f32) -> Pane {
        (rect(x, y, w, h), (240., 160.))
    }

    fn grid() -> [Pane; 5] {
        [pane(25., 75., 800., 600.), pane(0., 0., 700., 450.), pane(710., 0., 800., 450.), pane(0., 460., 700., 540.), pane(710., 460., 800., 540.)]
    }

    fn check(plan: &Plan, panes: &[Pane]) {
        for (i, (&s, &idx)) in plan.slots.iter().zip(&plan.order).enumerate() {
            let (w, h) = panes[idx].1;
            assert!(s.w >= w && s.h >= h);
            assert!(!plan.order[..i].contains(&idx));
            assert!(plan.slots[..i].iter().all(|p| p.right() + 10. <= s.x || s.right() + 10. <= p.x || p.bottom() + 10. <= s.y || s.bottom() + 10. <= p.y));
        }
    }

    #[test]
    fn split_only_the_front_window_in_four_directions() {
        let panes = [grid()[0], pane(-1020., -240., 960., 800.), pane(-1070., -300., 1060., 1800.)];
        for (x, y, dir) in [(-990., 160., 0), (-80., 160., 1), (-540., -210., 2), (-540., 540., 3)] {
            let p = over(&panes, 10., (x, y)).unwrap();
            check(&p, &panes);
            assert_eq!(p.order, [0, 1]);
            let (a, b) = (p.slots[0], p.slots[1]);
            assert!([a.right() + 10. == b.x, b.right() + 10. == a.x, a.bottom() + 10. == b.y, b.bottom() + 10. == a.y][dir]);
            assert_eq!((a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom())), (-1020., -240., -60., 560.));
        }
        assert!(over(&panes, 10., (100., 500.)).is_none());
    }

    #[test]
    fn vertical_seam_wins_at_a_cross_and_keeps_the_rows() {
        let panes = grid();
        for at in [(705., 455.), (699., 456.), (711., 450.)] {
            let p = over(&panes, 10., at).unwrap();
            check(&p, &panes);
            assert_eq!(p.order.len(), 5);
            assert_eq!((p.slots[0].y, p.slots[0].h), (0., 1000.));
            for (&i, r) in p.order.iter().zip(&p.slots).skip(1) {
                assert_eq!((r.y, r.h), (panes[i].0.y, panes[i].0.h));
            }
        }
    }

    #[test]
    fn a_single_seam_only_touches_its_two_neighbors() {
        let panes = grid();
        for (at, ids) in [((705., 250.), [0, 1, 2]), ((200., 455.), [0, 1, 3])] {
            let p = over(&panes, 10., at).unwrap();
            check(&p, &panes);
            assert_eq!(p.order, ids);
        }
    }

    #[test]
    fn seam_replaces_only_the_affected_keyboard_zones() {
        let panes = grid();
        let p = over(&panes, 10., (705., 250.)).unwrap();
        let slots = p.preserving(&panes[1..].iter().map(|s| s.0).collect::<Vec<_>>());
        assert_eq!(slots.len(), 5);
        assert_eq!(&slots[3..], &[panes[3].0, panes[4].0]);
    }

    #[test]
    fn portrait_junction_falls_back_to_horizontal_only_if_the_tall_slot_cannot_fit() {
        let mut panes = grid();
        for pane in &mut panes {
            pane.0 = orient(pane.0, false).offset(-1020., -250.);
        }
        let pos = (-565., 455.);
        let tall = over(&panes, 10., pos).unwrap();
        assert_eq!(tall.slots[0].h, 1510.);
        check(&tall, &panes);
        panes[0].1 = (650., 160.);
        let wide = over(&panes, 10., pos).unwrap();
        assert_eq!(wide.slots[0].w, 1000.);
        check(&wide, &panes);
    }

    #[test]
    fn full_height_neighbor_extends_to_the_whole_stack() {
        let mut panes = grid();
        panes[1].0.h = 1000.;
        panes.swap(3, 4);
        let p = over(&panes[..4], 10., (705., 120.)).unwrap();
        check(&p, &panes);
        assert_eq!(p.order.len(), 4);
        assert_eq!(p.slots[0].h, 1000.);
        assert_eq!(p.slots[2].right(), 1510.);
    }

    #[test]
    fn impossible_splits_and_hidden_seams_are_skipped() {
        let mut panes = grid();
        panes[0].1 = (1400., 1100.);
        assert!(over(&panes, 10., (705., 455.)).is_none());
        let mut cover = grid().to_vec();
        cover.insert(1, pane(250., 120., 810., 620.));
        let p = over(&cover, 10., (705., 455.)).unwrap();
        assert_eq!(p.order, [0, 1]);
    }
}
