//! Start and search are one panel: typing turns the first into the second.
use crate::calculator::{Action, Scope};
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

const PAD: f32 = 18.0;
const COLS: usize = 6;
const TILE: f32 = 92.0;
pub const ROWS: usize = 7;
const ROW: f32 = 50.0;
/// The card next to the results: its picture, names and button, and a line for everything else that can be done.
const CARD: f32 = 198.0;
const LINE: f32 = 34.0;

/// What is pinned in Start: the user's choice, or else the taskbar's pins.
pub fn pinned(st: &State) -> Vec<String> {
    match &st.cfg.bar.start_pins {
        Some(p) => p.clone(),
        None => st.pins().to_vec(),
    }
}
/// The apps listed below the pins.
fn listed(st: &State) -> &[smooth_platform::apps::App] {
    if st.cfg.search.all_apps {
        &st.apps
    } else {
        &[]
    }
}
fn searching(st: &State) -> bool {
    !st.draft(Field::Search).trim().is_empty()
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if st.pad.open {
        return (728.0f32.min(ctx.w - 24.), 494.0f32.min(ctx.h - 54.));
    }
    if searching(st) {
        let list = (st.results.len().min(ROWS) as f32 * ROW).max(CARD + 3.0 * LINE);
        // Enough for any of them, so that it stays as it is while going through the list.
        let list = st.results.iter().map(|h| CARD + h.more.len() as f32 * LINE).fold(list, f32::max);
        return (800.0f32.min(ctx.w - 24.0), PAD + 48.0 + 60.0 + list + 12.0 + 20.0 + PAD);
    }
    let pins = pinned(st).len().div_ceil(COLS).clamp(1, 3) as f32;
    let recent = if st.cfg.search.recent { st.recent.len().min(6).div_ceil(2) as f32 } else { 0.0 };
    // Pins, recent files and the beginning of all apps, so that it is clear there is more below.
    let apps = if listed(st).is_empty() { 0.0 } else { 34.0 + 2.4 * TILE };
    let list = 30.0 + pins * TILE + if recent > 0.0 { 34.0 + recent * 48.0 } else { 0.0 } + apps;
    (640.0, (PAD + 48.0 + 12.0 + list + 10.0 + 40.0 + PAD).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if st.pad.open {
        return super::calculator::draw(ui, a);
    }
    let mut top = a.cut_top(48.0);
    let calc = top.cut_right(48.);
    top.cut_right(8.);
    ui.p.fill(calc, 14., c.accent.alpha(0.18));
    ui.p.icon(g::CALC, calc, 20., if c.dark { c.accent.mix(c.text, 0.28) } else { c.text });
    ui.spot(calc, "Calculator", 14., Act::Calculate(Action::Open)).tip = Some("Calculator   Ctrl+K".into());
    ui.field(top, Field::Search, tr("Search apps, files and the web"), Some(g::SEARCH), 15.0);
    a.cut_top(12.0);
    if searching(st) {
        return results(ui, a);
    }
    let mut foot = a.cut_bottom(40.0);
    a.cut_bottom(10.0);
    let list = 30.0
        + pinned(st).len().div_ceil(COLS).max(1) as f32 * TILE
        + if recent(st) > 0 { 34.0 + recent(st).div_ceil(2) as f32 * 48.0 } else { 0.0 }
        + if listed(st).is_empty() { 0.0 } else { 34.0 + listed(st).len().div_ceil(COLS) as f32 * TILE };
    ui.out.body = Some((a, list));

    let me = foot.cut_left(260.0);
    let pic = rect(me.x, me.cy() - 15.0, 30.0, 30.0);
    ui.p.fill(pic, 15.0, c.accent);
    let name = if st.user.is_empty() { &st.cfg.general.name } else { &st.user };
    let initial: String = name.chars().next().unwrap_or('S').to_uppercase().collect();
    ui.center(&initial, pic, 13.5, 600, c.on_accent);
    ui.text(name, rect(pic.right() + 10.0, me.y, me.w - 40.0, me.h), 13.0, 600, c.text);
    ui.spot(me.inset(-4.0, 1.0), tr("Account settings"), 16.0, Act::Url("ms-settings:yourinfo".into()));
    for (gl, l, act) in [
        // Behind a menu, so that no single click turns the computer off.
        (g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
        (g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
        (g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
    ] {
        let b = foot.cut_right(40.0);
        ui.icon_button(b.center(36.0, 36.0), gl, l, act).tip = Some(l.into());
    }
}
fn recent(st: &State) -> usize {
    if st.cfg.search.recent {
        st.recent.len().min(6)
    } else {
        0
    }
}

fn tile(ui: &mut Ui, r: Rect, id: &str) {
    let name = ui.st.app_name(id);
    let q = r.inset(4.0, 3.0);
    ui.spot(q, &name, 16.0, Act::Launch(id.into())).alt = Act::Open(What::Menu(Menu::StartApp(id.into())));
    let key = ui.st.cfg.bar.icons.get(id).map_or(id, |s| s.as_str());
    ui.picture(&IconRef::App(key.into()), rect(q.cx() - 20.0, q.y + 12.0, 40.0, 40.0));
    ui.center(&name, rect(q.x + 5.0, q.bottom() - 28.0, q.w - 10.0, 20.0), 12.0, 400, ui.c.text);
}

pub fn body(ui: &mut Ui) {
    if ui.st.pad.open {
        return super::calculator::body(ui);
    }
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    ui.text(tr("Pinned"), a.cut_top(30.0).inset(6.0, 0.0), 13.0, 600, c.dim);
    let pins = pinned(st);
    if pins.is_empty() {
        ui.text(tr("Right-click an app to pin it here"), a.cut_top(TILE).inset(6.0, 0.0), 13.0, 400, c.faint);
    }
    for row in pins.chunks(COLS) {
        for (id, r) in row.iter().zip(a.cut_top(TILE).columns(COLS, 0.0)) {
            tile(ui, r, id);
        }
    }
    if recent(st) > 0 {
        ui.text(tr("Recent"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
        for row in st.recent[..recent(st)].chunks(2) {
            for ((name, path), mut r) in row.iter().zip(a.cut_top(48.0).columns(2, 6.0)) {
                r = r.inset(2.0, 2.0);
                ui.spot(r, name, 12.0, Act::Url(path.clone())).alt = Act::Open(What::Menu(Menu::File(path.clone())));
                r.cut_left(8.0);
                ui.picture(&IconRef::File(path.clone()), r.cut_left(28.0).center(26.0, 26.0));
                r.cut_left(10.0);
                ui.text(name, r, 12.5, 400, c.text);
            }
        }
    }
    // The list takes a moment after the start.
    if !listed(st).is_empty() {
        ui.text(tr("All apps"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
    }
    for row in listed(st).chunks(COLS) {
        for (app, r) in row.iter().zip(a.cut_top(TILE).columns(COLS, 0.0)) {
            tile(ui, r, &app.id);
        }
    }
}

fn picture(ui: &Ui, h: &Hit, r: Rect, preview: bool) {
    let (glyph, tint) = match &h.icon {
        IconRef::File(path) => {
            let full = preview.then(|| ui.st.icon(&format!("preview:{path}"))).flatten();
            if let Some(image) = full.or_else(|| ui.st.icon(path)) {
                ui.p.image_fit(&image, r, 1.);
                return;
            }
            if h.kind == tr("Folder") {
                (g::FOLDER, 0xb4a4ff)
            } else {
                let ext = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
                match ext.as_str() {
                    "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" => (g::PICTURE, 0xffaa85),
                    "csv" | "xls" | "xlsx" | "ods" => (g::FILE, 0x72e3bf),
                    _ => (g::FILE, 0x8dc7ff),
                }
            }
        }
        IconRef::Glyph(glyph) if h.kind == tr("Settings") => {
            let tone = match *glyph {
                g::WINDOW | g::SCREEN | g::POWER => 0xb6a4ff,
                g::KEYBOARD | g::SPEAKER => 0x75e2c1,
                g::APPS | g::DISK | g::BELL => 0xffb587,
                _ => 0x8dc7ff,
            };
            (*glyph, tone)
        }
        _ => return ui.picture(&h.icon, r),
    };
    let tint = smooth_core::color::rgb(tint);
    let ink = if ui.c.dark { tint } else { tint.mix(ui.c.text, 0.50) };
    let tile = r.center(r.h, r.h);
    ui.p.fill(tile, r.h * 0.28, ink.alpha(0.15));
    ui.p.icon(glyph, tile, r.h * 0.56, ink);
}

fn results(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut filters = a.cut_top(36.);
    let page = st.selected / ROWS;
    let pages = st.results.len().div_ceil(ROWS);
    if pages > 1 {
        let mut nav = filters.cut_right(132.);
        filters.cut_right(8.);
        let previous = (page + pages - 1) % pages;
        let next = (page + 1) % pages;
        ui.icon_button(nav.cut_left(36.), g::LEFT, "Previous results", Act::Calculate(Action::Select(previous * ROWS)));
        ui.icon_button(nav.cut_right(36.), g::RIGHT, "Next results", Act::Calculate(Action::Select(next * ROWS)));
        ui.center(&format!("{} / {}", page + 1, pages), nav, 12.5, 600, c.dim);
    }
    ui.segments(filters, &Scope::ITEMS.map(|(scope, label)| (label.into(), scope == st.pad.scope, Act::Calculate(Action::Filter(scope)))));
    a.cut_top(12.);
    let mut foot = a.cut_bottom(20.0);
    let chosen = st.results.get(st.selected);
    let copying = chosen.is_some_and(|h| matches!(h.act, Act::Calculate(Action::Enter)));
    let primary = if copying { tr("Copy") } else { tr("Open") };
    let shortcut = if chosen.is_some_and(|h| h.more.iter().any(|m| matches!(m.2, Act::Admin(_)))) { ("Ctrl + Enter", tr("As administrator")) } else { ("Ctrl + K", "Calculator") };
    for (key, what) in [("Enter", primary), shortcut, ("↑ ↓", tr("Choose")), ("Ctrl + 1–4", "Filter"), ("Esc", "Clear")] {
        let w = ui.p.measure(key, 11.0, 600) + 12.0;
        let k = foot.cut_left(w);
        ui.p.fill(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        let w = ui.p.measure(what, 11.5, 400) + 18.0;
        ui.text(what, foot.cut_left(w), 11.5, 400, c.faint);
    }
    a.cut_bottom(12.0);
    if st.results.is_empty() {
        let (title, hint) = match st.pad.scope {
            Scope::Files if st.pad.pending => ("Searching files…", st.draft(Field::Search)),
            Scope::Files if !st.cfg.search.files => ("File search is off", "Enable it in Settings → Start and search"),
            Scope::Files if st.draft(Field::Search).trim().chars().count() < 2 => ("Search files", "Type at least two characters"),
            _ => (tr("Nothing found"), st.draft(Field::Search)),
        };
        ui.empty(a, g::SEARCH, title, hint);
        return;
    }
    let mut side = a.cut_right(a.w * 0.4);
    a.cut_right(14.0);
    for (i, h) in st.results.iter().enumerate().skip(page * ROWS).take(ROWS) {
        let r = a.cut_top(ROW);
        let q = r.inset(0.0, 1.5);
        if i == st.selected {
            ui.out.ring = Some((q, 13.0));
        }
        let s = ui.spot(q, &format!("{}. {}", h.title, h.kind), 13.0, Act::Result(i));
        s.role = Role::Radio(i == st.selected);
        s.alt = match (&h.act, &h.icon) {
            (Act::Launch(id), _) => Act::Open(What::Menu(Menu::StartApp(id.clone()))),
            (_, IconRef::File(p)) => Act::Open(What::Menu(Menu::File(p.clone()))),
            _ => Act::None,
        };
        let mut r = q.inset(10.0, 0.0);
        picture(ui, h, r.cut_left(30.0).center(28.0, 28.0), false);
        r.cut_left(12.0);
        let w = ui.p.measure(h.kind, 11.5, 400) + 4.0;
        ui.right(h.kind, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
        if h.sub.is_empty() {
            ui.text(&h.title, r, 13.5, 600, c.text);
        } else {
            ui.text(&h.title, rect(r.x, r.y + 5.0, r.w, 20.0), 13.5, 600, c.text);
            ui.text(&h.sub, rect(r.x, r.y + 24.0, r.w, 17.0), 11.5, 400, c.dim);
        }
    }
    let Some(h) = st.results.get(st.selected) else { return };
    ui.card(side);
    side = side.inset(14.0, 16.0);
    if copying {
        let mut head = side.cut_top(32.);
        ui.p.icon(g::CALC, head.cut_left(28.), 17., c.accent);
        ui.text("Calculator", head, 14., 600, c.text);
        side.cut_top(14.);
        ui.text(&h.sub, side.cut_top(24.), 15., 400, c.dim);
        ui.text(&h.title, side.cut_top(52.), 32., 600, c.text);
        ui.button(side.cut_bottom(38.), Some(g::CALC), "Open keypad", Kind::Normal, Act::Calculate(Action::Open));
        side.cut_bottom(8.);
        ui.button(side.cut_bottom(38.), Some(g::COPY), "Copy result", Kind::Primary, Act::Calculate(Action::Enter));
        return;
    }
    let file = matches!(h.icon, IconRef::File(_));
    let pic = side.cut_top(if file { 76.0 } else { 62.0 });
    picture(ui, h, if file { pic.center(110., 72.) } else { pic.center(58., 58.) }, true);
    side.cut_top(10.0);
    ui.center(&h.title, side.cut_top(24.0), 16.0, 600, c.text);
    ui.center(if h.sub.is_empty() { h.kind } else { &h.sub }, side.cut_top(20.0), 12.0, 400, c.dim);
    side.cut_top(12.0);
    ui.button(side.cut_top(36.0), None, tr("Open"), Kind::Primary, Act::Result(st.selected));
    for (gl, l, act) in &h.more {
        if side.h < LINE {
            break;
        }
        side.cut_top(2.0);
        let mut r = side.cut_top(32.0);
        let bad = *gl == g::DELETE;
        ui.spot(r, l, 10.0, act.clone());
        r.cut_left(10.0);
        ui.p.icon(*gl, r.cut_left(18.0), 14.0, if bad { c.bad } else { c.dim });
        r.cut_left(10.0);
        ui.text(l, r, 13.0, 400, if bad { c.bad } else { c.text });
    }
}
