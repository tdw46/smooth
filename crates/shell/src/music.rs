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
#[derive(Default)]
pub struct Music {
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
    pub fn request_seek(&mut self, t: &media::Track, key: u64, seconds: f64) -> Option<media::Cmd> {
        self.scrub = None;
        if !t.can_seek || t.key != key || !seconds.is_finite() || t.duration <= 0. {
            return None;
        }
        self.browse = None;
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
        self.browse = None;
    }
    pub fn update(&mut self, song: Option<Song>) {
        if self.song != song {
            self.clear();
            self.song = song;
        }
    }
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
            Action::Browse(delta) => self.st.music.browse_lines(delta, self.st.track.as_ref().map_or(0., |t| t.now())),
            Action::Pick(key) => {
                let _ = self.to.media.send(media::Cmd::Select(key));
            }
            Action::Seek(key, ms) => {
                if let Some(cmd) = self.st.track.as_ref().and_then(|t| self.st.music.request_seek(t, key, ms as f64 / 1000.)) {
                    let _ = self.to.media.send(cmd);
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
        let Some(t) = &self.st.track else { return };
        let music = &mut self.st.music;
        if let Some(Ok(rows)) = &music.lyrics {
            let at = Instant::now();
            let now = music.position(t);
            let live = lyrics::index(rows, now).map_or(-1., |i| i as f32);
            let pos = music.browse.unwrap_or(live);
            let line = music.line.get_or_insert_with(|| Animated::new(pos));
            if pos != line.target() {
                let spring = if (line.target() - pos).abs() > 2. { None } else { self.motion.follow() };
                line.go(at, pos, spring);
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
    #[test]
    fn lyric_and_slider_targets_leave_the_clock_to_the_player() {
        let mut track = media::Track {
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
        };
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
