use crate::{
    app::{App, Tick},
    jobs::Msg,
    lyrics::{self, Line, Song},
    state::{Slide, What},
    views::topic,
};
use smooth_motion::Animated;
use smooth_platform::{audio, media};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Art,
    Lyrics,
    Players,
    Mixer,
}
#[derive(Clone, Copy)]
pub enum Action {
    Show(Option<Tab>),
    Enable(bool),
    Retry,
    Browse(i32),
    Follow,
    Seek(u64, u64),
    Pick(u64),
}
const LYRIC_HANDOFF: std::time::Duration = std::time::Duration::from_millis(1250);
#[derive(Clone, Copy)]
struct LyricSeek {
    key: u64,
    started: Instant,
    seconds: f64,
    floor: f64,
}
impl LyricSeek {
    fn active_for(self, t: &media::Track, at: Instant) -> bool {
        t.key == self.key && (at < self.started + LYRIC_HANDOFF || (t.at >= self.started && t.position.floor() == self.seconds.floor()))
    }
}

#[derive(Default)]
pub struct Music {
    lyric_seek: Option<LyricSeek>,
    pub tab: Option<Tab>,
    pub song: Option<Song>,
    pub lyrics: Option<Result<Vec<Line>, &'static str>>,
    pub line: Option<Animated>,
    pub art: Option<Animated>,
    pub browse: Option<f32>,
    pub scrub: Option<f64>,
    pub generation: u64,
    pub loading: bool,
    pub wheel: Option<(String, isize, i32, Instant)>,
    pub app_volume: Option<(String, String, f32)>,
}
impl Music {
    pub fn position(&self, t: &media::Track) -> f64 {
        self.scrub.unwrap_or_else(|| t.now())
    }
    pub fn lyric_position(&self, t: &media::Track, at: Instant) -> f64 {
        let now = self.position(t);
        let Some(seek) = self.lyric_seek.filter(|v| v.active_for(t, at) && self.scrub.is_none()) else { return now };
        let elapsed = at.saturating_duration_since(seek.started).as_secs_f64();
        if t.at < seek.started || now > seek.seconds + elapsed * t.rate + 0.12 {
            seek.floor
        } else {
            now.max(seek.floor)
        }
    }
    fn seek_lyric(&mut self, t: &media::Track, key: u64, ms: u64) -> Option<media::Cmd> {
        let seconds = (ms as f64 / 1000.).min(t.duration);
        let cmd = self.request_seek(t, key, seconds)?;
        self.lyric_seek = Some(LyricSeek { key, floor: seconds, seconds, started: Instant::now() });
        Some(cmd)
    }
    pub fn observe_track(&mut self, t: Option<&media::Track>) {
        self.scrub = None;
        let Some(seek) = self.lyric_seek else { return };
        let at = Instant::now();
        if let Some(t) = t.filter(|t| seek.active_for(t, at)) {
            self.lyric_seek = Some(LyricSeek { floor: self.lyric_position(t, at), ..seek });
        } else {
            self.lyric_seek = None;
        }
    }
    pub fn request_seek(&mut self, t: &media::Track, key: u64, seconds: f64) -> Option<media::Cmd> {
        self.scrub = None;
        if !t.can_seek || t.key != key || !seconds.is_finite() || t.duration <= 0. {
            return None;
        }
        self.browse = None;
        self.lyric_seek = None;
        Some(media::Cmd::Seek(key, seconds.clamp(0., t.duration)))
    }
    fn browse_lines(&mut self, delta: i32, now: f64) {
        if let Some(Ok(rows)) = &self.lyrics {
            let from = self.browse.unwrap_or_else(|| lyrics::index(rows, now).unwrap_or(0) as f32);
            self.browse = Some((from - delta as f32 / 120.).clamp(0., rows.len().saturating_sub(1) as f32));
        }
    }
    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.lyrics = None;
        self.line = None;
        self.lyric_seek = None;
        self.browse = None;
    }
    pub fn update(&mut self, song: Option<Song>) {
        if self.song != song {
            self.clear();
            self.song = song;
        }
    }
}

fn move_line(line: &mut Animated, at: Instant, pos: f32, motion: smooth_motion::Motion) {
    let spring = if (line.target() - pos).abs() > 2. { None } else { motion.follow().map(|s| smooth_motion::Spring::new(s.omega, 1.)) };
    line.set(line.value(at));
    line.go(at, pos, spring);
}

fn unique<'a>(sessions: &'a [audio::Session], paths: &[String]) -> Result<Option<&'a audio::Session>, ()> {
    let mut found = sessions.iter().filter(|s| s.playing && !s.exe.is_empty() && paths.iter().any(|p| s.exe.eq_ignore_ascii_case(p)));
    let first = found.next();
    if found.next().is_some() {
        Err(())
    } else {
        Ok(first)
    }
}

impl App {
    pub fn music_action(&mut self, action: Action) {
        if self.panel() != Some(&What::Home) {
            return;
        }
        match action {
            Action::Show(tab) => {
                let m = &mut self.st.music;
                m.browse = None;
                m.art = match tab {
                    Some(Tab::Art | Tab::Lyrics) => {
                        let to = if tab == Some(Tab::Lyrics) { 1. } else { 0. };
                        let mut art = if matches!(m.tab, Some(Tab::Lyrics | Tab::Art)) { m.art.take().unwrap_or_else(|| Animated::new(1. - to)) } else { Animated::new(to) };
                        art.go(Instant::now(), to, self.motion.follow());
                        Some(art)
                    }
                    _ => None,
                };
                m.tab = tab;
                let _ = self.to.audio.send(audio::Cmd::Watch(tab == Some(Tab::Mixer)));
                if tab != Some(Tab::Lyrics) {
                    self.cancel(Tick::Lyrics);
                }
            }
            Action::Enable(on) => {
                self.set(|cfg| cfg.home.lyrics = on);
                self.st.music.clear();
            }
            Action::Retry => self.st.music.clear(),
            Action::Follow => self.st.music.browse = None,
            Action::Browse(delta) => {
                let now = self.st.track.as_ref().map_or(0., |t| self.st.music.lyric_position(t, Instant::now()));
                self.st.music.browse_lines(delta, now)
            }
            Action::Pick(key) => {
                let _ = self.to.media.send(media::Cmd::Select(key));
            }
            Action::Seek(key, ms) => {
                if let Some(cmd) = self.st.track.as_ref().and_then(|t| self.st.music.seek_lyric(t, key, ms)) {
                    if self.to.media.send(cmd).is_err() {
                        self.st.music.lyric_seek = None;
                    }
                }
            }
        }
        self.dirty |= topic::MEDIA | topic::VIEW;
    }

    pub fn sync_lyrics(&mut self, fetch: bool) {
        if self.panel() != Some(&What::Home) {
            return;
        }
        if self.st.music.art.as_ref().is_some_and(|v| !v.settled(Instant::now())) {
            self.after(Tick::Lyrics, 16);
        }
        if self.st.music.tab != Some(Tab::Lyrics) || !self.st.cfg.home.lyrics || !self.st.cfg.home.media {
            return;
        }
        if let Some(end) = self.st.music.lyric_seek.map(|seek| seek.started + LYRIC_HANDOFF).filter(|end| *end > Instant::now()) {
            self.at(Tick::Lyrics, end);
        }
        let Some(t) = &self.st.track else { return };
        let music = &mut self.st.music;
        if let Some(Ok(rows)) = &music.lyrics {
            let at = Instant::now();
            let now = music.lyric_position(t, at);
            let live = lyrics::index(rows, now).map_or(-1., |i| i as f32);
            let pos = music.browse.unwrap_or(live);
            let line = music.line.get_or_insert_with(|| Animated::new(pos));
            if pos != line.target() {
                move_line(line, at, pos, self.motion);
                self.dirty |= topic::MEDIA;
            }
            if !line.settled(at) {
                self.after(Tick::Lyrics, 16);
            } else if t.playing {
                if let Some(next) = rows.get((live + 1.) as usize).filter(|l| l.ms as f64 <= t.duration * 1000.) {
                    let delay = ((next.ms as f64 - now * 1000.) / t.rate).ceil().max(1.) as u64;
                    self.after(Tick::Lyrics, delay);
                }
            }
            return;
        }
        if music.loading || music.lyrics.is_some() {
            return;
        }
        let Some(song) = music.song.clone() else { return };
        if !fetch {
            self.after(Tick::Lyrics, 400);
            return;
        }
        music.loading = true;
        let generation = music.generation;
        let link = self.link.clone();
        smooth_platform::util::thread("lyrics", move || link.send(Msg::Lyrics(generation, song.lookup())));
    }

    pub fn wheel_app(&mut self, id: String, monitor: isize, delta: i32) {
        let pending = &mut self.st.music.wheel;
        if let Some((last, m, amount, at)) = pending {
            if *last == id && *m == monitor && at.elapsed().as_millis() < 300 {
                *amount += delta;
                if amount.abs() < 60 {
                    return;
                }
            } else {
                *pending = None;
            }
        }
        if pending.is_none() {
            *pending = Some((id, monitor, delta, Instant::now()));
        }
        if pending.as_ref().is_some_and(|p| p.2.abs() >= 60) {
            let _ = self.to.audio.send(audio::Cmd::Inspect);
        }
    }
    pub fn finish_wheel(&mut self) {
        let Some((id, monitor, delta, when)) = self.st.music.wheel.take() else { return };
        if when.elapsed().as_millis() > 800 || delta.abs() < 60 {
            return;
        }
        let mut paths: Vec<String> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.exe.clone()).collect();
        paths.push(id.clone());
        if let Some(app) = self.st.app(&id) {
            paths.push(app.target.clone());
        }
        match unique(&self.st.sound.sessions, &paths) {
            Ok(Some(s)) => {
                let key = s.id.clone();
                let v = (s.volume + delta as f32 / 6000.).clamp(0., 1.);
                self.slide_to(&Slide::App(key.clone()), v);
                self.volume_shown();
                self.st.music.app_volume = Some((key, id, v));
            }
            Err(()) => {
                self.open(What::Home, Some(monitor), None);
                self.music_action(Action::Show(Some(Tab::Mixer)));
            }
            Ok(None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample_track() -> media::Track {
        media::Track {
            key: 7,
            rate: 1.,
            app: String::new(),
            title: String::new(),
            artist: String::new(),
            cover: None,
            playing: false,
            position: 50.,
            duration: 100.,
            at: Instant::now(),
            can_prev: false,
            can_next: false,
            can_seek: true,
            shuffle: None,
            repeat: None,
            sources: 1,
        }
    }
    #[test]
    fn lyric_click_skips_the_old_line_while_playback_catches_up() {
        let rows = lyrics::parse("[00:00]A\n[00:02.007]B\n[00:03]C\n[00:50]D");
        let mut t = sample_track();
        let mut m = Music { browse: Some(1.), ..Default::default() };
        assert_eq!(m.seek_lyric(&t, 7, 2007), Some(media::Cmd::Seek(7, 2.007)));
        let at = Instant::now();
        for reported in [50., 2., 2.007, 1.998, 2.1, 50., 2.7] {
            t.position = reported;
            t.at = at;
            m.observe_track(Some(&t));
            assert_eq!(lyrics::index(&rows, m.lyric_position(&t, at)), Some(1), "reported {reported}");
            assert_eq!(m.position(&t), reported);
        }
    }
    #[test]
    fn repeated_whole_seconds_do_not_undo_a_fractional_lyric_seek() {
        let mut t = sample_track();
        t.position = 76.795;
        let mut m = Music::default();
        let rows = lyrics::parse("[01:07]A\n[01:08.625]B\n[01:09.525]C");
        m.seek_lyric(&t, 7, 68625).unwrap();
        let start = m.lyric_seek.unwrap().started;
        for (ms, reported) in [(19, 76.815), (22, 68.003), (128, 77.002), (143, 68.002), (1165, 68.003), (1260, 68.098), (1600, 68.438), (2100, 68.938), (2200, 69.003)] {
            t.at = start + std::time::Duration::from_millis(ms);
            t.position = reported;
            m.observe_track(Some(&t));
            assert_eq!(lyrics::index(&rows, m.lyric_position(&t, t.at)), Some(2), "at {ms}ms");
        }
        t.position = 69.525;
        assert_eq!(lyrics::index(&rows, m.lyric_position(&t, t.at)), Some(3));
    }
    #[test]
    fn lyric_handoff_allows_advancement_retarget_and_recovery() {
        let mut t = sample_track();
        let mut m = Music::default();
        m.seek_lyric(&t, 7, 1001).unwrap();
        let start = m.lyric_seek.unwrap().started;
        let rows = lyrics::parse("[00:00]A\n[00:01.001]B\n[00:01.400]C");
        assert_eq!(lyrics::index(&rows, m.lyric_position(&t, start)), Some(1));
        t.position = 1.42;
        t.at = start + std::time::Duration::from_millis(420);
        assert_eq!(lyrics::index(&rows, m.lyric_position(&t, t.at)), Some(2));
        m.seek_lyric(&t, 7, 7600).unwrap();
        let start = m.lyric_seek.unwrap().started;
        assert_eq!(m.lyric_position(&t, start), 7.6);
        assert_eq!(m.lyric_position(&t, start + LYRIC_HANDOFF), 1.42);
        t.key = 8;
        assert_eq!(m.lyric_position(&t, start), 1.42);
        t.key = 7;
        m.scrub = Some(30.);
        assert_eq!(m.lyric_position(&t, start), 30.);
        m.request_seek(&t, 7, 30.).unwrap();
        assert_eq!(m.lyric_position(&t, start), 1.42);
        m.seek_lyric(&t, 7, 7600).unwrap();
        m.clear();
        assert_eq!(m.lyric_position(&t, start), 1.42);
    }
    #[test]
    fn lyric_motion_never_overshoots_even_when_reversed() {
        let at = Instant::now();
        let mut line = Animated::new(3.);
        move_line(&mut line, at, 5., Default::default());
        let reverse = at + std::time::Duration::from_millis(45);
        let mut last = line.value(reverse);
        assert!(last > 3. && last < 5.);
        move_line(&mut line, reverse, 3., Default::default());
        for ms in 0..500 {
            let v = line.value(reverse + std::time::Duration::from_millis(ms));
            assert!((3. ..=last).contains(&v));
            last = v;
        }
        assert_eq!(last, 3.);
        move_line(&mut line, reverse, 4., smooth_motion::Motion { reduced: true, ..Default::default() });
        assert_eq!(line.value(reverse), 4.);
    }
    #[test]
    fn lyric_and_slider_targets_leave_the_clock_to_the_player() {
        let mut track = sample_track();
        let mut music = Music { scrub: Some(80.), browse: Some(5.), ..Default::default() };
        assert_eq!(music.position(&track), 80.);
        assert_eq!(music.request_seek(&track, 7, 80.), Some(media::Cmd::Seek(7, 80.)));
        assert_eq!(music.position(&track), 50.);
        assert!(music.browse.is_none());
        assert_eq!(music.request_seek(&track, 7, 12.625), Some(media::Cmd::Seek(7, 12.625)));
        assert_eq!(track.now(), 50.);
        assert_eq!(music.request_seek(&track, 7, 110.), Some(media::Cmd::Seek(7, 100.)));
        assert_eq!(music.request_seek(&track, 8, 10.), None);
        assert_eq!(music.request_seek(&track, 7, f64::NAN), None);
        track.can_seek = false;
        assert_eq!(music.request_seek(&track, 7, 20.), None);
    }
    #[test]
    fn browsing_does_not_jump_with_playback() {
        let mut music = Music { lyrics: Some(Ok(lyrics::parse("[00:00]one\n[00:03]two\n[00:06]three"))), ..Music::default() };
        music.browse_lines(-120, 3.1);
        assert_eq!(music.browse, Some(2.));
        music.browse_lines(60, 0.);
        assert_eq!(music.browse, Some(1.5));
        music.browse_lines(480, 6.);
        assert_eq!(music.browse, Some(0.));
        music.clear();
        assert!(music.browse.is_none());
    }
    #[test]
    fn wheel_targets_only_one_active_session() {
        let make = |id: &str, exe: &str, playing| audio::Session { id: id.into(), exe: exe.into(), volume: 0.5, muted: false, playing };
        let mut list = vec![make("1", "A", true), make("2", "B", true), make("3", "A", false)];
        let a = vec!["a".into()];
        assert_eq!(unique(&list, &a).unwrap().unwrap().id, "1");
        assert!(unique(&list, &["missing".into()]).unwrap().is_none());
        list[2].playing = true;
        assert!(unique(&list, &a).is_err());
    }
}
