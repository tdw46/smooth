use crate::{
    app::{file, App, Tick},
    jobs::Msg,
    state::What,
    views::topic,
};
use smooth_core::{
    alarms::{Alarm, Repeat, Settings},
    date::minutes,
    store,
};
use smooth_motion::{Animated, Motion};
use smooth_platform::{
    downloads::{self, Snapshot, Transfer},
    util,
};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Local,
    Timers,
    Alarms,
    Downloads,
    Editor,
    Sources,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Show(Page),
    Back,
    Edit(Option<usize>),
    Roll(i64, i64),
    Preset(i64),
    Repeat(Repeat),
    Save,
    Toggle(usize),
    Delete(usize),
    Source(usize),
    Dismiss(bool),
    CancelSnooze,
}
#[derive(Default)]
pub struct Clock {
    pub page: Option<Page>,
    pub cfg: Settings,
    pub editing: Option<usize>,
    pub draft: Alarm,
    pub duration: Option<i64>,
    pub spin: Option<(i64, Animated)>,
    previous: Option<Page>,
    pub data: Snapshot,
    pub ring: Option<Animated>,
    pub entrance: Option<Animated>,
    pub selection: Option<Animated>,
    pub control: Option<(Action, Animated)>,
    pub pending: bool,
    sampled: Option<Instant>,
}
pub const PITCH: f32 = 36.;
impl Page {
    pub fn tab(self) -> Option<f32> {
        match self {
            Self::Local => Some(0.),
            Self::Alarms => Some(1.),
            Self::Timers => Some(2.),
            _ => None,
        }
    }
}
impl Clock {
    pub fn duration(&self) -> i64 {
        self.duration.unwrap_or(900)
    }
    pub fn roll(&mut self, unit: i64, delta: i64, h24: bool) {
        let (value, base) = match (self.page, unit) {
            (Some(Page::Timers), 3600) => (self.duration(), 24),
            (Some(Page::Timers), 60 | 1) => (self.duration(), 60),
            (Some(Page::Editor), 720) => (self.draft.minute, 2),
            (Some(Page::Editor), 60) => (self.draft.minute, if h24 { 24 } else { 12 }),
            (Some(Page::Editor), 1) => (self.draft.minute, 60),
            _ => return,
        };
        let old = value / unit % base;
        let next = value + ((old + delta).rem_euclid(base) - old) * unit;
        if self.page == Some(Page::Timers) {
            self.duration = Some(next)
        } else {
            self.draft.minute = next
        }
    }
    pub fn offset(&self, unit: i64) -> f32 {
        self.spin.filter(|(u, _)| *u == unit).map_or(0., |(_, s)| s.value(Instant::now()))
    }
    pub fn total(&self) -> Option<f32> {
        let mut n = 0f64;
        let mut d = 0f64;
        for t in &self.data.rows {
            if t.total == 0 {
                return None;
            }
            n += t.bytes as f64;
            d += t.total as f64;
        }
        (d > 0.).then(|| (n / d).min(1.) as f32)
    }
    pub fn progress(&self) -> Option<f32> {
        self.total().map(|v| self.ring.map_or(v, |a| a.value(Instant::now()).clamp(0., 1.)))
    }
    fn apply(&mut self, mut data: Snapshot, now: Instant, motion: Motion) {
        data.rows.sort_by(|a, b| a.paused.cmp(&b.paused).then_with(|| a.id.cmp(&b.id)));
        if let Some(dt) = self.sampled.map(|at| now.saturating_duration_since(at).as_secs_f64()).filter(|dt| *dt > 0. && *dt < 20.) {
            for t in &mut data.rows {
                if t.paused {
                    continue;
                }
                if let Some(p) = self.data.rows.iter().find(|r| r.id == t.id && !r.paused) {
                    if t.speed == 0 && t.source != "qBittorrent" {
                        t.speed = (t.bytes.saturating_sub(p.bytes) as f64 / dt) as u64;
                    }
                }
                if t.speed > 0 && t.total > t.bytes && t.eta.is_none() {
                    t.eta = Some((t.total - t.bytes).div_ceil(t.speed));
                }
            }
        }
        self.sampled = Some(now);
        self.data = data;
        self.ring = self.total().map(|v| {
            let mut ring = self.ring.unwrap_or_else(|| Animated::new(0.));
            if ring.target() != v {
                ring.go(now, v, motion.retreat());
            }
            ring
        });
    }
}
fn torrent_rows(bytes: &[u8]) -> Option<Vec<Transfer>> {
    let data: Vec<serde_json::Value> = serde_json::from_slice(bytes).ok()?;
    Some(
        data.iter()
            .take(32)
            .filter_map(|r| {
                let state = r["state"].as_str()?;
                let paused = matches!(state, "pausedDL" | "stoppedDL");
                if !paused && !matches!(state, "downloading" | "forcedDL" | "metaDL" | "stalledDL" | "queuedDL") {
                    return None;
                }
                let bytes = r["completed"].as_u64()?;
                let total = r["size"].as_u64().unwrap_or(0);
                if total > 0 && bytes >= total {
                    return None;
                }
                let eta = r["eta"].as_u64().filter(|v| !paused && *v > 0 && *v < 8640000);
                Some(Transfer {
                    source: "qBittorrent",
                    id: format!("qbit/{}", r["hash"].as_str()?),
                    name: r["name"].as_str()?.chars().take(150).collect(),
                    bytes,
                    total,
                    speed: if paused { 0 } else { r["dlspeed"].as_u64().unwrap_or(0) },
                    eta,
                    paused,
                })
            })
            .collect(),
    )
}
fn save(cfg: &Settings) -> bool {
    store::save(&file("activity.json"), cfg).is_ok()
}

impl App {
    pub fn clock_start(&mut self) {
        if self.run.trial {
            return;
        }
        let mut cfg: Settings = store::load(&file("activity.json"));
        cfg.alarms.retain(|a| (0..1440).contains(&a.minute));
        let now = util::local_now();
        if cfg.ringing.is_some_and(|v| now.saturating_sub(v) > 600 || v > now) {
            cfg.ringing = None;
            save(&cfg);
        }
        self.st.clock_panel.cfg = cfg;
        self.after(Tick::Downloads, 0);
    }
    pub fn alarms(&mut self) {
        let cfg = &mut self.st.clock_panel.cfg;
        if !cfg.check(self.st.now) {
            return;
        }
        let saved = save(cfg);
        if let Some(when) = cfg.ringing {
            unsafe {
                let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK);
            }
            let time = self.st.clock(minutes(when));
            if self.st.cfg.bar.pill {
                crate::uia::announce(self, &format!("Alarm {time}"));
            } else {
                self.say("Alarm", &time);
            }
        }
        if !saved {
            self.say("Alarm", "Could not save alarm changes");
        }
        self.dirty |= topic::CLOCK | topic::PILL;
    }
    pub fn poll_downloads(&mut self) {
        let enabled = self.st.clock_panel.cfg.sources();
        if !enabled.contains(&true) || self.run.trial || self.st.clock_panel.pending {
            return;
        }
        self.st.clock_panel.pending = true;
        let link = self.link.clone();
        util::thread("downloads", move || {
            let (mut data, body) = downloads::scan(enabled);
            if let Some(rows) = body.as_deref().and_then(torrent_rows) {
                data.available[2] = true;
                data.rows.extend(rows);
            }
            link.send(Msg::Downloads(enabled, data));
        });
    }
    pub fn receive_downloads(&mut self, enabled: [bool; 3], data: Snapshot) {
        let c = &mut self.st.clock_panel;
        c.pending = false;
        if c.cfg.sources() != enabled {
            self.after(Tick::Downloads, 0);
            return;
        }
        let changed = c.data.rows != data.rows || c.data.available != data.available;
        c.apply(data, Instant::now(), self.motion);
        let active = !c.data.rows.is_empty();
        let visible = matches!(c.page, Some(Page::Downloads | Page::Sources));
        self.after(
            Tick::Downloads,
            if active {
                1500
            } else if visible {
                4000
            } else {
                12000
            },
        );
        if changed || visible {
            self.dirty |= topic::CLOCK;
            self.clock_frame();
        }
    }
    pub fn clock_frame(&mut self) {
        let c = &self.st.clock_panel;
        self.dirty |= if c.ring.is_some_and(|v| !v.settled(Instant::now())) { topic::CLOCK } else { topic::VIEW };
        if [c.entrance, c.selection, c.ring, c.spin.map(|v| v.1), c.control.map(|v| v.1)].into_iter().flatten().any(|a| !a.settled(Instant::now())) {
            self.after(Tick::ClockFrame, 16);
        }
    }
    pub fn clock_action(&mut self, a: Action, monitor: isize) {
        use Action::*;
        if matches!(a, Show(_)) && self.panel() != Some(&What::Home) {
            self.open(What::Home, Some(monitor), None);
        }
        if !matches!(a, Dismiss(_)) && self.panel() != Some(&What::Home) {
            return;
        }
        if !matches!(a, Dismiss(_)) {
            if self.st.music.tab.is_some() {
                self.music_action(crate::music::Action::Show(None));
            }
            self.set_field(None);
        }
        let now = util::local_now();
        if let Roll(unit, steps) = a {
            let h24 = self.st.h24();
            let c = &mut self.st.clock_panel;
            let steps = if unit == 720 {
                let pos = c.draft.minute / 720;
                steps.clamp(-pos, 1 - pos)
            } else {
                steps
            };
            c.roll(unit, steps, h24);
            let mut spin = Animated::new((c.offset(unit) + steps as f32).clamp(-2., 2.));
            spin.go(Instant::now(), 0., self.motion.follow());
            c.spin = Some((unit, spin));
            self.clock_frame();
            return;
        }
        if matches!(a, Show(Page::Local)) {
            self.st.now = now;
        }
        let c = &mut self.st.clock_panel;
        let old = c.cfg.clone();
        let prev = c.page;
        match a {
            Show(page) => {
                if page == Page::Downloads && c.page != Some(page) {
                    c.previous = prev;
                }
                c.page = Some(page)
            }
            Back => {
                c.page = match c.page {
                    Some(Page::Editor) => Some(Page::Alarms),
                    Some(Page::Downloads) => c.previous.take(),
                    Some(Page::Sources) => Some(Page::Downloads),
                    _ => None,
                }
            }
            Edit(i) => {
                c.editing = i;
                c.draft = i.and_then(|j| c.cfg.alarms.get(j).copied()).unwrap_or(Alarm { minute: (minutes(now) + 30).rem_euclid(1440), ..Default::default() });
                c.page = Some(Page::Editor);
            }
            Roll(..) => return,
            Preset(n) => {
                c.duration = Some(n);
                c.spin = None;
            }
            Repeat(mode) => c.draft.repeat = mode,
            Save => {
                if c.page != Some(Page::Editor) {
                    return;
                }
                c.draft.set(now, true);
                if let Some(row) = c.editing.and_then(|i| c.cfg.alarms.get_mut(i)) {
                    *row = c.draft;
                } else {
                    c.cfg.alarms.push(c.draft);
                }
                c.cfg.alarms.sort_by_key(|r| r.minute);
                c.page = Some(Page::Alarms);
            }
            Toggle(i) => {
                if let Some(alarm) = c.cfg.alarms.get_mut(i) {
                    alarm.set(now, alarm.next.is_none());
                }
            }
            Delete(i) => {
                if i < c.cfg.alarms.len() {
                    c.cfg.alarms.remove(i);
                    c.page = Some(Page::Alarms);
                }
            }
            Source(0) => c.cfg.browsers = !c.cfg.browsers,
            Source(1) => c.cfg.steam = !c.cfg.steam,
            Source(2) => c.cfg.torrents = !c.cfg.torrents,
            Source(_) => return,
            Dismiss(snooze) => c.cfg.dismiss(now, snooze),
            CancelSnooze => c.cfg.snooze = None,
        }
        if old != c.cfg && (self.run.trial || !save(&c.cfg)) {
            c.cfg = old;
            c.page = prev;
            self.say("Clock", "Could not save changes");
            return;
        }
        if matches!(a, Toggle(_) | Source(_) | Repeat(_)) {
            let mut spring = Animated::new(0.);
            spring.go(Instant::now(), 1., self.motion.follow());
            c.control = Some((a, spring));
        } else {
            c.control = None;
        }
        if c.page != prev {
            c.selection = prev.and_then(Page::tab).zip(c.page.and_then(Page::tab)).map(|(from, to)| {
                let mut pos = c.selection.unwrap_or_else(|| Animated::new(from));
                pos.go(Instant::now(), to, self.motion.follow());
                pos
            });
        }
        if c.page != prev || matches!(a, Preset(_) | Delete(_)) {
            c.spin = None;
            let mut spring = Animated::new(0.);
            spring.go(Instant::now(), 1., self.motion.follow());
            c.entrance = Some(spring);
        }
        if c.cfg.sources() != old.sources() {
            self.dirty |= topic::CLOCK;
            c.data = Snapshot::default();
            c.ring = None;
        }
        if matches!(c.page, Some(Page::Downloads | Page::Sources)) {
            self.after(Tick::Downloads, 0);
        }
        self.dirty |= topic::VIEW | topic::PILL;
        self.clock_frame();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_wraps_without_carrying_into_other_columns() {
        let mut c = Clock { page: Some(Page::Timers), ..Default::default() };
        c.roll(1, -1, false);
        assert_eq!(c.duration(), 959);
        c.roll(3600, -1, false);
        assert_eq!(c.duration(), 23 * 3600 + 959);
        c.page = Some(Page::Editor);
        c.draft.minute = 23 * 60 + 59;
        c.roll(60, 1, false);
        c.roll(1, 1, false);
        assert_eq!(c.draft.minute, 720);
        c.roll(720, 1, false);
        assert_eq!(c.draft.minute, 0);
        c.roll(60, -1, true);
        assert_eq!(c.draft.minute, 1380);
    }
    #[test]
    fn speed_unknown_and_completion() {
        let mut c = Clock::default();
        let start = Instant::now();
        let row = |bytes, total| Snapshot { rows: vec![Transfer { bytes, total, ..Default::default() }], ..Default::default() };
        c.apply(row(20, 0), start, Motion::default());
        assert!(c.total().is_none());
        c.apply(row(40, 100), start + std::time::Duration::from_secs(2), Motion::default());
        assert_eq!(c.total(), Some(0.4));
        assert_eq!(c.data.rows[0].speed, 10);
        assert_eq!(c.data.rows[0].eta, Some(6));
        c.apply(Snapshot::default(), start + std::time::Duration::from_secs(3), Motion::default());
        assert!(c.progress().is_none());
    }
    #[test]
    fn qbit_respects_pause_resume_and_unknown_eta() {
        let row=br#"[{"name":"sample","hash":"a","state":"pausedDL","size":800,"completed":200,"eta":8640000},{"name":"b","hash":"b","state":"downloading","size":400,"completed":320,"dlspeed":20,"eta":4}]"#;
        let t = torrent_rows(row).unwrap();
        assert!(t[0].paused && t[0].eta.is_none());
        assert_eq!(t[1].speed, 20);
        assert_eq!(t[1].eta, Some(4));
        assert!(torrent_rows(b"denied").is_none());
    }
}
