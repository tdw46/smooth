use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Motion};
use smooth_platform::wins::{Landing, Movable};
use std::time::{Duration, Instant};

struct Tracks([Animated; 4]);

fn waiting(pending: Option<(Rect, Instant)>, current: Rect, last: Rect, now: Instant) -> Option<bool> {
    let (_, sent) = pending.filter(|_| current == last)?;
    Some(now.saturating_duration_since(sent) < Duration::from_millis(150))
}

impl Tracks {
    fn new(r: Rect) -> Self {
        Self([r.x, r.y, r.w, r.h].map(Animated::new))
    }

    fn go(&mut self, now: Instant, r: Rect, motion: Motion) {
        for (i, (track, value)) in self.0.iter_mut().zip([r.x, r.y, r.w, r.h]).enumerate() {
            track.go(now, value, if i < 2 { motion.follow() } else { motion.retreat() });
        }
    }

    fn frame(&self, now: Instant) -> Rect {
        let [x, y, w, h] = self.0.map(|t| if t.settled(now) { t.target() } else { t.value(now).round() });
        rect(x, y, w, h)
    }
}

pub struct Glide {
    pub window: Movable,
    tracks: Tracks,
    goal: Rect,
    extent: Rect,
    last: Rect,
    pending: Option<(Rect, Instant)>,
}

impl Glide {
    pub fn aims_at(&self, goal: Rect) -> bool {
        self.goal == goal
    }

    pub fn start(active: &mut Vec<Self>, h: isize, to: &Landing, motion: Motion) -> bool {
        if motion.follow().is_none() {
            active.retain(|g| g.window.h != h);
            return false;
        }
        let Some((window, from, goal)) = Movable::begin(h, to) else { return false };
        Self::place(active, window, from, goal, motion, Instant::now())
    }

    pub fn place(active: &mut Vec<Self>, window: Movable, from: Rect, goal: Rect, motion: Motion, now: Instant) -> bool {
        let previous = active.iter().position(|g| g.window.h == window.h).map(|i| active.swap_remove(i));
        if motion.follow().is_none() || ((from.w != goal.w || from.h != goal.h) && !window.live_resize()) {
            return window.step(from, goal);
        }
        let (x, y) = (from.x.min(goal.x), from.y.min(goal.y));
        let extent = rect(x, y, from.right().max(goal.right()) - x, from.bottom().max(goal.bottom()) - y);
        let mut g = previous.filter(|g| g.window == window && (g.last == from || g.pending.is_some_and(|p| p.0 == from))).unwrap_or_else(|| Self {
            window,
            tracks: Tracks::new(from),
            goal,
            extent,
            last: from,
            pending: None,
        });
        g.extent = extent;
        g.goal = goal;
        g.tracks.go(now, goal, motion);
        active.push(g);
        true
    }

    pub fn advance(&mut self, now: Instant, instant: bool) -> bool {
        let Some((window, current)) = self.window.current() else { return false };
        let crossing = window.monitor() != self.window.monitor();
        self.window = window;
        if let Some(keep) = waiting(self.pending, current, self.last, now) {
            return keep;
        }
        if let Some((expected, _)) = self.pending.take() {
            if current != expected {
                if crossing || (current.x == expected.x && current.y == expected.y && expected != self.goal) {
                    self.window.step(current, self.goal);
                }
                return false;
            }
            self.last = current;
        }
        if current != self.last {
            return false;
        }
        let mut next = if instant { self.goal } else { self.tracks.frame(now) };
        let e = self.extent;
        next.w = next.w.clamp(1., e.w);
        next.h = next.h.clamp(1., e.h);
        next.x = next.x.clamp(e.x, e.right() - next.w);
        next.y = next.y.clamp(e.y, e.bottom() - next.h);
        if next == current {
            return current != self.goal || (!instant && !self.tracks.0.iter().all(|t| t.settled(now)));
        }
        if !self.window.step(current, next) {
            return false;
        }
        self.pending = Some((next, now));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_window_never_queues_a_second_frame() {
        let seen = rect(100., 200., 800., 500.);
        let desired = seen.offset(20., 0.);
        let t = Instant::now();
        let pending = Some((desired, t));
        assert_eq!(waiting(pending, seen, seen, t + Duration::from_millis(32)), Some(true));
        assert_eq!(waiting(pending, seen, seen, t + Duration::from_millis(150)), Some(false));
        assert_eq!(waiting(pending, desired, seen, t + Duration::from_millis(32)), None);
        assert_eq!(waiting(None, seen, seen, t), None);
    }
    #[test]
    fn changing_speed_with_missed_frames_settles_exactly() {
        use smooth_motion::Speed;
        let a = rect(-1440., 82., 705., 830.);
        let b = rect(319., 10., 1090., 720.);
        for ms in [1, 16, 45, 123, 217] {
            let mut tracks = Tracks::new(a);
            let now = Instant::now();
            tracks.go(now, b, Motion { speed: Speed::Relaxed, ..Default::default() });
            let turn = now + Duration::from_millis(ms);
            let before = tracks.frame(turn);
            tracks.go(turn, a, Motion { speed: Speed::Snappy, ..Default::default() });
            assert_eq!(tracks.frame(turn), before);
            let finish = turn + Duration::from_secs(3);
            assert!(tracks.0.iter().all(|v| v.settled(finish)));
            assert_eq!(tracks.frame(finish), a);
            assert_eq!(tracks.frame(finish + Duration::from_secs(20)), a);
        }
    }
    #[test]
    fn release_and_reverse_without_a_jump() {
        let a = rect(-1510., 230., 700., 500.);
        let b = rect(-950., 10., 930., 980.);
        let mut tracks = Tracks::new(a);
        let now = Instant::now();
        tracks.go(now, b, Motion::default());
        let turn = now + Duration::from_millis(75);
        let frame = tracks.frame(turn);
        assert!(frame.x > a.x && frame.x < b.x && frame.h > a.h && frame.h < b.h);
        let before = tracks.0[0].at(turn);
        tracks.go(turn, a, Motion::default());
        assert_eq!(frame, tracks.frame(turn));
        assert!((before.1 - tracks.0[0].at(turn).1).abs() < 0.01);
        assert_eq!(tracks.frame(turn + Duration::from_secs(2)), a);
        tracks.go(turn, b, Motion { reduced: true, ..Motion::default() });
        assert_eq!(tracks.frame(turn), b);
    }
}
