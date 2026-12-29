use super::{home, quick};
use crate::{
    music::{Action, Tab},
    state::*,
    ui::*,
};
use smooth_core::{rect, Rect};
use smooth_platform::media::{Button, Cmd};

fn name(st: &State, id: &str) -> String {
    if id.to_ascii_lowercase().contains("applemusic") {
        "Apple Music".into()
    } else {
        st.app_name(id)
    }
}
pub fn draw(ui: &mut Ui) {
    if matches!(ui.st.music.tab, Some(Tab::Lyrics | Tab::Art)) {
        return player(ui);
    }
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(18., 18.);
    let mut h = a.cut_top(32.);
    ui.icon_button(h.cut_left(32.), g::BACK, "Back", Act::Music(Action::Show(None)));
    h.cut_left(8.);
    ui.text("Now playing", h.cut_left(150.), 18., 600, c.text);
    if let Some(t) = &st.track {
        ui.right(&name(st, &t.app), h, 13., 500, c.dim);
    }
    a.cut_top(12.);
    let card = a.cut_top(116.);
    if st.track.is_some() {
        home::media(ui, card);
    } else {
        ui.center("Nothing playing", card, 16., 600, c.dim);
    }
    a.cut_top(12.);
    ui.segments(
        a.cut_top(36.),
        &[(Tab::Lyrics, "Lyrics"), (Tab::Players, "Players"), (Tab::Mixer, "Volume")].map(|(tab, label)| (label.into(), st.music.tab == Some(tab), Act::Music(Action::Show(Some(tab))))),
    );
    a.cut_top(14.);
    match st.music.tab {
        Some(Tab::Mixer) => {
            ui.slider(a.cut_top(40.), if st.sound.muted { 0. } else { st.sound.volume }, Some(g::SPEAKER), "System volume", Slide::Volume);
            a.cut_top(10.);
            ui.text("App volume", a.cut_top(30.), 13., 600, c.dim);
            ui.out.body = Some((a, quick::session_height(st)));
        }
        Some(Tab::Players) if st.players.is_empty() => ui.center("Start playback in a media app", a, 14., 500, c.dim),
        Some(Tab::Players) => ui.out.body = Some((a, st.players.len() as f32 * 72.)),
        Some(Tab::Lyrics | Tab::Art) => unreachable!(),
        None => {}
    }
}
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if st.music.tab == Some(Tab::Mixer) {
        return quick::sessions(ui, a);
    }
    for (idx, p) in st.players.iter().enumerate() {
        let row = a.cut_top(72.).inset(0., 4.);
        let selected = st.track.as_ref().is_some_and(|t| t.key == p.key);
        ui.p.fill(row, 16., if selected { c.accent.alpha(0.18) } else { c.track });
        let mut r = row.inset(12., 0.);
        let keys = r.cut_right(136.);
        let mut label = name(st, &p.app);
        if st.players.iter().filter(|x| x.app == p.app).nth(1).is_some() {
            label.push_str(&format!(" · {}", 1 + st.players[..idx].iter().filter(|x| x.app == p.app).count()));
        }
        ui.spot(r, &label, 12., Act::Music(Action::Pick(p.key)));
        ui.picture(&IconRef::App(p.app.clone()), r.cut_left(44.).center(32., 32.));
        r.cut_left(6.);
        r.cut_top(10.);
        ui.text(&label, r.cut_top(24.), 14., 600, c.text);
        ui.text(
            match (p.playing, selected) {
                (true, true) => "Playing · Selected",
                (false, true) => "Paused · Selected",
                (true, false) => "Playing",
                _ => "Paused",
            },
            r.cut_top(19.),
            12.,
            500,
            if selected { c.accent } else { c.dim },
        );
        let cmd = |b| Cmd::Preview(p.key, b);
        home::transport_keys(
            ui,
            keys,
            p.playing,
            p.can_prev.then(|| cmd(Button::Previous)),
            p.can_play_pause.then(|| cmd(if p.playing { Button::Pause } else { Button::Play })),
            p.can_next.then(|| cmd(Button::Next)),
        );
    }
}

pub(super) fn lyrics_button(ui: &mut Ui, r: Rect, on: bool) {
    let c = ui.c;
    if on {
        ui.p.fill(r, 12., c.accent.alpha(0.18));
    }
    let ink = if on { c.accent } else { c.text };
    ui.p.icon('\u{E8BD}', r, 18., ink);
    for dx in [-3., 0., 3.] {
        ui.p.circle(r.cx() + dx, r.cy() - 1.5, 0.95, ink);
    }
    ui.spot(r, "Lyrics", 10., Act::Music(Action::Show(Some(if on { Tab::Art } else { Tab::Lyrics }))));
}

fn bar(ui: &mut Ui, r: Rect, label: &str, v: f32, slide: Option<Slide>) {
    let ink = ui.c.text;
    let v = v.clamp(0., 1.);
    let rail = r.center(r.w, 5.);
    ui.p.fill(rail, 2.5, ink.alpha(0.21));
    if v > 0. {
        ui.p.fill(rect(rail.x, rail.y, rail.w * v, 5.), 2.5, ink.alpha(0.94));
    }
    if let Some(slide) = slide {
        let s = ui.spot(r, label, 0., Act::Slide(slide));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
}

fn player(ui: &mut Ui) {
    use smooth_core::date::countdown;
    let (st, c) = (ui.st, ui.c);
    let lyrics_on = st.music.tab == Some(Tab::Lyrics);
    let area = ui.p.area();
    let tint = super::bar::music_color(st);
    ui.p.fill_gradient(area, 28., &[(0., tint.alpha(0.21)), (0.78, tint.alpha(0.13)), (1., tint.alpha(0.03))], false);
    let mut a = area.inset(30., 10.);
    let mut top = a.cut_top(48.);
    ui.icon_button(top.cut_left(32.), '\u{E76B}', "Back", Act::Music(Action::Show(None)));
    let Some(t) = &st.track else {
        ui.center("Nothing playing", a, 16., 600, c.dim);
        return;
    };
    if lyrics_on && st.cfg.home.lyrics {
        ui.spot(top.cut_right(86.), "Disable lyrics", 10., Act::Music(Action::Enable(false)));
        ui.right("Turn off lyrics", rect(top.x + top.w, top.y, 86., top.h), 12., 500, c.dim);
        if st.music.browse.is_some() {
            ui.button(top.cut_right(75.).center(74., 30.), None, "Live", Kind::Quiet, Act::Music(Action::Follow));
        }
    }
    let nav = a.cut_bottom(44.);
    let mut vol = a.cut_bottom(44.);
    let mut keys = a.cut_bottom(68.);
    let mut timer = a.cut_bottom(42.);
    let now = st.music.position(t);
    bar(ui, timer.cut_top(22.), "Position", if t.duration > 0. { (now / t.duration) as f32 } else { 0. }, t.can_seek.then_some(Slide::Seek));
    ui.text(&countdown(now as i64), timer, 12., 500, c.dim);
    ui.right(&format!("-{}", countdown((t.duration - now).max(0.) as i64)), timer, 12., 500, c.dim);
    ui.icon_button(vol.cut_left(28.), g::MUTE, "Mute", Act::Mute);
    ui.p.icon(g::VOLUME[3], vol.cut_right(28.), 18., c.dim);
    bar(ui, vol, "Volume", if st.sound.muted { 0. } else { st.sound.volume }, Some(Slide::Volume));
    keys = keys.center(keys.w.min(288.), 54.);
    for (i, (glyph, cmd, label, enabled)) in [
        (g::PREV, Cmd::Prev, "Previous", t.can_prev),
        (if t.playing { g::PAUSE } else { g::PLAY }, Cmd::Toggle, if t.playing { "Pause" } else { "Play" }, true),
        (g::NEXT, Cmd::Next, "Next", t.can_next),
    ]
    .into_iter()
    .enumerate()
    {
        let r = rect(keys.cx() + (i as f32 - 1.) * keys.w / 3. - 26., keys.y, 52., 52.);
        ui.p.icon(glyph, r, if i == 1 { 28. } else { 23. }, if enabled { c.text } else { c.faint });
        if enabled {
            ui.spot(r, label, 26., Act::Media(cmd));
        }
    }
    let button = |i: f32| rect(nav.x + i * (nav.w - 42.) / 3., nav.cy() - 21., 42., 42.);
    lyrics_button(ui, button(1.), lyrics_on);
    ui.icon_button(button(2.), g::HEADPHONES, "Volume and players", Act::Music(Action::Show(Some(Tab::Mixer))));
    for (i, glyph, label, cmd, on) in [
        (0., '\u{E8B1}', "Shuffle", t.shuffle.map(|v| Cmd::Shuffle(t.key, !v)), t.shuffle == Some(true)),
        (
            3.,
            if t.repeat == Some(1) { '\u{E8ED}' } else { '\u{E8EE}' },
            "Repeat",
            t.repeat.map(|v| {
                Cmd::Repeat(
                    t.key,
                    match v {
                        0 => 2,
                        2 => 1,
                        _ => 0,
                    },
                )
            }),
            t.repeat.unwrap_or_default() != 0,
        ),
    ] {
        let r = button(i);
        if on {
            ui.p.fill(r, 12., c.accent.alpha(0.18));
        }
        ui.p.icon(
            glyph,
            r,
            19.,
            if on {
                c.accent
            } else if cmd.is_some() {
                c.dim
            } else {
                c.faint
            },
        );
        if let Some(cmd) = cmd {
            let state = match cmd {
                Cmd::Repeat(..) => match t.repeat {
                    Some(1) => "One",
                    Some(2) => "All",
                    _ => "Off",
                },
                _ if on => "On",
                _ => "Off",
            };
            let s = ui.spot(r, label, 10., Act::Media(cmd));
            s.detail = state.into();
            s.tip = Some(format!("{label} · {state}"));
        }
    }
    let progress = st.music.art.as_ref().map_or(if lyrics_on { 1. } else { 0. }, |v| v.value(std::time::Instant::now())).clamp(0., 1.02);
    let large = a.w.min((a.h - 64.).max(48.));
    let small = 62f32.min(large);
    let side = large + (small - large) * progress;
    let cover = rect(a.x + (a.w - large) * 0.5 * (1. - progress), a.y, side, side);
    if let Some((_, image, _)) = &st.cover {
        ui.p.image(image, cover, 16. - progress * 3., 1.);
    } else {
        ui.p.fill(cover, 14., c.track);
        ui.picture(&IconRef::App(t.app.clone()), cover.center(side * 0.6, side * 0.6));
    }
    ui.spot(cover, "Toggle lyrics", 14., Act::Music(Action::Show(Some(if lyrics_on { Tab::Art } else { Tab::Lyrics }))));
    let x = a.x + (small + 18.) * progress;
    let y = a.y + (large + 12.) * (1. - progress) + progress * 8.;
    ui.text(&t.title, rect(x, y, a.w - (x - a.x), 25.), 18., 700, c.text);
    ui.text(&t.artist, rect(x, y + 24., a.w - (x - a.x), 21.), 15., 500, c.dim);
    if lyrics_on {
        a.cut_top((side + 25.).max(y - a.y + 55.).min(a.h));
        if a.h > 95. {
            lyrics(ui, a);
        }
    }
}

fn lyrics(ui: &mut Ui, a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if !st.cfg.home.lyrics {
        let mut b = a.center(a.w, 144.);
        ui.center("Synced lyrics", b.cut_top(38.), 19., 600, c.text);
        ui.center("While Lyrics is open, Smooth sends the track title", b.cut_top(21.), 13., 400, c.dim);
        ui.center("and artist to LRCLIB to find timed lines.", b.cut_top(21.), 13., 400, c.dim);
        b.cut_top(20.);
        ui.button(b.center(170., 38.), None, "Enable lyrics", Kind::Primary, Act::Music(Action::Enable(true)));
        return;
    }

    let Some(t) = st.track.as_ref().filter(|_| st.music.song.is_some()) else { return ui.center("Waiting for track details", a, 14., 500, c.dim) };
    match &st.music.lyrics {
        None => ui.center("Finding lyrics…", a, 14., 500, c.dim),
        Some(Err(msg)) => {
            let mut b = a.center(a.w, 88.);
            ui.center(msg, b.cut_top(40.), 15., 500, c.text);
            ui.button(b.center(100., 32.), None, "Retry", Kind::Normal, Act::Music(Action::Retry));
        }
        Some(Ok(rows)) => {
            let idx = crate::lyrics::index(rows, st.music.lyric_position(t, std::time::Instant::now()));
            let pos = st.music.line.as_ref().map_or(idx.map_or(-1., |i| i as f32), |line| line.value(std::time::Instant::now()));
            ui.p.clip(a);
            let at = (pos.max(0.) as usize).min(rows.len().saturating_sub(1));
            let start = at.saturating_sub(5);
            let mut y = a.y + a.h * 0.23;
            let mut blocks = vec![];
            for (i, line) in rows.iter().enumerate().skip(start).take(15) {
                let mut parts = Vec::new();
                let mut part = String::new();
                for word in line.text.split_whitespace() {
                    let candidate = if part.is_empty() { word.to_owned() } else { format!("{part} {word}") };
                    if !part.is_empty() && ui.p.measure(&candidate, 23., 700) > a.w - 2. {
                        parts.push(part);
                        part = word.to_owned();
                    } else {
                        part = candidate;
                    }
                }
                parts.push(part);
                let h = parts.len() as f32 * 30. + 17.;
                if i < at {
                    y -= h;
                } else if i == at {
                    y -= (pos - at as f32) * h;
                }
                blocks.push((i, line, parts, h));
            }
            for (i, line, parts, h) in blocks {
                let top = y.max(a.y);
                let bottom = (y + h).min(a.y + a.h);
                for part in parts {
                    let cy = y + 15.;
                    let fade = ((cy - a.y).min(a.y + a.h - cy) / 42.).clamp(0., 1.);
                    let ink = c.text.alpha(fade * if idx == Some(i) { 1. } else { 0.38 });
                    if fade > 0. {
                        ui.text(&part, rect(a.x, y, a.w, 30.), 23., 700, ink);
                    }
                    y += 30.;
                }
                if t.can_seek && bottom - top > 5. {
                    ui.spot(rect(a.x, top, a.w, bottom - top), "Seek to line", 10., Act::Music(Action::Seek(t.key, line.ms))).glow = None;
                }
                y += 17.;
            }
            ui.p.unclip();
        }
    }
}
