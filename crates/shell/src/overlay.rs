//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Spot};
use crate::views;
use crate::win;
use smooth_compose::parts::Lens;
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::{
    glass::{fade, go, Crossfade, Optics},
    thumbs::{Travel, PICKER_LIFT},
};
use smooth_compose::{Backdrop, Bitmap, Gfx, GlassStyle, Layer, Thumbs};
use smooth_compose::{Glass, Shape};
use smooth_core::config::{Edge, Island};
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::taskbar::Strip;
use smooth_platform::util::Monitor;
use smooth_platform::wins::{DockWindow, Landing};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    pub zoom: f32,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

impl Cargo {
    pub fn target_zoom(self, desktop: Rect) -> f32 {
        let fit = (desktop.w / self.home.w.max(1.)).min(desktop.h / self.home.h.max(1.));
        let target = (0.88 * fit).min(1.);
        let distance = (self.grip.1 - desktop.cy()).max(1.);
        let progress = ((self.grip.1 - self.at.1 as f32) / distance).clamp(0., 1.);
        1. + progress * (target - 1.)
    }

    pub fn bounds(self) -> Rect {
        let x = self.at.0 as f32 - (self.grip.0 - self.home.x) * self.zoom;
        let y = self.at.1 as f32 - (self.grip.1 - self.home.y) * self.zoom;
        rect(x, y, self.home.w * self.zoom, self.home.h * self.zoom)
    }
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    panel_owner(w).filter(|i| st.cfg.bar.enabled && !st.cfg.bar.floating_panels && (*i != Island::Pill || st.cfg.bar.pill))
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Start | What::Code | What::Clips | What::Shot | What::Update => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => None,
    }
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher | What::Overview)
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub overview: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if s.overview => Side::Panel,
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and the pointer's place.
    pub held: Option<(isize, Island, f32)>,
    pub cargo: Option<Cargo>,
    pub destination: Option<Landing>,
    pub layouts: Option<crate::arrange::LayoutShelf>,
}

impl Shown {
    pub fn browsing_desktops(&self, mission: &crate::desktops::Model) -> bool {
        self.panel.as_ref().is_some_and(|p| p.what == What::Overview) && !mission.flight.is_some_and(|f| f.direct)
    }
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Pop,
    Bar(Island),
}

pub(crate) fn feedback_path(screen: Rect, icon: Rect, window: Rect, opening: bool) -> Option<(Rect, Rect)> {
    if !screen.contains(window.cx(), window.cy()) || !screen.contains(icon.cx(), icon.cy()) || icon.w <= 0. {
        return None;
    }
    let size = (icon.w * 2.1).min(window.w * 0.5).min(window.h * 0.5);
    if size < icon.w {
        return None;
    }
    let x = icon.cx().clamp(window.x + size * 0.6, window.right() - size * 0.6);
    let y = if icon.cy() > window.cy() { window.bottom() - size * 0.85 } else { window.y + size * 0.85 };
    let target = rect(x - size * 0.5, y - size * 0.5, size, size);
    if !screen.contains(target.cx(), target.cy()) {
        return None;
    }
    Some(if opening { (icon, target) } else { (target, icon) })
}

struct DockFlight {
    window: DockWindow,
    icon: Rect,
    path: smooth_compose::thumbs::DockPath,
    started: Instant,
    restoring: bool,
    sent: bool,
    ready: Option<(Rect, Instant)>,
    fading: bool,
    handoff: Instant,
    end: Instant,
}

pub struct Overlay {
    pub m: Monitor,
    pub overview_only: bool,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    tip_host: isize,
    _tip_target: DesktopWindowTarget,
    labels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    island_style: Option<GlassStyle>,
    wall: Option<Layer>,
    lens: Lens,
    panorama: ContainerVisual,
    horizon: Option<(Rc<Bitmap>, Layer)>,
    frost: Option<(Rc<Bitmap>, Layer)>,
    old_walls: Vec<(Layer, Instant)>,
    blends: Vec<Crossfade>,
    started: Option<Instant>,
    transit: Option<crate::desktops::Transfer>,
    returning: Option<Instant>,
    dock: Option<DockFlight>,
    feedback: Option<(Layer, Instant)>,
    thumbs: Thumbs,
    lift: Option<(Cargo, Option<Instant>)>,
    thumbs_at: Option<Instant>,
    thumbs_for: Vec<(isize, Rect)>,
    strip: Option<Strip>,
    strip_at: Option<Instant>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<Glass>,
    optics: Option<SnapOptics>,
    badge: Option<Surface>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    hide_at: Option<Instant>,
}

impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = m.scale * st.cfg.general.size.factor();
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, (620.0 * scale, 150.0 * scale), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        let panorama = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&panorama)?;
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let tip_host = win::tooltip_host(show, m.x, m.y, m.w, m.h)?;
        let tip_target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(tip_host), false)? };
        let labels = c.CreateContainerVisual()?;
        tip_target.SetRoot(&labels)?;
        let o = Overlay {
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            overview_only: false,
            scale,
            show,
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            bars,
            panels,
            tip_host,
            _tip_target: tip_target,
            labels,
            touch,
            island_style: None,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st))?,
            wall: None,
            lens: Lens::new(gfx)?,
            panorama,
            horizon: None,
            frost: None,
            old_walls: vec![],
            blends: vec![],
            started: None,
            transit: None,
            returning: None,
            dock: None,
            feedback: None,
            thumbs: Thumbs::new(show),
            lift: None,
            thumbs_at: None,
            thumbs_for: vec![],
            strip: None,
            strip_at: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            optics: None,
            badge: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: Side::Here,
            alone: false,
            unseen: false,
            kept_off: false,
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            1.0
        } else {
            0.55
        }
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>) -> Result<()> {
        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                Backdrop::Wallpaper(brush)
            }
            None => Backdrop::Live,
        };
        let look = &st.cfg.look;
        let frost = look.island_liquid && !solid && smooth_platform::util::win11();
        let optics = Optics { frost: look.island_blur, refraction: look.glass_refraction, aberration: look.glass_aberration, rim: look.glass_rim, saturation: look.glass_saturation };
        let material = |band| if frost { Backdrop::liquid(&self.gfx, self.scale, band, optics).unwrap_or_else(|_| backdrop.clone()) } else { backdrop.clone() };
        let bar = material(22.);
        let backdrop = material(64.);
        self.island_style = Some(GlassStyle::new(&self.gfx, bar, self.scale, Self::shadow(st) * look.island_shadow)?);
        let panel_shadow = if matches!(backdrop, Backdrop::Liquid(_)) { look.island_shadow } else { 1. };
        self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st) * panel_shadow)?;
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for (_, s) in &mut self.bar {
            s.redo(&cx, self.island_style.as_ref().unwrap_or(&self.style))?;
        }
        for s in [&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.redo(&cx, &self.style)?;
        }
        if let Some(target) = self.target.take() {
            self.optics = None;
            self.panels.Children()?.Remove(&target.root)?;
        }
        if let Some(b) = &mut self.badge {
            b.redo(&cx, &self.style)?;
        }
        Ok(())
    }

    /// Keep maximised windows off the bar.
    pub fn band_height(&self) -> i32 {
        if self.overview_only {
            0
        } else {
            (layout::STRIP * self.scale).round() as i32
        }
    }
    pub fn reserve(&mut self, st: &State, on: bool) {
        if self.overview_only || !on {
            self.strip = None;
            self.strip_at = None;
            return;
        }
        let height = self.band_height();
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, st.cfg.bar.edge == Edge::Top, height);
        self.strip_at = Some(Instant::now());
    }
    /// Re-apply the reserved strip if Explorer dropped it from this screen's work area.
    pub fn check_strip(&mut self, st: &State) {
        if self.strip.is_none() || self.strip_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let height = self.band_height();
        let top = st.cfg.bar.edge == Edge::Top;
        if smooth_platform::taskbar::work_area(self.m.id).is_some_and(|w| smooth_platform::taskbar::strip_uncovered(w, &self.m, top, height)) {
            self.reserve(st, true);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let (m, h) = (&self.m, ((layout::STRIP + 4.0 - layout::MARGIN) * self.scale).round() as i32);
        match st.cfg.bar.edge {
            Edge::Bottom => (m.x, m.y + m.h - h, m.x + m.w, m.y + m.h),
            Edge::Top => (m.x, m.y, m.x + m.w, m.y + h),
        }
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_at = None;
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (mut panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        let overview = shown.panel.as_ref().is_some_and(|p| p.what == What::Overview);
        if overview {
            panel = shown.panel.clone();
        }
        if panel.as_ref().is_some_and(|p| p.what == What::Switcher) && !self.sheet.as_ref().is_some_and(|s| s.what == What::Switcher) {
            self.thumbs.clear();
        }
        let was_overview = self.sheet.as_ref().is_some_and(|s| s.what == What::Overview);
        if dirty == views::topic::SHELF
            && st.shelf.mode == crate::shelf::Mode::Browse
            && overview
            && was_overview
            && st.mission.flight.is_none()
            && self.transit.is_none()
            && shown.cargo.is_none()
            && self.lift.is_none()
        {
            let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
            if let Some(sheet) = &mut self.sheet {
                let bottom = views::mission::Picker::new(sheet.rect, st.mission.data.desktops.len()).strip_bottom();
                sheet.page.paint_controls(&cx, &What::Overview, sheet.rect, bottom)?;
            }
            return self.overview(st, motion, false, false, true, true);
        }
        let start = overview && !was_overview;
        let end = !overview && was_overview;
        if motion.reduced || overview || shown.cargo.is_some() || self.side != Side::Here {
            self.end_feedback();
        }
        if motion.reduced || overview || panel.is_some() || shown.cargo.is_some() || self.dock.as_ref().is_some_and(|f| !smooth_platform::wins::exists(f.window.h)) {
            if let Some(mut f) = self.dock.take() {
                if f.restoring && !f.sent && !overview && shown.cargo.is_none() && f.window.same_window() {
                    f.window.restore();
                }
                self.thumbs.clear();
            }
        }
        if (overview || panel.is_some()) && self.returning.take().is_some() {
            self.thumbs.clear();
        }
        if overview {
            if start {
                for (layer, _) in self.old_walls.drain(..) {
                    self.panorama.Children()?.Remove(&layer.visual)?;
                }
                self.blends.clear();
                self.panorama.SetOpacity(1.)?;
            }
            if st.mission.flight.is_some() {
                self.picker_frost(st, motion, false)?;
            }
            self.backdrop(st, motion)?;
            if st.mission.flight.is_none() {
                self.picker_frost(st, motion, true)?;
            }
        }
        if start {
            self.started = Some(Instant::now());
        }
        if (start || end) && panel.is_some() && self.sheet.is_some() {
            let s = self.sheet.take().unwrap();
            self.panels.Children()?.Remove(&s.glass.root)?;
        }
        let grown = panel.as_ref().and_then(|p| Some((grows_from(st, &p.what)?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = if self.overview_only { Vec::new() } else { layout::islands(st, &sh, &mut self.ctx, grown) };
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                places.retain_mut(|(i, r)| {
                    r.x += dx;
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= self.ctx.w - layout::MARGIN)
                });
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                p.1.x = ((self.ctx.w - p.1.w) / 2.0).round();
            }
        }
        let held_on_screen = shown.held.filter(|h| h.0 == self.m.id);
        if let Some((_, i, x)) = held_on_screen {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1.x = x - p.1.w / 2.0;
            }
        }
        let bottom = st.cfg.bar.edge == Edge::Bottom;
        let edge = if bottom { (0.5, 1.0) } else { (0.5, 0.0) };
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = held_on_screen.is_some_and(|h| h.1 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    // Growing swings a little, going back does not.
                    let spring = match panel {
                        _ if held || unseen => None,
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    s.update(&cx, &what, *r, dirty, spring)?;
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if *i == Island::Apps {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    self.bar.push((*i, s));
                }
                None => {
                    let s = Surface::new(&cx, self.island_style.as_ref().unwrap_or(&self.style), size, &what, *r, edge)?;
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in(px(*r, self.scale).center_point(), motion.popover())?;
                    }
                    self.carriers.push((*i, c));
                    self.bar.push((*i, s));
                }
            }
        }
        for (i, s) in old {
            s.glass.pop_out(motion.popover())?;
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            self.leaving.push((s, c));
        }

        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, cx.ctx, &p.what);
            match &p.what {
                What::Overview => rect(0., 0., cx.ctx.w, cx.ctx.h),
                w if in_the_middle(w) => layout::middle(cx.ctx, s),
                What::Menu(_) => layout::at(st, cx.ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(..) => layout::above(st, cx.ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if panel_owner(w).is_some() && grown.is_none() => layout::popover(st, cx.ctx, p.from, s),
                _ => layout::above(st, cx.ctx, p.from, s, 10.0),
            }
        };

        let slots = [(&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, floating(&panel, true), (0.5, 0.5)), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    if p.what == What::Overview && st.mission.flight.is_some() {
                        continue;
                    }
                    let r = rect_of(&p);
                    let jump = matches!(p.what, What::Menu(_)) && s.what != p.what;
                    if let What::Tip(_, task) = p.what {
                        s.glass.show_shadow(!task)?;
                    }
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    s.update(&cx, &p.what, r, dirty, if jump { None } else { motion.follow().filter(|_| quick).or(motion.panel()) })?;
                }
                (None, Some(p)) => {
                    let r = rect_of(&p);
                    let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                    if let What::Tip(_, task) = p.what {
                        s.glass.show_shadow(!task)?;
                        self.labels.Children()?.InsertAtTop(&s.glass.root)?;
                        win::visible(self.tip_host, true);
                        win::raise(self.tip_host);
                    } else {
                        self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    }
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        _ => (p.from.cx(), if bottom { r.bottom() } else { r.y }),
                    };
                    let center = (at.0 * self.scale, at.1 * self.scale);
                    if p.what == What::Overview {
                        s.glass.borderless()?;
                        s.glass.show()?;
                        if !st.mission.flight.is_some_and(|f| f.direct) {
                            go(&s.glass.root, h!("Offset.Y"), Some(-PICKER_LIFT), 0., motion.overview(), Duration::ZERO)?;
                        }
                        fade(&s.glass.root, Some(0.), 1., motion.content_in(), Duration::ZERO)?;
                    } else if let Some(spring) = motion.switcher().filter(|_| p.what == What::Switcher) {
                        let start = 0.80;
                        let _ = self.thumbs.spring_in(center, start, spring);
                        s.glass.spring_in(center, start, spring, motion.content_out())?;
                    } else {
                        s.glass.pop_in(center, motion.popover())?;
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let s = slot.take().unwrap();
                    if matches!(s.what, What::Switcher | What::Overview) {
                        self.thumbs.reset_scale();
                    }
                    if s.what == What::Overview {
                        let spring = motion.overview().filter(|_| self.transit.is_none());
                        go(&s.glass.root, h!("Offset.Y"), None, -PICKER_LIFT, spring, Duration::ZERO)?;
                        s.glass.dissolve(spring.map_or(motion.content_out(), |s| s.period() * 5))?;
                    } else {
                        s.glass.pop_out(motion.popover().mul_f32(0.8))?;
                    }
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        self.drag_surface(st, motion, if overview { None } else { shown.cargo.as_ref() }, shown.destination, shown.layouts, dirty)?;
        if end || st.mission.flight.is_some() {
            if self.lift.take().is_some() {
                self.thumbs.lower();
            }
            self.thumbs.unlabel();
        } else if overview && shown.cargo.is_none() {
            self.release_preview(motion);
        }
        if start {
            self.thumbs.reset_scale();
        }
        if overview || end {
            self.overview(st, motion, start, end, panel.is_some(), dirty & views::topic::SHELF != 0)?;
            if overview && st.mission.flight.is_none() {
                if let Some(c) = shown.cargo {
                    self.drag_preview(st, c)?;
                }
            }
        } else if self.cargo.is_none() && self.returning.is_none() && self.dock.is_none() {
            self.pictures(motion);
        }
        self.mask(st);
        Ok(())
    }

    pub fn app_icon(&self, id: &str) -> Option<crate::ui::Sprite> {
        let bar = self.surface(Slot::Bar(Island::Apps))?;
        if self.overview_only || self.side != Side::Here || bar.what != What::Island(Island::Apps) {
            return None;
        }
        let mut sprite = bar.page.out.sprites.iter().find(|s| s.key == id)?.clone();
        sprite.r = px(sprite.r.offset(bar.rect.x, bar.rect.y), self.scale);
        Some(sprite)
    }

    fn end_feedback(&mut self) {
        if let Some((layer, _)) = self.feedback.take() {
            let _ = self.panels.Children().and_then(|v| v.Remove(&layer.visual));
        }
    }

    pub fn app_feedback(&mut self, st: &State, motion: Motion, icon: &crate::ui::Sprite, frame: Rect, opening: bool) -> Result<()> {
        let Some(spring) = (if opening { motion.follow() } else { motion.retreat() }) else { return Ok(()) };
        if self.overview_only || self.side != Side::Here || self.cargo.is_some() || self.dock.is_some() || self.returning.is_some() || self.transit.is_some() || self.sheet.is_some() {
            return Ok(());
        }
        let window = frame.offset(-self.m.x as f32, -self.m.y as f32);
        let bounds = rect(0., 0., self.m.w as f32, self.m.h as f32);
        let Some((from, to)) = feedback_path(bounds, icon.r, window, opening) else { return Ok(()) };
        let layer = self.gfx.layer()?;
        let size = from.w.max(to.w);
        layer.paint(size / self.scale, size / self.scale, self.scale, |p| crate::ui::draw_sprite(p, &st.pal, &icon.draw, p.area()))?;
        let v = &layer.visual;
        let start = Duration::ZERO;
        go(v, h!("Offset.X"), Some(from.x), to.x, Some(spring), start)?;
        go(v, h!("Offset.Y"), Some(from.y), to.y, Some(spring), start)?;
        smooth_compose::glass::scale(v, Some(from.w / size), to.w / size, Some(spring), start)?;
        let duration = Duration::from_secs_f32(spring.settle(0.002));
        let hold = duration.mul_f32(if opening { 0.34 } else { 0.54 });
        fade(v, Some(1.), 0., duration - hold, hold)?;
        self.end_feedback();
        self.panels.Children()?.InsertAtBottom(v)?;
        self.feedback = Some((layer, Instant::now() + duration));
        Ok(())
    }

    pub fn reverse_dock(&mut self, h: isize, motion: Motion) -> Option<bool> {
        let flight = self.dock.as_mut().filter(|f| f.window.h == h && f.window.same_window())?;
        let restore = !flight.restoring;
        let spring = if restore { motion.dock_restore() } else { motion.sink() }?;
        let now = Instant::now();
        if (flight.restoring && flight.sent) || flight.fading || (restore && !flight.window.rearm()) {
            return None;
        }
        let elapsed = now.saturating_duration_since(flight.started).as_secs_f32();
        let path = self.thumbs.reverse_dock(h, flight.icon, flight.path, elapsed, spring)?;
        flight.started = Instant::now();
        flight.handoff = flight.started + Duration::from_secs_f32(path.duration);
        flight.end = flight.handoff + Duration::from_millis(if restore { 380 } else { 90 });
        flight.path = path;
        flight.restoring = restore;
        flight.sent = !restore;
        Some(restore)
    }

    pub fn dock_window(&mut self, h: isize, icon: Rect, motion: Motion, restore: bool) -> bool {
        let Some(spring) = (if restore { motion.dock_restore() } else { motion.sink() }) else { return false };
        if self.overview_only || self.side != Side::Here || self.returning.is_some() || self.cargo.is_some() || self.transit.is_some() {
            return false;
        }
        let Some(mut window) = DockWindow::capture(h, restore) else { return false };
        let frame = window.frame.offset(-self.m.x as f32, -self.m.y as f32);
        if !rect(0., 0., self.m.w as f32, self.m.h as f32).contains(frame.cx(), frame.cy()) {
            return false;
        }
        self.dock = None;
        self.thumbs_at = None;
        self.thumbs_for.clear();
        self.end_feedback();
        let icon = px(icon, self.scale);
        let Some(path) = self.thumbs.dock(h, frame, icon, spring, restore) else { return false };
        let started = Instant::now();
        let handoff = started + Duration::from_secs_f32(path.duration);
        let end = handoff + Duration::from_millis(if restore { 380 } else { 90 });
        if !restore && !window.suppress() {
            self.thumbs.clear();
            return false;
        }
        self.dock = Some(DockFlight { window, started, path, icon, restoring: restore, sent: !restore, ready: None, fading: false, handoff, end });
        true
    }

    fn picker_frost(&mut self, st: &State, motion: Motion, visible: bool) -> Result<()> {
        let model = &st.mission;
        let key = (model.data.current, self.m.id);
        let fog = visible.then(|| model.frost.get(&key).zip(model.walls.get(&key)).or_else(|| model.frost.get(&(0, self.m.id)).zip(model.walls.get(&(0, self.m.id))))).flatten();
        if let Some((bitmap, _)) = fog {
            if self.frost.as_ref().is_some_and(|(b, layer)| Rc::ptr_eq(b, bitmap) && !layer.stale()) {
                return Ok(());
            }
        }
        let spring = motion.overview();
        if let Some((_, layer)) = self.frost.take() {
            go(&layer.visual, h!("Opacity"), None, 0., spring, Duration::ZERO)?;
            self.old_walls.push((layer, Instant::now() + spring.map_or(Duration::ZERO, |s| s.period() * 6)));
        }
        if let Some((bitmap, wall)) = fog {
            let layer = self.gfx.layer()?;
            layer.paint(bitmap.w as f32, bitmap.h as f32, 1., |p| p.image(bitmap, p.area(), 0., 1.))?;
            layer.stretch()?;
            let height = self.m.h as f32 * bitmap.h as f32 / wall.h.max(1) as f32;
            layer.visual.SetSize(windows_numerics::Vector2 { X: self.m.w as f32, Y: height })?;
            self.panorama.Children()?.InsertAtTop(&layer.visual)?;
            go(&layer.visual, h!("Opacity"), Some(0.), 1., spring, Duration::ZERO)?;
            self.frost = Some((bitmap.clone(), layer));
        }
        Ok(())
    }

    fn backdrop(&mut self, st: &State, motion: Motion) -> Result<()> {
        let mission = &st.mission;
        if self.horizon.is_none() && mission.flight.is_some() {
            if let Some(source) = mission.walls.get(&(mission.data.current, self.m.id)).or_else(|| mission.walls.get(&(0, self.m.id))) {
                self.set_wall(source, motion, true)?;
            }
        }
        if let Some(wall) = mission.wall(self.m.id) {
            self.set_wall(wall, motion, false)?;
        }
        Ok(())
    }

    fn set_wall(&mut self, wall: &Rc<Bitmap>, motion: Motion, immediate: bool) -> Result<()> {
        if self.horizon.as_ref().is_some_and(|(b, l)| Rc::ptr_eq(b, wall) && !l.stale()) {
            return Ok(());
        }
        let layer = self.gfx.layer()?;
        layer.paint(wall.w as f32, wall.h as f32, 1., |p| p.image(wall, p.area(), 0., 1.))?;
        layer.stretch()?;
        layer.visual.SetSize(windows_numerics::Vector2 { X: self.m.w as f32, Y: self.m.h as f32 })?;
        let time = if immediate {
            Duration::ZERO
        } else if self.horizon.is_some() {
            motion.overview().map_or(Duration::ZERO, |s| s.period() * 8)
        } else {
            motion.content_out()
        };
        self.panorama.Children()?.InsertAtTop(&layer.visual)?;
        let start = Instant::now();
        self.blends.push(Crossfade::start(&layer.visual, true, start, start + time)?);
        if let Some((_, old)) = self.horizon.replace((wall.clone(), layer)) {
            self.old_walls.push((old, start + time));
        }
        Ok(())
    }

    fn overview(&mut self, st: &State, motion: Motion, start: bool, end: bool, another: bool, shelf: bool) -> Result<()> {
        self.thumbs_at = None;
        self.thumbs_for.clear();
        let now = Instant::now();
        let origins: Vec<_> = st
            .mission
            .data
            .frames
            .iter()
            .filter(|(h, _, _)| st.wins.iter().any(|w| w.hwnd == *h && !w.minimized && w.monitor == self.m.id))
            .map(|(h, r, _)| (*h, r.offset(-(self.m.x as f32), -(self.m.y as f32))))
            .collect();
        let spring = motion.overview();
        let progress = match (self.started, spring) {
            (Some(t), Some(s)) => s.sample(0., 0., 1., now.saturating_duration_since(t).as_secs_f32()).0,
            _ => 1.,
        };
        if end {
            self.picker_frost(st, motion, false)?;
            self.started = None;
            let transit = self.transit.take();
            let mut duration = if !another && transit.is_none() { spring.map_or(Duration::ZERO, |s| s.period() * 6) } else { Duration::ZERO };
            if let Some(s) = spring.filter(|_| !another) {
                let moving = if let Some(f) = transit {
                    let way = Travel::Arrive(f.direction * self.m.w as f32 * 0.18);
                    self.thumbs.show_moving(&origins.iter().rev().copied().collect::<Vec<_>>(), 8. * self.scale, &origins, s, way);
                    true
                } else {
                    self.thumbs.travel(&origins, s, Travel::Return(progress)).unwrap_or_default() > 0
                };
                if moving {
                    duration = Duration::from_secs_f32(s.settle(0.0005));
                }
            }
            let handoff = Instant::now();
            if let Some((_, layer)) = self.horizon.take() {
                let tail = if transit.is_some() { spring.map_or(Duration::ZERO, |s| s.period() * 4) } else { motion.content_out() }.min(duration);
                if !duration.is_zero() {
                    let remaining = self.old_walls.iter().map(|(_, t)| t.saturating_duration_since(handoff)).max().unwrap_or_default();
                    duration = duration.max(remaining + tail);
                }
                self.blends.push(Crossfade::start(&self.panorama, false, handoff + (duration - tail), handoff + duration)?);
                self.old_walls.push((layer, handoff + duration));
            }
            if !duration.is_zero() {
                self.returning = Some(handoff + duration);
            }
            if self.returning.is_none() {
                self.thumbs.clear();
                self.pictures(motion);
            }
            return Ok(());
        }
        if let Some(f) = st.mission.flight {
            if self.transit.is_none() {
                if let Some(sheet) = &self.sheet {
                    if !f.direct {
                        go(&sheet.glass.root, h!("Offset.Y"), None, -PICKER_LIFT, spring, Duration::ZERO)?;
                    }
                    fade(&sheet.glass.root, None, 0., if f.direct { Duration::ZERO } else { motion.content_out() }, Duration::ZERO)?;
                }
                if let Some(s) = spring {
                    let x = f.direction * self.m.w as f32 * 0.18;
                    if f.direct {
                        self.thumbs.show_moving(&origins.iter().rev().copied().collect::<Vec<_>>(), 8. * self.scale, &origins, s, Travel::Depart(x, 1.));
                    } else {
                        let _ = self.thumbs.travel(&origins, s, Travel::Depart(x, progress));
                    }
                }
                self.transit = Some(f);
            }
            return Ok(());
        }
        let recover = self.transit.take().is_some();
        if recover {
            self.thumbs.clear();
            if let Some(sheet) = &self.sheet {
                go(&sheet.glass.root, h!("Offset.Y"), None, 0., spring, Duration::ZERO)?;
                fade(&sheet.glass.root, None, 1., motion.content_in(), Duration::ZERO)?;
            }
        }
        let mut list = self.wanted_pictures();
        if let Some((c, _)) = self.lift {
            let key = self.local_preview(c);
            if !list.contains(&key) && st.wins.iter().any(|w| w.hwnd == c.win) {
                list.push(key);
            }
        }
        if let Some(s) = spring.filter(|_| start || recover) {
            self.thumbs.show_moving(&list, 9. * self.scale, &origins, s, Travel::Open);
            self.started = Some(Instant::now());
        } else if !shelf || !self.thumbs.reflow(&list) {
            self.thumbs.show(&list, 9. * self.scale);
        } else if st.shelf.moving() {
            return Ok(());
        }
        if let Some(sheet) = &self.sheet {
            let offset = sheet.rect;
            for (h, r, size) in sheet.page.out.previews.clone() {
                let key = (h, px(r.offset(offset.x, offset.y), self.scale));
                let _ = self.label(st, key, size, (start || recover) && spring.is_some());
            }
        }
        Ok(())
    }

    pub fn preview(&self, h: isize, press: (f32, f32)) -> Option<Cargo> {
        let sheet = self.sheet.as_ref()?;
        let (_, r, _) = sheet.page.out.previews.iter().find(|p| p.0 == h)?;
        let home = px(r.offset(sheet.rect.x, sheet.rect.y), self.scale).offset(self.m.x as f32, self.m.y as f32);
        Some(Cargo { zoom: 1., win: h, at: (0, 0), grip: ((press.0 * self.scale).round() + self.m.x as f32, (press.1 * self.scale).round() + self.m.y as f32), home, to: None })
    }

    pub fn desktop_tile(&self, id: Option<u128>) -> Option<Rect> {
        let sheet = self.sheet.as_ref()?;
        let spot = sheet.page.out.spots.iter().find(|s| matches!(s.act,Act::Desktop(d) if id.is_none_or(|v|v==d)))?;
        Some(px(spot.r.offset(sheet.rect.x, sheet.rect.y), self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    pub fn drop_tile(&self, st: &State, id: u128, h: isize) -> Option<Rect> {
        let data = &st.mission.data;
        let sheet = self.sheet.as_ref()?;
        let mut area = sheet.page.out.spots.iter().find(|s| matches!(s.act,Act::Desktop(d) if d==id))?.r;
        if !st.shelf.expanded {
            area.y = views::spaces::HEADER;
        }
        let frame = data.frames.iter().find(|f| f.0 == h)?.1;
        let tile = views::mission::miniature(&data.frames, area)(frame);
        Some(px(tile.offset(sheet.rect.x, sheet.rect.y), self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    fn local_bounds(&self, c: Cargo) -> Rect {
        c.bounds().offset(-(self.m.x as f32), -(self.m.y as f32))
    }

    fn local_preview(&self, c: Cargo) -> (isize, Rect) {
        (c.win, c.home.offset(-(self.m.x as f32), -(self.m.y as f32)))
    }

    fn label(&mut self, st: &State, key: (isize, Rect), size: f32, animate: bool) -> Result<bool> {
        let Some(win) = st.wins.iter().find(|w| w.hwnd == key.0) else { return Ok(false) };
        let id = st.owner.get(&key.0).or_else(|| st.mission.data.apps.get(&key.0)).filter(|k| !k.is_empty()).unwrap_or(&win.exe);
        let mut name = st.app_name(id);
        if name.is_empty() {
            name = win.title.clone();
        }
        let image = if st.files_app(id) { 1 } else { st.icon(id).map_or(0, |b| Rc::as_ptr(&b) as usize) };
        let badge = smooth_compose::thumbs::Caption { name: name.clone(), app: id.clone(), image, scale: self.scale, width: (key.1.w / self.scale + 14.).clamp(74., 294.), size };
        let ctx = self.ctx;
        self.thumbs.decorate(&self.gfx, key, badge, animate, |p| {
            views::mission::badge(&crate::ui::Ui::new(p, st, ctx), id, &name, size);
        })
    }

    pub fn drag_preview(&mut self, st: &State, c: Cargo) -> Result<()> {
        if self.lift.is_some_and(|(old, _)| old.win != c.win) {
            self.finish_preview();
        }
        let key = self.local_preview(c);
        let r = self.local_bounds(c);
        let local = self.sheet.as_ref().is_some_and(|s| s.page.out.previews.iter().any(|p| p.0 == c.win));
        if !local {
            if r.right() <= 0. || r.bottom() <= 0. || r.x >= self.m.w as f32 || r.y >= self.m.h as f32 {
                self.finish_preview();
                return Ok(());
            }
            if self.lift.is_none() {
                let mut list = self.wanted_pictures();
                list.push(key);
                self.thumbs.show(&list, 9. * self.scale);
                let _ = self.label(st, key, 42., false);
            }
        }
        if self.thumbs.carry(key, r, None)? {
            self.lift = Some((c, None));
        }
        Ok(())
    }

    fn finish_preview(&mut self) {
        if self.lift.take().is_some() {
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9. * self.scale);
            self.thumbs.lower();
        }
    }

    pub fn sent_preview(&mut self, target: Rect, spring: smooth_motion::Spring) -> bool {
        let Some((c, None)) = self.lift else { return false };
        let to = target.offset(-(self.m.x as f32), -(self.m.y as f32));
        if !self.thumbs.carry(self.local_preview(c), self.local_bounds(c), Some((to, spring))).unwrap_or(false) {
            return false;
        }
        self.lift = Some((c, Some(Instant::now() + Duration::from_secs_f32(spring.settle(0.0005)))));
        true
    }

    fn release_preview(&mut self, motion: Motion) {
        let Some((c, None)) = self.lift else { return };
        if let Some(s) = motion.overview() {
            let key = self.local_preview(c);
            if self.thumbs.carry(key, self.local_bounds(c), Some((key.1, s))).unwrap_or(false) {
                self.lift = Some((c, Some(Instant::now() + Duration::from_secs_f32(s.settle(0.0005)))));
                return;
            }
        }
        self.finish_preview();
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        self.drag_surface(st, motion, cargo, None, None, dirty)
    }

    #[cfg(test)]
    pub fn check_snap_glass(&mut self) {
        let started = Instant::now();
        let mut frames = 0;
        let mut last = [0.; 5];
        loop {
            self.tick(Instant::now());
            let o = self.optics.as_ref().expect("no glass on snap destination");
            if last != o.last {
                last = o.last;
                frames += 1;
            }
            let state = rf_glass::state(o.host);
            assert!(started.elapsed() < Duration::from_secs(4), "snap optics {state:?}");
            if o.live && self.target.as_ref().unwrap().settled(Instant::now()) {
                eprintln!("Liquid Glass running, {frames} distinct boundary frames");
                assert!(frames > 2);
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn drag_surface(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, destination: Option<Landing>, layouts: Option<crate::arrange::LayoutShelf>, dirty: u32) -> Result<()> {
        let layouts = layouts.filter(|s| s.monitor == self.m.id);
        if layouts.is_none() && destination.is_none() && cargo.is_none() && self.cargo.is_none() && self.target.is_none() && self.badge.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out(motion.popover())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
                self.thumbs_for.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }

        let k = self.scale;
        let landing = destination.or_else(|| cargo.and_then(|c| c.to)).filter(|l| l.monitor == self.m.id);
        let zone = landing.and_then(|l| l.zone);
        let to = landing.map(|l| {
            let r = l.seen.offset(-self.m.x as f32, -self.m.y as f32);
            if zone.is_some() {
                r
            } else {
                r.inset(3.0 * k, 3.0 * k)
            }
        });
        if let Some(layouts) = layouts {
            let what = What::LayoutShelf(layouts);
            let r = layouts.bounds(self.ctx.w);
            if let Some(s) = &mut self.badge {
                s.update(&cx, &what, r, dirty, motion.follow())?;
            } else {
                let s = Surface::new(&cx, &self.style, size, &what, r, (0.5, 0.))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.pop_in((r.cx() * k, 0.), motion.popover())?;
                self.badge = Some(s);
            }
        } else if let (Some(zone), Some(r)) = (zone.filter(|_| destination.is_none()), to) {
            let what = What::Snap(zone);
            let (w, h) = views::size(st, &self.gfx.shared, self.ctx, &what);
            let badge = rect((r.cx() / k - w / 2.0).round(), (r.cy() / k - h / 2.0).round(), w, h);
            if let Some(s) = &mut self.badge {
                s.update(&cx, &what, badge, dirty, motion.follow())?;
            } else {
                let s = Surface::new(&cx, &self.style, size, &what, badge, (0.5, 0.5))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.pop_in((r.cx(), r.cy()), motion.popover())?;
                self.badge = Some(s);
            }
        } else if let Some(s) = self.badge.take() {
            s.glass.pop_out(motion.popover())?;
            self.leaving.push((s, None));
        }
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let f = Glass::new(&self.gfx, size)?;
                    let style = GlassStyle {
                        backdrop: if st.look.transparency && smooth_platform::util::win11() && !matches!(self.style.backdrop, Backdrop::Solid) { Backdrop::Live } else { self.style.backdrop.clone() },
                        shadow: self.style.shadow.clone(),
                        shadow_reach: self.style.shadow_reach,
                    };
                    f.snap_style(&style, &st.pal, k)?;
                    f.set_anchor(0.5, 0.5)?;
                    self.panels.Children()?.InsertAtBottom(&f.root)?;
                    self.target = Some(f);
                }
                if let Some(f) = &self.target {
                    let opening = !f.visible();
                    let radius = if zone.is_some() { 20. } else { 12. } * k;
                    if opening {
                        let start = card.as_ref().map_or_else(|| to.inset(to.w * 0.135, to.h * 0.135), |(_, r)| px(*r, k));
                        f.move_to(Shape { rect: start, radius }, None)?;
                        f.pop_in((to.cx(), to.cy()), motion.popover())?;
                    }
                    f.move_to(Shape { rect: to, radius }, if opening { motion.panel() } else { motion.follow() })?;
                    if zone.is_some() && st.look.transparency && !matches!(self.style.backdrop, Backdrop::Solid) {
                        if self.optics.is_none() {
                            f.snap_optics(false)?;
                            self.optics = SnapOptics::start(self.show, &self.m, st, f.shape(Instant::now()));
                        }
                    } else {
                        self.optics = None;
                        f.snap_optics(false)?;
                    }
                }
            }
            (None, Some(t)) => {
                if t.visible() {
                    t.pop_out(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self, st: &State) -> Option<Rect> {
        let r = self.pop.as_ref()?.rect;
        let r = if st.cfg.bar.edge == Edge::Bottom { rect(r.x, r.y, r.w, self.ctx.h - r.y) } else { rect(r.x, 0.0, r.w, r.bottom()) };
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Drop the thumbnail composition device after a display or graphics reset and refresh any open preview.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        self.thumbs_for.clear();
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs_at = None;
        } else {
            self.thumbs_for = list;
            self.thumbs_at = Some(Instant::now());
        }
    }
    /// Rebuild thumbnails only when their composition device has been lost.
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand. They
    /// cannot travel with it: they go when it sets out, and come when it is there.
    fn pictures(&mut self, motion: Motion) {
        let list = self.wanted_pictures();
        if self.sheet.as_ref().is_some_and(|s| s.what == What::Switcher) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            self.thumbs.switcher(&list, 9. * self.scale, motion.follow());
            return;
        }
        let now = Instant::now();
        let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
        let delay = if self.sheet.is_some() { motion.content_out() / 2 } else { motion.popover().max(there) };
        match plan_thumbs(&list, self.thumbs.shows(&list), self.thumbs_at, &self.thumbs_for, now, delay) {
            ThumbPlan::Clear => {
                self.thumbs.clear();
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Shown => {
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Keep => {}
            ThumbPlan::Wait(at) => {
                if !self.thumbs.any(&list) {
                    // The windows of another app, whose panel this was a moment ago.
                    self.thumbs.clear();
                }
                self.thumbs_for = list;
                self.thumbs_at = Some(at);
            }
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if !self.overview_only && self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - strip } else { 0 };
            v.push((0, y, self.m.w, y + strip, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(st, b.0, b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(&s.what, s.rect.h) * k) as i32));
        }
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. The button for the
    /// desktop has all of its corner.
    fn to_the_edge(&self, st: &State, i: Island, r: Rect) -> Rect {
        let corner = i == Island::ShowDesktop && r.right() > self.ctx.w - layout::MARGIN - 1.0;
        let r = if corner { rect(r.x, r.y, self.ctx.w - r.x, r.h) } else { r };
        match st.cfg.bar.edge {
            Edge::Bottom => rect(r.x, r.cy(), r.w, self.ctx.h - r.cy()),
            Edge::Top => rect(r.x, 0.0, r.w, r.cy()),
        }
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                let What::Island(i) = f.what else { return None };
                self.to_the_edge(st, i, f.rect).contains(x, y).then(|| {
                    let row = if i == Island::Pill && st.pill() == Pill::Media { 0. } else { f.rect.h / 2. };
                    ((x - f.rect.x).min(f.rect.w - 1.0), row)
                })
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    pub fn artwork_monitor(&self, slot: Slot, place: Place) -> Option<isize> {
        if slot != Slot::Bar(Island::Pill) {
            return None;
        }
        let f = self.surface(slot)?;
        (f.what == What::Island(Island::Pill) && matches!(f.page.spot(place)?.act, Act::Media(smooth_platform::media::Cmd::Toggle))).then_some(self.m.id)
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// The pointer is over the apps, at `x` in units of the interface, or no longer there.
    pub fn magnify(&self, x: Option<f32>, motion: Motion) {
        let _ = match x {
            Some(x) => {
                let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
                self.lens.follow((x - left) * self.scale)
            }
            None => Ok(()),
        }
        .and_then(|_| self.lens.strength(x.is_some() as u8 as f32, motion.popover()));
    }
    pub fn lens_to(&self, x: f32) {
        let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
        let _ = self.lens.follow((x - left) * self.scale);
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(s) = &self.pop {
            s.page.levels(v, time);
        }
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.pop.as_ref().is_some_and(|s| s.page.has_wave()) || self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.ctx.w / 2.0);
        let dy = if st.cfg.bar.edge == Edge::Bottom { 76.0 } else { -76.0 } * self.scale;
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (r.x - x).max(x - r.right()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - s.rect.cx()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - s.rect.x, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(Away { x: pull, y: dy, scale: 0.66 - 0.36 * near }, motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                if let Some(spring) = motion.overview().filter(|_| self.side == Side::Panel) {
                    c.sink(Away { x: pull * 0.35, y: dy, scale: 0.65 }, spring, after)
                } else {
                    c.leave(Away { x: pull * 0.6, y: dy, scale: 0.72 }, motion.sink(), after, motion.popover())
                }
            };
        }
        longest + motion.popover()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask(st);
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, st: &State, motion: Motion, x: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let _ = self.touch.at(x * self.scale, if st.cfg.bar.edge == Edge::Bottom { self.m.h as f32 } else { 0.0 }, time);
    }
    /// An island rises to meet the pointer.
    pub fn lift(&self, st: &State, i: Island, up: bool, motion: Motion) {
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let dy = if st.cfg.bar.edge == Edge::Bottom { -3.0 } else { 3.0 } * self.scale;
        let _ = s.glass.lift(if up && !motion.reduced { dy.round() } else { 0.0 }, motion.follow());
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    pub fn returning_until(&self) -> Option<Instant> {
        self.returning
    }

    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        if let Some((_, Some(at))) = self.lift {
            if now >= at {
                self.finish_preview();
            } else {
                soon(Some(at));
            }
        }
        if let Some(badge) = &mut self.badge {
            soon(badge.tick(now));
        }
        if let Some(f) = &self.target {
            soon(f.tick(now).ok().flatten());
            if !f.visible() {
                self.optics = None;
            } else if let Some(o) = self.optics.as_mut() {
                soon(o.tick(f, now));
            }
        }
        if let Some((_, end)) = &self.feedback {
            if now >= *end {
                self.end_feedback()
            } else {
                soon(Some(*end))
            }
        }
        if let Some(flight) = &mut self.dock {
            if now < flight.handoff {
                soon(Some(flight.handoff));
            } else if !flight.fading && (!flight.sent || now < flight.end) {
                if !flight.sent {
                    flight.sent = true;
                    self.thumbs.freeze_dock();
                    if flight.window.restore() {
                        flight.end = now + Duration::from_millis(380);
                    } else {
                        flight.end = now;
                    }
                }
                if flight.restoring {
                    let frame = flight.window.restored_frame();
                    if flight.ready.map(|(r, _)| r) != frame {
                        flight.ready = frame.map(|r| (r, now));
                    }
                }
                if !flight.restoring || flight.ready.is_some_and(|(_, at)| now.duration_since(at) >= Duration::from_millis(108)) {
                    let fade = Duration::from_millis(if flight.restoring { 94 } else { 68 });
                    flight.fading = true;
                    if !flight.restoring || self.thumbs.fade_dock(fade.as_secs_f32()).is_ok() {
                        flight.end = Instant::now() + fade;
                    } else {
                        flight.end = now;
                    }
                } else {
                    soon(Some(now + Duration::from_millis(10)));
                }
            }
            if now >= flight.end {
                self.dock = None;
                self.thumbs.clear();
            } else {
                soon(Some(flight.end));
            }
        }
        let mut tip_finished = false;
        if self.returning.is_some_and(|t| now >= t) {
            self.thumbs.clear();
            self.returning = None;
        }
        soon(self.returning);
        self.blends.retain_mut(|blend| {
            let next = blend.tick(now).unwrap_or_default();
            soon(next);
            next.is_some()
        });
        self.old_walls.retain(|(layer, t)| {
            if now >= *t {
                let _ = self.panorama.Children().and_then(|v| v.Remove(&layer.visual));
            }
            now < *t
        });
        soon(self.old_walls.iter().map(|v| v.1).min());
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None if matches!(s.what, What::Tip(..)) => {
                        tip_finished = true;
                        self.labels.Children().and_then(|k| k.Remove(&s.glass.root))
                    }
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if tip_finished && self.tip.is_none() && !self.leaving.iter().any(|(s, _)| matches!(s.what, What::Tip(..))) {
            win::visible(self.tip_host, false);
        }
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }
        soon(self.thumbs_at);
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

struct SnapOptics {
    host: isize,
    overlay: isize,
    dark: bool,
    live: bool,
    last: [f32; 5],
}

impl SnapOptics {
    fn options(&mut self, shape: Shape) -> rf_glass::GlassOptions {
        let r = shape.rect;
        self.last = [r.x, r.y, r.w, r.h, shape.radius];
        rf_glass::GlassOptions { shape: Some([r.x, r.y, r.w, r.h]), radius_px: Some(shape.radius), cut_corners: true, ..rf_glass::GlassOptions::window(self.dark) }
    }

    fn start(overlay: isize, m: &Monitor, st: &State, shape: Shape) -> Option<Self> {
        let dark = st.pal.dark;
        let look = &st.cfg.look;
        let host = win::tooltip_host(0, m.x, m.y, m.w, m.h).ok()?;
        let mut lens = Self { host, overlay, dark, live: false, last: [0.; 5] };
        rf_glass::set_look(rf_glass::LookParams { frost: look.island_blur * 100., tint: 60., refraction: look.glass_refraction * 100., saturation: look.glass_saturation * 100. });
        rf_glass::set_liquid(true, false, (look.glass_aberration * 100.).round() as u8, (look.glass_rim * 100.).round() as u8);
        rf_glass::exclude_from_capture(overlay, true);
        if !rf_glass::attach_with(host, lens.options(shape)) {
            return None;
        }
        win::behind(host, overlay).ok()?;
        Some(lens)
    }

    fn tick(&mut self, f: &Glass, now: Instant) -> Option<Instant> {
        let state = rf_glass::state(self.host);
        let live = matches!(state, rf_glass::GlassState::Running);
        if self.live != live {
            let _ = f.snap_optics(live);
            self.live = live;
        }
        let last = self.last;
        let options = self.options(f.shape(now));
        if self.last != last {
            rf_glass::set_options(self.host, options);
        }
        if !f.settled(now) || matches!(state, rf_glass::GlassState::Starting) {
            Some(now + Duration::from_millis(8))
        } else if live {
            Some(now + Duration::from_millis(180))
        } else {
            None
        }
    }
}

impl Drop for SnapOptics {
    fn drop(&mut self) {
        win::visible(self.host, false);
        rf_glass::detach(self.host);
        rf_glass::exclude_from_capture(self.overlay, false);
        win::destroy(self.host);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.optics = None;
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.tip_host);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[derive(Debug, PartialEq)]
enum ThumbPlan {
    Clear,
    Shown,
    Keep,
    Wait(Instant),
}

/// Decide whether live window previews need a new reveal timer. Repeated refreshes while a popover
/// is still opening must keep the first deadline instead of pushing it forward indefinitely.
fn plan_thumbs(list: &[(isize, Rect)], shown: bool, pending_at: Option<Instant>, pending_for: &[(isize, Rect)], now: Instant, delay: Duration) -> ThumbPlan {
    if list.is_empty() {
        return ThumbPlan::Clear;
    }
    if shown {
        return ThumbPlan::Shown;
    }
    if pending_at.is_some() && pending_for == list {
        return ThumbPlan::Keep;
    }
    ThumbPlan::Wait(now + delay)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_and_confirmed_close_share_one_display_local_path() {
        for (w, h) in [(1080., 1920.), (3440., 1440.)] {
            let screen = rect(0., 0., w, h);
            for y in [16., h - 64.] {
                let icon = rect(w * 0.7, y, 36., 36.);
                let window = rect(26., 120., 760., 820.);
                let (_, target) = feedback_path(screen, icon, window, true).unwrap();
                assert!(window.contains(target.cx(), target.cy()));
                assert_eq!(feedback_path(screen, icon, window, false), Some((target, icon)));
                assert!(feedback_path(screen, icon, window.offset(-w, 0.), true).is_none());
                assert!(feedback_path(screen, icon, window.offset(w, 0.), true).is_none());
            }
        }
    }

    #[test]
    fn drag_scales_from_the_grip_to_the_desktop_center_and_back() {
        let desk = rect(-830., 20., 200., 100.);
        let mut c = Cargo { win: 1, home: rect(-960., 400., 800., 600.), grip: (-800., 670.), at: (-800, 670), zoom: 1., to: None };
        let small = 88. / 600.;
        for (y, f) in [(670, 0.), (370, 0.5), (70, 1.), (35, 1.), (370, 0.5), (670, 0.), (750, 0.)] {
            c.at = (-750, y);
            c.zoom = c.target_zoom(desk);
            assert!((c.zoom - (1. - f * (1. - small))).abs() < 0.0001);
            let r = c.bounds();
            assert!((r.x + r.w * 0.2 + 750.).abs() < 0.001);
            assert!((r.y + r.h * 0.45 - y as f32).abs() < 0.001);
        }
        c.home = rect(-850., 500., 100., 80.);
        assert_eq!(c.target_zoom(desk), 1.);
    }

    #[test]
    #[ignore = "requires a signed-in Windows desktop"]
    fn native_pill_controls() {
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        win::register().unwrap();
        let m = smooth_platform::util::monitors().remove(0);
        let gfx = Gfx::new().unwrap();
        let mut st = crate::render::demo(true, None, None);
        st.code = None;
        let mut overlay = Overlay::new(&gfx, &st, &m).unwrap();
        let motion = Motion::default();
        overlay.restyle(&st, motion, false, None).unwrap();
        for action in [Slide::Volume, Slide::Seek] {
            st.volume_held = action == Slide::Volume;
            overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
            let page = &overlay.surface(Slot::Bar(Island::Pill)).unwrap().page;
            let r = page.out.spots.iter().find(|s| matches!(&s.act, Act::Slide(slide) if *slide == action)).unwrap().r;
            for f in [0.01, 0.5, 0.99] {
                let hit = page.hit(r.x + f * r.w, r.cy()).unwrap();
                assert!(matches!(&page.spot(hit).unwrap().act, Act::Slide(s) if *s == action));
            }
            if action == Slide::Seek {
                let slot = Slot::Bar(Island::Pill);
                let hit = page.hit(15., r.cy()).unwrap();
                assert_eq!(overlay.artwork_monitor(slot, hit), Some(m.id));
                assert_eq!(overlay.artwork_monitor(slot, page.hit(15., 0.).unwrap()), None);
                assert_eq!(overlay.artwork_monitor(slot, page.hit(r.cx(), r.cy()).unwrap()), None);
                let art = page.spot(hit).unwrap();
                assert!(matches!(art.act, Act::Media(smooth_platform::media::Cmd::Toggle)));
                assert_eq!(art.label, smooth_core::i18n::tr("Pause"));
                assert!(matches!(page.spot(page.hit(art.r.x + art.r.w + 1., r.cy()).unwrap()).unwrap().act, Act::Toggle(What::Home)));
            } else {
                assert!(matches!(page.spot(page.hit(15., r.cy()).unwrap()).unwrap().act, Act::Toggle(What::Home)));
            }
        }
        st.events[0].start = st.now + 60;
        st.artwork_hover = Some(m.id);
        st.track.as_mut().unwrap().playing = false;
        st.track.as_mut().unwrap().can_seek = false;
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        let page = &overlay.surface(Slot::Bar(Island::Pill)).unwrap().page;
        assert!(!page.out.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::Seek))));
        let art = page.spot(page.hit(23., 23.).unwrap()).unwrap();
        assert!(matches!(art.act, Act::Media(smooth_platform::media::Cmd::Toggle)));
        assert_eq!(art.label, smooth_core::i18n::tr("Play"));
        st.artwork_hover = None;
        assert!(matches!(st.pill(), Pill::Next(..)));
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        let before = overlay.island(Island::Apps).unwrap();
        for (id, expected) in [(m.id.wrapping_add(1), before.cx()), (m.id, 100.)] {
            let held = Shown { held: Some((id, Island::Apps, 100.)), ..Default::default() };
            overlay.refresh(&st, motion, &held, u32::MAX).unwrap();
            assert_eq!(overlay.island(Island::Apps).unwrap().cx(), expected);
        }
        st.cfg.bar.pill = false;
        st.cfg.bar.floating_panels = false;
        let show = |what| Shown { panel: Some(Panel { what, monitor: m.id, from: rect(100., 100., 30., 30.) }), ..Default::default() };
        overlay.refresh(&st, motion, &show(What::Start), u32::MAX).unwrap();
        assert!(overlay.island(Island::Pill).is_none());
        assert!(overlay.pop.is_some());
        use crate::{calculator::Action, state::Field};
        use smooth_core::edit::TextBox;
        st.cfg.look.island_liquid = true;
        st.cfg.bar.pill = true;
        st.field = Some(Field::Search);
        overlay.restyle(&st, motion, false, None).unwrap();
        for floating in [false, true] {
            st.cfg.bar.floating_panels = floating;
            for motion in [motion, Motion { reduced: true, ..motion }] {
                st.pad.reset();
                let q = "120+25%";
                st.drafts.insert(Field::Search, TextBox::new(q));
                st.results = crate::search::results(&st, q);
                st.selected = 0;
                overlay.refresh(&st, motion, &show(What::Start), u32::MAX).unwrap();
                let start = |o: &Overlay| {
                    if floating {
                        Slot::Pop
                    } else {
                        assert!(o.island(Island::Pill).is_some());
                        Slot::Bar(Island::Pill)
                    }
                };
                let slot = start(&overlay);
                let search = overlay.surface(slot).unwrap();
                assert!(search.glass.has_optics());
                assert!(search.page.out.spots.iter().any(|s| matches!(s.act, Act::Calculate(Action::Enter))));
                st.pad.open = true;
                st.pad.changed(q, false);
                let mut t = TextBox::new(q);
                assert_eq!(st.pad.accept(&mut t, false, false).as_deref(), Some("150"));
                st.drafts.insert(Field::Search, t);
                overlay.refresh(&st, motion, &show(What::Start), u32::MAX).unwrap();
                let pad = overlay.surface(slot).unwrap();
                assert!(pad.glass.has_optics());
                let page = &pad.page;
                let keys = page.out.spots.iter().filter(|s| matches!(s.act, Act::Calculate(Action::Insert(_) | Action::Reset | Action::Erase | Action::Equals | Action::Use(_)))).collect::<Vec<_>>();
                assert_eq!(keys.len(), 25);
                for key in keys {
                    let at = page.hit(key.r.cx(), key.r.cy()).unwrap();
                    assert_eq!(page.spot(at).unwrap().label, key.label);
                }
                let history = page.out.body.unwrap().0;
                let at = page.hit(history.x + 32., history.y + 24.).unwrap();
                assert!(matches!(page.spot(at).unwrap().act, Act::Calculate(Action::Use(0))));
            }
        }
        st.pad.reset();
        st.cfg.bar.enabled = false;
        overlay.refresh(&st, motion, &show(What::Settings(crate::state::Page::Features)), u32::MAX).unwrap();
        assert!(overlay.bar.is_empty());
        assert!(overlay.sheet.is_some());
        st.cfg.bar.enabled = true;
        st.cfg.bar.pill = true;
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        assert_eq!(overlay.bar.iter().filter(|(i, _)| *i == Island::Pill).count(), 1);
    }

    #[test]
    #[ignore = "requires a signed-in Windows desktop and shared DWM thumbnails"]
    fn native_mission_spread() {
        use smooth_platform::util;
        use windows::core::w;
        use windows::Win32::System::WinRT::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _queue = unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        win::register().unwrap();
        let m = util::monitors().remove(0);
        let gfx = Gfx::new().unwrap();
        let mut st = crate::render::demo(true, None, None);
        let sample =
            unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Overview preview"), WS_OVERLAPPEDWINDOW, -12000, -12000, 640, 420, None, None, None, None).unwrap() };
        unsafe {
            let _ = ShowWindow(sample, SW_SHOWNOACTIVATE);
        }
        let h = util::id(sample);
        st.wins.truncate(1);
        st.wins[0].hwnd = h;
        st.wins[0].monitor = m.id;
        st.wins[0].minimized = false;
        st.mission.data = crate::views::mission::example(&st.wins);
        let shown = Shown { panel: Some(Panel { what: What::Overview, monitor: m.id, from: Rect::default() }), ..Default::default() };
        let motion = Motion::default();
        let mut overlay = Overlay::new(&gfx, &st, &m).unwrap();
        overlay.restyle(&st, motion, false, None).unwrap();
        let mut shelf = crate::arrange::LayoutShelf { monitor: m.id, count: 5, portrait: m.h > m.w, expanded: false, choice: None };
        for choice in [None, Some(smooth_core::config::Tiling::Desk), Some(smooth_core::config::Tiling::Rows)] {
            shelf.expanded = choice.is_some();
            shelf.choice = choice;
            overlay.refresh(&st, motion, &Shown { layouts: Some(shelf), ..Default::default() }, u32::MAX).unwrap();
            let badge = overlay.badge.as_ref().unwrap();
            assert_eq!(badge.rect, shelf.bounds(overlay.ctx.w));
            assert_eq!(badge.what, What::LayoutShelf(shelf));
        }
        overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
        assert!(overlay.badge.is_none());
        let sheet = overlay.sheet.as_ref().unwrap();
        assert_eq!(sheet.rect, rect(0., 0., overlay.ctx.w, overlay.ctx.h));
        assert_eq!(views::radius(&sheet.what, sheet.rect.h), 0.);
        assert!(sheet.page.out.thumbs.iter().any(|p| p.0 == h));
        assert_eq!(sheet.page.out.spots.iter().filter(|s| matches!(s.act, Act::NameDesktop(_))).count(), 3);
        use crate::shelf::Action as A;
        let control = |o: &Overlay, cmd: A| o.sheet.as_ref().unwrap().page.out.spots.iter().find_map(|s| matches!(s.act,Act::Shelf(a) if a==cmd).then_some(s.r));
        let mut sample_drag = overlay.preview(h, (310., 320.)).unwrap();
        let key = overlay.local_preview(sample_drag);
        assert!(overlay.label(&st, key, 42., false).unwrap());
        sample_drag.at = (m.x + 450, m.y + 256);
        let before = overlay.wanted_pictures();
        overlay.drag_preview(&st, sample_drag).unwrap();
        assert_eq!(overlay.lift, Some((sample_drag, None)));
        assert_eq!(overlay.wanted_pictures(), before);
        overlay.release_preview(motion);
        let deadline = overlay.lift.unwrap().1.unwrap();
        overlay.tick(deadline);
        assert!(overlay.lift.is_none());
        assert_eq!(overlay.wanted_pictures(), before);
        let desktop_tile = overlay.desktop_tile(Some(2)).unwrap();
        let destination = overlay.drop_tile(&st, 2, h).unwrap();
        assert!(desktop_tile.contains(destination.cx(), destination.cy()));
        let mut carried = overlay.preview(h, (310., 320.)).unwrap();
        carried.at = (desktop_tile.cx() as i32, desktop_tile.cy() as i32);
        carried.zoom = carried.target_zoom(desktop_tile);
        assert!(carried.zoom < 1.);
        overlay.drag_preview(&st, carried).unwrap();
        assert!(overlay.sent_preview(destination, motion.overview().unwrap()));
        assert_eq!(overlay.wanted_pictures(), before);
        let deadline = overlay.lift.unwrap().1.unwrap();
        overlay.tick(deadline);
        assert!(overlay.lift.is_none());
        assert!(overlay.thumbs.shows(&before));
        let chip = control(&overlay, A::Toggle).unwrap();
        let desktop = |o: &Overlay| o.sheet.as_ref().unwrap().page.out.spots.iter().find(|s| matches!(s.act, Act::Desktop(1))).unwrap().r;
        let row = desktop(&overlay);
        assert!(chip.bottom() <= row.y);
        let name = overlay.sheet.as_ref().unwrap().page.out.spots.iter().find(|s| matches!(s.act, Act::NameDesktop(1))).unwrap().r;
        let (slot, place) = overlay.hit(&st, name.cx(), name.cy()).unwrap();
        assert!(matches!(overlay.spot(slot, place.unwrap()).unwrap().0.act, Act::NameDesktop(1)));
        assert!(control(&overlay, A::New).is_none());
        let hit = |o: &Overlay, st: &State, r: Rect| {
            let (slot, place) = o.hit(st, r.cx(), r.cy())?;
            match o.spot(slot, place?)?.0.act {
                Act::Shelf(a) => Some(a),
                _ => None,
            }
        };
        let now = Instant::now();
        let hover = hit(&overlay, &st, chip);
        assert_eq!(hover, Some(A::Toggle));
        assert!(st.shelf.drag_over(hover, motion, now));
        assert!(!st.shelf.drag_over(hover, motion, now));
        assert!(st.shelf.advance(now + Duration::from_millis(55)));
        assert!(st.shelf.amount > 0. && st.shelf.amount < 1.);
        st.cfg.spaces.push(smooth_core::config::Space { slot: 4, name: "Review".into(), ..Default::default() });
        overlay.refresh(&st, motion, &shown, crate::views::topic::VIEW).unwrap();
        assert_eq!(control(&overlay, A::Toggle), Some(chip));
        assert!(desktop(&overlay).y > row.y);
        for ms in [65, 80, 100, 130, 170, 240, 330, 460, 600] {
            st.shelf.advance(now + Duration::from_millis(ms));
            overlay.refresh(&st, motion, &shown, crate::views::topic::SHELF).unwrap();
            let current = overlay.wanted_pictures();
            assert_eq!(current.len(), before.len());
            assert!(overlay.thumbs.shows(&current));
            assert_eq!(control(&overlay, A::Toggle), Some(chip));
            assert!(desktop(&overlay).y > row.y);
        }
        assert!(!overlay.thumbs.reflow(&[]));
        assert!(overlay.thumbs.shows(&overlay.wanted_pictures()));
        assert!(!st.shelf.drag_over(None, motion, now));
        assert!(!st.shelf.advance(now + Duration::from_secs(2)));
        assert!(st.shelf.expanded);
        overlay.refresh(&st, motion, &shown, crate::views::topic::VIEW).unwrap();
        let card = control(&overlay, A::Open(4)).unwrap();
        assert_eq!(hit(&overlay, &st, card), Some(A::Open(4)));
        assert_eq!(hit(&overlay, &st, control(&overlay, A::New).unwrap()), Some(A::New));
        assert!(card.y >= chip.bottom());
        assert!(overlay.sheet.as_ref().unwrap().page.out.spots.iter().filter(|s| matches!(s.act, Act::MissionWindow(..))).all(|s| s.r.y >= card.bottom()));
        assert!(overlay.sheet.as_ref().unwrap().page.out.spots.iter().any(|s| matches!(s.alt, Act::Shelf(A::Options(4)))));
        st.shelf.mode = crate::shelf::Mode::Options(4);
        overlay.refresh(&st, motion, &shown, crate::views::topic::VIEW).unwrap();
        for action in [A::Rename(4), A::Update(4), A::Duplicate(4), A::Delete(4), A::Back] {
            assert_eq!(hit(&overlay, &st, control(&overlay, action).unwrap()), Some(action));
        }
        st.cfg.spaces = (1..=9).map(|slot| smooth_core::config::Space { slot, name: format!("Space {slot}"), ..Default::default() }).collect();
        st.shelf.mode = crate::shelf::Mode::Browse;
        st.shelf.page = 8;
        for (w, height) in [(540, 960), (1024, 640), (1920, 1080)] {
            let ctx = crate::ui::Ctx { w: w as f32, h: height as f32, monitor: m.id, apps: 10 };
            gfx.offscreen(w, height, 1., |p| {
                let mut ui = crate::ui::Ui::new(p, &st, ctx);
                crate::views::mission::draw(&mut ui);
                assert!(ui.out.spots.iter().any(|s| matches!(s.act, Act::Shelf(A::Open(9)))));
                assert!(!ui.out.spots.iter().any(|s| matches!(s.act, Act::Shelf(A::New))));
                for s in ui.out.spots.iter().filter(|s| matches!(s.act, Act::Shelf(_))) {
                    assert!(s.r.x >= 0. && s.r.right() <= ctx.w && s.r.h > 0. && s.r.bottom() < ctx.h);
                }
            })
            .unwrap();
        }
        st.shelf = Default::default();
        st.cfg.spaces.clear();
        overlay.refresh(&st, motion, &shown, crate::views::topic::VIEW).unwrap();
        let copies: Vec<_> = overlay.wanted_pictures().into_iter().filter(|p| p.0 == h).collect();
        assert_eq!(copies.len(), 2);
        assert!(copies[0].1.bottom() < copies[1].1.y);
        assert_eq!(overlay.thumbs.travel(&[(h, rect(180., 80., 640., 420.))], motion.overview().unwrap(), Travel::Open).unwrap(), 2);
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        assert!(overlay.sheet.is_none());
        assert!(overlay.returning.is_some());
        overlay.tick(Instant::now() + Duration::from_secs(2));
        assert!(overlay.returning.is_none() && overlay.old_walls.is_empty());
        st.mission.walls.insert((0, m.id), Bitmap::new(1, 1, vec![120, 75, 15, 255]));
        overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
        let travel = |way| overlay.thumbs.travel(&[(h, rect(180., 80., 640., 420.))], motion.overview().unwrap(), way).unwrap();
        assert!(travel(Travel::Depart(200., 1.)) > 0);
        assert!(travel(Travel::Arrive(200.)) > 0);
        let next_wall = Bitmap::new(1, 1, vec![10, 90, 140, 255]);
        st.mission.walls.insert((2, m.id), next_wall.clone());
        st.mission.flight = Some(crate::desktops::Transfer { from: 1, to: 2, direction: 1., sent: false, direct: false });
        overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
        assert!(Rc::ptr_eq(&overlay.horizon.as_ref().unwrap().0, &next_wall));
        let blend_end = overlay.old_walls[0].1;
        st.mission.data.current = 2;
        overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
        assert!(overlay.horizon.is_some() && overlay.old_walls.len() == 1);
        st.mission.flight = None;
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        assert!(overlay.returning.is_some() && overlay.horizon.is_none());
        let finish = overlay.returning.unwrap();
        assert!(finish >= blend_end + motion.overview().unwrap().period() * 4);
        overlay.tick(blend_end);
        assert!(overlay.returning.is_some() && overlay.old_walls.len() == 1);
        overlay.tick(finish);
        assert!(overlay.blends.is_empty());
        assert!(overlay.returning.is_none() && overlay.old_walls.is_empty());
        st.mission.frost.insert((2, m.id), Bitmap::new(1, 1, vec![15, 100, 160, 255]));
        overlay.step_aside(&st, motion, Side::Here, None);
        overlay.step_aside(&st, motion, Side::Panel, None);
        overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
        assert!(overlay.frost.is_some());
        overlay.step_aside(&st, motion, Side::Here, None);
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        assert!(overlay.frost.is_none());
        overlay.tick(Instant::now() + Duration::from_secs(2));
        assert!(overlay.old_walls.is_empty());
        let still = Motion { reduced: true, ..motion };
        overlay.overview_only = true;
        let other = Shown { panel: Some(Panel { what: What::Overview, monitor: -1, from: Rect::default() }), ..Default::default() };
        overlay.refresh(&st, still, &other, u32::MAX).unwrap();
        assert!(overlay.bar.is_empty() && overlay.sheet.is_some());
        overlay.refresh(&st, still, &Shown::default(), u32::MAX).unwrap();
        assert!(overlay.returning.is_none());
        win::destroy(h);
    }
    #[test]
    #[ignore = "requires a signed-in Windows compositor"]
    fn native_dock_reversal() {
        use smooth_platform::util;
        use windows::core::w;
        use windows::Win32::System::WinRT::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _queue = unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        win::register().unwrap();
        let mut m = util::monitors().into_iter().find(|m| m.primary).unwrap();
        m.x = -12500;
        m.y = -12500;
        let gfx = Gfx::new().unwrap();
        let motion = Motion::default();
        let st = crate::render::demo(true, None, None);
        let mut overlay = Overlay::new(&gfx, &st, &m).unwrap();
        overlay.restyle(&st, motion, false, None).unwrap();
        overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
        let icon = overlay.app_icon(&st.tasks[0].id).unwrap();
        let sample = unsafe {
            CreateWindowExW(WS_EX_APPWINDOW | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Motion sample"), WS_OVERLAPPEDWINDOW, m.x + 140, m.y + 120, 420, 280, None, None, None, None)
                .unwrap()
        };
        let h = util::id(sample);
        unsafe {
            let _ = ShowWindow(sample, SW_SHOWNOACTIVATE);
        }
        let window = DockWindow::capture(h, false).unwrap();
        assert!(!window.interrupted());
        crate::app_motion::verify_prompt(&window);
        let reduced = Motion { reduced: true, ..motion };
        overlay.app_feedback(&st, reduced, &icon, window.frame, true).unwrap();
        assert!(overlay.feedback.is_none());
        for opening in [true, false] {
            overlay.app_feedback(&st, motion, &icon, window.frame, opening).unwrap();
            let end = overlay.feedback.as_ref().unwrap().1;
            overlay.tick(end);
            assert!(overlay.feedback.is_none());
        }
        let anchor = rect(overlay.ctx.w * 0.6, overlay.ctx.h - 55., 38., 34.);
        assert!(overlay.dock_window(h, anchor, motion, false));
        unsafe {
            let _ = ShowWindow(sample, SW_SHOWMINNOACTIVE);
        }
        assert!(unsafe { IsIconic(sample) }.as_bool());
        assert_eq!(overlay.reverse_dock(h + 1, motion), None);
        assert_eq!(overlay.reverse_dock(h, reduced), None);
        for restore in [true, false, true, false] {
            let f = overlay.dock.as_mut().unwrap();
            f.started = Instant::now() - Duration::from_secs_f32(f.path.duration * 0.44);
            assert_eq!(overlay.reverse_dock(h, motion), Some(restore));
            assert!(unsafe { IsIconic(sample) }.as_bool());
        }
        assert_eq!(overlay.reverse_dock(h, motion), Some(true));
        let flight = overlay.dock.as_mut().unwrap();
        flight.handoff = Instant::now();
        flight.started = flight.handoff - Duration::from_secs_f32(flight.path.duration);
        assert_eq!(overlay.reverse_dock(h, motion), Some(false));
        overlay.tick(Instant::now() + Duration::from_secs(2));
        assert!(overlay.dock.is_none());
        assert!(unsafe { IsIconic(sample) }.as_bool());
        wins_for_test_close(h);
        crate::app_motion::verify_destroyed(&window);
    }

    fn wins_for_test_close(h: isize) {
        use windows::Win32::UI::WindowsAndMessaging::*;
        smooth_platform::wins::close(h);
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }

    #[test]
    #[ignore = "shows a temporary window and changes focus"]
    fn native_dock_round_trip() {
        use smooth_platform::{util, wins};
        use windows::core::w;
        use windows::Win32::System::WinRT::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _queue = unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        win::register().unwrap();
        let m = util::monitors().into_iter().find(|m| m.primary).unwrap();
        let gfx = Gfx::new().unwrap();
        let st = crate::render::demo(true, None, None);
        let motion = Motion::default();
        let mut overlay = Overlay::new(&gfx, &st, &m).unwrap();
        let icon = rect(overlay.ctx.w * 0.52, overlay.ctx.h - 54., 38., 34.);
        let sample = unsafe { CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), w!("Smooth dock preview"), WS_OVERLAPPEDWINDOW, m.w / 2 - 240, m.h / 2 - 160, 480, 320, None, None, None, None).unwrap() };
        let h = util::id(sample);
        win::visible(h, true);
        wins::front(h);
        win::visible(overlay.show, true);
        win::raise(overlay.show);
        let pump = |overlay: &mut Overlay| unsafe {
            let mut msg = MSG::default();
            let mut faded = false;
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                overlay.tick(Instant::now());
                if let Some(flight) = &overlay.dock {
                    faded |= flight.fading && (!flight.restoring || flight.ready.is_some());
                } else {
                    break faded;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        pump(&mut overlay);
        let before = DockWindow::capture(h, false).unwrap().frame;
        assert!(!overlay.dock_window(h, icon, Motion { reduced: true, ..motion }, false));
        assert!(!overlay.dock_window(0, icon, motion, true));
        assert!(overlay.dock_window(h, icon, motion, false));
        wins::minimize(h);
        assert!(pump(&mut overlay));
        assert!(unsafe { IsIconic(sample) }.as_bool());
        assert!(overlay.dock_window(h, icon, motion, true));
        assert_eq!(overlay.dock.as_ref().unwrap().window.frame, before);
        assert!(pump(&mut overlay));
        assert_eq!(DockWindow::capture(h, false).unwrap().frame, before);
        unsafe {
            let _ = ShowWindow(sample, SW_MAXIMIZE);
        }
        pump(&mut overlay);
        let zoomed = DockWindow::capture(h, false).unwrap().frame;
        assert!(unsafe { IsZoomed(sample) }.as_bool());
        assert!(overlay.dock_window(h, icon, motion, false));
        wins::minimize(h);
        assert!(pump(&mut overlay));
        assert!(overlay.dock_window(h, icon, motion, true));
        assert_eq!(overlay.dock.as_ref().unwrap().window.frame, zoomed);
        assert!(pump(&mut overlay));
        assert!(unsafe { IsZoomed(sample) }.as_bool());
        assert_eq!(DockWindow::capture(h, false).unwrap().frame, zoomed);
        assert!(overlay.dock_window(h, icon, motion, false));
        win::destroy(h);
        overlay.tick(Instant::now() + Duration::from_secs(1));
        assert!(overlay.dock.is_none());
    }
    #[test]
    #[ignore = "requires a signed-in Windows desktop"]
    fn switcher_reopens_during_its_spring() {
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        win::register().unwrap();
        let m = smooth_platform::util::monitors().remove(0);
        let gfx = Gfx::new().unwrap();
        let mut st = crate::render::demo(true, None, None);
        for (frost, aberration) in [(0., 0.), (0.5, 1.), (1., 0.5)] {
            let material = Backdrop::liquid(&gfx, 1., 36., Optics { frost, refraction: 1., aberration, saturation: 0.6, rim: 0.6 }).unwrap();
            let style = GlassStyle::new(&gfx, material, 1., 0.32).unwrap();
            let glass = Glass::new(&gfx, (320., 48.)).unwrap();
            glass.style(&style, &st.pal).unwrap();
            assert!(glass.has_optics());
        }
        st.switch.truncate(4);
        assert!(!st.switch.is_empty());
        let sample = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let w = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!("Switcher fixture"),
                WS_OVERLAPPEDWINDOW,
                -12500,
                -12500,
                640,
                420,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
            smooth_platform::util::id(w)
        };
        let old = st.switch[0];
        st.switch[0] = sample;
        st.wins.iter_mut().find(|w| w.hwnd == old).unwrap().hwnd = sample;
        let owner = st.owner.remove(&old).unwrap();
        st.owner.insert(sample, owner);
        let mut overlay = Overlay::new(&gfx, &st, &m).unwrap();
        overlay.restyle(&st, Motion::default(), false, None).unwrap();
        let memory = Shown { panel: Some(Panel { what: What::Widget(Island::Memory), monitor: m.id, from: rect(100., 540., 100., 36.) }), ..Default::default() };
        let instant = Motion { reduced: true, ..Default::default() };
        overlay.refresh(&st, instant, &memory, u32::MAX).unwrap();
        assert!(overlay.pop.as_ref().unwrap().glass.has_optics());
        assert!(overlay.bar.iter().all(|(_, s)| s.glass.has_optics()));
        overlay.restyle(&st, instant, true, None).unwrap();
        assert!(!overlay.pop.as_ref().unwrap().glass.has_optics());
        st.cfg.look.island_liquid = false;
        overlay.restyle(&st, instant, false, None).unwrap();
        assert!(matches!(overlay.style.backdrop, Backdrop::Live));
        st.cfg.look.island_liquid = true;
        overlay.restyle(&st, instant, false, None).unwrap();
        overlay.refresh(&st, instant, &Shown::default(), u32::MAX).unwrap();
        let shown = Shown { panel: Some(Panel { what: What::Switcher, monitor: m.id, from: Rect::default() }), ..Default::default() };
        let motion = Motion::default();
        overlay.thumbs.spring_in((100., 100.), 0.8, motion.switcher().unwrap()).unwrap();
        assert!(overlay.thumbs.healthy());
        overlay.thumbs.reset_scale();
        for &layout in smooth_core::config::SwitcherLayout::ALL {
            st.cfg.general.switcher_layout = layout;
            for motion in [motion, motion, Motion { reduced: true, ..motion }] {
                overlay.refresh(&st, motion, &shown, u32::MAX).unwrap();
                let sheet = overlay.sheet.as_ref().unwrap();
                assert_eq!(sheet.what, What::Switcher);
                assert!(sheet.rect.w > 0. && sheet.rect.h > 0.);
                assert!(sheet.glass.has_optics());
                st.selected = 0;
                overlay.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
                let list = overlay.wanted_pictures();
                assert!(list.iter().any(|v| v.0 == st.switch[st.selected]));
                assert!(overlay.thumbs.shows(&list));
                assert!(overlay.thumbs.any(&[(sample, Rect::default())]));
                st.selected = 1;
                overlay.refresh(&st, motion, &shown, views::topic::VIEW).unwrap();
                overlay.refresh(&st, motion, &Shown::default(), u32::MAX).unwrap();
                assert!(overlay.sheet.is_none());
            }
        }
        win::destroy(sample);
    }

    #[test]
    fn refreshes_do_not_starve_pending_window_previews() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(180);
        let a = [(1, rect(10.0, 20.0, 160.0, 90.0))];
        let b = [(2, rect(10.0, 20.0, 160.0, 90.0))];

        assert_eq!(plan_thumbs(&a, false, None, &[], t0, delay), ThumbPlan::Wait(t0 + delay));
        // Another refresh arrives before the reveal deadline: keep the original deadline.
        assert_eq!(plan_thumbs(&a, false, Some(t0 + delay), &a, t0 + Duration::from_millis(80), delay), ThumbPlan::Keep);
        // Once shown on a healthy device, no extra timer is armed.
        assert_eq!(plan_thumbs(&a, true, None, &[], t0 + delay, delay), ThumbPlan::Shown);
        // Switching to another app reschedules for the new target.
        assert_eq!(plan_thumbs(&b, false, Some(t0 + delay), &a, t0 + Duration::from_millis(100), delay), ThumbPlan::Wait(t0 + Duration::from_millis(100) + delay));
        // If the preview device is lost (`shown == false`), a refresh schedules recovery immediately.
        assert_eq!(plan_thumbs(&a, false, None, &[], t0 + Duration::from_secs(5), delay), ThumbPlan::Wait(t0 + Duration::from_secs(5) + delay));
        assert_eq!(plan_thumbs(&[], false, Some(t0 + delay), &a, t0, delay), ThumbPlan::Clear);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            for what in [What::Start, What::Home, What::Clips, What::Code, What::Shot, What::Update] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            assert_eq!(grows_from(&st, &What::Quick(Quick::Main)), (!floating).then_some(Island::Status));
            assert_eq!(grows_from(&st, &What::Widget(Island::Github)), None);
        }
    }
    #[test]
    fn islands_retreat_only_for_the_picker_and_return_on_dismissal() {
        let shown = Shown { panel: Some(Panel { what: What::Overview, monitor: 1, from: Rect::default() }), ..Default::default() };
        let mut mission = crate::desktops::Model::default();
        let side = |shown: &Shown, mission: &crate::desktops::Model| Side::of(Scene { middle: true, overview: shown.browsing_desktops(mission), ..Default::default() });
        assert_eq!(side(&shown, &mission), Side::Panel);
        for direct in [false, true] {
            for sent in [false, true] {
                mission.flight = Some(crate::desktops::Transfer { from: 1, to: 2, direction: 1., sent, direct });
                assert_eq!(side(&shown, &mission), if direct { Side::Here } else { Side::Panel });
                assert_eq!(side(&Shown::default(), &mission), Side::Here);
            }
        }
        mission.flight = None;
        assert_eq!(side(&Shown::default(), &mission), Side::Here);
    }

    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(Scene { overview: true, revealed: true, news: true, ..Default::default() }), Side::Panel);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
