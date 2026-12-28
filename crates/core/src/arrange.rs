use crate::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Grid,
    Main,
    Columns,
    Rows,
}

fn part(start: f32, size: f32, i: usize, n: usize, gap: f32) -> (f32, f32) {
    let edge = |k: usize| ((size + gap) * k as f32 / n as f32).round();
    (start + edge(i), edge(i + 1) - edge(i) - gap)
}

impl Layout {
    pub const ALL: [Self; 4] = [Self::Grid, Self::Main, Self::Columns, Self::Rows];

    pub fn slots(self, work: Rect, gap: f32, count: usize) -> Vec<Rect> {
        if !(1..=9).contains(&count) {
            return vec![];
        }
        let a = work.inset(gap, gap);
        let mut out = Vec::with_capacity(count);
        if self == Self::Main && count > 1 {
            let w = ((a.w - gap) * 0.6).round();
            out.push(rect(a.x, a.y, w, a.h));
            for i in 0..count - 1 {
                let (y, h) = part(a.y, a.h, i, count - 1, gap);
                out.push(rect(a.x + w + gap, y, a.w - w - gap, h));
            }
        } else {
            let rows = match self {
                Self::Rows => count,
                Self::Grid => {
                    if a.w >= a.h {
                        count.div_ceil((count as f32).sqrt().ceil() as usize)
                    } else {
                        (count as f32).sqrt().ceil() as usize
                    }
                }
                _ => 1,
            };
            for row in 0..rows {
                let cols = count / rows + usize::from(row < count % rows);
                let (y, h) = part(a.y, a.h, row, rows, gap);
                for col in 0..cols {
                    let (x, w) = part(a.x, a.w, col, cols, gap);
                    out.push(rect(x, y, w, h));
                }
            }
        }
        out
    }
}

use crate::config::Tiling;

fn split(a: Rect, gap: f32, fraction: f32, horizontal: bool) -> (Rect, Rect) {
    if horizontal {
        let h = ((a.h - gap) * fraction).round();
        (rect(a.x, a.y, a.w, h), rect(a.x, a.y + h + gap, a.w, a.h - h - gap))
    } else {
        let w = ((a.w - gap) * fraction).round();
        (rect(a.x, a.y, w, a.h), rect(a.x + w + gap, a.y, a.w - w - gap, a.h))
    }
}

impl Tiling {
    pub fn slots(self, work: Rect, gap: f32, n: usize) -> Vec<Rect> {
        if n < 2 {
            return Layout::Grid.slots(work, gap, n);
        }
        let portrait = work.h > work.w;
        let (w, h) = if portrait { (work.h, work.w) } else { (work.w, work.h) };
        let a = rect(gap, gap, w - 2. * gap, h - 2. * gap);
        let mut out = Vec::with_capacity(n);
        let pair = |r, f| split(r, gap, f, false);
        let stack = |r, f| split(r, gap, f, true);
        match self {
            Self::Desk if n <= 6 => {
                let (l, r) = pair(a, if n == 5 { 0.44 } else { 0.57 });
                let (lt, lb) = stack(l, 0.57);
                let (rt, rb) = stack(r, 0.54);
                match n {
                    2 => out.extend([l, r]),
                    3 => out.extend([l, rt, rb]),
                    4 => out.extend([lt, lb, rt, rb]),
                    _ => {
                        let (one, two) = pair(rb, 0.5);
                        out.push(lt);
                        if n == 6 {
                            let (x, y) = pair(lb, 0.5);
                            out.extend([x, y]);
                        } else {
                            out.push(lb);
                        }
                        out.extend([rt, one, two]);
                    }
                }
            }
            Self::Rails if n == 2 => {
                let (rail, main) = pair(a, 0.34);
                out.extend([rail, main]);
            }
            Self::Rails if (3..=6).contains(&n) => {
                let (left, rest) = pair(a, 0.25);
                let (main, right) = pair(rest, 2. / 3.);
                for (r, two) in [(left, n >= 4), (main, n == 6), (right, n >= 5)] {
                    if two {
                        let (top, bottom) = stack(r, 0.55);
                        out.extend([top, bottom]);
                    } else {
                        out.push(r);
                    }
                }
            }
            _ => {
                let rows = if n > 6 {
                    n.div_ceil((n as f32).sqrt().ceil() as usize)
                } else if n == 2 {
                    1
                } else {
                    2
                };
                for i in 0..rows {
                    let cols = n / rows + usize::from(i >= rows - n % rows);
                    let (y, h) = part(a.y, a.h, i, rows, gap);
                    for j in 0..cols {
                        let (x, w) = part(a.x, a.w, j, cols, gap);
                        out.push(rect(x, y, w, h));
                    }
                }
            }
        }
        for r in &mut out {
            if portrait {
                *r = rect(r.y, r.x, r.h, r.w);
            }
            *r = r.offset(work.x, work.y);
        }
        out
    }
}

#[test]
fn nested_layouts_fill_both_orientations_and_transpose_exactly() {
    for kind in Tiling::ALL {
        for n in 2..=6 {
            for gap in [8., 10., 16.] {
                let s = kind.slots(rect(0., 0., 1921., 1081.), gap, n);
                let p = kind.slots(rect(-1081., -300., 1081., 1921.), gap, n);
                assert_eq!((s.len(), p.len()), (n, n));
                let mut area = 0.;
                for (i, r) in s.iter().enumerate() {
                    assert_eq!(p[i], rect(r.y - 1081., r.x - 300., r.h, r.w));
                    assert!(r.x >= gap && r.y >= gap && r.right() <= 1921. - gap && r.bottom() <= 1081. - gap);
                    assert!(s[..i].iter().all(|b| r.right() + gap <= b.x || b.right() + gap <= r.x || r.bottom() + gap <= b.y || b.bottom() + gap <= r.y));
                    area += (r.w + gap) * (r.h + gap);
                }
                assert_eq!(area, (1921. - gap) * (1081. - gap));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partitions_cover_odd_and_negative_screens_once() {
        for area in [rect(-3441., 0., 3441., 1383.), rect(290., -1921., 1081., 1921.)] {
            for mode in Layout::ALL {
                assert!(mode.slots(area, 10., 0).is_empty());
                assert!(mode.slots(area, 10., 10).is_empty());
                for n in 1..=9 {
                    let slots = mode.slots(area, 10., n);
                    assert_eq!(slots.len(), n);
                    let mut covered = 0.;
                    for (i, a) in slots.iter().enumerate() {
                        assert!(a.w > 0. && a.h > 0. && a.x >= area.x + 10. && a.y >= area.y + 10.);
                        assert!(a.right() <= area.right() - 10. && a.bottom() <= area.bottom() - 10.);
                        for b in &slots[..i] {
                            assert!(a.right() + 10. <= b.x || b.right() + 10. <= a.x || a.bottom() + 10. <= b.y || b.bottom() + 10. <= a.y);
                        }
                        covered += (a.w + 10.) * (a.h + 10.);
                    }
                    assert_eq!(covered, (area.w - 10.) * (area.h - 10.));
                }
            }
        }
    }
}
