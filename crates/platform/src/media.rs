//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

#[path = "media_seek.rs"]
mod seek;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    pub key: u64,
    pub rate: f64,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub shuffle: Option<bool>,
    pub repeat: Option<i32>,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() * self.rate } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && self.key == o.key
            && self.rate == o.rate
            && self.shuffle == o.shuffle
            && self.repeat == o.repeat
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek, o.sources)
            && (self.now() - o.now()).abs() < 0.30
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Sessions came or went; look again.
    Sessions,
    /// Something about the current one changed.
    Changed,
    /// Title or cover changed.
    Song,
    Toggle,
    Next,
    Prev,
    Seek(u64, f64),
    Modes(bool),
    Shuffle(u64, bool),
    Repeat(u64, i32),
    Current(u64, Button),
    /// Follow the next app that has something to play.
    Select(u64),
    Players,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

struct Transport {
    key: u64,
    app: String,
    session: Session,
    token: i64,
}
impl Transport {
    fn new(key: u64, session: Session, tx: &Sender<Cmd>) -> Result<Self> {
        let app = session.SourceAppUserModelId()?.to_string();
        let tx = tx.clone();
        let token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Cmd::Players);
            Ok(())
        }))?;
        Ok(Self { key, app, session, token })
    }

    fn state(&self) -> Result<Player> {
        let info = self.session.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        Ok(Player {
            key: self.key,
            app: self.app.clone(),
            playing,
            can_play_pause: c.IsPlayPauseToggleEnabled()? || if playing { c.IsPauseEnabled()? } else { c.IsPlayEnabled()? },
            can_prev: c.IsPreviousEnabled()?,
            can_next: c.IsNextEnabled()?,
        })
    }

    fn press(s: &Session, button: Button) -> Result<()> {
        let info = s.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        match button {
            Button::Previous if c.IsPreviousEnabled()? => {
                s.TrySkipPreviousAsync()?;
            }
            Button::Next if c.IsNextEnabled()? => {
                s.TrySkipNextAsync()?;
            }
            Button::Pause if playing && c.IsPauseEnabled()? => {
                s.TryPauseAsync()?;
            }
            Button::Play if !playing && c.IsPlayEnabled()? => {
                s.TryPlayAsync()?;
            }
            Button::Play | Button::Pause if playing == (button == Button::Pause) && c.IsPlayPauseToggleEnabled()? => {
                s.TryTogglePlayPauseAsync()?;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.token);
    }
}

const TICKS: f64 = 1e7;

fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 20_000_000 {
        return None;
    }
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    rd.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b).ok()?;
    image::decode(&b, 400).ok()
}

struct Watch {
    session: Session,
    tokens: [i64; 3],
}
impl Watch {
    fn new(session: Session, tx: &Sender<Cmd>) -> Result<Watch> {
        let send = |c: Cmd| {
            let tx = tx.clone();
            move || {
                let _ = tx.send(c);
                Ok(())
            }
        };
        let (a, b, c) = (send(Cmd::Song), send(Cmd::Changed), send(Cmd::Changed));
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| a()))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| b()))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| c()))?,
        ];
        Ok(Watch { session, tokens })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn read(s: &Session, key: u64, song: &(String, String, Option<Arc<Pixels>>), sources: usize) -> Result<Track> {
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let t = s.GetTimelineProperties()?;
    let playing = i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let end = t.EndTime()?.Duration as f64 / TICKS - t.StartTime()?.Duration as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.LastUpdatedTime()?.UniversalTime as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    let rate = i.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.).clamp(0.05, 8.);
    let app = s.SourceAppUserModelId()?.to_string();
    Ok(Track {
        key,
        rate,
        app: app.clone(),
        title: song.0.clone(),
        artist: song.1.clone(),
        cover: song.2.clone(),
        playing,
        position: ((t.Position()?.Duration - t.StartTime()?.Duration) as f64 / TICKS + age * rate).max(0.0),
        duration: end.max(0.0),
        at: Instant::now(),
        can_next: c.IsNextEnabled()?,
        can_prev: c.IsPreviousEnabled()?,
        can_seek: (c.IsPlaybackPositionEnabled()? || seek::apple(&app)) && end > 0.0,
        shuffle: c.IsShuffleEnabled().unwrap_or(false).then(|| i.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false)),
        repeat: c.IsRepeatEnabled().unwrap_or(false).then(|| i.AutoRepeatMode().and_then(|r| r.Value()).map_or(0, |v| v.0)),
        sources,
    })
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let Ok(m) = Manager::RequestAsync().and_then(|a| a.join()) else { return };
        let send = own.clone();
        let _ = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let send = own.clone();
        let _ = m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let mut watch: Option<Watch> = None;
        let mut picked: Option<Session> = None;
        let mut song = (String::new(), String::new(), None);
        let mut last: Option<Track> = None;
        let mut cmd = Cmd::Sessions;
        let mut transports = Vec::new();
        let mut players = Vec::new();
        let mut sequence = 0;
        let mut current_key = 0;
        let mut recheck = None;
        let mut buttons: Option<seek::Buttons> = None;
        let mut watch_modes = false;
        let mut next_poll = Instant::now();
        let mut all: Vec<Session> = vec![];
        loop {
            if let Cmd::Modes(on) = cmd {
                watch_modes = on;
            }
            if cmd == Cmd::Sessions {
                all = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
                // A stale preview click must never control a replacement session.
                transports = all
                    .iter()
                    .filter_map(|s| {
                        sequence += 1;
                        Transport::new(sequence, s.clone(), &own).ok()
                    })
                    .collect();
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = Transport::press(&p.session, button);
                }
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Players) {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            if let Cmd::Select(key) = cmd {
                let Some(p) = transports.iter().find(|p| p.key == key) else {
                    cmd = Cmd::Changed;
                    continue;
                };
                picked = Some(p.session.clone());
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Select(_)) || watch.is_none() {
                if picked.as_ref().is_some_and(|p| !all.contains(p)) {
                    picked = None;
                }
                let chosen = picked.clone().or_else(|| m.GetCurrentSession().ok()).or_else(|| all.first().cloned());
                current_key = chosen
                    .as_ref()
                    .and_then(|s| {
                        if let Some(p) = transports.iter().find(|p| p.session == *s) {
                            return Some(p.key);
                        }
                        let id = s.SourceAppUserModelId().ok()?.to_string();
                        let mut matches = transports.iter().filter(|p| p.app == id);
                        let key = matches.next()?.key;
                        matches.next().is_none().then_some(key)
                    })
                    .unwrap_or_else(|| {
                        sequence += 1;
                        sequence
                    });
                let same = matches!((&watch,&chosen),(Some(w),Some(c)) if w.session==*c);
                if !same {
                    buttons = None;
                    song = Default::default();
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    cmd = Cmd::Song;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    Cmd::Current(key, button) if key == current_key => Transport::press(s, button),
                    Cmd::Shuffle(key, _) | Cmd::Repeat(key, _) if key == current_key && buttons.as_ref().is_some_and(|b| b.apply(cmd)) => Ok(()),
                    Cmd::Shuffle(key, b) if key == current_key => s.TryChangeShuffleActiveAsync(b).and_then(|op| op.join()).map(|_| ()),
                    Cmd::Repeat(key, m) if key == current_key => s.TryChangeAutoRepeatModeAsync(windows::Media::MediaPlaybackAutoRepeatMode(m)).and_then(|op| op.join()).map(|_| ()),
                    Cmd::Seek(key, seconds) => {
                        recheck = last.as_ref().filter(|track| track.key == key && key == current_key && seek::send(s, track, seconds)).map(|_| (key, seconds, Instant::now()));
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if cmd == Cmd::Song {
                    if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|a| a.join()) {
                        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                        let new = p.Thumbnail().ok().and_then(|t| cover(&t));
                        // Keep the same picture object when nothing changed, so nothing is redrawn.
                        let keep = song.0 == title && song.1 == artist && song.2.as_deref() == new.as_ref();
                        if !keep {
                            song = (title, artist, new.map(Arc::new));
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            let mut now = watch.as_ref().and_then(|w| read(&w.session, current_key, &song, all.len()).ok()).filter(|t| !t.title.is_empty());
            let active = watch_modes && now.as_ref().is_some_and(|t| seek::apple(&t.app));
            if let Some(track) = now.as_mut().filter(|_| active) {
                let requested = matches!(cmd, Cmd::Shuffle(..) | Cmd::Repeat(..));
                if requested || matches!(cmd, Cmd::Modes(true) | Cmd::Song | Cmd::Select(_) | Cmd::Sessions) || Instant::now() >= next_poll {
                    seek::Buttons::refresh(&mut buttons, track);
                    next_poll = Instant::now() + std::time::Duration::from_millis(if requested { 100 } else { 1500 });
                } else if let Some(previous) = last.as_ref().filter(|t| t.key == track.key) {
                    track.shuffle = previous.shuffle;
                    track.repeat = previous.repeat;
                }
            } else {
                buttons = None;
            }
            let seeking = matches!(cmd, Cmd::Seek(..)) || recheck.is_some();
            if let Some((key, seconds, since)) = recheck {
                if now.as_ref().is_none_or(|t| t.key != key || (t.now() - seconds).abs() <= 1.) || since.elapsed().as_millis() >= 900 || cmd == Cmd::Song {
                    recheck = None;
                }
            }
            if now != last || seeking {
                last = now.clone();
                post(now);
            }
            cmd = if recheck.is_some() || active {
                let wait = if recheck.is_some() { std::time::Duration::from_millis(100) } else { next_poll.saturating_duration_since(Instant::now()) };
                match rx.recv_timeout(wait) {
                    Ok(c) => c,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Cmd::Changed,
                    Err(_) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                }
            };
            // Players announce every change several times over.
            while cmd == Cmd::Changed {
                match rx.try_recv() {
                    Ok(c) => cmd = c,
                    Err(_) => break,
                }
            }
        }
    });
    tx
}
