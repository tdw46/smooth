use super::{Layout, Rect, Tile, Tiling};
mod menu;

pub(super) struct Plan {
    pub slots: Vec<Rect>,
    pub order: Vec<usize>,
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

impl Plan {
    pub fn new(tiles: &[Tile], work: Rect, gap: f32, kind: Tiling, point: Option<(f32, f32)>) -> Option<Self> {
        let bounds: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        let max = ((work.w / 240.).floor() * (work.h / 160.).floor()) as usize;
        for n in (1..=tiles.len().min(max)).rev() {
            let layouts = std::iter::once(kind.slots(work, gap, n))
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
                if let Some(order) = assign(&bounds, &slots, point) {
                    let plan = Self { slots, order };
                    if point.is_some() {
                        return Some(plan);
                    }
                    fallback = Some(plan);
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

    pub fn swap(&mut self, tiles: &[Tile], p: (f32, f32), slop: f32) -> bool {
        let Some(from) = self.order.iter().position(|&i| i == 0) else { return false };
        if self.slots[from].inset(-slop, -slop).contains(p.0, p.1) {
            return false;
        }
        let Some(to) = self.slots.iter().position(|r| r.inset(-slop, -slop).contains(p.0, p.1)) else { return false };
        if tiles[0].destination(self.slots[to]).is_none() {
            return false;
        }
        if tiles[self.order[to]].destination(self.slots[from]).is_some() {
            self.order.swap(from, to);
            return true;
        }
        let bounds: Vec<_> = tiles.iter().map(|t| (t.visible(), t.minimum())).collect();
        if let Some(order) = assign(&bounds, &self.slots, Some(p)) {
            if order[to] == 0 {
                self.order = order;
                return true;
            }
        }
        false
    }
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
