//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

pub fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Features => (g::FOCUS, "Features"),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Spaces => (g::WINDOW, tr("Saved Spaces")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let step = (nav.h / Page::ALL.len() as f32).min(40.);
    for x in Page::ALL {
        let r = nav.cut_top(step).inset(0.0, 1.5);
        let on = x == p;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true };
        rows(&mut l, p);
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    rows(&mut List { ui, a, dry: false }, p);
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn switcher_layout(&mut self, current: SwitcherLayout) {
        let mut a = self.a.cut_top(90.0);
        if self.dry {
            return;
        }
        let w = a.w / SwitcherLayout::ALL.len() as f32;
        for &style in SwitcherLayout::ALL {
            let slot = a.cut_left(w).inset(3., 3.);
            let active = style == current;
            let c = self.ui.c;
            let title = super::switcher::label(style);
            self.ui.p.fill(slot, ROW_RADIUS, if active { c.accent.alpha(0.17) } else { c.card });
            if active {
                self.ui.p.stroke(slot.inset(0.8, 0.8), ROW_RADIUS, 1.6, c.accent);
            }
            super::switcher::diagram(self.ui, style, rect(slot.x, slot.y + 8., slot.w, 43.), active);
            self.ui.center(title, rect(slot.x, slot.bottom() - 30., slot.w, 24.), 12., if active { 600 } else { 400 }, c.text);
            let spot = self.ui.spot(slot, title, ROW_RADIUS, Act::Set(Rc::new(move |c| c.general.switcher_layout = style)));
            spot.role = Role::Radio(active);
            spot.detail = "Alt+Tab".into();
        }
    }
    fn section(&mut self, s: &str) {
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

struct Feature<'a> {
    name: &'a str,
    hint: &'a str,
    icon: char,
    color: u32,
    on: Option<bool>,
    act: Act,
}

impl List<'_, '_, '_> {
    fn tiles(&mut self, items: &[Feature], compact: bool) {
        let cols = if self.a.w >= 540. { 2 } else { 1 };
        for row in items.chunks(cols) {
            let mut strip = self.a.cut_top(if compact { 53. } else { 66. });
            let width = (strip.w + 8.) / cols as f32;
            if self.dry {
                continue;
            }
            for item in row {
                let mut r = strip.cut_left(width - 8.).inset(0., 3.);
                strip.cut_left(8.);
                let c = self.ui.c;
                let tint = smooth_core::color::rgb(item.color);
                let tone = if c.dark { tint } else { tint.mix(c.text, 0.44) };
                self.ui.p.fill(r, ROW_RADIUS, c.card);
                if let Some(on) = item.on {
                    self.ui.toggle(r, 13., ROW_RADIUS, on, item.name, item.act.clone());
                    r.cut_right(62.);
                } else {
                    self.ui.spot(r, item.name, ROW_RADIUS, item.act.clone());
                    self.ui.p.icon(g::RIGHT, r.cut_right(35.), 12., c.dim);
                }
                if let Some(spot) = self.ui.out.spots.last_mut() {
                    spot.detail = item.hint.into();
                }
                let icon = r.cut_left(56.).center(34., 34.);
                self.ui.p.fill(icon, 11., tone.alpha(0.15));
                self.ui.p.icon(item.icon, icon, 16., tone);
                let sub = !item.hint.is_empty();
                self.ui.text(item.name, if sub { r.offset(0., -10.) } else { r }, 13.5, 600, c.text);
                if sub {
                    self.ui.text(item.hint, r.offset(0., 10.), 11.8, 400, c.dim);
                }
            }
        }
    }
}

fn island_action(i: Island, on: bool) -> Act {
    Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) }))
}

fn features(l: &mut List) {
    use crate::features::Action;
    let st = l.ui.st;
    let c = &st.cfg;
    let shell = st.defaults.companion;
    let g = &c.general;
    let b = &c.bar;
    let a = &c.alerts;
    let pill = b.enabled && b.pill;
    let toggle = |name, hint, icon, color, on, f: fn(&mut Config)| Feature { name, hint, icon, color, on: Some(on), act: Act::Set(Rc::new(f)) };
    if st.defaults.reviewing {
        let text = if shell {
            "Disable the Smooth switcher, Mission Control, snapping, volume and clipboard shortcuts, and alerts? The dock and Start will stay available."
        } else {
            "Return the taskbar, shortcuts, snapping and alerts to Windows? Reopen Smooth from Start. Your pins and layouts stay saved."
        };
        l.note(text);
        let mut row = l.a.cut_top(40.);
        if !l.dry {
            l.ui.button(row.cut_right(110.).inset(0., 3.), None, "Apply", Kind::Primary, Act::Defaults(Action::Apply));
            row.cut_right(8.);
            l.ui.button(row.cut_right(100.).inset(0., 3.), None, "Cancel", Kind::Normal, Act::Defaults(Action::Cancel));
        }
    } else if st.defaults.applied() {
        l.button("Windows defaults applied", "Undo is available until Smooth restarts.", "Undo", Act::Defaults(Action::Undo));
    } else {
        l.button(
            "Windows defaults",
            if shell { "Return shortcuts and alerts. Keep the dock and Start." } else { "Return the taskbar, shortcuts and alerts to Windows." },
            "Review",
            Act::Defaults(Action::Review),
        );
    }
    l.section("Desktop");
    let bar = if shell {
        Feature { name: "Desktop shell", hint: "Managed by rustyfiles", icon: g::SCREEN, color: 0x8dc7ff, on: None, act: Act::FileSettings("windows/explorer") }
    } else {
        toggle("Smooth bar", "Show desktop islands", g::SCREEN, 0x8dc7ff, b.enabled, |c| c.bar.enabled ^= true)
    };
    let start = if shell {
        toggle("Start shortcuts", "Windows key and search", g::APPS, 0xecadfb, g.win_key, |c| c.general.win_key ^= true)
    } else {
        toggle("Start menu", "Button and shortcuts", g::APPS, 0xecadfb, b.start, |c| c.bar.start ^= true)
    };
    l.tiles(
        &[
            bar,
            start,
            toggle("Center pill", "Media and live updates", g::PLAY, 0xffaa85, b.pill, |c| c.bar.pill ^= true),
            toggle("App switcher", "Alt+Tab", g::WINDOW, 0x86d4ff, g.alt_tab, |c| c.general.alt_tab ^= true),
            toggle("Mission Control", "Win+Tab", g::CAST, 0xbaafff, g.mission_control, |c| c.general.mission_control ^= true),
            toggle("Window snapping", "Drag by the title bar", g::PLACE, 0x66dabb, b.title_snap, |c| c.bar.title_snap ^= true),
        ],
        false,
    );
    if !b.enabled {
        l.note("The bar is hidden. Run Smooth again to open Settings.");
    }
    if !pill {
        l.note("Pill alerts and volume controls are paused. Your preferences are saved.");
    }
    l.section("Notifications");
    l.tiles(
        &[
            toggle("Pill banners", "Show incoming alerts", g::BELL, 0xff9cab, a.in_pill, |c| c.alerts.in_pill ^= true),
            toggle("Notification list", "In the Home panel", g::HOME, 0x83c8ff, c.home.notifications, |c| c.home.notifications ^= true),
            toggle("Login codes", "Offer detected codes", g::KEY, 0xfcd27b, a.codes, |c| c.alerts.codes ^= true),
            Feature { name: "Windows banners", hint: "System notification settings", icon: g::SETTINGS, color: 0xbdadff, on: None, act: Act::Url("ms-settings:notifications".into()) },
        ],
        false,
    );
    if a.in_pill && pill {
        l.note("For one banner per alert, turn off pill banners or disable the corresponding Windows banners.");
    }
    l.section("Controls");
    l.tiles(
        &[
            toggle("Volume keys", "Show volume in the pill", g::SPEAKER, 0x8adbc8, g.media_keys, |c| c.general.media_keys ^= true),
            toggle("Clipboard", if c.feeds.clipboard { "Win+V" } else { "Enable history in Privacy" }, g::COPY, 0x81c6ff, g.clips_key, |c| c.general.clips_key ^= true),
            toggle("Screenshots", "Offer in the pill", g::CAMERA, 0xffcc8b, a.shots, |c| c.alerts.shots ^= true),
            toggle("Spring snapping", "Animate tile changes", g::BOLT, 0xe5a0ff, b.spring_snap, |c| c.bar.spring_snap ^= true),
        ],
        false,
    );
    l.section("Bar islands");
    let islands = [
        (Island::Memory, g::MEMORY, 0x8ac0ff),
        (Island::Cpu, g::CPU, 0xffb479),
        (Island::Disk, g::DISK, 0xf3cc83),
        (Island::Network, g::NETWORK, 0x81dec1),
        (Island::Ai, g::BOLT, 0xdca1fd),
        (Island::Github, g::CODE, 0x80caf9),
        (Island::ScreenTime, g::CLOCK, 0xf7a3bc),
        (Island::Wallpaper, g::PICTURE, 0x93d9c5),
        (Island::ShowDesktop, g::SCREEN, 0xc3adff),
    ];
    let mut tiles: Vec<_> = islands
        .into_iter()
        .map(|(i, icon, color)| {
            let on = b.order.contains(&i);
            Feature { name: island_name(i), hint: "", icon, color, on: Some(on), act: island_action(i, on) }
        })
        .collect();
    tiles.push(Feature { name: "Tray icons", hint: "Choose pinned icons", icon: g::PIN, color: 0xffbb8a, on: None, act: Act::Open(What::Quick(Quick::Tray)) });
    l.tiles(&tiles, true);
    l.button("Bar settings", "Position, auto-hide and multiple displays", "Configure", Act::Open(What::Settings(Page::Bar)));
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            if crate::files().is_some() {
                l.button("Desktop and files", "Folder defaults and experimental Windows shell", "Configure", Act::FileSettings("windows/explorer"));
                l.button("Liquid Glass", "Frost, refraction and colour in rustyfiles", "Adjust", Act::FileSettings("appearance/glass"));
            }
            if !crate::companion() {
                l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
                l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            }
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            let liquid = cfg.look.island_liquid && cfg.look.glass != Glass::Solid;
            let backgrounds = [("Liquid", Glass::Live, true), (tr("Live"), Glass::Live, false), (tr("Wallpaper"), Glass::Wallpaper, false), (tr("Solid"), Glass::Solid, false)];
            let choices = backgrounds.map(|(label, mode, lens)| {
                let active = if liquid { lens } else { !lens && cfg.look.glass == mode };
                let select = Rc::new(move |c: &mut Config| {
                    c.look.island_liquid = lens;
                    c.look.glass = mode;
                }) as Change;
                (label, active, select)
            });
            l.pick(tr("Background"), "Liquid Glass on islands, app lists and panels", &choices);
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            if liquid {
                for (label, help, value, action) in [
                    ("Frost", "Soften the backdrop", cfg.look.island_blur, Slide::IslandBlur),
                    ("Edge refraction", "Bend the backdrop near the edge", cfg.look.glass_refraction, Slide::GlassRefraction),
                    ("Chromatic aberration", "Separate colours along refracted edges", cfg.look.glass_aberration, Slide::GlassAberration),
                    ("Rim light", "Highlight the top and bottom edges", cfg.look.glass_rim, Slide::GlassRim),
                    ("Saturation", "Bring out the colours behind the glass", cfg.look.glass_saturation, Slide::GlassSaturation),
                ] {
                    if let Some(q) = l.row(label, help, 230.0) {
                        let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                        l.ui.slider(r, value, None, label, action);
                    }
                }
            }
            let shadow = if liquid { "Glass shadow" } else { "Island shadow" };
            if let Some(q) = l.row(shadow, "Slide left to remove the shadow", 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, cfg.look.island_shadow, None, shadow, Slide::IslandShadow);
            }
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Features => features(l),
        Page::Spaces => spaces(l),
        Page::Bar => {
            l.section(tr("Window management"));
            l.toggle(tr("Title bar snapping"), tr("Drag to an edge or corner. Hold Shift to bypass."), cfg.bar.title_snap, |c| c.bar.title_snap ^= true);
            l.button(tr("Window layouts"), tr("Hold Alt while dragging a title bar"), tr("Tiling"), Act::Open(What::Quick(Quick::Layouts(0))));
            l.toggle(tr("Spring snapping"), tr("Animate layouts and snap taskbar previews"), cfg.bar.spring_snap, |c| c.bar.spring_snap ^= true);
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.note(tr("Drag islands along the bar to arrange them."));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, island_action(i, on));
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle("Synced lyrics", "Send song title and artist to LRCLIB only while Lyrics is open", cfg.home.lyrics, |c| c.home.lyrics ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note("Press Ctrl+K in Start for the calculator. Enter copies the answer. The last 32 calculations stay in memory until cleared or Smooth exits.");
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Win+Tab", "Mission Control", cfg.general.mission_control, |c| c.general.mission_control ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            if cfg.general.alt_tab {
                l.switcher_layout(cfg.general.switcher_layout);
                l.note("Press F6 while holding Alt in the switcher to change layouts. Turn off Alt+Tab to use Windows.");
            }
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            if !crate::companion() {
                l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
            }
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}

fn spaces(l: &mut List) {
    use crate::spaces::{label, Command as C};
    let st = l.ui.st;
    let m = &st.spaces;
    let enabled = st.cfg.general.resume_session;
    l.toggle(tr("Resume previous session"), tr("Save up to nine windows locally and ask at sign-in"), enabled, |c| c.general.resume_session ^= true);
    if let Some(issue) = m.session.issue {
        l.note(tr(issue));
    }
    if enabled {
        let sub = plural(m.session.count() as u64, "window", "windows");
        l.note(&format!("{} · {}\n{}", tr("Current session"), sub, tr("Only app paths, displays and positions are saved. No tabs or unsaved work. Turning this off clears both sessions.")));
        if !m.session.previous().is_empty() {
            let names = m.session.names();
            if let Some(mut r) = l.row(tr("Previous session"), &names, 200.) {
                if m.busy() {
                    l.ui.button(r.cut_right(104.).center(98., 32.), None, tr("Cancel"), Kind::Normal, Act::Space(C::Cancel));
                } else {
                    l.ui.button(r.cut_right(104.).center(98., 32.), None, tr("Restore"), Kind::Primary, Act::Space(C::RestoreSession));
                    l.ui.button(r.cut_right(96.).center(90., 32.), None, tr("Forget"), Kind::Quiet, Act::Space(C::ForgetSession));
                }
            }
        }
        l.section(tr("Saved Spaces"));
    }
    let saved = |slot| st.cfg.spaces.iter().find(|s| s.slot == slot);
    let slot = m.slot();
    let a = l.a.cut_top(50.);
    if !l.dry {
        let w = a.w / 9.;
        for i in 0..9 {
            let q = rect(a.x + i as f32 * w, a.y, w, a.h).inset(3., 6.);
            let on = m.index == i;
            let s = saved(i + 1);
            let title = format!("{}", i + 1);
            let spot = l.ui.button(q, None, &title, if on { Kind::Primary } else { Kind::Normal }, Act::Space(C::Slot(i)));
            spot.role = Role::Radio(on);
            if let Some(s) = s {
                spot.detail = s.name.clone();
                l.ui.p.circle(q.right() - 10., q.y + 9., 2.5, if on { l.ui.c.on_accent } else { l.ui.c.accent });
            }
        }
    }
    if !m.status.is_empty() {
        l.note(&m.status)
    }
    if let Some(i) = m.silenced {
        if let Some(mut q) = l.row(tr("Do not disturb"), &format!("Space {i} · Smooth notifications paused"), 100.) {
            l.ui.button(q.cut_right(100.).center(96., 32.), None, tr("Resume"), Kind::Normal, Act::Space(C::Resume));
        }
    }
    if let Some(s) = saved(slot) {
        let mut sub = plural(s.items.len() as u64, "window", "windows");
        if s.quiet {
            sub = format!("{sub}   ·   {}", tr("Quiet"));
        }
        if let Some(mut q) = l.row(&s.name, &sub, 220.) {
            let (name, cmd) = if m.busy() {
                (tr("Cancel"), C::Cancel)
            } else if m.confirm {
                (tr("Delete"), C::Delete)
            } else {
                (tr("Open"), C::Recall)
            };
            l.ui.button(q.cut_right(112.).center(104., 34.), None, name, Kind::Primary, Act::Space(cmd));
            if !m.busy() {
                let (name, cmd) = if m.confirm { (tr("Cancel"), C::Cancel) } else { (tr("Delete"), C::Delete) };
                l.ui.button(q.cut_right(106.).center(100., 34.), None, name, Kind::Quiet, Act::Space(cmd));
            }
        }
        if m.confirm {
            l.note("Delete this saved space? Open apps will stay in place.")
        }
        if !s.items.is_empty() {
            let mut displays = vec![];
            for p in &s.items {
                if !displays.contains(&&p.display) {
                    displays.push(&p.display)
                }
            }
            let r = l.a.cut_top(148.).inset(2., 5.);
            if !l.dry {
                let w = (r.w / displays.len() as f32).min(260.);
                let c = l.ui.c;
                for (j, d) in displays.iter().enumerate() {
                    let q = rect(r.cx() - w * displays.len() as f32 / 2. + j as f32 * w, r.y, w, r.h).inset(4., 0.);
                    l.ui.p.fill(q, 15., c.card);
                    let q = q.inset(6., 6.);
                    for (i, p) in s.items.iter().enumerate().filter(|(_, p)| &p.display == *d).rev() {
                        let [x, y, b, h] = p.bounds.map(|v| if v.is_finite() { v.clamp(0., 1.) } else { 0. });
                        let box_ = rect(q.x + x * q.w, q.y + y * q.h, b.min(1. - x) * q.w, h.min(1. - y) * q.h);
                        if box_.w < 10. || box_.h < 10. {
                            continue;
                        }
                        let tile = box_.inset(2., 2.);
                        l.ui.p.fill(tile, 8., if i == 0 { c.accent } else { c.track });
                        if tile.w > 22. && tile.h > 18. {
                            l.ui.text(&format!("{}", i + 1), tile.center(10., 16.), 12., 600, if i == 0 { c.on_accent } else { c.text });
                        }
                    }
                }
            }
        }
        for (i, p) in s.items.iter().enumerate() {
            let title = format!("{}     {}", i + 1, label(&p.exe));
            if let Some(mut r) = l.row(&title, "", 110.) {
                if i == 0 {
                    l.ui.text(tr("Primary"), r.cut_right(90.), 12., 600, l.ui.c.accent);
                }
            }
        }
        for link in &s.links {
            if let Some(mut q) = l.row("", "", 0.) {
                let glyph = if link.starts_with("http") { g::LINK } else { g::FOLDER };
                l.ui.p.icon(glyph, q.cut_left(26.), 15., l.ui.c.accent);
                l.ui.text(link, q, 13., 400, l.ui.c.text);
            }
        }
        return;
    }
    if let Some(mut r) = l.row(tr("New space"), "Save current positions on this PC", 104.) {
        l.ui.button(r.cut_right(104.).center(100., 34.), None, tr("Save"), Kind::Primary, Act::Space(C::Save));
    }
    l.field(tr("Space name"), "", Field::SpaceName, "Create");
    l.switch(tr("Do not disturb"), "Pause Smooth notifications until you resume or change spaces", m.quiet, Act::Space(C::Quiet));
    if let Some(mut q) = l.row(tr("Folder or web page"), "Stored as plain text in settings", 344.) {
        l.ui.button(q.cut_right(82.).center(76., 32.), None, tr("Add"), Kind::Normal, Act::Space(C::Add));
        l.ui.field(q.cut_right(260.).center(250., 34.), Field::SpaceTarget, "C:\\…   /   https://…", None, 13.);
    }
    for (i, s) in m.links.iter().enumerate() {
        if let Some(mut r) = l.row(s, "", 38.) {
            l.ui.icon_button(r.cut_right(32.).center(30., 30.), g::CLOSE, tr("Delete"), Act::Space(C::Remove(i)));
        }
    }
    l.section(tr("Open apps"));
    l.note("Choose up to nine restored, resizable windows. The primary window comes forward first. Switching slots clears unsaved selections.");
    for w in st.wins.iter().filter(|w| !w.exe.is_empty() && !w.minimized) {
        let key = (w.hwnd, w.pid);
        let on = m.selected.contains(&key);
        let primary = m.selected.first() == Some(&key);
        if let Some(mut q) = l.row("", " ", 210.) {
            let id = st.owner.get(&w.hwnd).unwrap_or(&w.exe);
            let icon = q.cut_left(38.).center(26., 26.);
            l.ui.picture(&IconRef::App(id.clone()), icon);
            let mut info = q;
            info.cut_right(218.);
            info.cut_top(8.);
            l.ui.text(&st.app_name(id), info.cut_top(20.), 13.5, 500, l.ui.c.text);
            l.ui.text(&w.title, info.cut_top(18.), 12., 400, l.ui.c.dim);
            let c = if on { tr("Remove") } else { tr("Select") };
            l.ui.button(q.cut_right(102.).center(96., 32.), None, c, Kind::Normal, Act::Space(C::Select(w.hwnd, w.pid))).detail = w.title.clone();
            if on {
                l.ui.button(q.cut_right(108.).center(102., 32.), None, tr("Primary"), if primary { Kind::Primary } else { Kind::Quiet }, Act::Space(C::Primary(w.hwnd)));
            }
        }
    }
    for &(h, pid) in &m.selected {
        if !st.wins.iter().any(|w| w.hwnd == h && w.pid == pid && !w.minimized) {
            if let Some(mut q) = l.row("Window unavailable", "", 110.) {
                l.ui.button(q.cut_right(102.).center(96., 32.), None, tr("Remove"), Kind::Normal, Act::Space(C::Select(h, pid)));
            }
        }
    }
}
