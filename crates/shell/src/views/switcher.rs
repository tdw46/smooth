//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::{config::SwitcherLayout as Layout, rect, Rect};

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;

/// Columns and tile size for `n` windows on this screen.
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
    let tile = |cols: usize| (room.0 / cols as f32).min(330.0).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // As big as possible while everything fits. Several ways to do that: rather wide than tall, and full rows.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let wide = cols as f32 * most / (rows as f32 * (most / 1.6 + HEAD));
        (wide / 2.2).ln().abs() + 0.3 * (cols * rows - n) as f32
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) > most - 0.5).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    (cols, most, most / 1.6 + HEAD)
}

/// Column and row of the `i`th of `n` windows. A last row that is not full stands in the middle.
fn cell(i: usize, n: usize, cols: usize) -> (f32, f32) {
    let row = i / cols;
    let free = cols - (n - row * cols).min(cols);
    ((i % cols) as f32 + free as f32 / 2.0, row as f32)
}

pub(super) fn label(layout: Layout) -> &'static str {
    match layout {
        Layout::Grid => "Grid",
        Layout::Carousel => "Carousel",
        Layout::Ribbon => "Ribbon",
        Layout::List => "List",
        Layout::Spatial => "Spatial map",
        Layout::Stack => "Stack",
    }
}

#[derive(Clone, Copy, Debug)]
struct Card {
    index: usize,
    r: Rect,
    row: bool,
}

struct Plan {
    w: f32,
    h: f32,
    cards: Vec<Card>,
}

fn plan(layout: Layout, ctx: Ctx, windows: &[isize], anchor: usize, frames: &[(isize, Rect)]) -> Plan {
    let n = windows.len();
    let wide = (ctx.w * 0.90 - PAD * 2.).max(180.);
    let high = (ctx.h * 0.82 - PAD * 2. - HEAD).max(112.);
    let mut cards = Vec::new();
    if n == 0 {
        return Plan { w: wide.min(360.), h: 100., cards };
    }
    let focus = anchor.min(n - 1);
    let page = |limit: usize| {
        let limit = limit.max(1);
        let first = focus / limit * limit;
        first..n.min(first + limit)
    };
    let mut card = |index, r: Rect, row| cards.push(Card { index, r: r.inset(4., 4.), row });
    let (w, h) = match layout {
        Layout::Grid => {
            let range = page(((wide / 166.) as usize).clamp(1, 9) * ((high / 132.) as usize).max(1));
            let count = range.len();
            let (cols, tw, th) = grid(count, ctx);
            let tw = tw.min(wide / cols as f32);
            let th = th.min(high / count.div_ceil(cols) as f32);
            let width = (cols as f32 * tw).max(250.).min(wide);
            for (j, i) in range.enumerate() {
                let (x, y) = cell(j, count, cols);
                card(i, rect((width - cols as f32 * tw) * 0.5 + x * tw, y * th, tw, th), false);
            }
            (width, count.div_ceil(cols) as f32 * th)
        }
        Layout::Carousel => {
            let capacity = if wide >= 930. {
                5
            } else if wide >= 510. {
                3
            } else {
                1
            };
            let count = n.min(capacity);
            let middle = (count - 1) / 2;
            let weight = |i: usize| match i.abs_diff(middle) {
                0 => 1.,
                1 => 0.58,
                _ => 0.39,
            };
            let sum = (0..count).map(weight).sum::<f32>();
            let w = wide.min(510. * sum);
            let h = high.min(w / sum * 0.61 + 48.);
            let mut x = 0.;
            for j in 0..count {
                let i = (focus + n + j - middle) % n;
                let width = w * weight(j) / sum;
                let height = (h * (0.30 + 0.70 * weight(j))).max(102.).min(h);
                card(i, rect(x, (h - height) * 0.5, width, height), false);
                x += width;
            }
            (w, h)
        }
        Layout::Ribbon => {
            let range = page(((wide / 144.) as usize).clamp(1, 10));
            let count = range.len();
            let width = (wide / count as f32).min(if count == 1 { 285. } else { 190. });
            let h = high.min(0.53 * width + 42.);
            for (j, i) in range.enumerate() {
                card(i, rect(j as f32 * width, 0., width, h), false);
            }
            (width * count as f32, h)
        }
        Layout::List => {
            let range = page(((high / 64.) as usize).clamp(1, 12));
            let w = wide.min(476.);
            let h = range.len() as f32 * 64.;
            for (j, i) in range.enumerate() {
                card(i, rect(0., j as f32 * 64., w, 64.), true);
            }
            (w, h)
        }
        Layout::Spatial => {
            let range = page(((wide / 255.) as usize).clamp(1, 5) * ((high / 188.) as usize).clamp(1, 3));
            let count = range.len() as f32;
            let w = wide.min(460. * count.sqrt());
            let h = high.min(285. * count.sqrt());
            let shapes: Vec<_> = range
                .clone()
                .map(|i| {
                    let frame = frames.iter().find(|v| v.0 == windows[i]).map(|v| v.1).unwrap_or_else(|| rect(i as f32 * 60., i as f32 * 35., 900., 600.));
                    let scale = (frame.w * frame.h).sqrt().clamp(600., 1050.);
                    let aspect = (frame.w / frame.h.max(1.)).clamp(1.05, 1.94).sqrt();
                    frame.center(scale * aspect, scale / aspect)
                })
                .collect();
            let slots = super::mission::overview_targets(&shapes, rect(0., 0., w, h), 10.);
            if slots.iter().any(|r| r.w < 115. || r.h < 92.) {
                return plan(Layout::Grid, ctx, windows, focus, frames);
            }
            let x = slots.iter().map(|s| s.x).fold(w, f32::min);
            let y = slots.iter().map(|s| s.y).fold(h, f32::min);
            for (i, slot) in range.zip(slots) {
                card(i, slot.offset(-x, -y), false);
            }
            (w - 2. * x, h - 2. * y)
        }
        Layout::Stack => {
            let w = wide.min(390.);
            let rows = (n - 1).min(((high - 130.) / 54.) as usize).min(3);
            let h = (high - rows as f32 * 54.).min(w * 0.61 + 40.);
            card(focus, rect(0., 0., w, h), false);
            for j in 0..rows {
                let inset = (j + 1) as f32 * 9.;
                card((focus + j + 1) % n, rect(inset, h + j as f32 * 54., w - 2. * inset, 54.), true);
            }
            (w, h + rows as f32 * 54.)
        }
    };
    Plan { w, h, cards }
}

fn current(st: &State, ctx: Ctx) -> Plan {
    plan(st.cfg.general.switcher_layout, ctx, &st.switch, st.switch_anchor.unwrap_or(st.selected), &st.switch_frames)
}

pub(super) fn diagram(ui: &Ui, layout: Layout, r: Rect, on: bool) {
    let state = plan(layout, Ctx { w: 1366., h: 920., apps: 0, monitor: 0 }, &[1, 2, 3, 4, 5], 2, &[]);
    let bounds = r.center(r.w - 20., r.h - 3.);
    let h = bounds.h.min(bounds.w * state.h / state.w * 1.7);
    let w = bounds.w.min(bounds.h * state.w / state.h * 1.7);
    for card in state.cards {
        let q = card.r;
        let dest = rect(r.cx() - w * 0.5 + q.x * w / state.w, r.cy() - h * 0.5 + q.y * h / state.h, q.w * w / state.w, q.h * h / state.h).inset(0.85, 0.85);
        let color = if on { ui.c.accent } else { ui.c.text };
        ui.p.fill(
            dest,
            2.0,
            color.alpha(if card.index == 2 {
                0.98
            } else if on {
                0.55
            } else {
                0.31
            }),
        );
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let p = current(st, ctx);
    (p.w + 2. * PAD, p.h + 2. * PAD + HEAD)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let layout = st.cfg.general.switcher_layout;
    let mut area = ui.p.area().inset(PAD, PAD);
    let mut head = area.cut_top(HEAD).inset(6., 0.).offset(0., -3.);
    let count = st.switch.len();
    if count > 0 && head.w > 195. {
        ui.right(&format!("{} / {}", st.selected + 1, count), head.cut_right(65.), 12., 500, c.dim);
    }
    if st.draft(Field::Filter).is_empty() {
        let name = label(layout);
        let title = head.cut_left((ui.p.measure(name, 13., 600) + 12.).min(head.w));
        ui.text(name, title, 13., 600, c.text);
        if head.w > 84. {
            let key = head.cut_left(29.).center(27., 18.);
            ui.p.fill(key, 5., c.card);
            ui.p.stroke(key, 5., 1., c.line);
            ui.center("F6", key, 10., 600, c.dim);
            head.cut_left(14.);
        }
        if head.w > 105. {
            if let Some(win) = st.switch.get(st.selected).and_then(|h| st.wins.iter().find(|w| w.hwnd == *h)) {
                ui.text(&win.title, head, 12.5, 400, c.dim);
            }
        }
    } else {
        ui.p.icon(g::SEARCH, head.cut_left(26.), 14., c.dim);
        ui.edit(head, Field::Filter, "", 14.);
    }
    if count == 0 {
        return ui.empty(area, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    for card in current(st, ui.ctx).cards {
        let i = card.index;
        let hwnd = st.switch[i];
        let Some(win) = st.wins.iter().find(|x| x.hwnd == hwnd) else { continue };
        let id = st.owner.get(&hwnd).cloned().unwrap_or_default();
        let r = card.r.offset(area.x, area.y);
        let on = i == st.selected;
        let radius = if card.row { 13. } else { 16. };
        ui.p.fill(r, radius, if on { c.accent.alpha(0.16) } else { c.card });
        if on {
            ui.out.ring = Some((r, radius));
        }
        let s = ui.spot(r, &win.title, radius, Act::Window(hwnd));
        s.role = Role::Radio(on);
        s.glow = None;
        s.detail = format!("{} / {}", i + 1, count);
        let files = crate::is_files(&win.exe) || st.files_app(&id);
        let picture = |ui: &mut Ui, r: Rect| {
            if files {
                ui.p.icon(g::FOLDER, r, r.h * 0.94, c.accent);
            } else {
                ui.picture(&IconRef::App(id.clone()), r);
            }
        };
        let mut t = if card.row { r.inset(9., 0.) } else { rect(r.x + 10., r.y + 5., r.w - 16., 23.) };
        let x = t.cut_right(26.);
        let action = if id.is_empty() || id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) || win.exe.to_ascii_lowercase().ends_with("\\explorer.exe") {
            Act::CloseWindow(hwnd)
        } else {
            Act::EndTask(id.clone())
        };
        ui.task_button(x, &win.title, action);
        let shot = if card.row {
            let h = r.h - 14.;
            let q = t.cut_left((h * 1.55).min(t.w * 0.33));
            t.cut_left(11.);
            q.center(q.w, h)
        } else {
            rect(r.x + 7., r.y + 32., r.w - 14., r.h - 39.)
        };
        if t.w >= 64. {
            picture(ui, t.cut_left(19.).center(17., 17.));
            t.cut_left(7.);
        }
        if i < 9 && t.w >= 42. {
            ui.center(&(i + 1).to_string(), t.cut_right(19.), 11., 600, if on { c.text } else { c.dim });
        }
        if t.w >= 10. {
            let app = st.app_name(&id);
            let detail = layout == Layout::List && !app.is_empty() && app != win.title;
            let title = if detail { t.offset(0., -9.) } else { t };
            ui.text(&win.title, title, if card.row { 13. } else { 12.5 }, if on { 600 } else { 400 }, if on { c.text } else { c.text.alpha(0.86) });
            if detail {
                ui.text(&app, t.offset(0., 10.), 11., 400, c.dim);
            }
        }
        ui.p.fill(shot, 9., c.card);
        if win.minimized {
            // The window manager keeps the last picture of it, which covers this. One that was never open has none.
            let size = 48_f32.min(shot.h * 0.65);
            picture(ui, shot.center(size, size));
        }
        ui.out.thumbs.push((hwnd, shot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimized_windows_have_a_picture_too() {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for (hwnd, minimized) in [(1, false), (2, true)] {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "Files".into(), aumid: String::new(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.switch.push(hwnd);
        }
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(&st, ctx);
        let mut shown = vec![];
        let gfx = smooth_compose::Gfx::new().unwrap();
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            p.inner(rect(0.0, 0.0, w, h), |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                shown = ui.out.thumbs.iter().map(|t| t.0).collect();
            })
        })
        .unwrap();
        assert_eq!(shown, [1, 2]);
        for &style in Layout::ALL {
            st.cfg.general.switcher_layout = style;
            st.selected = 1;
            let (w, h) = size(&st, ctx);
            gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1., |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                assert_eq!(ui.out.thumbs.len(), 2);
                let active = ui.out.spots.iter().find(|s| s.role == Role::Radio(true)).unwrap();
                assert!(matches!(active.act, Act::Window(2)));
                assert_eq!(Some(active.r), ui.out.ring.map(|v| v.0));
                assert_eq!(ui.out.spots.iter().filter(|s| matches!(s.act, Act::CloseWindow(_))).count(), 2);
            })
            .unwrap();
        }
    }

    #[test]
    fn all_styles_keep_the_selection_visible_and_controls_separate() {
        let windows: Vec<_> = (1..=99).collect();
        let frames: Vec<_> = windows.iter().map(|&i| (i, rect(-2700. + (i % 3) as f32 * 800., (i % 4) as f32 * 500., if i % 3 == 0 { 360. } else { 3440. }, 1440.))).collect();
        for &layout in Layout::ALL {
            for (w, h) in [(480., 360.), (800., 600.), (1080., 1920.), (3440., 1440.), (1366., 768.)] {
                let ctx = Ctx { apps: 0, monitor: 1, w, h };
                for n in [0, 1, 2, 3, 4, 5, 7, 12, 19, 38, 99] {
                    for selected in 0..n.max(1) {
                        let p = plan(layout, ctx, &windows[..n], selected, &frames);
                        assert!(p.w + 2. * PAD <= w && p.h + 2. * PAD + HEAD <= h);
                        assert_eq!(p.cards.iter().filter(|c| c.index == selected).count(), usize::from(n > 0));
                        for (j, c) in p.cards.iter().enumerate() {
                            let r = c.r;
                            assert!(r.x >= -0.1 && r.y >= -0.1 && r.right() <= p.w + 0.1 && r.bottom() <= p.h + 0.1 && r.w >= 88. && r.h >= 44., "{layout:?} {w}x{h} n={n} {r:?}");
                            for d in &p.cards[..j] {
                                assert_ne!(c.index, d.index);
                                let b = d.r;
                                assert!(r.right() <= b.x || r.x >= b.right() || r.bottom() <= b.y || r.y >= b.bottom(), "{layout:?} {r:?} {b:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn a_short_last_row_stands_in_the_middle() {
        let cells = |n, cols| (0..n).map(|i| cell(i, n, cols)).collect::<Vec<_>>();
        assert_eq!(cells(5, 3), [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.5, 1.0), (1.5, 1.0)]);
        assert_eq!(cells(4, 2), [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        assert_eq!(cells(1, 1), [(0.0, 0.0)]);
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 3));
    }
}
