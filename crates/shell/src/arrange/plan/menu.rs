use super::{assign, Plan, Rect};
use smooth_core::rect;

type Bounds = (Rect, (f32, f32));

enum Pane {
    Leaf(usize),
    Split { across: bool, ratio: f32, first: Box<Pane>, second: Box<Pane> },
}

impl Pane {
    fn tree(slots: &[Rect], ids: &[usize], gap: f32) -> Option<Self> {
        if let [i] = ids {
            return Some(Self::Leaf(*i));
        }
        for across in [true, false] {
            let start = |i: usize| if across { slots[i].x } else { slots[i].y };
            let end = |i: usize| if across { slots[i].right() } else { slots[i].bottom() };
            let low = ids.iter().map(|&i| start(i)).reduce(f32::min)?;
            let high = ids.iter().map(|&i| end(i)).reduce(f32::max)?;
            for &i in ids {
                let cut = end(i);
                if cut >= high || ids.iter().any(|&j| end(j) > cut && start(j) < cut + gap) {
                    continue;
                }
                let (a, b): (Vec<_>, Vec<_>) = ids.iter().copied().partition(|&j| end(j) <= cut);
                return Some(Self::Split { across, ratio: (cut - low) / (high - low - gap), first: Box::new(Self::tree(slots, &a, gap)?), second: Box::new(Self::tree(slots, &b, gap)?) });
            }
        }
        None
    }

    fn minimum(&self, order: &[usize], bounds: &[Bounds], gap: f32) -> (f32, f32, bool) {
        match self {
            Self::Leaf(i) => {
                let (w, h) = bounds[order[*i]].1;
                (w, h, order[*i] == 0)
            }
            Self::Split { across, first, second, .. } => {
                let (w, h, a) = first.minimum(order, bounds, gap);
                let (x, y, b) = second.minimum(order, bounds, gap);
                if *across {
                    (w + x + gap, h.max(y), a || b)
                } else {
                    (w.max(x), h + y + gap, a || b)
                }
            }
        }
    }

    fn place(&self, area: Rect, fit: &mut Fit, bias: f32) {
        match self {
            Self::Leaf(i) => fit.slots[*i] = area,
            Self::Split { across, ratio, first, second } => {
                let (w, h, a) = first.minimum(fit.order, fit.bounds, fit.gap);
                let (x, y, b) = second.minimum(fit.order, fit.bounds, fit.gap);
                let (total, lo, min_end) = if *across { (area.w, w, x) } else { (area.h, h, y) };
                let hi = total - fit.gap - min_end;
                let normal = ((total - fit.gap) * ratio).round().clamp(lo, hi);
                let limit = if a {
                    hi
                } else if b {
                    lo
                } else {
                    normal
                };
                let cut = if let Some(inward) = fit.inward.filter(|_| a || b) {
                    let depth = if *across { inward.0 } else { inward.1 };
                    let available = total - fit.gap;
                    let base = if fit.slots.len() == 2 {
                        0.5
                    } else if a {
                        *ratio
                    } else {
                        1. - ratio
                    };
                    let share = base * (2. / 3.) + depth / 3.;
                    (available * if a { share } else { 1. - share }).round().clamp(lo, hi)
                } else {
                    (normal + (limit - normal) * bias).round()
                };
                let offset = cut + fit.gap;
                let (left, right) = if *across {
                    (rect(area.x, area.y, cut, area.h), rect(area.x + offset, area.y, area.w - offset, area.h))
                } else {
                    (rect(area.x, area.y, area.w, cut), rect(area.x, area.y + offset, area.w, area.h - offset))
                };
                first.place(left, fit, bias);
                second.place(right, fit, bias);
            }
        }
    }
}

struct Fit<'a> {
    order: &'a [usize],
    bounds: &'a [Bounds],
    gap: f32,
    slots: &'a mut [Rect],
    inward: Option<(f32, f32)>,
}

pub(super) struct Guide {
    template: Vec<Rect>,
    tree: Pane,
    bounds: Vec<Bounds>,
    outer: Rect,
    gap: f32,
    last: Option<(f32, f32)>,
    next: Vec<Rect>,
}

impl Guide {
    pub(super) fn begin(bounds: &[Bounds], slots: Vec<Rect>, work: Rect, gap: f32, point: (f32, f32)) -> Option<Plan> {
        let tree = Pane::tree(&slots, &(0..slots.len()).collect::<Vec<_>>(), gap)?;
        let outer = work.inset(gap, gap);
        let mut guide = Self { template: slots.clone(), tree, bounds: bounds.to_vec(), outer, gap, last: None, next: slots };
        let mut order = if guide.template.len() == 2 {
            let other = (1..bounds.len()).find(|&i| guide.fits(&[0, i]))?;
            vec![0, other]
        } else if let Some(order) = assign(bounds, &guide.template, Some(point)) {
            order
        } else if guide.template.len() <= 6 && guide.template.len() == bounds.len() {
            let mut order: Vec<_> = (0..bounds.len()).collect();
            let mut best = None;
            let mut cost = f32::INFINITY;
            permutations(&mut order, 0, usize::MAX, &mut |indices| {
                if !guide.fits(indices) {
                    return;
                }
                let score = indices
                    .iter()
                    .enumerate()
                    .map(|(slot, &i)| {
                        let r = guide.template[slot];
                        if i == 0 {
                            super::nearest(r, point) * 100.
                        } else {
                            (bounds[i].0.cx() - r.cx()).powi(2) + (bounds[i].0.cy() - r.cy()).powi(2)
                        }
                    })
                    .sum::<f32>();
                if score < cost {
                    best = Some(indices.to_vec());
                    cost = score;
                }
            });
            best?
        } else {
            return None;
        };
        let mut slots = guide.template.clone();
        guide.follow(&mut order, &mut slots, point);
        Some(Plan { slots, order, guide: Some(guide) })
    }

    fn fits(&self, order: &[usize]) -> bool {
        let (w, h, _) = self.tree.minimum(order, &self.bounds, self.gap);
        w <= self.outer.w && h <= self.outer.h
    }

    pub(super) fn follow(&mut self, order: &mut [usize], slots: &mut [Rect], point: (f32, f32)) -> bool {
        if self.last == Some(point) {
            return false;
        }
        let Some(from) = order.iter().position(|&i| i == 0) else { return false };
        let (x, y) = point;
        let mut swapped = false;
        if self.last.is_none() || !self.template[from].inset(-self.gap, -self.gap).contains(x, y) {
            let to = (0..slots.len()).min_by(|&a, &b| super::nearest(self.template[a], point).total_cmp(&super::nearest(self.template[b], point))).unwrap_or(from);
            if from != to {
                order.swap(from, to);
                if self.fits(order) {
                    swapped = true;
                } else {
                    order.swap(from, to);
                    if let Some(next) = assign(&self.bounds, &self.template, Some(point)).filter(|n| n[to] == 0) {
                        order.copy_from_slice(&next);
                        swapped = true;
                    }
                }
            }
        }
        self.last = Some(point);
        let depth = |at: f32, center: f32, size: f32| (1. - 2. * (at - center).abs() / size.max(1.)).clamp(0., 1.);
        let inward = Some((depth(x, self.outer.cx(), self.outer.w), depth(y, self.outer.cy(), self.outer.h)));
        self.tree.place(self.outer, &mut Fit { order, bounds: &self.bounds, gap: self.gap, slots: &mut self.next, inward }, 0.);
        if !swapped && self.next == slots {
            return false;
        }
        slots.copy_from_slice(&self.next);
        true
    }
}

fn area(r: Rect) -> f32 {
    r.w * r.h
}

pub(super) fn focused(bounds: &[Bounds], slots: &[Rect], work: Rect, gap: f32) -> Option<Plan> {
    let largest = slots.iter().copied().map(area).reduce(f32::max)?;
    let mut leads: Vec<_> = (0..slots.len()).filter(|&i| area(slots[i]) == largest).collect();
    let focus = bounds.first()?.0;
    let distance = |i: usize| (slots[i].cx() - focus.cx()).powi(2) + (slots[i].cy() - focus.cy()).powi(2);
    leads.sort_by(|&a, &b| distance(a).total_cmp(&distance(b)));
    for &i in &leads {
        let r = slots[i];
        if let Some(order) = assign(bounds, slots, Some((r.cx(), r.cy()))) {
            if order[i] == 0 {
                return Some(Plan { slots: slots.to_vec(), order, guide: None });
            }
        }
    }
    if slots.len() > 6 || slots.len() != bounds.len() {
        return None;
    }
    let tree = Pane::tree(slots, &(0..slots.len()).collect::<Vec<_>>(), gap)?;
    let outer = work.inset(gap, gap);
    let mut best = None;
    let mut cost = f32::INFINITY;
    let mut candidate = slots.to_vec();
    let mut order: Vec<_> = (0..slots.len()).collect();
    for lead in leads {
        order.swap(0, lead);
        permutations(&mut order, 0, lead, &mut |order| {
            let (w, h, _) = tree.minimum(order, bounds, gap);
            if w > outer.w || h > outer.h {
                return;
            }
            for bias in [0., 0.25, 0.5, 0.75, 1.] {
                tree.place(outer, &mut Fit { order, bounds, gap, slots: &mut candidate, inward: None }, bias);
                if candidate.iter().any(|&r| area(r) > area(candidate[lead])) {
                    continue;
                }
                let score: f32 = candidate
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let (s, prev) = (slots[i], bounds[order[i]].0);
                        (s.w - r.w).powi(2) + (s.h - r.h).powi(2) + 0.02 * ((r.cx() - prev.cx()).powi(2) + (r.cy() - prev.cy()).powi(2))
                    })
                    .sum();
                if score < cost {
                    cost = score;
                    best = Some(Plan { slots: candidate.clone(), order: order.to_vec(), guide: None });
                }
                break;
            }
        });
        order.swap(0, lead);
    }
    best
}

fn permutations(order: &mut [usize], i: usize, fixed: usize, f: &mut impl FnMut(&[usize])) {
    if i == order.len() {
        f(order);
    } else if i == fixed {
        permutations(order, i + 1, fixed, f);
    } else {
        for j in i..order.len() {
            if j != fixed {
                order.swap(i, j);
                permutations(order, i + 1, fixed, f);
                order.swap(i, j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::config::Tiling;

    fn check(bounds: &[Bounds], slots: &[Rect], work: Rect) -> Plan {
        let plan = focused(bounds, slots, work, 10.).unwrap();
        let lead = plan.order.iter().position(|&i| i == 0).unwrap();
        let mut used = plan.order.clone();
        used.sort_unstable();
        assert_eq!(used, (0..slots.len()).collect::<Vec<_>>());
        for (i, &s) in plan.slots.iter().enumerate() {
            let (w, h) = bounds[plan.order[i]].1;
            assert!(s.w >= w && s.h >= h);
            assert!(area(s) <= area(plan.slots[lead]));
            assert!(s.x >= work.x + 10. && s.y >= work.y + 10. && s.right() <= work.right() - 10. && s.bottom() <= work.bottom() - 10.);
            assert!(plan.slots[..i].iter().all(|b| s.right() + 10. <= b.x || b.right() + 10. <= s.x || s.bottom() + 10. <= b.y || b.bottom() + 10. <= s.y));
        }
        plan
    }

    #[test]
    fn wide_launcher_can_leave_the_centre_for_either_neighbour() {
        let work = rect(0., 0., 3440., 1367.);
        let slots = Tiling::Rails.slots(work, 10., 3);
        let left = (slots[0], (773., 127.));
        let right = (slots[2], (402., 302.));
        let launcher = (slots[1], (1264., 842.));
        for peers in [[left, launcher, right], [right, left, launcher], [launcher, left, right]] {
            let p = check(&peers, &slots, work);
            assert_eq!(p.order[1], 0);
        }
        let tall = rect(-1367., -220., 1367., 3440.);
        let slots = Tiling::Rails.slots(tall, 10., 3);
        let peers = [(slots[0], (302., 402.)), (slots[1], (842., 1264.)), (slots[2], (127., 773.))];
        assert_eq!(check(&peers, &slots, tall).order[1], 0);
    }

    #[test]
    fn popup_keeps_largest_pane_in_every_preset_and_uses_proximity_for_ties() {
        for work in [rect(0., 0., 3440., 1367.), rect(-1080., -300., 1080., 1920.)] {
            for kind in Tiling::ALL {
                for n in 2..=6 {
                    let slots = kind.slots(work, 10., n);
                    let mut peers: Vec<_> = slots.iter().map(|&r| (r, (200., 140.))).collect();
                    for _ in 0..n {
                        let plan = check(&peers, &slots, work);
                        assert_eq!(plan.slots, slots);
                        if slots.iter().all(|&r| area(r) <= area(peers[0].0)) {
                            assert_eq!(plan.slots[plan.order.iter().position(|&i| i == 0).unwrap()], peers[0].0);
                        }
                        peers.rotate_left(1);
                    }
                }
            }
        }
    }
}
