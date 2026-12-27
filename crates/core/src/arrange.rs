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
