use crate::desktops::Snapshot;
use crate::state::*;
use crate::ui::*;
use smooth_core::{rect, Rect};

pub fn example(wins: &[smooth_platform::wins::Win]) -> Snapshot {
    let frames = [
        rect(40., 80., 1100., 770.),
        rect(1140., 65., 705., 732.),
        rect(1270., 790., 676., 438.),
        rect(60., 880., 760., 480.),
        rect(360., 220., 470., 565.),
        rect(855., 890., 380., 460.),
        rect(1200., 580., 950., 660.),
    ];
    Snapshot {
        current: 1,
        apps: Default::default(),
        desktops: vec![(1, "Studio".into()), (2, "Design".into()), (3, "Development".into())],
        frames: wins.iter().enumerate().map(|(i, w)| (w.hwnd, frames[i % frames.len()], 1)).chain([(0, frames[1], 2), (0, frames[0], 3), (0, frames[4], 3)]).collect(),
    }
}

pub struct Picker {
    row: Rect,
    pitch: f32,
    visible: usize,
    h: f32,
    windows: Rect,
    pub fade: (f32, f32),
}

fn content(screen: Rect) -> Rect {
    let mut area = screen.inset(20., 0.);
    area.cut_bottom(16.);
    area
}

impl Picker {
    pub fn strip_bottom(&self) -> f32 {
        self.windows.y + super::spaces::MAX_TRAVEL * 1.06
    }

    pub fn new(screen: Rect, count: usize) -> Self {
        let mut windows = content(screen);
        windows.cut_top(super::spaces::HEADER);
        let capacity = (((windows.w - 110.) / 154.).floor() as usize).max(1);
        let visible = count.min(capacity);
        let pitch = ((windows.w - 100.) / visible.max(1) as f32).clamp(48., 214.);
        let h = (pitch * 0.52).min((windows.h * 0.178).clamp(82., 162.) - 36.);
        let row = windows.cut_top(h + 36.).center(pitch * visible as f32 + 54., h + 36.);
        windows.cut_top(18.);
        let fraction = |y: f32| ((y - screen.y) / screen.h.max(1.)).clamp(0., 1.);
        let edge = row.y + h;
        let feather = (screen.h * 0.16).clamp(108., 216.);
        let fade = (fraction(edge), fraction(edge + feather));
        Self { row, pitch, visible, h, windows, fade }
    }
}

pub fn caption(ui: &Ui, title: &str, r: Rect, size: f32, weight: u16) {
    let black = smooth_core::color::rgb(0);
    for (d, alpha) in [(2., 0.062), (1., 0.115)] {
        for (x, y) in [(0., -d), (d, 0.), (0., d), (-d, 0.), (-d * 0.7, d * 0.7), (d * 0.7, d * 0.7), (-d * 0.7, -d * 0.7), (d * 0.7, -d * 0.7)] {
            ui.center(title, r.offset(x, 1. + y), size, weight, black.alpha(alpha));
        }
    }
    ui.center(title, r.offset(0., 1.), size, weight, black.alpha(0.42));
    ui.center(title, r, size, weight, smooth_core::color::rgb(0xffffff));
}

pub fn badge(ui: &Ui, id: &str, title: &str, size: f32) {
    let r = ui.p.area();
    let icon = rect(r.cx() - size / 2., 2., size, size);
    ui.picture(&IconRef::App(id.to_owned()), icon);
    caption(ui, title, rect(4., icon.bottom() + 1., r.w - 8., 19.), 12.5, 600);
}

pub fn miniature(frames: &[(isize, Rect, u128)], r: Rect) -> impl Fn(Rect) -> Rect {
    let extent = frames.iter().fold((0f32, 0f32, 1f32, 1f32), |(x, y, w, h), (_, r, _)| (x.min(r.x), y.min(r.y), w.max(r.right()), h.max(r.bottom())));
    let a = r.inset(7., 6.);
    let a = rect(a.x, a.y, a.w, (a.h - 19.).max(1.));
    let k = (a.w / (extent.2 - extent.0)).min(a.h / (extent.3 - extent.1));
    let bounds = a.center((extent.2 - extent.0) * k, (extent.3 - extent.1) * k);
    move |f| rect(bounds.x + (f.x - extent.0) * k, bounds.y + (f.y - extent.1) * k, f.w * k, f.h * k)
}

fn desktop_strip(ui: &mut Ui, picker: &Picker) {
    let (st, c) = (ui.st, ui.c);
    let model = &st.mission;
    let data = &model.data;
    let count = data.desktops.len();
    let Picker { row, pitch, visible, h, .. } = *picker;
    if visible == 0 {
        return;
    }
    let first = model.offset.min(count - visible);
    if first > 0 {
        ui.icon_button(rect(row.x - 34., row.y + h / 2. - 16., 32., 32.), g::LEFT, "Previous desktops", Act::ScrollDesktops(-1));
    }
    for i in first..first + visible {
        let (id, _) = data.desktops[i];
        let selected = id == data.current;
        let title = data.label(i);
        let r = rect(row.x + (i - first) as f32 * pitch + 6., row.y, pitch - 12., h);
        let white = smooth_core::color::rgb(0xffffff);
        let ink = smooth_core::color::rgb(0x080a12);
        ui.p.fill(r.inset(-1., -1.), 12., white.alpha(0.28));
        if let Some(b) = model.walls.get(&(id, 0)).or_else(|| model.walls.get(&(0, ui.ctx.monitor))).or(st.wallpaper.as_ref()) {
            ui.p.image(b, r, 11., 1.);
        } else {
            ui.p.fill_gradient(r, 11., &[(0., c.accent), (1., ink)], false);
        }
        let project = miniature(&data.frames, r);
        let mut icons = Vec::new();
        for (source, f, _) in data.frames.iter().filter(|(_, _, desk)| *desk == id).take(20) {
            let tile = project(*f);
            if *source != 0 && tile.w >= 5. && tile.h >= 5. {
                ui.out.thumbs.push((*source, tile));
            }
            if let Some(key) = st.owner.get(source).or_else(|| data.apps.get(source)) {
                if !key.is_empty() && !icons.contains(&key) {
                    icons.push(key);
                }
            }
        }
        icons.truncate(((r.w - 16.) / 19.).max(0.) as usize);
        if !icons.is_empty() {
            let tray = rect(r.x, r.bottom() - 24., r.w, 22.).center(icons.len() as f32 * 19. + 8., 21.);

            for (idx, key) in icons.iter().enumerate() {
                ui.picture(&IconRef::App((*key).clone()), rect(tray.x + 5. + idx as f32 * 19., tray.y + 2., 17., 17.));
            }
        }
        if selected {
            ui.p.stroke(r.inset(-3., -3.), 15., 2.5, c.accent);
        }
        let spot = ui.spot(r, &title, 12., Act::Desktop(id));
        spot.role = Role::Radio(selected);
        spot.alt = Act::NameDesktop(id);
        let mut label = rect(r.x, r.bottom() + 5., r.w, 28.);
        if model.editing.as_ref().is_some_and(|x| x.0 == id) && st.field == Some(Field::Desktop) {
            ui.p.fill(label, 8., c.card);
            ui.p.stroke(label, 8., 1.4, c.accent);
            let text = label.inset(6., 1.);
            ui.spot(label, "Desktop name", 8., Act::Field(Field::Desktop));
            ui.edit(text, Field::Desktop, "Desktop name", 13.);
        } else {
            if model.removing == Some(id) {
                ui.icon_button(label.cut_right(25.), g::CLOSE, "Cancel", Act::RemoveDesktop(0, false));
                ui.button(label, None, "Remove?", Kind::Primary, Act::RemoveDesktop(id, true));
                continue;
            }
            if data.removable(id) {
                ui.icon_button(label.cut_right(25.), g::CLOSE, "Remove empty desktop", Act::RemoveDesktop(id, false));
            }

            let title_area = rect(r.x, r.bottom() + 5., r.w, 28.).inset((r.right() - label.right()).min(r.w * 0.28), 0.);
            caption(ui, &title, title_area, 12.5, if selected { 600 } else { 500 });
            ui.spot(label, &title, 7., Act::NameDesktop(id)).glow = None;
        }
    }
    let x = row.right() - 43.;
    let add = rect(x, row.y + h / 2. - 18., 36., 36.);

    ui.icon_button(add, g::ADD, "New desktop", Act::CreateDesktop);
    if first + visible < count {
        ui.icon_button(rect(row.right() + 2., row.y + h / 2. - 16., 32., 32.), g::RIGHT, "More desktops", Act::ScrollDesktops(1));
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut picker = Picker::new(ui.p.area(), st.mission.data.desktops.len());
    let mut area = picker.windows;
    let (edge, clear) = picker.fade;
    let shade = smooth_core::color::rgb(if c.text.r > 0.5 { 0x090b16 } else { 0xf8f9ff });
    let fade = clear - edge;
    ui.p.fill_gradient(
        ui.p.area(),
        0.,
        &[
            (0., shade.alpha(0.38)),
            (edge, shade.alpha(0.32)),
            (edge + fade * 0.125, shade.alpha(0.31)),
            (edge + fade * 0.25, shade.alpha(0.28)),
            (clear - fade * 0.25, shade.alpha(0.10)),
            (clear - fade * 0.125, shade.alpha(0.07)),
            (clear, shade.alpha(0.06)),
            (1., shade.alpha(0.07)),
        ],
        false,
    );
    let strip = ui.out.thumbs.len();
    let extent = super::spaces::draw(ui, content(ui.p.area()));
    picker.row = picker.row.offset(0., extent * st.shelf.amount);
    let amount = st.shelf.hold.unwrap_or(st.shelf.amount);
    desktop_strip(ui, &picker);
    ui.out.thumbs[strip..].reverse();
    let windows = ui.out.thumbs.len();
    let data = &st.mission.data;
    if st.mission.error {
        ui.center("Windows could not apply that change", area.cut_top(24.).offset(0., extent * amount), 13., 500, c.text);
    }
    let local: Vec<_> = st.wins.iter().filter(|w| w.monitor == ui.ctx.monitor || (w.monitor == 0 && ui.ctx.monitor == st.monitor)).collect();
    let frames: Vec<_> = local.iter().map(|w| data.frames.iter().find(|f| f.0 == w.hwnd).map_or(rect(0., 0., 960., 640.), |f| f.1)).collect();
    if frames.is_empty() {
        return;
    }
    let mut slots = spread(&frames, area);
    make_room(&mut slots, area, extent, amount);
    for ((w, slot), f) in local.iter().zip(slots).zip(&frames) {
        let head = 41f32.min(slot.h * 0.30);
        let k = ((slot.h - head) / f.h).min(slot.w / f.w);
        let r = slot.center(f.w * k, f.h * k).offset(0., -head * 0.5);
        if r.w > 4. && r.h > 4. {
            ui.out.thumbs.push((w.hwnd, r));
            ui.out.previews.push((w.hwnd, r, (head * 1.04).min(r.w).clamp(16., 42.)));
        }
        if matches!(st.shelf.mode, crate::shelf::Mode::Capture(_)) {
            use crate::shelf::Action;
            let selected = st.shelf.selected.iter().position(|k| *k == (w.hwnd, w.pid));
            if let Some(i) = selected {
                ui.p.stroke(r.inset(-2., -2.), 11., 3., c.accent);
                let tag = rect(r.x, r.bottom() + 4., if i == 0 { 72. } else { 24. }, 22.);
                ui.p.fill(tag, 11., c.accent);
                let title = if i == 0 { smooth_core::i18n::tr("Primary").to_owned() } else { (i + 1).to_string() };
                ui.center(&title, tag, 11.5, 600, c.on_accent);
            }
            let spot = ui.spot(slot, &w.title, 10., Act::Shelf(Action::Pick(w.hwnd, w.pid)));
            spot.alt = Act::Shelf(Action::First(w.hwnd, w.pid));
            spot.role = Role::Radio(selected.is_some());
        } else {
            ui.spot(slot, &w.title, 10., Act::MissionWindow(w.hwnd, w.pid));
        }
    }
    ui.out.thumbs[windows..].reverse();
}

fn spread(frames: &[Rect], area: Rect) -> Vec<Rect> {
    overview_targets(frames, area.inset(area.w * 0.036, area.h * 0.052), 26.)
}

fn make_room(slots: &mut [Rect], area: Rect, extent: f32, amount: f32) {
    if amount <= 0. || extent <= 0. {
        return;
    }
    let height = slots.iter().map(|r| 2. * (r.bottom() - area.cy())).fold(1., f32::max);
    let travel = extent.min(area.h.max(0.) * 0.85);
    let target = ((area.h - travel) * (1. - 2. * 0.052) / height).clamp(0., 1.);
    let scale = 1. + (target - 1.) * amount;
    for r in slots {
        r.x = area.cx() + (r.x - area.cx()) * scale;
        r.y = area.cy() + travel * amount * 0.5 + (r.y - area.cy()) * scale;
        r.w *= scale;
        r.h *= scale;
    }
}

fn stagger(index: usize, count: usize) -> f32 {
    if count < 2 {
        0.
    } else {
        [-1., 1., -0.52, 0.68, -0.81, 0.43][index % 6]
    }
}

pub(super) fn overview_targets(frames: &[Rect], area: Rect, preferred_gap: f32) -> Vec<Rect> {
    struct Row<'a> {
        windows: &'a [usize],
        width: f32,
        height: f32,
        rise: f32,
        sway: f32,
    }

    let n = frames.len();
    if n == 0 {
        return Vec::new();
    }
    let width = (area.w).max(1.0);
    let height = (area.h).max(1.0);
    let frame_width = |i: usize| frames[i].w.max(1.);
    let frame_height = |i: usize| frames[i].h.max(1.);
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| frames[i].cy() as i64);

    let mut best_rows = Vec::new();
    let mut best_scale = 0.0;
    let mut best_gap = 0.0;
    for row_count in 1..=n {
        let columns = n.div_ceil(row_count);
        let gap = preferred_gap.min(width * 0.45 / columns.saturating_sub(1).max(1) as f32).min(height * 0.45 / row_count.saturating_sub(1).max(1) as f32);
        let mut remaining = order.as_slice();
        let rows: Vec<_> = (0..row_count)
            .map(|row| {
                let count = n / row_count + usize::from(row < n % row_count);
                let (windows, rest) = remaining.split_at(count);
                remaining = rest;
                let width: f32 = windows.iter().map(|&i| frame_width(i)).sum();
                let height = windows.iter().map(|&i| frame_height(i)).fold(0.0, f32::max);
                let rise = if count == 1 {
                    0.
                } else if row_count == 1 {
                    height * 0.20
                } else {
                    height * 0.105
                };
                let sway = if row_count == 1 { 0. } else { width / count as f32 * if count == 1 { 0.18 } else { 0.13 } };
                Row { windows, width, height, rise, sway }
            })
            .collect();
        let total_height: f32 = rows.iter().map(|row| row.height + 2. * row.rise).sum();
        let mut scale = 0.86_f32.min((height - gap * (row_count - 1) as f32) / total_height);
        for row in &rows {
            scale = scale.min((width - gap * (row.windows.len() - 1) as f32) / (row.width + 2. * row.sway));
        }
        if scale > best_scale * 1.02 {
            best_rows = rows;
            best_scale = scale;
            best_gap = gap;
        }
    }

    let mut y = 0.;
    let mut targets = vec![Rect::default(); n];
    for (index, row) in best_rows.iter().enumerate() {
        let count = row.windows.len();
        let row_width = row.width * best_scale + best_gap * (count - 1) as f32;
        let row_height = (row.height + 2. * row.rise) * best_scale;
        let mut x = (width - row_width) / 2.0 + stagger(index, best_rows.len()) * row.sway * best_scale;
        let mut windows = row.windows.to_vec();
        windows.sort_by_key(|&i| frames[i].cx() as i64);
        for (column, i) in windows.into_iter().enumerate() {
            let window_width = frame_width(i) * best_scale;
            let window_height = frame_height(i) * best_scale;
            let drift = stagger(column, count) * (row.rise * best_scale + (row.height * best_scale - window_height) * 0.32);
            let top = y + (row_height - window_height) / 2.0 + if index % 2 == 0 { drift } else { -drift };
            targets[i] = rect(x, top, window_width, window_height);
            x += window_width + best_gap;
        }
        y += row_height + best_gap;
    }
    let left = targets.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
    let top = targets.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
    let right = targets.iter().map(Rect::right).fold(f32::NEG_INFINITY, f32::max);
    let bottom = targets.iter().map(Rect::bottom).fold(f32::NEG_INFINITY, f32::max);
    let dx = area.cx() - (left + right) * 0.5;
    let dy = area.cy() - (top + bottom) * 0.5;
    for slot in &mut targets {
        *slot = slot.offset(dx, dy);
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shelf_keeps_rows_and_interpolates_every_preview_from_its_home() {
        for (w, h) in [(1920., 1080.), (3440., 1440.), (900., 1600.), (1280., 720.)] {
            let area = Picker::new(rect(0., 0., w, h), 3).windows;
            for n in 1..=20 {
                let frames: Vec<_> = (0..n).map(|i| rect((i % 4) as f32 * 448., (i / 4) as f32 * 310., if i % 3 == 0 { 450. } else { 1100. }, 620.)).collect();
                let home = spread(&frames, area);
                let mut open = home.clone();
                make_room(&mut open, area, 210., 1.);
                for step in (0..=53).chain((0..53).rev()) {
                    let t = step as f32 / 50.;
                    let mut current = home.clone();
                    make_room(&mut current, area, 210., t);
                    for ((a, b), r) in home.iter().zip(&open).zip(current) {
                        for (start, end, actual) in [(a.x, b.x, r.x), (a.y, b.y, r.y), (a.w, b.w, r.w), (a.h, b.h, r.h)] {
                            assert!((start + (end - start) * t - actual).abs() < 0.002);
                        }
                        assert!(r.y >= area.y + 210. * t - 0.01 && r.bottom() <= area.bottom() + 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn spread_is_centered_and_staggered_even_for_matching_windows() {
        for (w, h) in [(1920., 1080.), (2752., 1152.), (900., 1600.)] {
            let picker = Picker::new(rect(0., 0., w, h), 3);
            assert_eq!(picker.row.y, 36.);
            assert!((picker.fade.0 * h - picker.row.y - picker.h).abs() < 0.01);
            let span = (picker.fade.1 - picker.fade.0) * h;
            assert!(picker.fade.1 * h > picker.windows.y && picker.fade.1 < 0.4);
            assert!((107.9..=216.1).contains(&span));
            let area = picker.windows;
            for n in 1..=20 {
                let frames = vec![rect(0., 0., 1280., 800.); n];
                let slots = spread(&frames, area);
                assert_eq!(slots, spread(&frames, area));
                assert_eq!(slots.len(), n);
                let mut bounds = slots[0];
                for s in &slots[1..] {
                    let (x, y) = (bounds.x.min(s.x), bounds.y.min(s.y));
                    bounds = rect(x, y, bounds.right().max(s.right()) - x, bounds.bottom().max(s.bottom()) - y);
                }
                assert!((area.cx() - bounds.cx()).abs() < 0.01 && (area.cy() - bounds.cy()).abs() < 0.01);
                if n > 1 {
                    assert!(bounds.w > slots[0].w * 1.1 && bounds.h > slots[0].h * 1.1);
                }
            }
        }
    }

    #[test]
    fn spread_keeps_relative_sizes_and_never_overlaps() {
        let area = rect(20., 130., 1260., 680.);
        assert!(overview_targets(&[], area, 34.).is_empty());
        for n in 1..=64 {
            let frames: Vec<_> = (0..n).map(|i| rect((i % 4) as f32 * 50. - 200., i as f32 * 60., 320. + (i % 7) as f32 * 164., 410. + (i % 5) as f32 * 121.)).collect();
            let slots = overview_targets(&frames, area, 34.);
            let scale = slots[0].w / frames[0].w;
            assert!(scale > 0. && scale <= 0.861);
            for (i, s) in slots.iter().enumerate() {
                assert!((s.w / frames[i].w - scale).abs() < 0.001 && (s.h / frames[i].h - scale).abs() < 0.001);
                assert!(s.x >= area.x - 0.01 && s.y >= area.y - 0.01 && s.right() <= area.right() + 0.01 && s.bottom() <= area.bottom() + 0.01);
                for t in &slots[..i] {
                    assert!(s.x >= t.right() || s.y >= t.bottom() || t.x >= s.right() || t.y >= s.bottom());
                }
            }
        }
    }
}
