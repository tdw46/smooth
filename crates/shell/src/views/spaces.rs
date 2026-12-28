use crate::shelf::{Action as A, Mode};
use crate::state::{Act, Field, IconRef};
use crate::ui::*;
use smooth_compose::Bitmap;
use smooth_core::color::rgb;
use smooth_core::config::Space;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};
use smooth_platform::image::Pixels;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

struct Lens {
    source: Weak<Bitmap>,
    area: Rect,
    size: (f32, f32),
    bitmap: Rc<Bitmap>,
}
#[derive(Default)]
pub struct Cache(RefCell<HashMap<(isize, bool), Lens>>);

fn refract(wall: &Bitmap, area: Rect, (sw, sh): (f32, f32), radius: f32) -> Rc<Bitmap> {
    let w = area.w.round().clamp(1., 1100.) as usize;
    let h = area.h.round().clamp(1., 150.) as usize;
    let mut p = Pixels { w: w as u32, h: h as u32, bgra: vec![0; w * h * 4] };
    let scale = area.w / w as f32;
    for y in 0..h {
        let sy = (((area.y + y as f32 * area.h / h as f32) / sh * wall.h as f32) as usize).min(wall.h as usize - 1);
        for x in 0..w {
            let sx = (((area.x + x as f32 * scale) / sw * wall.w as f32) as usize).min(wall.w as usize - 1);
            let src = (sy * wall.w as usize + sx) * 4;
            let dest = (y * w + x) * 4;
            p.bgra[dest..dest + 4].copy_from_slice(&wall.bgra[src..src + 4]);
        }
    }
    p.blur(9.min(h / 4).max(1));
    let mut out = p.bgra.clone();
    let r = radius.min(h as f32 * 0.5);
    for y in 0..h {
        for x in 0..w {
            let dx = (r - x.min(w - 1 - x) as f32).max(0.);
            let dy = (r - y.min(h - 1 - y) as f32).max(0.);
            if dx + dy == 0. {
                continue;
            }
            let m = dx.hypot(dy);
            let bend = (1. - (r - m) / 11.).clamp(0., 1.).powi(2);
            if bend == 0. {
                continue;
            }
            let nx = if x < w / 2 { dx / m } else { -dx / m };
            let ny = if y < h / 2 { dy / m } else { -dy / m };
            for c in 0..3 {
                let shift = bend * (7. + (c as f32 - 1.) * 2.);
                let sx = ((x as f32 + nx * shift).round() as usize).min(w - 1);
                let sy = ((y as f32 + ny * shift).round() as usize).min(h - 1);
                let spec = bend * ny.abs() * if ny > 0. { 56. } else { 30. };
                out[(y * w + x) * 4 + c] = (p.bgra[(sy * w + sx) * 4 + c] as f32 + spec).min(255.) as u8;
            }
        }
    }
    Bitmap::new(w as u32, h as u32, out)
}

fn glass(ui: &Ui, r: Rect, radius: f32, button: bool) {
    let st = ui.st;
    let c = ui.c;
    let size = (ui.ctx.w, ui.ctx.h);
    let monitor = ui.ctx.monitor;
    for i in 1..=5 {
        let d = i as f32 * 1.4;
        ui.p.fill(r.inset(-d, -d).offset(0., 2.), radius + d, rgb(0x040513).alpha(0.023));
    }
    if let Some(wall) = st.mission.wall(monitor).or(st.wallpaper.as_ref()).filter(|b| st.look.transparency && b.w > 0 && b.h > 0) {
        let mut cache = st.shelf.glass.0.borrow_mut();
        let key = (monitor, button);
        if !cache.get(&key).is_some_and(|v| v.area == r && v.size == size && v.source.ptr_eq(&Rc::downgrade(wall))) {
            cache.insert(key, Lens { source: Rc::downgrade(wall), area: r, size, bitmap: refract(wall, r, size, radius) });
        }
        ui.p.image(&cache[&key].bitmap, r, radius, 1.);
    } else {
        ui.p.fill(r, radius, c.solid)
    }
    ui.p.fill_gradient(r, radius, &[(0., c.tint.0.alpha(0.64)), (1., c.tint.1.alpha(0.72))], false);
    ui.p.stroke(r, radius, 1., c.rim);
    for (y, opacity) in [(r.y, 0.48), (r.bottom() - 1., 0.24)] {
        let white = rgb(0xffffff);
        ui.p.fill_gradient(rect(r.x + radius, y, r.w - 2. * radius, 1.), 0., &[(0., white.alpha(0.)), (0.35, white.alpha(opacity)), (0.7, white.alpha(opacity * 0.6)), (1., white.alpha(0.))], true);
    }
}

fn card(ui: &mut Ui, s: &Space, r: Rect) {
    let st = ui.st;
    let c = ui.c;
    let hot = st.shelf.target == Some(s.slot);
    ui.p.fill(r, 15., if hot { c.accent.alpha(0.29) } else { c.card });
    ui.p.stroke(r, 15., if hot { 2. } else { 1. }, if hot { c.accent } else { c.line });
    let mut body = r.inset(10., 7.);
    let mut title = body.cut_bottom(24.);
    let num = title.cut_left(21.).center(18., 18.);
    ui.p.fill(num, 6., c.track);
    ui.center(&s.slot.to_string(), num, 11., 600, c.text);
    title.cut_left(4.);
    if s.quiet {
        ui.p.icon(g::MOON, title.cut_right(16.), 12., c.dim)
    }
    ui.text(&s.name, title, 12.5, 600, c.text);
    let mut displays = vec![];
    for p in &s.items {
        if !displays.contains(&p.display.as_str()) {
            displays.push(p.display.as_str())
        }
    }
    if displays.is_empty() {
        ui.p.icon(g::LINK, body, 22., c.accent);
    }
    for (j, display) in displays.iter().enumerate() {
        let width = body.w / displays.len() as f32;
        let bounds = rect(body.x + width * j as f32, body.y, width, body.h - 3.);
        for (i, p) in s.items.iter().enumerate().rev().filter(|(_, p)| p.display == *display) {
            let [x, y, w, h] = p.bounds.map(|n| if n.is_finite() { n.clamp(0., 1.) } else { 0. });
            let tile = rect(bounds.x + x * bounds.w, bounds.y + y * bounds.h, w.min(1. - x) * bounds.w, h.min(1. - y) * bounds.h).inset(1.5, 1.5);
            let side = tile.w.min(tile.h);
            if side < 3. {
                continue;
            }
            let radius = (side / 3.).min(7.);
            ui.p.fill(tile, radius, if i == 0 { c.accent.alpha(0.56) } else { c.raised });
            ui.p.stroke(tile, radius, 0.8, c.rim);
            if side > 14. {
                let key = st.wins.iter().find(|w| w.exe.eq_ignore_ascii_case(&p.exe)).and_then(|w| st.owner.get(&w.hwnd)).unwrap_or(&p.exe);
                let d = (side - 6.).min(26.);
                ui.picture(&IconRef::App(key.clone()), tile.center(d, d));
            }
        }
    }
    let spot = ui.spot(r, &s.name, 15., Act::Shelf(A::Open(s.slot)));
    spot.alt = Act::Shelf(A::Options(s.slot));
    spot.detail = tr("Saved Spaces").into();
}

fn button(ui: &mut Ui, r: Rect, icon: char, label: &str, kind: Kind, action: A) {
    if r.w < ui.p.measure(label, 13., 600) + 38. {
        let spot = ui.button(r, Some(icon), "", kind, Act::Shelf(action));
        spot.label = label.into();
        spot.tip = Some(label.into());
    } else {
        ui.button(r, Some(icon), label, kind, Act::Shelf(action));
    }
}

fn browse(ui: &mut Ui, mut row: Rect, capacity: usize) {
    let st = ui.st;
    let c = ui.c;
    let mut items: Vec<_> = st.cfg.spaces.iter().collect();
    items.sort_by_key(|s| s.slot);
    let first = st.shelf.page.min(items.len().saturating_sub(capacity));
    if items.len() > capacity {
        let left = row.cut_left(30.).center(28., 30.);
        let right = row.cut_right(30.).center(28., 30.);
        if first > 0 {
            ui.icon_button(left, g::LEFT, "Previous spaces", Act::Shelf(A::Page(-1)));
        }
        if first + capacity < items.len() {
            ui.icon_button(right, g::RIGHT, "More spaces", Act::Shelf(A::Page(1)));
        }
    }
    let count = items.len().min(capacity) + usize::from(items.len() < 9);
    let w = row.w / count.max(1) as f32;
    for s in items.iter().skip(first).take(capacity) {
        card(ui, s, row.cut_left(w).inset(4., 0.));
    }
    if items.len() < 9 {
        let add = row.inset(4., 0.);
        let hot = st.shelf.target == Some(0);
        ui.p.fill(add, 15., if hot { c.accent.alpha(0.25) } else { c.card });
        ui.p.stroke(add, 15., if hot { 2. } else { 1. }, if hot { c.accent } else { c.line });
        let mut a = add.inset(4., 6.);
        let text = a.cut_bottom(24.);
        let plus = a.center(32., 32.);
        ui.p.fill(plus, 16., c.accent);
        ui.p.icon(g::ADD, plus, 16., c.on_accent);
        let label = tr("Save current space");
        ui.center(if ui.p.measure(label, 12., 600) < text.w { label } else { tr("New space") }, text, 12., 600, c.text);
        ui.spot(add, label, 15., Act::Shelf(A::New));
    }
}

fn edit(ui: &mut Ui, mut row: Rect, mode: Mode) {
    let c = ui.c;
    let st = ui.st;
    let slot = match mode {
        Mode::Capture(n) | Mode::Delete(n) | Mode::Options(n) | Mode::Rename(n) => n,
        Mode::Browse => return,
    };
    let saved = st.cfg.spaces.iter().find(|s| s.slot == slot);
    let name = saved.map_or("", |s| s.name.as_str());
    let heading = row.cut_top(27.);
    let mut controls = row.center(row.w, 35.);
    match mode {
        Mode::Options(n) => {
            ui.center(name, heading, 14., 600, c.text);
            let w = controls.w / 5.;
            for (glyph, label, action) in [
                (g::EDIT, tr("Rename"), A::Rename(n)),
                (g::REFRESH, tr("Update"), A::Update(n)),
                (g::COPY, tr("Duplicate"), A::Duplicate(n)),
                (g::DELETE, tr("Delete"), A::Delete(n)),
                (g::CLOSE, tr("Cancel"), A::Back),
            ] {
                button(ui, controls.cut_left(w).inset(3., 0.), glyph, label, Kind::Normal, action);
            }
        }
        Mode::Delete(n) => {
            ui.center(&format!("{} “{}”?", tr("Delete"), name), heading, 14., 600, c.text);
            let mut bar = controls.center(controls.w.min(290.), 35.);
            let half = bar.w / 2.;
            button(ui, bar.cut_left(half).inset(3., 0.), g::CLOSE, tr("Cancel"), Kind::Normal, A::Back);
            button(ui, bar.inset(3., 0.), g::DELETE, tr("Delete"), Kind::Primary, A::Confirm(n));
        }
        Mode::Capture(_) | Mode::Rename(_) => {
            let capture = matches!(mode, Mode::Capture(_));
            let title = if !capture {
                tr("Rename")
            } else if saved.is_some() {
                tr("Update")
            } else {
                tr("Save current space")
            };
            let hint =
                if capture { format!("{}   ·   {} / 9   ·   Click to select restored windows · Right-click for primary", title, st.shelf.selected.len()) } else { format!("{title}   ·   {name}") };
            ui.center(&hint, heading, 13., 600, c.text);
            ui.icon_button(controls.cut_right(37.), g::CLOSE, tr("Cancel"), Act::Shelf(A::Back));
            let w = (controls.w * 0.23).clamp(40., 106.);
            button(ui, controls.cut_right(w).inset(3., 0.), g::CHECK, tr("Save"), Kind::Primary, A::Commit);
            if capture {
                button(ui, controls.cut_right(w).inset(3., 0.), g::MOON, tr("Quiet"), if st.shelf.quiet { Kind::Primary } else { Kind::Normal }, A::Quiet);
            }
            ui.field(controls.inset(4., 0.), Field::LayoutName, tr("Space name"), None, 13.5);
        }
        Mode::Browse => {}
    }
}

pub const HEADER: f32 = 36.;
const MAX_HEIGHT: f32 = 122.;
const STATUS_HEIGHT: f32 = 22.;
const SESSION_HEIGHT: f32 = 56.;
const GAP: f32 = 10.;
pub const MAX_TRAVEL: f32 = MAX_HEIGHT + STATUS_HEIGHT + SESSION_HEIGHT + GAP;

pub fn draw(ui: &mut Ui, mut area: Rect) -> f32 {
    let st = ui.st;
    let c = ui.c;
    let shelf = &st.shelf;
    let label = tr("Spaces");
    let head = area.cut_top(HEADER).cut_top(32.);
    let chip = head.center((ui.p.measure(label, 13., 600) + 54.).min(head.w), head.h);

    let mut line = chip.inset(15., 0.);
    ui.p.icon(if shelf.expanded { g::UP } else { g::DOWN }, line.cut_right(16.), 11., smooth_core::color::rgb(0xffffff));
    super::mission::caption(ui, label, line, 13., 600);
    let toggle = ui.spot(chip, label, 16., Act::Shelf(A::Toggle));
    toggle.glow = None;
    toggle.role = Role::Toggle(shelf.expanded);
    if shelf.amount <= 0. {
        return 0.;
    }
    let width = area.w.min(1540.);
    let extra = usize::from(st.cfg.spaces.len() < 9);
    let fit = (width / 152.).floor() as usize;
    let paged = st.cfg.spaces.len() + extra > fit;
    let capacity = if paged { (((width - 72.) / 144.).floor() as usize).saturating_sub(extra).max(1) } else { fit.max(1) };
    let total = st.cfg.spaces.len().min(capacity) + extra;
    let ideal = if shelf.mode != Mode::Browse {
        632.
    } else if total == 1 {
        238.
    } else {
        total as f32 * 173. + 20. + if paged { 60. } else { 0. }
    };
    let status = !shelf.status.is_empty() || st.spaces.silenced.is_some();
    let h = (ui.ctx.h * 0.126).clamp(96., MAX_HEIGHT) + if status { STATUS_HEIGHT } else { 0. };
    let session = shelf.mode == Mode::Browse && !st.spaces.session.previous().is_empty();
    let h = h + if session { SESSION_HEIGHT } else { 0. };
    let w = width.min(if session { ideal.max(404.) } else { ideal });
    let full = rect(area.cx() - w / 2., area.y, w, h);
    let shown = (h * shelf.amount).max(0.);
    let start = ui.out.spots.len();
    ui.p.clip(rect(full.x - 10., full.y - 9., w + 20., shown + 9. + 10. * shelf.amount.clamp(0., 1.)));
    glass(ui, full, 23., false);
    ui.spot(full, "Spaces", 23., Act::None).glow = None;
    let mut row = full.inset(7., 10.);
    if session {
        use crate::spaces::Command as C;
        let mut band = row.cut_top(SESSION_HEIGHT).inset(5., 0.);
        band.cut_bottom(6.);
        ui.p.fill(band, 14., c.accent.alpha(0.13));
        band = band.inset(9., 0.);
        ui.p.icon(g::WINDOW, band.cut_left(28.), 18., c.accent);
        band.cut_left(6.);
        let (label, command) = if st.spaces.busy() { (tr("Cancel"), C::Cancel) } else { (tr("Restore"), C::RestoreSession) };
        let button = band.cut_right(98.).center(96., 32.);
        ui.button(button, None, label, Kind::Primary, Act::Space(command));
        band.cut_right(8.);
        ui.text(tr("Previous session"), rect(band.x, band.y + 5., band.w, 20.), 13., 600, c.text);
        ui.text(&st.spaces.session.names(), rect(band.x, band.y + 25., band.w, 18.), 12., 400, c.dim);
    }
    if status {
        let mut status = row.cut_bottom(STATUS_HEIGHT);
        if st.spaces.silenced.is_some() {
            ui.button(status.cut_right(96.), Some(g::BELL), tr("Resume"), Kind::Quiet, Act::Shelf(A::Resume));
        }
        ui.center(if shelf.status.is_empty() { tr("Quiet") } else { &shelf.status }, status, 12., 500, c.text);
    }
    if shelf.mode == Mode::Browse {
        browse(ui, row, capacity)
    } else {
        edit(ui, row.inset(8., 0.), shelf.mode)
    }
    ui.p.unclip();
    for s in &mut ui.out.spots[start..] {
        s.r.h = s.r.h.min((full.y + shown - s.r.y).max(0.));
    }
    h + GAP
}
