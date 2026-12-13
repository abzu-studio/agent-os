//! The look: no window. Light along the screen's four edges, a different
//! motion for each phase, sound waves on the bottom edge while Claude talks,
//! a caption, and a chip naming what Claude is doing. Surfaces exist
//! only while voice is active; nothing is mapped (or composited) otherwise.

use crate::draw::{Canvas, Rgba, text_width};
use ab_glyph::FontVec;
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle,
    protocol::{wl_output, wl_shm, wl_surface},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::f32::consts::PI;

/// Logical sizes: the edge light's depth and the bottom panel's height.
const EDGE: f32 = 34.0;
const PANEL: f32 = 250.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// Recording: the edges breathe with your voice.
    Listen,
    /// Transcribing: the light gathers to the bottom centre.
    Hear,
    /// Claude thinking: two comets circle the screen.
    Think,
    /// A tool running: a flash runs round, the chip names the action.
    Act,
    /// Claude talking: waves along the bottom.
    Speak,
    Error,
}

/// What to draw this frame.
pub struct Look<'a> {
    pub phase: Phase,
    /// Seconds since the phase began.
    pub t: f32,
    /// Mic level while listening, voice envelope while speaking (0..1).
    pub level: f32,
    /// Recent envelope for the waves (newest last).
    pub wave: &'a [f32],
    pub chip: &'a str,
    pub caption: &'a str,
    /// Overall opacity (fade in and out).
    pub vis: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

struct Edge {
    side: Side,
    layer: LayerSurface,
    sc: ink::scale::Scale,
    size: (u32, u32),
}

pub struct Ui {
    registry: RegistryState,
    output: OutputState,
    compositor: CompositorState,
    shell: LayerShell,
    shm: Shm,
    pool: Option<SlotPool>,
    edges: Vec<Edge>,
    scaler: ink::scale::Scaler,
    /// A frame callback arrived: the compositor wants the next frame.
    pub frame: bool,
    font: FontVec,
    pub accent: (Rgba, Rgba, Rgba),
}

impl Ui {
    pub fn new(
        conn: &Connection,
    ) -> Result<
        (
            Ui,
            smithay_client_toolkit::reexports::client::EventQueue<Ui>,
        ),
        Box<dyn std::error::Error>,
    > {
        let (globals, queue) =
            smithay_client_toolkit::reexports::client::globals::registry_queue_init(conn)?;
        let qh = queue.handle();
        let ui = Ui {
            registry: RegistryState::new(&globals),
            output: OutputState::new(&globals, &qh),
            compositor: CompositorState::bind(&globals, &qh)?,
            shell: LayerShell::bind(&globals, &qh)?,
            shm: Shm::bind(&globals, &qh)?,
            pool: None,
            edges: Vec::new(),
            scaler: ink::scale::Scaler::bind(&globals, &qh),
            frame: false,
            font: crate::font()?,
            accent: crate::theme(),
        };
        Ok((ui, queue))
    }

    pub fn shown(&self) -> bool {
        !self.edges.is_empty()
    }

    pub fn show(&mut self, qh: &QueueHandle<Ui>) {
        if self.shown() {
            return;
        }
        for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
            let s = self.compositor.create_surface(qh);
            let l = self.shell.create_layer_surface(
                qh,
                s,
                Layer::Overlay,
                Some(if side == Side::Bottom {
                    "scope-panel"
                } else {
                    "scope"
                }),
                None,
            );
            let (a, w, h) = match side {
                Side::Top => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, 0, EDGE as u32),
                Side::Bottom => (
                    Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                    0,
                    PANEL as u32,
                ),
                Side::Left => (Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM, EDGE as u32, 0),
                Side::Right => (Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM, EDGE as u32, 0),
            };
            l.set_anchor(a);
            l.set_size(w, h);
            l.set_exclusive_zone(-1);
            l.set_keyboard_interactivity(KeyboardInteractivity::None);
            // Clicks go straight through.
            if let Ok(r) = Region::new(&self.compositor) {
                l.wl_surface().set_input_region(Some(r.wl_region()));
            }
            l.commit();
            self.edges.push(Edge {
                side,
                sc: self.scaler.surface(l.wl_surface(), qh),
                layer: l,
                size: (0, 0),
            });
        }
    }

    pub fn hide(&mut self) {
        self.edges.clear();
        self.pool = None;
    }

    fn screen(&self) -> (f32, f32) {
        let w = self
            .edges
            .iter()
            .find(|e| e.side == Side::Bottom)
            .map_or(0, |e| e.size.0);
        let h = self
            .edges
            .iter()
            .find(|e| e.side == Side::Left)
            .map_or(0, |e| e.size.1);
        (w as f32, h as f32)
    }

    pub fn draw(
        &mut self,
        qh: &QueueHandle<Ui>,
        look: &Look,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (sw, sh) = self.screen();
        if sw == 0.0 || sh == 0.0 {
            return Ok(());
        }
        self.frame = false;
        let px = |e: &Edge| e.sc.px(e.size.0 as i32, e.size.1 as i32);
        let total: usize = self
            .edges
            .iter()
            .map(&px)
            .map(|(w, h)| (w * h) as usize * 4)
            .sum();
        let pool = match &mut self.pool {
            Some(p) => p,
            p => p.insert(SlotPool::new(total * 2, &self.shm)?),
        };
        let light = Light::new(look, sw, sh, self.accent);
        for e in &self.edges {
            let (s, (pw, ph)) = (e.sc.get(), px(e));
            let (buffer, buf) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888)?;
            let mut c = Canvas {
                buf,
                w: pw as usize,
                h: ph as usize,
            };
            c.buf.fill(0);
            light.edge(&mut c, e.side, s);
            if e.side == Side::Bottom {
                panel(&mut c, &self.font, look, s, self.accent);
            }
            let surf = e.layer.wl_surface();
            e.sc.set(surf, e.size.0 as i32, e.size.1 as i32);
            surf.damage_buffer(0, 0, pw, ph);
            if e.side == Side::Bottom {
                surf.frame(
                    qh,
                    smithay_client_toolkit::compositor::FrameCallbackData(surf.clone()),
                );
            }
            buffer.attach_to(surf)?;
            e.layer.commit();
        }
        Ok(())
    }
}

/// The edge light as a function of the place around the screen.
struct Light {
    phase: Phase,
    t: f32,
    level: f32,
    vis: f32,
    w: f32,
    h: f32,
    deep: Rgba,
    accent: Rgba,
    hot: Rgba,
}

fn gauss(d: f32, s: f32) -> f32 {
    (-(d / s) * (d / s)).exp()
}

impl Light {
    fn new(l: &Look, w: f32, h: f32, (deep, accent, red): (Rgba, Rgba, Rgba)) -> Light {
        let accent = if l.phase == Phase::Error { red } else { accent };
        Light {
            phase: l.phase,
            t: l.t,
            level: l.level,
            vis: l.vis,
            w,
            h,
            deep,
            accent,
            hot: Rgba(1.0, 1.0, 1.0, 1.0),
        }
    }

    /// Brightness 0..1 at perimeter position `p` (clockwise from top-left).
    fn at(&self, p: f32) -> f32 {
        let per = 2.0 * (self.w + self.h);
        let bc = self.w + self.h + self.w / 2.0; // bottom centre
        let circ = |a: f32| {
            let d = (p - a).rem_euclid(per);
            d.min(per - d)
        };
        let t = self.t;
        match self.phase {
            Phase::Listen => {
                let breathe = 0.5 + 0.5 * (t * 2.2).sin();
                let base = 0.4 + 0.1 * breathe + 0.5 * self.level;
                base * (0.45 + 0.55 * gauss(circ(bc), per * 0.22))
            }
            Phase::Hear => {
                let k = (t * 2.5).min(1.0);
                0.85 * gauss(circ(bc), per * (0.3 - 0.24 * k)) + 0.1 * (1.0 - k)
            }
            Phase::Think | Phase::Act => {
                let speed = if self.phase == Phase::Act { 0.55 } else { 0.22 };
                let head = (t * speed * per).rem_euclid(per);
                // Comets with a tail behind the head (clockwise motion).
                let comet = |a: f32| {
                    let d = (a - p).rem_euclid(per);
                    let ahead = per - d;
                    if ahead < d {
                        gauss(ahead, per * 0.01)
                    } else {
                        gauss(d, per * 0.07)
                    }
                };
                let flash = if self.phase == Phase::Act {
                    0.5 * (-t * 3.0).exp()
                } else {
                    0.0
                };
                0.18 + 0.82 * comet(head).max(comet(head + per / 2.0)) + flash
            }
            Phase::Speak => 0.2 + 0.75 * self.level * gauss(circ(bc), per * 0.12),
            Phase::Error => 0.6 * (-t * 1.5).exp() * gauss(circ(bc), per * 0.25),
        }
        .clamp(0.0, 1.0)
    }

    fn color(&self, i: f32) -> Rgba {
        let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
        let (a, b, k) = if i < 0.7 {
            (self.deep, self.accent, i / 0.7)
        } else {
            (self.accent, self.hot, (i - 0.7) / 0.3 * 0.6)
        };
        Rgba(mix(a.0, b.0, k), mix(a.1, b.1, k), mix(a.2, b.2, k), 1.0)
    }

    /// Fill one edge surface: per position along the edge the brightness once,
    /// per row (or column) into the screen the falloff once.
    fn edge(&self, c: &mut Canvas, side: Side, s: f32) {
        let depth = EDGE * s;
        let n = match side {
            Side::Top | Side::Bottom => c.w,
            _ => c.h,
        };
        let along: Vec<[u8; 4]> = (0..n)
            .map(|i| {
                let u = (i as f32 + 0.5) / s;
                let p = match side {
                    Side::Top => u,
                    Side::Right => self.w + u,
                    Side::Bottom => self.w + self.h + (self.w - u),
                    Side::Left => 2.0 * self.w + self.h + (self.h - u),
                };
                let i = self.at(p);
                let col = self.color(i);
                let a = i * self.vis;
                [
                    (col.2 * a * 255.0) as u8,
                    (col.1 * a * 255.0) as u8,
                    (col.0 * a * 255.0) as u8,
                    (a * 255.0) as u8,
                ]
            })
            .collect();
        let fall = |d: f32| {
            let x = (d / depth).min(1.0);
            (1.0 - x) * (1.0 - x)
        };
        let px = |p: [u8; 4], f: f32| p.map(|v| (v as f32 * f) as u8);
        match side {
            Side::Top | Side::Bottom => {
                let rows = (depth.ceil() as usize).min(c.h);
                for r in 0..rows {
                    let f = fall(r as f32);
                    let y = if side == Side::Top { r } else { c.h - 1 - r };
                    for (x, p) in along.iter().enumerate() {
                        c.buf[(y * c.w + x) * 4..][..4].copy_from_slice(&px(*p, f));
                    }
                }
            }
            _ => {
                for (y, p) in along.iter().enumerate() {
                    for col in 0..c.w {
                        let x = if side == Side::Left {
                            col
                        } else {
                            c.w - 1 - col
                        };
                        c.buf[(y * c.w + x) * 4..][..4].copy_from_slice(&px(*p, fall(col as f32)));
                    }
                }
            }
        }
    }
}

/// The bottom panel's content: waves, caption, chip.
fn panel(c: &mut Canvas, font: &FontVec, l: &Look, s: f32, (deep, accent, _): (Rgba, Rgba, Rgba)) {
    let (w, h) = (c.w as f32, c.h as f32);
    let cx = w / 2.0;
    let text = Rgba(0.95, 0.96, 1.0, l.vis);
    // Caption layout first: the waves take its width.
    let size = 26.0 * s;
    let lh = size * 1.42;
    let (px, py) = (34.0 * s, 18.0 * s);
    let lines = if l.caption.is_empty() {
        Vec::new()
    } else {
        wrap(
            font,
            size,
            l.caption,
            (w * 0.4).clamp(900.0 * s, 1300.0 * s),
        )
    };
    let tw = lines
        .iter()
        .map(|t| text_width(font, size, t))
        .fold(0.0, f32::max);
    let (cw, ch) = (tw + 2.0 * px, lines.len() as f32 * lh + 2.0 * py);
    let bottom = h - 74.0 * s;
    // Waves: the voice envelope, newest at the centre spreading outwards, as
    // wide as the caption; they fade out with the voice instead of lying flat.
    let peak = l.wave.iter().fold(0.0f32, |m, &v| m.max(v));
    if l.phase == Phase::Speak && peak > 0.02 {
        let half = if lines.is_empty() {
            300.0 * s
        } else {
            cw / 2.0
        };
        let base = h - 46.0 * s;
        let amp = 16.0 * s;
        let fade = (peak * 5.0).min(1.0) * l.vis;
        for (k, (alpha, freq, sp, r)) in [(0.95, 0.021, 5.0, 1.5), (0.35, 0.034, -7.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let col = Rgba(accent.0, accent.1, accent.2, alpha * fade);
            let steps = (half / s) as usize; // a segment every 2 px
            let mut prev = None;
            for i in 0..=steps {
                let u = i as f32 / steps as f32 * 2.0 - 1.0; // -1..1
                let f = (1.0 - u.abs()) * (l.wave.len() - 1) as f32;
                let (j, fr) = (f as usize, f.fract());
                let env = l.wave[j] + (l.wave[(j + 1).min(l.wave.len() - 1)] - l.wave[j]) * fr;
                let win = (PI * (u + 1.0) / 2.0).sin().powi(2);
                let x = cx + u * half;
                let y = base + amp * env * win * (x / s * freq + l.t * sp + k as f32 * 2.1).sin();
                if let Some(p) = prev {
                    c.line(p, (x, y), r * s, col);
                }
                prev = Some((x, y));
            }
        }
    }
    // Caption: centred, balanced lines on a square ink card ticked at its corners
    // in the accent, text in the accent blue lifted just enough to read on the
    // ink, like the chip. Your words show in white, the agent's in blue.
    let mut top = bottom;
    if !lines.is_empty() {
        let a = l.vis;
        let (x, y) = (cx - cw / 2.0, bottom - ch);
        c.panel(
            x.max(0.0) as usize,
            y.max(0.0) as usize,
            cw as usize,
            ch as usize,
            Rgba(deep.0 * 0.3, deep.1 * 0.3, deep.2 * 0.3, a),
        );
        let tick = Rgba(accent.0, accent.1, accent.2, a);
        c.ticks((x, y, cw, ch), (10.0 * s).round(), s.round().max(1.0), tick);
        let lum = 0.2126 * accent.0 + 0.7152 * accent.1 + 0.0722 * accent.2;
        let lift = |v: f32| v + (1.0 - v) * if lum < 0.45 { 0.55 } else { 0.15 };
        let col = if l.phase == Phase::Speak {
            Rgba(lift(accent.0), lift(accent.1), lift(accent.2), a)
        } else {
            Rgba(text.0, text.1, text.2, a)
        };
        for (i, line) in lines.iter().enumerate() {
            c.text(
                font,
                size,
                cx - text_width(font, size, line) / 2.0,
                y + py + lh * (i as f32 + 0.5) - 3.0 * s,
                line,
                col,
            );
        }
        top = y;
    }
    // Chip: a square ink card with the action, just above the caption.
    if !l.chip.is_empty() {
        let size = 17.0 * s;
        let tw = text_width(font, size, l.chip);
        let (pw, ph) = (tw + 32.0 * s, 34.0 * s);
        let (x, y) = (cx - pw / 2.0, (top - ph - 8.0 * s).max(0.0));
        let a = l.vis * (l.t * 6.0).min(1.0);
        c.panel(
            x.max(0.0) as usize,
            y as usize,
            pw as usize,
            ph as usize,
            Rgba(deep.0 * 0.3, deep.1 * 0.3, deep.2 * 0.3, a),
        );
        let tick = Rgba(accent.0, accent.1, accent.2, a);
        c.ticks((x, y, pw, ph), (8.0 * s).round(), s.round().max(1.0), tick);
        c.text(
            font,
            size,
            x + 16.0 * s,
            y + ph / 2.0 - 1.0 * s,
            l.chip,
            Rgba(text.0, text.1, text.2, a),
        );
    }
}

/// Up to two lines, balanced (the narrowest width that keeps the line
/// count), so no word sits alone on the last line.
fn wrap(font: &FontVec, size: f32, t: &str, max: f32) -> Vec<String> {
    let fill = |max: f32| {
        let mut out: Vec<String> = Vec::new();
        for word in t.split_whitespace() {
            match out.last_mut() {
                Some(l) if text_width(font, size, &format!("{l} {word}")) <= max => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => out.push(word.to_string()),
            }
        }
        out
    };
    let mut out = fill(max);
    // Keep the end visible: the latest words matter most.
    if out.len() > 2 {
        out.drain(..out.len() - 2);
        out[0].insert_str(0, "… ");
        return out;
    }
    if out.len() == 2 {
        let (mut lo, mut hi) = (max / 2.0, max);
        for _ in 0..8 {
            let mid = (lo + hi) / 2.0;
            if fill(mid).len() <= 2 {
                hi = mid
            } else {
                lo = mid
            }
        }
        out = fill(hi);
    }
    out
}

impl ink::scale::Scaled for Ui {
    // The overlay redraws every frame while shown.
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {}
}

impl CompositorHandler for Ui {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        f: i32,
    ) {
        if let Some(e) = self
            .edges
            .iter_mut()
            .find(|e| e.layer.wl_surface() == surface)
        {
            e.sc.whole(f);
        }
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame = true;
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Ui {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for Ui {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface) {
        self.edges.retain(|e| &e.layer != l);
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        l: &LayerSurface,
        cfg: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(e) = self.edges.iter_mut().find(|e| &e.layer == l) {
            e.size = (cfg.new_size.0.max(1), cfg.new_size.1.max(1));
            self.frame = true;
        }
    }
}

impl ShmHandler for Ui {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Ui {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_registry!(Ui);
smithay_client_toolkit::delegate_dispatch2!(Ui);

/// The whole screen with the overlay on a dark desktop, for `--preview`.
pub fn preview(
    look: &Look,
    w: usize,
    h: usize,
    accent: (Rgba, Rgba, Rgba),
    font: &FontVec,
) -> Vec<u8> {
    let light = Light::new(look, w as f32, h as f32, accent);
    let mut out = vec![0u8; w * h * 4];
    // SCOPE_BG=FILE.ppm (binary P6, w x h): draw over that screen instead.
    let bg = std::env::var("SCOPE_BG")
        .ok()
        .and_then(|f| std::fs::read(f).ok());
    if let Some(px) = bg
        .as_ref()
        .and_then(|b| b.get(b.len().checked_sub(w * h * 3)?..))
    {
        for (p, s) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(px.as_chunks::<3>().0)
        {
            *p = [s[2], s[1], s[0], 255];
        }
    } else {
        for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            // Light on the left half, dark on the right: the caption must read on both.
            let v = if i % w < w / 2 {
                236.0
            } else {
                18.0 + 10.0 * (i / w) as f32 / h as f32
            };
            p.copy_from_slice(&[(v * 1.03).min(255.0) as u8, v as u8, (v * 0.97) as u8, 255]);
        }
    }
    let (e, pn) = (EDGE as usize, PANEL as usize);
    for (side, x, y, sw, sh) in [
        (Side::Top, 0, 0, w, e),
        (Side::Right, w - e, 0, e, h),
        (Side::Bottom, 0, h - pn, w, pn),
        (Side::Left, 0, 0, e, h),
    ] {
        let mut buf = vec![0u8; sw * sh * 4];
        let mut c = Canvas {
            buf: &mut buf,
            w: sw,
            h: sh,
        };
        light.edge(&mut c, side, 1.0);
        if side == Side::Bottom {
            panel(&mut c, font, look, 1.0, accent);
        }
        for r in 0..sh {
            for col in 0..sw {
                let s = &buf[(r * sw + col) * 4..][..4];
                let d = &mut out[((y + r) * w + x + col) * 4..][..4];
                let a = s[3] as f32 / 255.0;
                for k in 0..3 {
                    d[k] = (s[k] as f32 + d[k] as f32 * (1.0 - a)).min(255.0) as u8;
                }
            }
        }
    }
    out
}
