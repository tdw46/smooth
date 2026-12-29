//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
use smooth_shapes::{rect, Rect};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows_numerics::Matrix3x2;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

struct Tree {
    dev: IDCompositionDesktopDevice,
    host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

impl Tree {
    fn new(win: HWND) -> Option<Tree> {
        unsafe {
            (|| -> Result<Tree> {
                let dev: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
                let _target = dev.CreateTargetForHwnd(win, true)?;
                let host = dev.CreateVisual()?;
                _target.SetRoot(&host)?;
                Ok(Tree { dev, host, _target })
            })()
            .ok()
        }
    }
    fn raise(&self, page: &IDCompositionVisual2) -> Result<()> {
        unsafe {
            self.host.RemoveVisual(page)?;
            self.host.AddVisual(page, false, None)
        }
    }
    fn valid(&self) -> bool {
        unsafe {
            match self.dev.cast::<IDCompositionDevice>() {
                Ok(d) => d.CheckDeviceState().is_ok_and(|ok| ok.as_bool()),
                Err(_) => true,
            }
        }
    }
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
    /// The last list applied on the current tree, including windows DWM refused to register.
    wanted: Vec<(isize, Rect)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Plain,
    Rounded,
    Dock,
}

impl Frame {
    fn source_flags(self) -> u32 {
        match self {
            Self::Dock => 0,
            _ => DWM_TNP_RECTSOURCE,
        }
    }
}

#[derive(PartialEq)]
pub struct Caption {
    pub name: String,
    pub app: String,
    pub image: usize,
    pub scale: f32,
    pub width: f32,
    pub size: f32,
}

struct Pic {
    label: Option<(Caption, IDCompositionVisual2)>,
    lifted: bool,
    source: isize,
    /// The place it was given, and the part of it that it fills.
    at: Rect,
    fills: Rect,
    natural: (f32, f32),
    k: f32,
    id: isize,
    /// Only with rounded corners.
    page: Option<IDCompositionVisual2>,
    bands: Vec<Band>,
    extra: Vec<isize>,
}

#[derive(Debug, PartialEq)]
enum Recovery {
    /// Committed cleanly, or nothing needed DirectComposition.
    Done,
    /// Device failed on first try: drop it, build a fresh one, and try rounded thumbnails again.
    Rebuild,
    /// Still failing after a rebuild: drop it and fall back to plain DWM thumbnails.
    Plain,
}

fn after_commit(ok: bool, rebuilt: bool) -> Recovery {
    if ok {
        Recovery::Done
    } else if !rebuilt {
        Recovery::Rebuild
    } else {
        Recovery::Plain
    }
}

fn settled(tree_valid: bool, wanted: &[(isize, Rect)], list: &[(isize, Rect)]) -> bool {
    tree_valid && wanted == list
}

fn spring_curve(tree: &Tree, start: f32, end: f32, spring: smooth_motion::Spring) -> Result<IDCompositionAnimation> {
    curve_until(tree, start, end, spring, spring.settle(0.0005))
}

fn curve_until(tree: &Tree, start: f32, end: f32, spring: smooth_motion::Spring, duration: f32) -> Result<IDCompositionAnimation> {
    unsafe {
        let curve = tree.dev.CreateAnimation()?;
        let step = duration / 40.;
        for i in 0..40 {
            let t = i as f32 * step;
            let (a, v) = spring.sample(start, 0., end, t);
            let (b, w) = spring.sample(start, 0., end, t + step);
            let slope = (b - a) / step;
            curve.AddCubic(t as f64, a, v, (3. * slope - 2. * v - w) / step, (v + w - 2. * slope) / (step * step))?;
        }
        curve.End(duration as f64, end)?;

        Ok(curve)
    }
}

#[derive(Clone, Copy)]
pub enum Travel {
    Open,
    Switch,
    Return(f32),
    Depart(f32, f32),
    Arrive(f32),
    Dock { icon: Rect, path: DockPath },
}

impl Travel {
    fn duration(self, spring: smooth_motion::Spring) -> f32 {
        match self {
            Self::Dock { path, .. } => path.duration,
            _ => spring.settle(0.0005),
        }
    }
}

#[derive(Clone, Copy)]
pub struct DockPath {
    from: f32,
    to: f32,
    tangent: f32,
    pub duration: f32,
}

impl DockPath {
    fn new(spring: smooth_motion::Spring, restore: bool) -> Self {
        let to = if restore { 1. } else { 0. };
        let duration = if restore { 12.5 / spring.omega } else { spring.settle(0.0005) };
        Self { from: 1. - to, to, tangent: 2. * to - 1., duration }
    }

    fn phase(self, t: f32) -> (f32, f32) {
        let u = (t / self.duration).clamp(0., 1.);
        let d = self.to - self.from;
        let correction = self.tangent - d;
        let x = self.from + u * (d + correction * (1. - u).powi(2));
        (x.clamp(0., 1.), (d + correction * (1. - u) * (1. - 3. * u)) / self.duration)
    }

    fn reversed(self, elapsed: f32, spring: smooth_motion::Spring) -> Self {
        let (from, velocity) = self.phase(elapsed);
        let mut next = Self::new(spring, self.to == 0.);
        next.from = from;
        next.duration *= (next.to - from).abs().sqrt().max(0.16);
        next.tangent = (velocity * next.duration).clamp(-2. * from, 2. * (1. - from));
        next
    }

    fn progress(self, t: f32) -> (f32, f32) {
        let (u, speed) = self.phase(t);
        let remaining = 1. - u;
        let value = if u < 0.5 { u.powi(3) * (10. + u * (6. * u - 15.)) } else { 1. - remaining.powi(3) * (10. + remaining * (6. * remaining - 15.)) };
        (value, speed * 30. * u.powi(2) * remaining.powi(2))
    }

    fn bend(self, t: f32) -> (f32, f32) {
        let (p, speed) = self.progress(t);
        pinch(p, speed)
    }
}

pub const PICKER_LIFT: f32 = 36.;

fn dock_point(window: Rect, scale: f32, icon: Rect) -> (f32, f32, f32) {
    let k = (icon.w / window.w).min(icon.h / window.h).min(1.) * 0.22;
    (scale * k, icon.cx() - window.w * k * 0.5, icon.cy() - window.h * k * 0.5)
}

type Movement<'a> = (&'a [(isize, Rect)], smooth_motion::Spring, Travel);

type Band = (IDCompositionVisual2, IDCompositionVisual2);
const BANDS: usize = 24;
const TENSION: f32 = 5.4;

fn bend(band: usize, height: f32, anchor: f32, target: f32) -> [(i32, i32, f32); 6] {
    let start = band as f32 / BANDS as f32;
    let stop = (band + 1) as f32 / BANDS as f32;
    let weight = |p: f32| {
        let t = if target >= height / 2. { p } else { 1. - p };
        (t * t * (3. - 2. * t)).powi(2)
    };
    let slope = (weight(stop) - weight(start)) / (stop - start);
    let offset = weight(start) - slope * start;
    let destination = if target >= height / 2. { target.max(height) } else { target.min(0.) };
    let pull = |p: f32| weight(p) * destination;
    let y = (pull(stop) - pull(start)) / (stop - start);
    [(1, 0, anchor * slope / height), (3, 0, anchor * offset), (1, 3, slope / height), (3, 3, offset), (1, 1, y / height), (3, 1, pull(start) - start * y)]
}

fn pinch(progress: f32, speed: f32) -> (f32, f32) {
    let left = 1. - progress;
    let norm = 256. / 27.;
    ((norm * progress * left.powi(3)).min(1.), norm * speed * left.powi(2) * (1. - 4. * progress))
}

fn genie(t: &Tree, pic: &Pic, icon: Rect, path: DockPath) -> Result<()> {
    let duration = path.duration;
    let h = pic.fills.h / pic.k;
    let anchor = (icon.cx() - pic.fills.x) / pic.k;
    unsafe {
        for (i, (band, _)) in pic.bands.iter().enumerate() {
            let matrix = t.dev.CreateMatrixTransform3D()?;
            for (row, col, amplitude) in bend(i, h, anchor, (icon.cy() - pic.fills.y) / pic.k) {
                let value = if row == col { 1. } else { 0. };
                let curve = t.dev.CreateAnimation()?;
                let amp = amplitude * TENSION;
                let step = duration / 32.;
                for i in 0..32 {
                    let time = i as f32 * step;
                    let (a, v) = path.bend(time);
                    let (b, w) = path.bend(time + step);
                    let slope = (b - a) / step;
                    curve.AddCubic(time as f64, value + amp * a, amp * v, amp * (3. * slope - 2. * v - w) / step, amp * (v + w - 2. * slope) / (step * step))?;
                }
                curve.End(duration as f64, value)?;
                matrix.SetMatrixElement(row, col, &curve)?;
            }
            band.SetEffect(&matrix)?;
        }
        Ok(())
    }
}

fn sliced(t: &Tree, visual: &IUnknown, mut next: impl FnMut() -> Result<IUnknown>, size: (f32, f32)) -> Result<(IDCompositionVisual2, Vec<Band>)> {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    unsafe {
        let root = t.dev.CreateVisual()?;
        let mut bands = Vec::with_capacity(BANDS);
        for i in 0..BANDS {
            let child = if i == 0 { visual.clone() } else { next()? };
            let part = t.dev.CreateVisual()?;
            let clip = t.dev.CreateVisual()?;
            clip.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
            clip.SetClip2(&D2D_RECT_F { left: 0., top: size.1 * i as f32 / BANDS as f32, right: size.0, bottom: size.1 * (i + 1) as f32 / BANDS as f32 })?;
            clip.AddVisual(&child.cast::<IDCompositionVisual2>()?, false, None)?;
            part.AddVisual(&clip, false, None)?;
            root.AddVisual(&part, false, None)?;
            bands.push((part, clip));
        }
        Ok((root, bands))
    }
}

fn moving_layers(origins: &[(isize, Rect)], pictures: &[Pic]) -> Vec<(usize, Rect)> {
    origins
        .iter()
        .rev()
        .filter_map(|(h, home)| {
            let (i, _) = pictures.iter().enumerate().filter(|(_, p)| p.source == *h).max_by(|(_, a), (_, b)| a.at.y.total_cmp(&b.at.y))?;
            Some((i, *home))
        })
        .collect()
}

impl Thumbs {
    pub fn travel(&self, origins: &[(isize, Rect)], spring: smooth_motion::Spring, way: Travel) -> Result<usize> {
        let Some(tree) = self.tree.as_ref() else { return Ok(0) };
        let mut count = 0;
        let mut homes = vec![None; self.shown.len()];
        for (index, home) in moving_layers(origins, &self.shown) {
            homes[index] = Some(home);
            if let Some(page) = &self.shown[index].page {
                tree.raise(page)?;
            }
        }
        unsafe {
            for (pic, original) in self.shown.iter().zip(homes) {
                let Some(page) = &pic.page else { continue };
                let current = pic.fills;
                let home = original.unwrap_or(current);
                let interpolate = |t: f32| (1. + (pic.k - 1.) * t, home.x + (current.x - home.x) * t, home.y + (current.y - home.y) * t);
                let shifted = |q: (f32, f32, f32), x: f32| (q.0 * 0.84, q.1 + x + current.w * 0.08, q.2 + current.h * 0.08);
                let picker = |progress: f32| (pic.k, current.x, current.y - PICKER_LIFT * (1. - progress));
                let (start, end, fade) = match way {
                    Travel::Switch => {
                        let dest = (pic.k, current.x, current.y);
                        let (k, prev) = fit(home, pic.natural);
                        let nearby = original.is_some() && (prev.cx() - current.cx()).abs() < current.w.max(prev.w) * 1.30 && (prev.cy() - current.cy()).abs() < current.h.min(prev.h) * 0.35;
                        if nearby {
                            ((k, prev.x, prev.y), dest, None)
                        } else {
                            ((pic.k * 0.91, current.x + current.w * 0.045, current.y + current.h * 0.045), dest, Some((0.55, 1.)))
                        }
                    }
                    Travel::Open if original.is_some() => (interpolate(0.), interpolate(1.), None),
                    Travel::Open => (picker(0.), picker(1.), Some((0., 1.))),
                    Travel::Return(t) if original.is_some() => (interpolate(t), interpolate(0.), None),
                    Travel::Return(t) => (picker(t), picker(0.), Some((t.clamp(0., 1.), 0.))),
                    Travel::Depart(x, t) => {
                        let at = if original.is_some() { interpolate(t) } else { interpolate(1.) };
                        (at, shifted(at, -x), Some((1., 0.)))
                    }
                    Travel::Dock { icon, .. } => (dock_point(current, pic.k, icon), (pic.k, current.x, current.y), None),
                    Travel::Arrive(x) => (shifted(interpolate(1.), x), interpolate(1.), Some((0., 1.))),
                };
                if let Travel::Dock { icon, path } = way {
                    if !pic.bands.is_empty() {
                        genie(tree, pic, icon, path)?;
                    }
                }
                let matrix = tree.dev.CreateMatrixTransform()?;
                let curve = |a: f32, b: f32| {
                    if let Travel::Dock { path, .. } = way {
                        let d = path.duration;
                        let anim = tree.dev.CreateAnimation()?;
                        let sample = |t| {
                            let (x, v) = path.progress(t);
                            (a + (b - a) * x, (b - a) * v)
                        };
                        let step = d / 24.;
                        for i in 0..24 {
                            let t = i as f32 * step;
                            let (x, v) = sample(t);
                            let (y, w) = sample(t + step);
                            let slope = (y - x) / step;
                            anim.AddCubic(t as f64, x, v, (3. * slope - 2. * v - w) / step, (v + w - 2. * slope) / (step * step))?;
                        }
                        anim.End(d as f64, if path.to == 1. { b } else { a })?;
                        Ok::<_, Error>(anim)
                    } else {
                        curve_until(tree, a, b, spring, way.duration(spring))
                    }
                };
                let scale = curve(start.0, end.0)?;
                matrix.SetMatrixElement(0, 0, &scale)?;
                matrix.SetMatrixElement(1, 1, &scale)?;
                matrix.SetMatrixElement(2, 0, &curve(start.1, end.1)?)?;
                matrix.SetMatrixElement(2, 1, &curve(start.2, end.2)?)?;
                page.SetTransform(&matrix)?;
                if let Travel::Dock { path, .. } = way {
                    let effect = tree.dev.CreateEffectGroup()?;
                    let opacity = tree.dev.CreateAnimation()?;
                    let step = path.duration / 32.;
                    let alpha = |t| (path.progress(t).0 * 6.).clamp(0., 1.);
                    for i in 0..32 {
                        let t = i as f32 * step;
                        opacity.AddCubic(t as f64, alpha(t), (alpha(t + step) - alpha(t)) / step, 0., 0.)?;
                    }
                    opacity.End(path.duration as f64, path.to)?;
                    effect.SetOpacity(&opacity)?;
                    page.SetEffect(&effect)?;
                } else if let Some((a, b)) = fade {
                    let effect = tree.dev.CreateEffectGroup()?;
                    let opacity = spring_curve(tree, a, b, smooth_motion::Spring::new(spring.omega * 1.65, 1.))?;
                    effect.SetOpacity(&opacity)?;
                    page.SetEffect(&effect)?;
                }
                count += 1;
            }
            tree.dev.Commit()?;
        }
        Ok(count)
    }
    pub fn spring_in(&mut self, center: (f32, f32), start: f32, spring: smooth_motion::Spring) -> Result<()> {
        let Some(tree) = self.tree() else { return Ok(()) };
        unsafe {
            let transform = tree.dev.CreateScaleTransform()?;
            transform.SetCenterX2(center.0)?;
            transform.SetCenterY2(center.1)?;
            let curve = spring_curve(tree, start, 1., spring)?;
            transform.SetScaleX(&curve)?;
            transform.SetScaleY(&curve)?;
            tree.host.SetTransform(&transform)?;
            tree.dev.Commit()
        }
    }

    pub fn reset_scale(&self) {
        if let Some(tree) = &self.tree {
            unsafe {
                let _ = tree.host.SetTransform2(&Matrix3x2 { M11: 1., M22: 1., ..Default::default() }).and_then(|_| tree.dev.Commit());
            }
        }
    }

    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![], wanted: vec![] }
    }
    /// Whether the composition device, if created, is still valid.
    pub fn healthy(&self) -> bool {
        self.tree.as_ref().is_none_or(Tree::valid)
    }
    fn tree(&mut self) -> Option<&Tree> {
        if !self.healthy() {
            self.tree = None;
        }
        if self.tree.is_none() {
            self.tree = Tree::new(self.win);
        }
        self.tree.as_ref()
    }
    /// Whether this exact list has already been applied on a healthy device.
    pub fn shows(&self, list: &[(isize, Rect)]) -> bool {
        settled(self.healthy(), &self.wanted, list)
    }
    /// Drop the composition device so the next preview builds a fresh one after a display or DWM reset.
    pub fn recover(&mut self) {
        self.clear();
        self.tree = None;
    }
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        self.present(list, radius, None);
    }
    pub fn switcher(&mut self, list: &[(isize, Rect)], radius: f32, spring: Option<smooth_motion::Spring>) {
        if self.shows(list) {
            return;
        }
        if let Some(spring) = spring.filter(|_| self.healthy() && !self.wanted.is_empty() && !list.is_empty()) {
            let previous = self.wanted.clone();
            self.show_moving(list, radius, &previous, spring, Travel::Switch);
        } else {
            self.show(list, radius);
        }
    }
    pub fn reflow(&mut self, list: &[(isize, Rect)]) -> bool {
        if !self.healthy() || self.wanted.len() != list.len() || !self.wanted.iter().zip(list).all(|(a, b)| a.0 == b.0) {
            return false;
        }
        if self.wanted == list {
            return true;
        }
        let mut slots = self.wanted.iter().zip(list);
        for pic in &mut self.shown {
            let Some((_, &(_, at))) = slots.find(|(old, _)| **old == (pic.source, pic.at)) else {
                self.recover();
                return false;
            };
            if pic.at != at {
                pic.at = at;
                (pic.k, pic.fills) = fit(at, pic.natural);
                if pic.position().is_err() {
                    self.recover();
                    return false;
                }
            }
        }
        if self.tree.as_ref().is_some_and(|tree| unsafe { tree.dev.Commit() }.is_err()) {
            self.recover();
            return false;
        }
        self.wanted.copy_from_slice(list);
        true
    }

    pub fn stretch(&mut self, list: &[(isize, Rect)]) -> bool {
        if self.shown.is_empty() {
            self.apply(list, 8., Frame::Rounded);
        }
        let Some(tree) = &self.tree else { return false };
        if self.shown.len() != list.len() || list.is_empty() {
            return false;
        }
        for (pic, &(source, r)) in self.shown.iter().zip(list) {
            let Some(page) = &pic.page else { return false };
            if source != pic.source || pic.fills.w <= 0. || pic.fills.h <= 0. {
                return false;
            }
            let matrix = Matrix3x2 { M11: r.w * pic.k / pic.fills.w, M22: r.h * pic.k / pic.fills.h, M31: r.x, M32: r.y, M12: 0., M21: 0. };
            if unsafe { page.SetTransform2(&matrix) }.is_err() {
                return false;
            }
        }
        unsafe { tree.dev.Commit().is_ok() }
    }

    pub fn decorate(&mut self, gfx: &crate::Gfx, key: (isize, Rect), badge: Caption, animate: bool, draw: impl FnOnce(&mut crate::Painter)) -> Result<bool> {
        use windows::Win32::Graphics::{Direct2D::ID2D1DeviceContext, Dxgi::Common::*};
        let Some(t) = self.tree.as_ref() else { return Ok(false) };
        let Some(p) = self.shown.iter_mut().rfind(|p| (p.source, p.at) == key) else { return Ok(false) };
        let Some(page) = &p.page else { return Ok(false) };
        if p.label.as_ref().is_some_and(|(old, _)| *old == badge) {
            return Ok(true);
        }
        let scale = badge.scale;
        let w = (badge.width * scale).ceil() as u32;
        let h = ((badge.size + 28.) * scale).ceil() as u32;
        unsafe {
            let factory = t.dev.CreateSurfaceFactory(&*gfx.device.borrow())?;
            let surface = factory.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut at)?;
            dc.SetDpi(96., 96.);
            let base = Matrix3x2 { M11: scale, M22: scale, M31: at.x as f32, M32: at.y as f32, ..Default::default() };
            dc.SetTransform(&base);
            dc.Clear(None);
            draw(&mut crate::Painter::new(&dc, gfx, base, scale, (w as f32 / scale, h as f32 / scale)));
            surface.EndDraw()?;
            let visual = t.dev.CreateVisual()?;
            visual.SetContent(&surface)?;
            visual.SetTransform2(&p.label_matrix(&badge))?;
            if animate {
                let alpha = t.dev.CreateAnimation()?;
                alpha.AddCubic(0., 0., 0., 0., 0.)?;
                alpha.AddCubic(0.12, 0., 8., 0., 0.)?;
                alpha.End(0.245, 1.)?;
                let effect = t.dev.CreateEffectGroup()?;
                effect.SetOpacity(&alpha)?;
                visual.SetEffect(&effect)?;
            }
            page.AddVisual(&visual, false, None)?;
            if let Some((_, old)) = p.label.replace((badge, visual)) {
                page.RemoveVisual(&old)?;
            }
            t.dev.Commit()?;
        }
        Ok(true)
    }

    pub fn unlabel(&mut self) {
        for p in &mut self.shown {
            if let (Some(page), Some((_, label))) = (&p.page, p.label.take()) {
                unsafe {
                    let _ = page.RemoveVisual(&label);
                }
            }
        }
        if let Some(t) = &self.tree {
            unsafe {
                let _ = t.dev.Commit();
            }
        }
    }

    pub fn carry(&mut self, key: (isize, Rect), from: Rect, landing: Option<(Rect, smooth_motion::Spring)>) -> Result<bool> {
        let Some(p) = self.shown.iter_mut().rfind(|p| (p.source, p.at) == key) else { return Ok(false) };
        let zoom = from.w / p.at.w.max(1.);
        let q = from.center(p.fills.w * zoom, p.fills.h * zoom);
        let Some((t, page)) = self.tree.as_ref().zip(p.page.as_ref()) else {
            let saved = p.fills;
            p.fills = landing.map_or(q, |(target, _)| fit(target, p.natural).1);
            p.put();
            p.fills = saved;
            p.lifted = true;
            return Ok(true);
        };
        unsafe {
            if !p.lifted {
                t.host.RemoveVisual(page)?;
                t.host.AddVisual(page, false, None)?;
                p.lifted = true;
            }
            if let Some((target, s)) = landing {
                let (k, end) = fit(target, p.natural);
                let matrix = t.dev.CreateMatrixTransform()?;
                let scale = spring_curve(t, p.k * zoom, k, s)?;
                matrix.SetMatrixElement(0, 0, &scale)?;
                matrix.SetMatrixElement(1, 1, &scale)?;
                matrix.SetMatrixElement(2, 0, &spring_curve(t, q.x, end.x, s)?)?;
                matrix.SetMatrixElement(2, 1, &spring_curve(t, q.y, end.y, s)?)?;
                page.SetTransform(&matrix)?;
                if target != p.at {
                    if let Some((_, label)) = &p.label {
                        let effect = t.dev.CreateEffectGroup()?;
                        effect.SetOpacity(&spring_curve(t, 1., 0., s)?)?;
                        label.SetEffect(&effect)?;
                    }
                }
            } else {
                page.SetTransform2(&Matrix3x2 { M11: p.k * zoom, M22: p.k * zoom, M31: q.x, M32: q.y, ..Default::default() })?;
            }
            t.dev.Commit()?;
        }
        Ok(true)
    }

    pub fn lower(&mut self) {
        for p in self.shown.iter_mut().filter(|p| p.lifted) {
            p.lifted = false;
            if let Some((_, label)) = &p.label {
                unsafe {
                    let _ = label.SetEffect(None::<&IDCompositionEffect>);
                }
            }
            p.put();
        }
        if let Some(t) = &self.tree {
            for p in &self.shown {
                if let Some(page) = &p.page {
                    let _ = t.raise(page);
                }
            }
            unsafe {
                let _ = t.dev.Commit();
            }
        }
    }

    pub fn freeze_dock(&self) {
        if let [pic] = self.shown.as_slice() {
            unsafe {
                const DWM_TNP_FREEZE: u32 = 0x10_0000;
                let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_FREEZE, ..Default::default() };
                let _ = DwmUpdateThumbnailProperties(pic.id, &p);
                if let (Some(t), Some((band, first))) = (&self.tree, pic.bands.first()) {
                    pic.put();
                    let _ = band.SetEffect(None::<&IDCompositionEffect>);
                    let _ = first.SetClip(None::<&IDCompositionClip>);
                    for (_, clip) in &pic.bands[1..] {
                        let _ = clip.RemoveAllVisuals();
                    }
                    if t.dev.Commit().is_ok() {
                        let _ = t.dev.WaitForCommitCompletion();
                    }
                }
            }
        }
    }

    pub fn fade_dock(&self, seconds: f32) -> Result<()> {
        let (Some(tree), [pic]) = (&self.tree, self.shown.as_slice()) else { return Ok(()) };
        let Some(page) = &pic.page else { return Ok(()) };
        unsafe {
            let opacity = tree.dev.CreateAnimation()?;
            opacity.AddCubic(0., 1., 0., -3. / seconds.powi(2), 2. / seconds.powi(3))?;
            opacity.End(seconds as f64, 0.)?;
            let effect = tree.dev.CreateEffectGroup()?;
            effect.SetOpacity(&opacity)?;
            page.SetEffect(&effect)?;
            tree.dev.Commit()
        }
    }

    pub fn dock(&mut self, source: isize, window: Rect, icon: Rect, spring: smooth_motion::Spring, restore: bool) -> Option<DockPath> {
        self.clear();
        let list = [(source, window)];
        let path = DockPath::new(spring, restore);
        let way = Travel::Dock { icon, path };
        self.apply(&list, 8., Frame::Dock);

        if self.travel(&list, spring, way) == Ok(1) {
            self.wanted.extend_from_slice(&list);
            Some(path)
        } else {
            self.clear();
            None
        }
    }

    pub fn reverse_dock(&self, source: isize, icon: Rect, path: DockPath, elapsed: f32, spring: smooth_motion::Spring) -> Option<DockPath> {
        let [pic] = self.shown.as_slice() else { return None };
        if pic.source != source || !self.healthy() {
            return None;
        }
        let path = path.reversed(elapsed, spring);
        (self.travel(&[(source, pic.fills)], spring, Travel::Dock { icon, path }) == Ok(1)).then_some(path)
    }

    pub fn show_moving(&mut self, list: &[(isize, Rect)], radius: f32, origins: &[(isize, Rect)], spring: smooth_motion::Spring, way: Travel) {
        self.present(list, radius, Some((origins, spring, way)));
    }
    fn present(&mut self, list: &[(isize, Rect)], radius: f32, movement: Option<Movement<'_>>) {
        if !self.healthy() {
            self.recover();
        }
        if self.wanted == list && movement.is_none() {
            return;
        }
        self.apply(list, radius, Frame::Rounded);
        let mut rebuilt = false;
        loop {
            let ok = match movement {
                Some((origins, spring, way)) => self.travel(origins, spring, way).is_ok(),
                None => self.tree.as_ref().is_none_or(|t| unsafe { t.dev.Commit() }.is_ok()),
            };
            match after_commit(ok, rebuilt) {
                Recovery::Done => break,
                Recovery::Rebuild => {
                    rebuilt = true;
                    self.recover();
                    self.apply(list, radius, Frame::Rounded);
                }
                Recovery::Plain => {
                    self.recover();
                    self.apply(list, radius, Frame::Plain);
                    break;
                }
            }
        }
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    fn apply(&mut self, list: &[(isize, Rect)], radius: f32, frame: Frame) {
        let mut old = std::mem::take(&mut self.shown);
        let mut reordering = false;
        for (source, at) in list {
            // Starting over makes it blink, so one that has only moved is moved. Rounding to whole
            // pixels may have changed its size by one.
            let same = |p: &Pic| p.source == *source && (p.at.w - at.w).abs() < 1.5 && (p.at.h - at.h).abs() < 1.5;
            let found = old.iter().position(same);
            reordering |= found != Some(0);
            let pic = match found {
                Some(i) => {
                    let p = old.remove(i);
                    if reordering && p.page.as_ref().zip(self.tree.as_ref()).is_some_and(|(v, t)| t.raise(v).is_err()) {
                        self.drop_pic(p);
                        self.add(*source, *at, radius, frame)
                    } else {
                        Some(p.moved(*at))
                    }
                }
                None => self.add(*source, *at, radius, frame),
            };
            self.shown.extend(pic);
        }
        for p in old {
            self.drop_pic(p);
        }
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.shown.iter().any(|p| list.iter().any(|l| l.0 == p.source))
    }
    pub fn clear(&mut self) {
        self.wanted.clear();
        if self.shown.is_empty() {
            if !self.healthy() {
                self.tree = None;
            }
            return;
        }
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if !t.valid() || unsafe { t.dev.Commit() }.is_err() {
                self.tree = None;
            }
        }
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            for id in p.extra {
                let _ = DwmUnregisterThumbnail(id);
            }
            if let (Some(v), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&v);
            }
        }
    }
    fn add(&mut self, src: isize, at: Rect, radius: f32, frame: Frame) -> Option<Pic> {
        let win = self.win;
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            if size.cx <= 0 || size.cy <= 0 {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            }
            let (w, h) = (size.cx as f32, size.cy as f32);
            let (k, q) = fit(at, (w, h));
            let whole = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
            if frame != Frame::Plain {
                if let (Some(f), Some(t)) = (shared(), self.tree()) {
                    const ENABLE_3D: u32 = 0x400_0000;
                    let p = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | frame.source_flags() | DWM_TNP_OPACITY | ENABLE_3D,
                        rcDestination: whole,
                        rcSource: whole,
                        opacity: 255,
                        fVisible: true.into(),
                        ..Default::default()
                    };
                    let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
                    if f(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_ok() && !v.is_null() {
                        let v = IUnknown::from_raw(v);
                        let mut extra = Vec::new();
                        let slices = (frame == Frame::Dock)
                            .then(|| {
                                sliced(
                                    t,
                                    &v,
                                    || {
                                        let (mut ptr, mut key) = (std::ptr::null_mut(), 0isize);
                                        f(win, source, 2, &p, t.dev.as_raw(), &mut ptr, &mut key).ok()?;
                                        extra.push(key);
                                        if ptr.is_null() {
                                            return Err(Error::empty());
                                        }
                                        Ok(IUnknown::from_raw(ptr))
                                    },
                                    (w, h),
                                )
                            })
                            .and_then(Result::ok);
                        let (content, bands) = match slices {
                            Some((root, bands)) => (root.into(), bands),
                            None => {
                                for key in extra.drain(..) {
                                    let _ = DwmUnregisterThumbnail(key);
                                }
                                (v, Vec::new())
                            }
                        };
                        if let Ok(page) = place(t, &content, q, k, (w, h), if bands.is_empty() { radius } else { 0. }) {
                            let _ = DwmUnregisterThumbnail(plain);
                            return Some(Pic { label: None, lifted: false, source: src, at, fills: q, natural: (w, h), k, id, page: Some(page), bands, extra });
                        }
                        for key in extra {
                            let _ = DwmUnregisterThumbnail(key);
                        }
                        let _ = DwmUnregisterThumbnail(id);
                    }
                }
            }
            let p = Pic { label: None, lifted: false, source: src, at, fills: q, natural: (w, h), k, id: plain, page: None, bands: Vec::new(), extra: Vec::new() };
            p.put();
            Some(p)
        }
    }
}

fn fit(at: Rect, (w, h): (f32, f32)) -> (f32, Rect) {
    let k = (at.w / w).min(at.h / h).min(1.0);
    let q = at.center((w * k).round(), (h * k).round());
    (k, rect(q.x.round(), q.y.round(), q.w, q.h))
}

impl Pic {
    fn label_matrix(&self, badge: &Caption) -> Matrix3x2 {
        let w = (badge.width * badge.scale).ceil();
        Matrix3x2 {
            M11: 1. / self.k,
            M22: 1. / self.k,
            M31: ((self.fills.w - w) * 0.5).round() / self.k,
            M32: (self.fills.h - (badge.size * 0.66 + 2.) * badge.scale).round() / self.k,
            ..Default::default()
        }
    }
    fn moved(mut self, at: Rect) -> Pic {
        if self.at == at {
            return self;
        }
        self.fills = self.fills.offset(at.x - self.at.x, at.y - self.at.y);
        self.at = at;
        self.put();
        self
    }
    fn put(&self) {
        let _ = self.position();
    }
    fn position(&self) -> Result<()> {
        let q = self.fills;
        unsafe {
            if let Some((badge, visual)) = &self.label {
                visual.SetTransform2(&self.label_matrix(badge))?;
            }
            match &self.page {
                Some(v) => v.SetTransform2(&Matrix3x2 { M11: self.k, M12: 0.0, M21: 0.0, M22: self.k, M31: q.x, M32: q.y }),
                None => {
                    let to = RECT { left: q.x as i32, top: q.y as i32, right: q.right() as i32, bottom: q.bottom() as i32 };
                    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION, rcDestination: to, fVisible: true.into(), ..Default::default() };
                    DwmUpdateThumbnailProperties(self.id, &p)
                }
            }
        }
    }
}

fn place(t: &Tree, v: &IUnknown, at: Rect, k: f32, size: (f32, f32), radius: f32) -> Result<IDCompositionVisual2> {
    unsafe {
        let v: IDCompositionVisual2 = v.cast()?;
        let clip = t.dev.CreateRectangleClip()?;
        clip.SetLeft2(0.0)?;
        clip.SetTop2(0.0)?;
        clip.SetRight2(size.0)?;
        clip.SetBottom2(size.1)?;
        let q = radius / k;
        clip.SetTopLeftRadiusX2(q)?;
        clip.SetTopLeftRadiusY2(q)?;
        clip.SetTopRightRadiusX2(q)?;
        clip.SetTopRightRadiusY2(q)?;
        clip.SetBottomLeftRadiusX2(q)?;
        clip.SetBottomLeftRadiusY2(q)?;
        clip.SetBottomRightRadiusX2(q)?;
        clip.SetBottomRightRadiusY2(q)?;
        let page = t.dev.CreateVisual()?;
        page.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: at.x, M32: at.y })?;
        if radius > 0. {
            let body = t.dev.CreateVisual()?;
            body.SetClip(&clip)?;
            body.AddVisual(&v, false, None)?;
            page.AddVisual(&body, false, None)?;
        } else {
            page.AddVisual(&v, false, None)?;
        }
        t.host.AddVisual(&page, false, None)?;
        Ok(page)
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_lands_on_the_visible_frame_before_handoff() {
        use smooth_motion::{Motion, Speed, Style};
        assert_eq!(Frame::Dock.source_flags() & DWM_TNP_RECTSOURCE, 0);
        assert_ne!(Frame::Rounded.source_flags() & DWM_TNP_RECTSOURCE, 0);

        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            for style in [Style::Springy, Style::Calm] {
                let motion = Motion { style, speed, reduced: false };
                let spring = motion.dock_restore().unwrap();
                let way = Travel::Dock { icon: rect(1680., 1370., 38., 34.), path: DockPath::new(spring, true) };
                let mut previous = 0.;
                for i in 1..=100 {
                    let (at, _) = spring.sample(0., 0., 7680., way.duration(spring) * i as f32 / 100.);
                    assert!((previous..=7680.).contains(&at));
                    previous = at;
                }
                assert!(7680. - previous < 0.5);
                assert!(Motion { reduced: true, ..motion }.dock_restore().is_none());
            }
        }
    }

    #[test]
    fn reversing_preserves_position_and_bend_at_every_stage() {
        let motion = smooth_motion::Motion::default();
        for restore in [false, true] {
            let spring = if restore { motion.dock_restore() } else { motion.sink() }.unwrap();
            let first = DockPath::new(spring, restore);
            for i in 0..=100 {
                let mut path = first;
                for _ in 0..4 {
                    let elapsed = path.duration * i as f32 / 100.;
                    let spring = if path.to == 0. { motion.dock_restore() } else { motion.sink() }.unwrap();
                    let next = path.reversed(elapsed, spring);
                    assert_eq!(path.progress(elapsed).0, next.progress(0.).0);
                    assert_eq!(path.bend(elapsed).0, next.bend(0.).0);
                    assert_eq!(next.progress(next.duration).0, 1. - path.to);
                    assert_eq!(next.bend(next.duration).0, 0.);
                    for j in 0..=50 {
                        let t = next.duration * j as f32 / 50.;
                        assert!((0. ..=1.).contains(&next.progress(t).0));
                        assert!((0. ..=1.).contains(&next.bend(t).0));
                    }
                    path = next;
                }
            }
        }
    }

    #[test]
    fn genie_releases_the_frame_before_the_native_handoff() {
        assert_eq!(pinch(0., 0.), (0., 0.));
        assert_eq!(pinch(0.25, 1.), (1., 0.));
        assert_eq!(pinch(1., 0.), (0., 0.));
        assert!(pinch(0.999, 1.).0 * TENSION * 7680. < 0.5);
        for restore in [true, false] {
            let path = DockPath::new(smooth_motion::Motion::default().dock_restore().unwrap(), restore);
            let mut prev = if restore { 0. } else { 1. };
            for step in 0..=1000 {
                let time = path.duration * step as f32 / 1000.;
                let dist = path.progress(time).0 / (1. + TENSION * path.bend(time).0);
                assert!(if restore { dist >= prev } else { dist <= prev }, "{prev} -> {dist}");
                prev = dist;
            }
            assert!(path.bend(path.duration * if restore { 0.99 } else { 0.01 }).0 * TENSION * 7680. < 0.5);
        }
    }

    #[test]
    fn genie_is_continuous_and_aims_at_the_icon() {
        for (anchor, target) in [(-350., 1130.), (2320., 1130.), (1360., -470.), (630., 690.)] {
            for strength in [0., 1., 4., 7.5] {
                let mut last: Option<(f32, f32)> = None;
                for band in 0..BANDS {
                    let coeffs = bend(band, 720., anchor, target);
                    let project = |y: f32| {
                        let term = |i: usize| strength * (coeffs[i].2 * y + coeffs[i + 1].2);
                        let d = 1. + term(2);
                        assert!(d > 0.);
                        ((640. + term(0)) / d, (y + term(4)) / d)
                    };
                    let step = 720. / BANDS as f32;
                    let top = project(band as f32 * step);
                    let bottom = project((band + 1) as f32 * step);
                    assert!(top.1 < bottom.1);
                    if let Some((x, y)) = last {
                        assert!((x - top.0).abs() < 0.01 && (y - top.1).abs() < 0.01);
                    }
                    if strength == 0. {
                        assert_eq!(top, (640., band as f32 * step));
                    }
                    if strength == 7.5 && (target < 0. && band == 0 || target > 0. && band == BANDS - 1) {
                        let tip = if target < 0. { top } else { bottom };
                        assert!((tip.0 - anchor).abs() < (640. - anchor).abs() * 0.13);
                    }
                    last = Some(bottom);
                }
            }
        }
    }

    #[test]
    fn dock_point_centres_any_window_on_the_clicked_icon() {
        for window in [rect(0., 0., 3440., 1440.), rect(-42., 150., 540., 970.)] {
            for icon in [rect(180., 9., 38., 34.), rect(2440., 1360., 57., 51.)] {
                let (k, x, y) = dock_point(window, 0.75, icon);
                assert!((x + window.w * k / 1.5 - icon.cx()).abs() < 0.001);
                assert!((y + window.h * k / 1.5 - icon.cy()).abs() < 0.001);
                assert!(k > 0. && k < 0.1);
            }
        }
    }

    #[test]
    fn overview_stacks_by_native_depth_even_when_reusing_previews() {
        let pic = |source, y| Pic {
            label: None,
            lifted: false,
            source,
            at: rect(0., y, 120., 80.),
            fills: Rect::default(),
            natural: (120., 80.),
            k: 1.,
            id: 0,
            page: None,
            bands: Vec::new(),
            extra: Vec::new(),
        };
        let pages = [pic(10, 8.), pic(20, 8.), pic(20, 200.), pic(30, 200.), pic(10, 200.)];
        let stack = |ids: &[isize]| {
            let order = ids.iter().map(|&h| (h, Rect::default())).collect::<Vec<_>>();
            moving_layers(&order, &pages).into_iter().map(|v| v.0).collect::<Vec<_>>()
        };
        assert_eq!(stack(&[10, 20, 30]), [3, 2, 4]);
        assert_eq!(stack(&[20, 10, 30]), [3, 4, 2]);
        assert_eq!(stack(&[30, 99, 10]), [4, 3]);
        assert!(stack(&[]).is_empty());
    }

    #[test]
    fn resizing_uses_the_original_source_aspect_and_center() {
        let natural = (960., 540.);
        let full = rect(100., 200., 1000., 600.);
        assert_eq!(fit(full, natural), (1., rect(120., 230., 960., 540.)));
        assert_eq!(fit(rect(0., 0., 480., 400.), natural), (0.5, rect(0., 65., 480., 270.)));
        assert_eq!(fit(rect(0., 0., 900., 270.), natural), (0.5, rect(210., 0., 480., 270.)));
    }

    #[test]
    fn commit_failure_rebuilds_once_then_falls_back_to_plain() {
        assert_eq!(after_commit(true, false), Recovery::Done);
        assert_eq!(after_commit(true, true), Recovery::Done);
        assert_eq!(after_commit(false, false), Recovery::Rebuild);
        assert_eq!(after_commit(false, true), Recovery::Plain);
    }

    #[test]
    fn settled_list_requires_a_healthy_device_and_matching_targets() {
        let a = [(1, rect(0.0, 0.0, 100.0, 60.0))];
        let b = [(2, rect(0.0, 0.0, 100.0, 60.0))];
        assert!(settled(true, &a, &a));
        assert!(!settled(false, &a, &a), "a lost device must rebuild even for the same list");
        assert!(!settled(true, &a, &b));
        assert!(!settled(true, &[], &a));
    }
}
