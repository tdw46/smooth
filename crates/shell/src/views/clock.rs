use crate::{
    clock::{Action as A, Page},
    state::Act,
    ui::*,
};
use smooth_core::{
    alarms::Repeat,
    color::{rgb, Color},
    date::minutes,
    rect, Rect,
};
use std::time::Instant;
fn act(a: A) -> Act {
    Act::Clock(a)
}
pub fn size(page: Page, ctx: Ctx) -> (f32, f32) {
    let h: f32 = match page {
        Page::Editor => 534.,
        Page::Sources => 420.,
        Page::Downloads => 542.,
        _ => 570.,
    };
    (if matches!(page, Page::Downloads | Page::Sources) { 448f32 } else { 404f32 }.min(ctx.w - 24.), h.min(ctx.h - 48.))
}
fn reveal(ui: &Ui) -> f32 {
    ui.st.clock_panel.entrance.map_or(1., |v| v.value(Instant::now()).clamp(0., 1.03))
}
fn switch(ui: &mut Ui, r: Rect, pad: f32, on: bool, label: &str, action: A) {
    let c = ui.c;
    let (w, h) = if matches!(action, A::Toggle(_)) { (55., 30.) } else { (42., 24.) };
    let t = rect(r.right() - pad - w, r.cy() - h / 2., w, h);
    let v = ui.st.clock_panel.control.filter(|(a, _)| *a == action).map_or(1., |(_, v)| v.value(Instant::now()));
    let x = if on { v } else { 1. - v };
    ui.p.fill(t, h / 2., c.text.alpha(0.25).mix(rgb(0x34c736), x.clamp(0., 1.)));
    ui.p.circle(t.x + h / 2. + (w - h) * x, t.cy(), h / 2. - 2.4, Color::WHITE);
    ui.spot(r, label, 14., act(action)).role = Role::Toggle(on);
}
fn badge(ui: &Ui, r: Rect, glyph: char, col: Color) {
    ui.p.fill(r, r.w * 0.36, col.alpha(0.15));
    ui.p.icon(glyph, r, 17., col);
}
pub fn download_ring(ui: &Ui, r: Rect, progress: Option<f32>, col: Color) {
    let radius = r.w * 0.435;
    if let Some(v) = progress {
        ui.p.ring(r.cx(), r.cy(), radius, (radius * 0.17).max(2.2), v, col, ui.c.track);
    } else {
        for i in 0..12 {
            let f = i as f32 / 12.;
            ui.p.arc(r.cx(), r.cy(), radius, 2., f, f + 0.036, col.alpha(0.72));
        }
    }
    ui.p.icon(g::DOWNLOAD, r, r.w * 0.42, col);
}
fn relative(now: i64, at: i64) -> String {
    let d = (at - now).max(0) / 60;
    if d >= 1440 {
        format!("In {}d {}h", d / 1440, d / 60 % 24)
    } else if d >= 60 {
        format!("In {}h {}m", d / 60, d % 60)
    } else {
        format!("In {d} min")
    }
}

fn amber(ui: &Ui) -> Color {
    if ui.c.dark {
        rgb(0xff9f0a)
    } else {
        rgb(0xb64e00)
    }
}
fn glass(ui: &Ui, r: Rect, alpha: f32) {
    let t = ui.c.text;
    let radius = if r.w == r.h { r.h * 0.5 } else { (r.h * 0.5).min(31.) };
    ui.p.fill_gradient(r, radius, &[(0., t.alpha(alpha + 0.025)), (1., t.alpha(alpha - 0.018))], false);
    ui.p.stroke(r.inset(0.5, 0.5), radius, 1., t.alpha(alpha + 0.036));
}
fn round_icon(ui: &mut Ui, r: Rect, glyph: char, name: &str, a: A) {
    if matches!(a, A::Edit(None) | A::Save) {
        ui.p.fill(r, r.w / 2., rgb(0xff9f0a));
    } else {
        glass(ui, r, 0.115);
    }
    let (x, y) = (r.cx(), r.cy());
    match a {
        A::Back => {
            for s in [-1., 1.] {
                ui.p.line((x - 4.6, y + s * 0.75), (x + 3.1, y - s * 7.1), 2.25, ui.c.text);
            }
        }
        A::Edit(None) => {
            ui.p.line((x - 9., y), (x + 9., y), 2.25, Color::WHITE);
            ui.p.line((x, y - 9.), (x, y + 9.), 2.25, Color::WHITE);
        }
        A::Show(Page::Downloads) => {
            ui.p.line((x, y - 10.), (x, y + 4.), 2., ui.c.text);
            for s in [-1., 1.] {
                ui.p.line((x - s * 0.6, y + 4.5), (x + s * 6.6, y - 2.7), 2., ui.c.text);
            }
            ui.p.line((x - 8., y + 8.), (x + 8., y + 8.), 2., ui.c.text);
        }
        _ => ui.p.icon(glyph, r, 19., Color::WHITE),
    }
    ui.spot(r, name, r.w / 2., act(a)).tip = Some(name.into());
}
fn dial(ui: &Ui, r: Rect) {
    let rad = r.w / 2.;
    let white = Color::WHITE;
    let orange = rgb(0xff9f0a);
    let center = (r.cx(), r.cy());
    let point = |turn: f32, d: f32| {
        let (s, c) = (turn * std::f32::consts::TAU).sin_cos();
        (r.cx() + s * rad * d, r.cy() - c * rad * d)
    };
    ui.p.circle(r.cx(), r.cy(), rad, rgb(0x08080b).alpha(0.96));
    ui.p.arc(r.cx(), r.cy(), rad, 1., 0., 1., white.alpha(0.23));
    ui.p.arc(r.cx(), r.cy(), rad - 2., 2., 0., 1., white.alpha(0.04));
    for i in 1..=60 {
        let turn = i as f32 / 60.;
        let major = i % 5 == 0;
        ui.p.line(point(turn, if major { 0.87 } else { 0.89 }), point(turn, 0.94), if major { 2.25 } else { 1. }, white);
        if major {
            let (x, y) = point(turn, 0.735);
            ui.center(&(i / 5).to_string(), rect(x - rad * 0.19, y - rad * 0.16, rad * 0.38, rad * 0.32), rad * 0.196, 500, white);
        }
    }
    let time = ui.st.now.rem_euclid(43200) as f32;
    for (period, length, width, ink) in [(43200., 0.50, 6.6, white), (3600., 0.84, 4.2, white), (60., 0.9, 2.1, orange)] {
        let t = if period == 3600. { time - time % 60. } else { time };
        let end = point(t % period / period, length);
        ui.p.line(center, end, width, ink);
        ui.p.circle(end.0, end.1, width / 2., ink);
    }
    ui.p.circle(r.cx(), r.cy(), 7., white);
    ui.p.circle(r.cx(), r.cy(), 3.6, orange);
}
fn clock_face(ui: &Ui, mut a: Rect) {
    use smooth_core::i18n::{capital, long_date};
    a.cut_bottom(12.);
    let date = a.cut_bottom(29.);
    let time = a.cut_bottom(60.);
    let d = a.w.min(a.h).min(280.) * (0.91 + 0.09 * reveal(ui));
    if d > 30. {
        dial(ui, a.center(d, d));
    }
    ui.center(&ui.st.clock(minutes(ui.st.now)), time, 47., 700, ui.c.text);
    ui.center(&capital(&long_date(ui.st.today())), date, 19., 400, ui.c.text);
}
fn tab_icon(ui: &Ui, page: Page, r: Rect, ink: Color, selected: bool) {
    let (x, y) = (r.cx(), r.cy());
    let w = if selected { 2.5 } else { 1.75 };
    let line = |a, b| ui.p.line(a, b, w, ink);
    let radius = if page == Page::Timers { 10.7 } else { 11.6 };
    ui.p.arc(x, y, radius, w, 0., 1., ink);
    if page == Page::Timers {
        line((x - 3.6, y - 13.8), (x + 3.6, y - 13.8));
        line((x, y - 13.8), (x, y - 11.));
        line((x, y), (x - 4.5, y - 6.));
        line((x + 8., y - 10.8), (x + 10.5, y - 8.3));
    } else {
        line((x, y - 8.), (x, y + 0.8));
        line((x, y), (x + 5.6, y));
        if page == Page::Alarms {
            for side in [-1., 1.] {
                line((x + side * 6., y + 9.5), (x + side * 9.2, y + 13.));
                let start = if side < 0. { 0.72 } else { 0.025 };
                ui.p.arc(x + side * 8.5, y - 8., 4.7, w, start, start + 0.255, ink);
            }
        }
    }
}
fn tabs(ui: &mut Ui, r: Rect, page: Page) {
    glass(ui, r, 0.065);
    let a = r.inset(7., 7.);
    let at = ui.st.clock_panel.selection.map_or(page.tab().unwrap_or_default(), |v| v.value(Instant::now()).clamp(-0.03, 2.03));
    glass(ui, rect(a.x + a.w * at / 3., a.y, a.w / 3., a.h), 0.142);
    for (i, (p, label)) in [(Page::Local, "Clock"), (Page::Alarms, "Alarms"), (Page::Timers, "Timers")].into_iter().enumerate() {
        let w = a.w / 3.;
        let b = rect(a.x + w * i as f32, a.y, w, a.h);
        let selected = p == page;
        let ink = if selected { amber(ui) } else { ui.c.text };
        let mut content = b.inset(0., 3.);
        tab_icon(ui, p, content.cut_top(31.), ink, selected);
        ui.center(label, content, 15., 500, ink);
        ui.spot(b, label, 28., act(A::Show(p))).role = Role::Radio(selected);
    }
}
pub fn draw(ui: &mut Ui, page: Page) {
    let clock = &ui.st.clock_panel;
    let mut a = ui.p.area().inset(15., 13.);
    let header = a.cut_top(44.);
    let mut nav = header.inset(6., 2.);
    round_icon(ui, nav.cut_left(40.), g::LEFT, "Back", A::Back);
    if matches!(page, Page::Downloads | Page::Sources) {
        ui.center(if page == Page::Sources { "Download sources" } else { "Downloads" }, header.inset(50., 0.), 20., 600, ui.c.text);
        if page == Page::Sources {
            return sources(ui, a);
        }
        return downloads(ui, a);
    }
    let editing = page == Page::Editor;
    if editing {
        round_icon(ui, nav.cut_right(40.), g::CHECK, "Save alarm", A::Save);
    } else {
        round_icon(ui, nav.cut_right(40.), g::DOWNLOAD, "Downloads", A::Show(Page::Downloads));
        tabs(ui, a.cut_bottom(73.), page);
    }
    let mut title = a.cut_top(47.).inset(6., 0.);
    if page == Page::Alarms {
        round_icon(ui, title.cut_right(40.).center(39., 39.), g::ADD, "Add alarm", A::Edit(None));
    }
    let label = match page {
        Page::Local => "Clock",
        Page::Timers => "Timers",
        Page::Alarms => "Alarms",
        _ if clock.editing.is_some() => "Edit Alarm",
        _ => "Add Alarm",
    };
    ui.text(label, title.offset(2., 0.), 35., 700, ui.c.text);
    if page != Page::Alarms {
        a = a.offset(0., (1. - reveal(ui)) * 9.);
    }
    match page {
        Page::Local => clock_face(ui, a),
        Page::Alarms => {
            let cfg = &clock.cfg;
            if cfg.ringing.is_some() {
                let mut b = a.cut_top(44.).inset(4., 3.);
                ui.button(b.cut_right(90.), None, "Dismiss", Kind::Primary, act(A::Dismiss(false)));
                b.cut_right(6.);
                ui.button(b.cut_right(100.), None, "Snooze 9m", Kind::Normal, act(A::Dismiss(true)));
                ui.text("Ringing", b, 16., 600, amber(ui));
            } else if let Some(at) = cfg.snooze {
                let mut b = a.cut_top(44.).inset(4., 3.);
                ui.button(b.cut_right(82.), None, "Cancel", Kind::Normal, act(A::CancelSnooze));
                ui.text(&format!("Snoozed until {}", ui.st.clock(minutes(at))), b, 15., 500, amber(ui));
            }
            if cfg.alarms.is_empty() {
                ui.empty(a, g::BELL, "No alarms", "Click + to add an alarm");
            } else {
                ui.out.body = Some((a.inset(12., 0.), cfg.alarms.len() as f32 * 105.));
            }
        }
        Page::Timers => timers(ui, a),
        Page::Editor => editor(ui, a),
        _ => {}
    }
}
fn alarm_rows(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    for (i, alarm) in st.clock_panel.cfg.alarms.iter().enumerate() {
        let mut row = a.cut_top(105.);
        if i > 0 {
            ui.p.fill(rect(row.x, row.y, row.w, 0.9), 0., c.text.alpha(0.22));
        }
        let time = st.clock(alarm.minute);
        let on = alarm.next.is_some();
        switch(ui, row.cut_right(70.), 0., on, &format!("Alarm {time}"), A::Toggle(i));
        ui.spot(row, "Edit alarm", 12., act(A::Edit(Some(i)))).detail = time.clone();
        let (numbers, suffix) = time.split_once(' ').unwrap_or((&time, ""));
        let t = row.cut_top(69.);
        ui.text(numbers, t.offset(0., 4.), 56., 350, c.text);
        let mut tail = t;
        tail.cut_left(ui.p.measure(numbers, 56., 350) + 8.);
        ui.text(suffix, tail.offset(0., 10.), 39., 400, c.text);
        ui.text(if alarm.repeat == Repeat::Daily { "Every day" } else { alarm.repeat.label() }, row.cut_top(24.).offset(0., -2.), 17., 400, c.text);
    }
}

fn picker(ui: &mut Ui, r: Rect, timer: bool) {
    let clock = &ui.st.clock_panel;
    let h24 = ui.st.h24();
    let value = if timer { clock.duration() } else { clock.draft.minute };
    let units: &[i64] = if timer {
        &[3600, 60, 1]
    } else if h24 {
        &[60, 1]
    } else {
        &[60, 1, 720]
    };
    glass(ui, r.center(r.w, 44.), 0.147);
    let pitch = crate::clock::PITCH;
    let w = (r.w - 18.) / units.len() as f32;
    ui.p.clip(r);
    for (i, &unit) in units.iter().enumerate() {
        let x = r.x + 9. + i as f32 * w;
        let period = unit == 720;
        let base = if period {
            2
        } else if i != 0 {
            60
        } else if timer || h24 {
            24
        } else {
            12
        };
        let current = value / unit % base;
        let offset = clock.offset(unit);
        let suffix = if timer { ["hours", "min", "sec"][i] } else { "" };
        for step in -5i64..=5 {
            let d = step as f32 + offset;
            if d.abs() > 2.6 {
                continue;
            }
            let n = (current + step).rem_euclid(base);
            let selected = (1. - d.abs()).max(0.);
            let alpha = (1. - d.abs() * 0.43).max(0.) + 0.16 * (d.abs() - 1.).clamp(0., 1.);
            if period && !(0..=1).contains(&(current + step)) {
                continue;
            }
            let b = rect(x, r.cy() + d * pitch - pitch * 0.5, w, pitch);
            let label = if period {
                if n == 0 {
                    "AM".into()
                } else {
                    "PM".into()
                }
            } else if timer {
                if d.abs() < 0.5 {
                    format!("{n} {suffix}")
                } else {
                    n.to_string()
                }
            } else if i == 0 && !h24 {
                if n == 0 {
                    "12".into()
                } else {
                    n.to_string()
                }
            } else {
                format!("{n:02}")
            };
            let size = (22. + selected * 1.5).min((w - 3.) * 23.5 / ui.p.measure(&label, 23.5, 500).max(1.));
            ui.center(&label, b, size, 500, ui.c.text.alpha(alpha));
        }
        for step in -2..=2 {
            let b = rect(x, r.cy() + (step as f32 - 0.5) * pitch, w, pitch);
            let name = if timer { ["hours", "minutes", "seconds"][i] } else { ["hour", "minute", "period"][i] };
            let hit = ui.spot(b, &format!("Set {name}"), 0., act(A::Roll(unit, if period && !(0..=1).contains(&(current + step)) { 0 } else { step })));
            hit.detail = if period {
                if current == 0 {
                    "AM".into()
                } else {
                    "PM".into()
                }
            } else {
                current.to_string()
            };
        }
    }
    ui.p.unclip();
}
fn editor(ui: &mut Ui, mut a: Rect) {
    let clock = &ui.st.clock_panel;
    let mut alarm = clock.draft;
    picker(ui, a.cut_top(196.).inset(5., 0.), false);
    a.cut_top(12.);
    ui.text("Repeat", a.cut_top(26.), 16., 600, ui.c.text);
    a.cut_top(6.);
    ui.segments(a.cut_top(42.), &Repeat::ALL.map(|v| (v.label().into(), v == alarm.repeat, act(A::Repeat(v)))));
    alarm.set(ui.st.now, true);
    ui.center(&format!("{}  ·  {}", ui.st.clock(alarm.minute), relative(ui.st.now, alarm.next.unwrap_or(ui.st.now))), a.cut_top(48.), 15., 500, ui.c.dim);
    if let Some(i) = clock.editing {
        let r = a.cut_top(42.);
        glass(ui, r, 0.09);
        ui.center("Delete Alarm", r, 16., 600, rgb(0xff5148));
        ui.spot(r, "Delete alarm", 21., act(A::Delete(i)));
    }
}
fn timers(ui: &mut Ui, mut a: Rect) {
    use smooth_core::date::countdown;
    let (st, c) = (ui.st, ui.c);
    let timer = st.timer.as_ref();
    let length = st.clock_panel.duration();
    let green = rgb(0x28b936);
    let extra = (a.h - 180. - 94.).max(0.);
    let presets = a.cut_bottom(extra.min(if timer.is_none() { 84. } else { 38. }));
    let buttons = a.cut_bottom((a.h - 180.).clamp(66., 104.));
    let diameter = 84f32.min(buttons.h).min(a.w * 0.32);
    let cancel = buttons.center(diameter, diameter).offset(-a.w * 0.20, 0.);
    let start = buttons.center(diameter, diameter).offset(a.w * 0.20, 0.);
    let (action, label, color) = if let Some(t) = timer {
        let left = t.left().as_secs_f32();
        let radius = (a.h.min(a.w) * 0.5 - 10.).max(0.);
        ui.p.ring(a.cx(), a.cy(), radius, 7., left / t.total.max(1) as f32, amber(ui), c.track);
        let value = countdown(left.ceil() as i64);
        ui.center(&value, a, if value.len() > 5 { 43. } else { 60. }, 300, c.text);
        ui.center(
            if t.focus {
                "Focus"
            } else if t.paused.is_some() {
                "Paused"
            } else {
                "Remaining"
            },
            a.center(150., 24.).offset(0., -50.),
            15.,
            500,
            c.dim,
        );
        if t.paused.is_none() {
            (Act::TimerPause, "Pause", rgb(0xff9500))
        } else {
            (Act::TimerPause, "Resume", green)
        }
    } else {
        picker(ui, a.inset(4., 0.), true);
        let w = presets.w * 0.23;
        for (i, n) in [5, 15, 30].into_iter().enumerate() {
            if presets.h < 36. {
                break;
            }
            let b = rect(presets.x + a.w / 2. - w / 2. + (i as f32 - 1.) * a.w * 0.28, presets.y + (presets.h - 36.).min(15.), w, 36.);
            let s = format!("{n} min");
            glass(ui, b, 0.11);
            ui.center(&s, b, 16., 500, c.text);
            ui.spot(b, &s, 18., act(A::Preset(n * 60)));
        }
        (Act::Timer(length), "Start", green)
    };
    glass(ui, cancel, 0.18);
    ui.center("Cancel", cancel, 18., 600, c.text);
    ui.spot(cancel, "Cancel", diameter / 2., if timer.is_some() { Act::TimerStop } else { act(A::Back) });
    let active = timer.is_some() || length > 0;
    ui.p.fill_gradient(start, diameter / 2., &[(0., color), (1., color.mix(rgb(0x004100), 0.25))], false);
    ui.p.stroke(start.inset(0.5, 0.5), diameter / 2., 1., Color::WHITE.alpha(0.18));
    if !active {
        ui.p.fill(start, diameter / 2., c.solid.alpha(0.68));
    }
    ui.center(label, start, if label == "Resume" { 17. } else { 20. }, 600, Color::WHITE);
    if active {
        ui.spot(start, label, diameter / 2., action);
    }
}

fn downloads(ui: &mut Ui, mut a: Rect) {
    let clock = &ui.st.clock_panel;
    let c = ui.c;
    a.cut_top(14.);
    let hero = a.cut_top(112.);
    let accent = rgb(0x55cddd).mix(c.accent, 0.17);
    ui.p.fill_gradient(hero, 19., &[(0., accent.alpha(0.23)), (1., c.card)], true);
    ui.p.stroke(hero, 19., 1., accent.alpha(0.18));
    let mut inner = hero.inset(16., 14.);
    let art = inner.cut_left(82.);
    inner.cut_left(17.);
    let mut head = inner.cut_top(20.);
    ui.p.icon(g::DOWNLOAD, head.cut_left(16.), 13., accent);
    head.cut_left(5.);
    inner.cut_top(2.);
    let main = inner.cut_top(40.);
    let rows = &clock.data.rows;
    let active = rows.iter().filter(|t| !t.paused).count();
    let speed = rows.iter().map(|t| t.speed).fold(0u64, u64::saturating_add);
    let size = rows.iter().map(|t| t.bytes).fold(0u64, u64::saturating_add);
    let d = 66. + 6. * reveal(ui);
    if rows.is_empty() {
        badge(ui, art.center(64., 64.), g::DOWNLOAD, accent)
    } else {
        download_ring(ui, art.center(d, d), clock.progress(), accent);
    }
    ui.text("Download activity", head, 13., 600, c.text);
    let value = if rows.is_empty() {
        "All clear".into()
    } else if active == 0 {
        "Paused".into()
    } else if speed == 0 {
        format!("{active} active")
    } else {
        super::bar::speed(speed as f64)
    };
    ui.text(&value, main, 28., 600, c.text);
    let summary = if rows.is_empty() { "No active downloads".into() } else { format!("{} active  ·  {} paused  ·  {} received", active, rows.len() - active, bytes(size)) };
    ui.text(&summary, inner, 12.5, 400, c.dim);

    a.cut_top(12.);
    let mut row = a.cut_top(34.);
    ui.button(row.cut_right(108.), Some(g::SETTINGS), "Sources", Kind::Normal, act(A::Show(Page::Sources)));
    ui.text("Transfers", row, 14., 600, c.text);
    a.cut_top(8.);
    if rows.is_empty() {
        let (icon, line, hint) = if !clock.cfg.sources().contains(&true) {
            (g::DOWNLOAD, "Choose a source", "Enable a supported app in Sources")
        } else {
            (g::DOWNLOAD, "Nothing downloading", "Supported transfers appear here")
        };
        ui.empty(a, icon, line, hint);
    } else {
        ui.out.body = Some((a, rows.len() as f32 * 80.));
    }
}
pub fn body(ui: &mut Ui, page: Page) {
    let (st, c) = (ui.st, ui.c);
    let clock = &st.clock_panel;
    let mut a = ui.p.area().offset(0., (1. - reveal(ui)) * 9.);

    if page == Page::Alarms {
        alarm_rows(ui, a);
    } else if page == Page::Downloads {
        for t in &clock.data.rows {
            let r = a.cut_top(80.).inset(0., 3.);
            ui.p.fill(r, 16., c.card);
            let mut row = r.inset(12., 10.);
            let (glyph, ink) = match t.source {
                "Steam" => (g::APPS, rgb(0x76baff)),
                "qBittorrent" => (g::DOWNLOAD, rgb(0xb39aff)),
                _ => (g::GLOBE, rgb(0x59ddbc)),
            };
            badge(ui, row.cut_left(40.).center(38., 38.), glyph, ink);
            row.cut_left(11.);
            let mut name = row.cut_top(20.);
            let value = if t.paused { "Paused".into() } else { t.fraction().map_or("—".into(), super::bar::percent) };
            ui.right(&value, name.cut_right(55.), 12., 600, if t.paused { c.warn } else { c.text });
            ui.text(&t.name, name, 14., 600, c.text);
            row.cut_top(6.);
            let bar = row.cut_top(4.);
            ui.p.fill(bar, 2., c.track);
            if let Some(v) = t.fraction() {
                let w = bar.w * v * reveal(ui).min(1.);
                if w > 1. {
                    ui.p.fill(rect(bar.x, bar.y, w, 4.), 2., if t.paused { c.faint } else { ink });
                }
            }
            row.cut_top(5.);
            let mut parts = vec![t.source.to_string(), if t.total > 0 { format!("{} of {}", bytes(t.bytes), bytes(t.total)) } else { format!("{} received", bytes(t.bytes)) }];
            if t.speed > 0 && !t.paused {
                parts.push(super::bar::speed(t.speed as f64));
            }
            if let Some(s) = t.eta {
                parts.push(format!("{} left", smooth_core::date::countdown(s as i64)));
            }
            ui.text(&parts.join("  ·  "), row, 11.5, 400, c.dim);
        }
    }
}

fn sources(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let clock = &st.clock_panel;
    let items = [
        (g::GLOBE, "Edge, Chrome and Brave", "Active records in the local History database", rgb(0x59ddbc)),
        (g::APPS, "Steam", "Download counters in local app manifests", rgb(0x76baff)),
        (g::DOWNLOAD, "qBittorrent", "Local Web UI on 127.0.0.1:8080 without login", rgb(0xb39aff)),
    ];
    for (i, (g, name, detail, col)) in items.into_iter().enumerate() {
        let r = a.cut_top(86.).inset(0., 4.);
        ui.p.fill(r, 16., c.card);
        let on = clock.cfg.sources()[i];
        let mut row = r.inset(12., 8.);
        badge(ui, row.cut_left(36.).center(36., 36.), g, col);
        row.cut_left(10.);
        row.cut_right(45.);
        ui.text(name, row.cut_top(21.), 14., 600, c.text);
        ui.text(detail, row.cut_top(20.), 11.5, 400, c.dim);
        let ok = clock.data.available[i];
        let status = if !on {
            "Off"
        } else if ok {
            "Connected"
        } else if clock.pending {
            "Checking…"
        } else {
            "Unavailable"
        };
        ui.text(status, row, 11.5, 600, if ok && on { col } else { c.dim });
        switch(ui, r, 12., on, name, A::Source(i));
    }
    a.cut_top(10.);
    ui.center("Other sources are unsupported. No traffic estimates.", a.cut_top(22.), 12., 400, c.dim);
    ui.center("Transfer details stay in memory on this PC.", a.cut_top(20.), 12., 400, c.dim);
}
