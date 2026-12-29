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
        Some(Tab::Lyrics) => lyrics(ui, a),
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
fn lyrics(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if !st.cfg.home.lyrics {
        let mut b = a.center(a.w, 144.);
        ui.center("Synced lyrics", b.cut_top(38.), 19., 600, c.text);
        ui.center("While Lyrics is open, Smooth sends the track title", b.cut_top(21.), 14., 400, c.dim);
        ui.center("and artist to LRCLIB to find timed lines.", b.cut_top(21.), 14., 400, c.dim);
        b.cut_top(20.);
        ui.button(b.center(170., 38.), None, "Enable lyrics", Kind::Primary, Act::Music(Action::Enable(true)));
        return;
    }
    let mut foot = a.cut_bottom(32.);
    ui.button(foot.cut_right(88.), None, "Turn off", Kind::Normal, Act::Music(Action::Enable(false)));
    ui.text("Lyrics from LRCLIB", foot, 12., 500, c.dim);
    a.cut_bottom(8.);
    let Some(t) = st.track.as_ref().filter(|_| st.music.song.is_some()) else { return ui.center("Waiting for track details", a, 14., 500, c.dim) };
    match &st.music.lyrics {
        None => ui.center("Finding lyrics…", a, 14., 500, c.dim),
        Some(Err(msg)) => {
            let mut b = a.center(a.w, 88.);
            ui.center(msg, b.cut_top(40.), 15., 500, c.text);
            ui.button(b.center(100., 32.), None, "Retry", Kind::Normal, Act::Music(Action::Retry));
        }
        Some(Ok(rows)) => {
            let idx = crate::lyrics::index(rows, t.now());
            let pos = st.music.line.as_ref().map_or(idx.map_or(-1., |i| i as f32), |line| line.value(std::time::Instant::now()));
            ui.p.clip(a);
            let start = (pos as usize).saturating_sub(3);
            for (i, line) in rows.iter().enumerate().skip(start).take(8) {
                let d = i as f32 - pos;
                let r = rect(a.x, a.cy() + d * 46. - 22., a.w, 44.);
                let weight = (1. - d.abs()).max(0.);
                let ink = c.dim.mix(c.text, weight).alpha((1. - 0.26 * d.abs()).clamp(0., 1.));
                ui.center(&line.text, r, 15. + weight * 5., 600, ink);
                if t.can_seek && r.y >= a.y && r.y + r.h <= a.y + a.h {
                    ui.spot(r, "Seek to line", 10., Act::Music(Action::Seek(t.key, line.ms)));
                }
            }
            ui.p.unclip();
        }
    }
}
