//! The screen while voice is on: two full-screen layers over the desktop that
//! exist only then, and let clicks through to it. The still one (the dimming,
//! labels, words) is drawn again only when what it says changes; the beam above
//! it is drawn every frame at half resolution and scaled up by the compositor
//! (wp_viewporter), so a frame touches only the beam's box. The compositor fades
//! both in, the figure coming up to its size as they appear, and fades the beam
//! out; the still one leaves by itself ([`leave`]), since the blur behind it
//! would otherwise be gone at once.

use crate::beam::{self, Plane, Pt};
use crate::scope::{self, Look, Pal};
use ab_glyph::FontVec;
use ink::draw::Canvas;
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle, delegate_noop,
    globals::GlobalList,
    protocol::{wl_output, wl_shm, wl_surface},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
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
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// Recording: your voice is the trace.
    Listen,
    /// Transcribing: the trace settles.
    Hear,
    /// The agent thinking: a turning Lissajous figure.
    Think,
    /// A tool running: the beam draws what it acts on.
    Act,
    /// The agent talking: its voice as a second trace, its words appearing.
    Speak,
    Error,
}

/// The fastest the beam redraws: smooth, and a third of the work of 165 Hz.
const FRAME: Duration = Duration::from_micros(16_000);
/// The figure's size as voice opens, of its own.
const OPEN: f32 = 0.84;
/// Seconds the still layer takes to leave, and the side of its grain's tile.
const LEAVE: f32 = 0.26;
const GRAIN: usize = 128;

struct Beam {
    layer: LayerSurface,
    view: Option<WpViewport>,
    pool: Option<SlotPool>,
    /// Buffers and the box each one has drawn in.
    bufs: Vec<(Buffer, (usize, usize, usize, usize))>,
    plane: Option<Plane>,
    /// The box the buffer on screen has drawn in.
    shown: (usize, usize, usize, usize),
}

pub struct Ui {
    registry: RegistryState,
    output: OutputState,
    compositor: CompositorState,
    shell: LayerShell,
    shm: Shm,
    viewporter: Option<WpViewporter>,
    base: Option<LayerSurface>,
    beam: Option<Beam>,
    pool: ink::shm::Pool,
    pub size: (u32, u32),
    pub scale: i32,
    /// A frame callback arrived: the compositor wants the next frame.
    pub frame: bool,
    last: Instant,
    font: FontVec,
    pub pal: Pal,
    /// What the still picture on screen shows, and how far the desktop is dimmed.
    key: String,
    dim: ink::Spring,
    /// Leaving: how far (0..1) and in how many frames, the picture that fades,
    /// and the grain it clears in.
    leave: Option<(f32, usize)>,
    img: Vec<u8>,
    grain: Vec<u8>,
    // The beam: what it shows, what it is turning from, and how far.
    cur: Vec<Pt>,
    from: Vec<Pt>,
    morph: f32,
    id: u64,
    /// The stretch of the opal the beam is lit in, easing to the moment's,
    /// how far it is towards red, and frames drawn (the grain's clock).
    tone: [f32; 3],
    skin: (beam::Skin, [f32; 3]),
    tick: usize,
    track: [ink::Spring; 5],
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
        let pal = Pal::load();
        let ui = Ui {
            registry: RegistryState::new(&globals),
            output: OutputState::new(&globals, &qh),
            compositor: CompositorState::bind(&globals, &qh)?,
            shell: LayerShell::bind(&globals, &qh)?,
            shm: Shm::bind(&globals, &qh)?,
            viewporter: bind(&globals, &qh),
            base: None,
            beam: None,
            pool: ink::shm::Pool::default(),
            size: (0, 0),
            scale: 1,
            frame: false,
            last: Instant::now(),
            font: crate::font()?,
            pal,
            key: String::new(),
            dim: Default::default(),
            leave: None,
            img: Vec::new(),
            grain: (0..GRAIN * GRAIN)
                .map(|i| (beam::hash(i as f32 * 0.731) * 255.0) as u8)
                .collect(),
            cur: Vec::new(),
            from: Vec::new(),
            morph: 1.0,
            id: 0,
            tone: [0.0; 3],
            skin: (beam::skin(beam::COOL, 0.0), [0.0; 3]),
            tick: 0,
            track: Default::default(),
        };
        Ok((ui, queue))
    }

    pub fn shown(&self) -> bool {
        self.base.is_some()
    }

    /// Colours as of now: the theme may have changed while voice lingered.
    pub fn retheme(&mut self) {
        self.pal = Pal::load();
        self.key.clear();
    }

    /// Open, or come back from leaving.
    pub fn show(&mut self, qh: &QueueHandle<Ui>) {
        if self.beam.is_some() {
            return;
        }
        // The desktop stays in view under both, so both let clicks through to it.
        let layer = |ui: &Ui, ns: &str| {
            let l = ui.shell.create_layer_surface(
                qh,
                ui.compositor.create_surface(qh),
                Layer::Overlay,
                Some(ns),
                None,
            );
            l.set_anchor(Anchor::all());
            l.set_exclusive_zone(-1);
            l.set_keyboard_interactivity(KeyboardInteractivity::None);
            if let Ok(r) = Region::new(&ui.compositor) {
                l.wl_surface().set_input_region(Some(r.wl_region()));
            }
            l
        };
        if self.base.is_none() {
            let base = layer(self, "scope");
            base.commit();
            self.base = Some(base);
            self.dim = Default::default();
            self.track = Default::default();
        }
        let b = layer(self, "scope-beam");
        let view = self
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(b.wl_surface(), qh, ()));
        b.commit();
        self.beam = Some(Beam {
            layer: b,
            view,
            pool: None,
            bufs: Vec::new(),
            plane: None,
            shown: (0, 0, 0, 0),
        });
        self.key.clear();
        self.cur.clear();
        (self.leave, self.img) = (None, Vec::new());
    }

    pub fn hide(&mut self) {
        self.beam = None;
        self.base = None;
        self.pool = ink::shm::Pool::default();
        (self.leave, self.img) = (None, Vec::new());
        self.size = (0, 0);
    }

    /// Time until the next frame may be drawn, while one is wanted.
    pub fn wait(&self) -> Option<Duration> {
        // (Leaving is drawn at the screen's own rate: its grain needs every frame.)
        let pace = if self.leave.is_some() {
            Duration::ZERO
        } else {
            FRAME
        };
        (self.shown() && self.frame).then(|| pace.saturating_sub(self.last.elapsed()))
    }

    /// One frame; `leaving` fades voice out instead, and is true once it is gone.
    pub fn draw(
        &mut self,
        qh: &QueueHandle<Ui>,
        l: &Look,
        leaving: bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let (w, h) = self.size;
        if w == 0 || h == 0 || leaving && ink::a11y::still() {
            return Ok(leaving);
        }
        if !self.frame || self.leave.is_none() && self.last.elapsed() < FRAME {
            return Ok(false);
        }
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.frame = false;
        let s = self.scale.max(1) as usize;
        let (pw, ph) = (w as usize * s, h as usize * s);
        if leaving {
            let (k, n) = match self.leave {
                Some((k, n)) => (k + dt / LEAVE, n + 1),
                None => {
                    // The compositor fades the beam; the last picture fades here.
                    self.beam = None;
                    self.img.resize(pw * ph * 4, 0);
                    let dim = (self.dim.x * 24.0).round() / 24.0;
                    let c = &mut Canvas {
                        buf: &mut self.img,
                        w: pw,
                        h: ph,
                    };
                    scope::paint(c, &self.font, l, &self.pal, s as f32, dim);
                    (0.0, 0)
                }
            };
            self.leave = Some((k, n));
            if k >= 1.0 {
                return Ok(true);
            }
            let (buffer, buf) =
                self.pool
                    .buffer(&self.shm, pw as i32, ph as i32, wl_shm::Format::Argb8888)?;
            leave(buf, &self.img, &self.grain, pw, k, n);
            let base = self.base.as_ref().unwrap();
            let surf = base.wl_surface();
            surf.damage_buffer(0, 0, pw as i32, ph as i32);
            surf.frame(
                qh,
                smithay_client_toolkit::compositor::FrameCallbackData(surf.clone()),
            );
            buffer.attach_to(surf)?;
            base.commit();
            self.pool.shown(buffer);
            return Ok(false);
        }
        // ---- The still layer, when its picture changes.
        // The dimming eases between its levels in a few steps, each one a repaint.
        self.dim.step(scope::dim(l, &self.pal), 9.0, 1.0, dt);
        let dim = (self.dim.x * 24.0).round() / 24.0;
        let key = format!("{pw}x{ph}|{dim}|{}", scope::key(l));
        if key != self.key {
            let (buffer, buf) =
                self.pool
                    .buffer(&self.shm, pw as i32, ph as i32, wl_shm::Format::Argb8888)?;
            scope::paint(
                &mut Canvas { buf, w: pw, h: ph },
                &self.font,
                l,
                &self.pal,
                s as f32,
                dim,
            );
            self.key = key;
            let base = self.base.as_ref().unwrap();
            let surf = base.wl_surface();
            surf.set_buffer_scale(s as i32);
            surf.damage_buffer(0, 0, pw as i32, ph as i32);
            buffer.attach_to(surf)?;
            base.commit();
            self.pool.shown(buffer);
        }
        self.pool.trim();
        // ---- The beam.
        let (lines, id) = scope::shape(l, w as f32, h as f32, &mut self.track, dt);
        let target = beam::resample(&lines);
        let goal = scope::tone(l.phase);
        if self.cur.is_empty() {
            // Opening: the figure comes up to its size as the compositor fades it in.
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            self.from = target
                .iter()
                .map(|p| [cx + (p[0] - cx) * OPEN, cy + (p[1] - cy) * OPEN, p[2]])
                .collect();
            self.morph = 0.0;
            self.id = id;
            self.tone = goal;
        } else if id != self.id {
            self.from = std::mem::take(&mut self.cur);
            self.morph = 0.0;
            self.id = id;
        }
        // The colours drift to the moment's own, about as fast as the beam morphs.
        for (t, g) in self.tone.iter_mut().zip(goal) {
            *t += (g - *t) * (1.0 - (-dt * 5.0).exp());
        }
        if self
            .tone
            .iter()
            .zip(self.skin.1)
            .any(|(a, b)| (a - b).abs() > 0.004)
        {
            self.skin = (
                beam::skin((self.tone[0], self.tone[1]), self.tone[2]),
                self.tone,
            );
        }
        self.morph = if ink::a11y::still() {
            1.0
        } else {
            (self.morph + dt / 0.75).min(1.0)
        };
        self.cur = if self.morph < 1.0 {
            beam::mix(&self.from, &target, self.morph)
        } else {
            target
        };
        let full = self.viewporter.is_none();
        let b = self.beam.as_mut().unwrap();
        let (bw, bh) = if full {
            (pw, ph)
        } else {
            (pw.div_ceil(2), ph.div_ceil(2))
        };
        if b.plane.as_ref().is_none_or(|p| p.w != bw || p.h != bh) {
            b.plane = Some(Plane::new(bw, bh));
            b.bufs.clear();
            b.pool = None;
        }
        let plane = b.plane.as_mut().unwrap();
        let still = ink::a11y::still();
        plane.clear(!still);
        plane.stroke(&self.cur, bw as f32 / w as f32, 1.0, self.skin.0.wide);
        plane.fill(&self.cur, bw as f32 / w as f32);
        self.tick += !still as usize;
        let pool = match &mut b.pool {
            Some(p) => p,
            p => p.insert(SlotPool::new(bw * bh * 4 * 2, &self.shm)?),
        };
        let free = b
            .bufs
            .iter()
            .position(|(buf, _)| buf.canvas(pool).is_some());
        let i = match free {
            Some(i) => i,
            None if b.bufs.len() < 3 => {
                let (buf, px) = pool.create_buffer(
                    bw as i32,
                    bh as i32,
                    bw as i32 * 4,
                    wl_shm::Format::Argb8888,
                )?;
                px.fill(0);
                b.bufs.push((buf, (0, 0, 0, 0)));
                b.bufs.len() - 1
            }
            None => return Ok(false), // the compositor holds them all: skip a frame
        };
        let d = plane.dirty;
        let old = b.bufs[i].1;
        let u = if old.0 >= old.2 {
            d
        } else if d.0 >= d.2 {
            old
        } else {
            (
                old.0.min(d.0),
                old.1.min(d.1),
                old.2.max(d.2),
                old.3.max(d.3),
            )
        };
        let (buf, _) = &b.bufs[i];
        if let Some(px) = buf.canvas(pool) {
            let flow = if still { 0 } else { (l.clock * 5.0) as usize };
            plane.composite(px, u, &self.skin.0, flow, self.tick);
        }
        b.bufs[i].1 = d;
        let surf = b.layer.wl_surface();
        if let Some(v) = &b.view {
            v.set_destination(w as i32, h as i32);
        } else {
            surf.set_buffer_scale(s as i32);
        }
        // Damage what changes from the buffer on screen too: its trail may lie
        // outside this buffer's boxes, and would stay on screen otherwise.
        let u = if b.shown.0 >= b.shown.2 {
            u
        } else if u.0 >= u.2 {
            b.shown
        } else {
            (
                u.0.min(b.shown.0),
                u.1.min(b.shown.1),
                u.2.max(b.shown.2),
                u.3.max(b.shown.3),
            )
        };
        b.shown = d;
        if u.0 < u.2 {
            surf.damage_buffer(
                u.0 as i32,
                u.1 as i32,
                (u.2 - u.0) as i32,
                (u.3 - u.1) as i32,
            );
        }
        surf.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surf.clone()),
        );
        b.bufs[i].0.attach_to(surf)?;
        b.layer.commit();
        Ok(false)
    }
}

/// The still picture `img` leaving, `k` (0..1) of the way and `n` frames in,
/// into `buf`. What it says and its tint fade first, down to the least veil the
/// compositor still blurs behind (its layer rule's ignore_alpha, 0.1: an alpha
/// of 26). The blur itself can only be on or off at a pixel, so it leaves as
/// grain: each frame a smaller share of the pixels, drawn afresh, keep it. At
/// the screen's rate the eye sees the desktop come into focus, not snap.
fn leave(buf: &mut [u8], img: &[u8], grain: &[u8], w: usize, k: f32, n: usize) {
    let s = (256.0 * (1.0 - beam::ease(k / 0.4))) as u32;
    let b = (255.0 * (1.0 - beam::ease((k - 0.3) / 0.7))) as u8;
    let (ox, oy, m) = (n * 53, n * 89, GRAIN - 1);
    let rows = buf.chunks_exact_mut(w * 4).zip(img.chunks_exact(w * 4));
    for (y, (out, src)) in rows.enumerate() {
        let g = &grain[((y + oy) & m) * GRAIN..][..GRAIN];
        let px = out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0);
        for (x, (o, p)) in px.enumerate() {
            let a = p[3] as u32;
            let veil = (a > 25) as u32 * (25 + (g[(x + ox) & m] < b) as u32);
            *o = if s == 0 {
                [0, 0, 0, veil as u8]
            } else {
                let al = ((a * s) >> 8).max(veil);
                let ch = |i: usize| ((p[i] as u32 * s) >> 8).min(al) as u8;
                [ch(0), ch(1), ch(2), al as u8]
            };
        }
    }
}

fn bind(g: &GlobalList, qh: &QueueHandle<Ui>) -> Option<WpViewporter> {
    g.bind(qh, 1..=1, ()).ok()
}

delegate_noop!(Ui: ignore WpViewporter);
delegate_noop!(Ui: ignore WpViewport);

impl CompositorHandler for Ui {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        f: i32,
    ) {
        self.scale = f;
        self.frame = true;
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
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.hide();
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        l: &LayerSurface,
        cfg: LayerSurfaceConfigure,
        _: u32,
    ) {
        if self.base.as_ref() == Some(l) {
            self.size = (cfg.new_size.0.max(1), cfg.new_size.1.max(1));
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

/// The whole screen for `--preview`: the still picture with the beam on it,
/// see-through where the desktop shows (premultiplied BGRA).
pub fn preview(l: &Look, w: usize, h: usize, font: &FontVec, frames: usize) -> Vec<u8> {
    let pal = Pal::load();
    let mut img = vec![0; w * h * 4];
    scope::paint(
        &mut Canvas {
            buf: &mut img,
            w,
            h,
        },
        font,
        l,
        &pal,
        1.0,
        scope::dim(l, &pal),
    );
    let mut track: [ink::Spring; 5] = Default::default();
    let (bw, bh) = (w.div_ceil(2), h.div_ceil(2));
    let mut plane = Plane::new(bw, bh);
    let n = frames.max(1);
    let [lo, hi, err] = scope::tone(l.phase);
    let skin = beam::skin((lo, hi), err);
    for i in 0..n {
        // The last frames leave their trail, as on screen.
        let mut lk = l.clone();
        lk.clock -= (n - 1 - i) as f32 / 60.0;
        let (lines, _) = scope::shape(&lk, w as f32, h as f32, &mut track, 1.0 / 60.0);
        if i + 20 >= n {
            let pts = beam::resample(&lines);
            plane.clear(true);
            plane.stroke(&pts, 0.5, 1.0, skin.wide);
            plane.fill(&pts, 0.5);
        }
    }
    let mut px = vec![0u8; bw * bh * 4];
    let flow = (l.clock * 5.0) as usize;
    plane.composite(&mut px, (0, 0, bw, bh), &skin, flow, n);
    // Scale the beam up (bilinear) and lay it over the picture (premultiplied).
    for y in 0..h {
        let gy = (y as f32 + 0.5) / 2.0 - 0.5;
        let (y0, fy) = (gy.max(0.0) as usize, gy.max(0.0).fract());
        let y1 = (y0 + 1).min(bh - 1);
        for x in 0..w {
            let gx = (x as f32 + 0.5) / 2.0 - 0.5;
            let (x0, fx) = (gx.max(0.0) as usize, gx.max(0.0).fract());
            let x1 = (x0 + 1).min(bw - 1);
            let d = &mut img[(y * w + x) * 4..][..4];
            let at = |xx: usize, yy: usize, k: usize| px[(yy * bw + xx) * 4 + k] as f32;
            let v = |k| {
                let a = at(x0, y0, k) + (at(x1, y0, k) - at(x0, y0, k)) * fx;
                let b = at(x0, y1, k) + (at(x1, y1, k) - at(x0, y1, k)) * fx;
                a + (b - a) * fy
            };
            let sa = v(3) / 255.0;
            for (k, c) in d.iter_mut().enumerate() {
                *c = (v(k) + *c as f32 * (1.0 - sa)).min(255.0) as u8;
            }
        }
    }
    img
}
