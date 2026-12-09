//! Live workspace preview: hovering a workspace button opens a popup with
//! that workspace's windows, captured through Hyprland's toplevel-export
//! protocol and refreshed 4 times a second. Nothing exists or runs while no
//! workspace is hovered; closing the popup frees its buffers.

use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{Connection, QueueHandle, WEnum, protocol::wl_shm::Format},
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface},
    },
    shm::slot::{Buffer, SlotPool},
};
use wayland_protocols_hyprland::toplevel_export::v1::client::{
    hyprland_toplevel_export_frame_v1::{Event, Flags, HyprlandToplevelExportFrameV1 as Frame},
    hyprland_toplevel_export_manager_v1::HyprlandToplevelExportManagerV1 as Manager,
};

use crate::{
    Bar,
    draw::{Canvas, Rgba},
    hypr::Client,
};

const WIDTH: f32 = 360.0;
const PAD: f32 = 8.0;
const REFRESH: Duration = Duration::from_millis(250);

/// User data for the export manager and its frames.
pub struct Cap;

type Shm = (Format, i32, i32, i32); // format, width, height, stride

pub struct Preview {
    pub ws: i32,
    pub layer: LayerSurface,
    pool: SlotPool,
    /// Window rects in logical popup pixels, with their latest thumbnail.
    wins: Vec<(Client, Option<Vec<u8>>)>,
    next: usize,
    frame: Option<(Frame, Option<Shm>, bool, Option<Buffer>)>,
    k: f32,
    origin: (f32, f32),
    height: f32,
    pub due: Option<Instant>,
    pub configured: bool,
    pub dirty: bool,
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(f) = &self.frame {
            f.0.destroy();
        }
    }
}

impl Preview {
    /// Physical rect of window `i` in the popup buffer.
    fn rect(&self, i: usize, s: f32) -> (usize, usize, usize, usize) {
        let c = &self.wins[i].0;
        let r = |v: f32| (v * s).round().max(1.0) as usize;
        let x = PAD + (c.x - self.origin.0) * self.k;
        let y = PAD + (c.y - self.origin.1) * self.k;
        (r(x), r(y), r(c.w * self.k), r(c.h * self.k))
    }
}

impl Bar {
    pub fn preview_open(&mut self, qh: &QueueHandle<Self>, ws: i32, x: f32) {
        self.preview = None;
        let Some(h) = &self.hypr else { return };
        let (mx, my, mw, mh) = h.monitor();
        let k = (WIDTH - 2.0 * PAD) / mw;
        let height = mh * k + 2.0 * PAD;
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Top,
            Some("cosbar-preview"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_size(WIDTH as u32, height as u32);
        layer.set_margin(6, 0, 0, x.max(6.0) as i32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        let Ok(pool) = SlotPool::new((WIDTH * height * 4.0) as usize, &self.shm) else {
            return;
        };
        let wins = h.clients(ws).into_iter().map(|c| (c, None)).collect();
        self.preview = Some(Preview {
            ws,
            layer,
            pool,
            wins,
            next: 0,
            frame: None,
            k,
            origin: (mx, my),
            height,
            due: None,
            configured: false,
            dirty: true,
        });
        self.capture_next(qh);
    }

    /// Start the next refresh round once it is due.
    pub fn preview_tick(&mut self, qh: &QueueHandle<Self>) {
        let (Some(p), Some(h)) = (self.preview.as_mut(), &self.hypr) else {
            return;
        };
        if p.due.is_none_or(|d| d > Instant::now()) {
            return;
        }
        let mut old = std::mem::take(&mut p.wins);
        p.wins = h
            .clients(p.ws)
            .into_iter()
            .map(|c| {
                let t = old
                    .iter_mut()
                    .find(|o| o.0.addr == c.addr)
                    .and_then(|o| o.1.take());
                (c, t)
            })
            .collect();
        p.next = 0;
        p.due = None;
        p.dirty = true;
        self.capture_next(qh);
    }

    fn capture_next(&mut self, qh: &QueueHandle<Self>) {
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        match (&self.export, p.wins.get(p.next)) {
            (Some(m), Some((c, _))) => {
                // Hyprland identifies windows by the low 32 bits of their address.
                p.frame = Some((
                    m.capture_toplevel(0, c.addr as u32, qh, Cap),
                    None,
                    false,
                    None,
                ));
            }
            (Some(_), None) => p.due = Some(Instant::now() + REFRESH),
            (None, _) => {}
        }
    }

    pub fn preview_draw(&mut self) {
        let s = self.scale.max(1);
        let Some(p) = self.preview.as_mut().filter(|p| p.configured) else {
            return;
        };
        p.dirty = false;
        let (pw, ph) = ((WIDTH as i32) * s, (p.height as i32) * s);
        let sf = s as f32;
        let rects: Vec<_> = (0..p.wins.len()).map(|i| p.rect(i, sf)).collect();
        let Ok((buffer, buf)) = p.pool.create_buffer(pw, ph, pw * 4, Format::Argb8888) else {
            return;
        };
        let mut c = Canvas {
            buf,
            w: pw as usize,
            h: ph as usize,
        };
        c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
        let t = self.theme;
        c.round_rect(
            0.0,
            0.0,
            pw as f32,
            ph as f32,
            12.0 * sf,
            Rgba::hex(t.accent, 0.6),
        );
        c.round_rect(
            sf,
            sf,
            pw as f32 - 2.0 * sf,
            ph as f32 - 2.0 * sf,
            11.0 * sf,
            Rgba::hex(t.bg, 1.0),
        );
        for (i, &(x, y, w, h)) in rects.iter().enumerate() {
            match &p.wins[i].1 {
                Some(t) if t.len() == w * h * 4 => c.blit(x, y, w, t),
                _ => {
                    c.round_rect(
                        x as f32,
                        y as f32,
                        w as f32,
                        h as f32,
                        4.0 * sf,
                        Rgba::hex(t.fg, 0.08),
                    );
                    if let Some(f) = &self.font {
                        let cy = y as f32 + h as f32 / 2.0;
                        c.text(
                            f,
                            11.0 * sf,
                            x as f32 + 6.0 * sf,
                            cy,
                            &p.wins[i].0.class,
                            Rgba::hex(t.dim, 1.0),
                        );
                    }
                }
            }
        }
        let surface = p.layer.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, pw, ph);
        if buffer.attach_to(surface).is_ok() {
            p.layer.commit();
        }
    }
}

impl Dispatch2<Manager, Bar> for Cap {
    fn event(
        &self,
        _: &mut Bar,
        _: &Manager,
        _: <Manager as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<Bar>,
    ) {
    }
}

impl Dispatch2<Frame, Bar> for Cap {
    fn event(
        &self,
        bar: &mut Bar,
        frame: &Frame,
        ev: Event,
        _: &Connection,
        qh: &QueueHandle<Bar>,
    ) {
        let s = bar.scale.max(1) as f32;
        let Some(p) = bar
            .preview
            .as_mut()
            .filter(|p| p.frame.as_ref().is_some_and(|f| &f.0 == frame))
        else {
            return frame.destroy();
        };
        let (_, _, tw, th) = p.rect(p.next.min(p.wins.len().saturating_sub(1)), s);
        let Some(cur) = p.frame.as_mut() else { return };
        let done = match ev {
            Event::Buffer {
                format: WEnum::Value(f),
                width,
                height,
                stride,
            } if cur.1.is_none()
                && matches!(
                    f,
                    Format::Argb8888 | Format::Xrgb8888 | Format::Abgr8888 | Format::Xbgr8888
                ) =>
            {
                cur.1 = Some((f, width as i32, height as i32, stride as i32));
                false
            }
            Event::Flags {
                flags: WEnum::Value(f),
            } => {
                cur.2 = f.contains(Flags::YInvert);
                false
            }
            Event::BufferDone => match cur.1.map(|(f, w, h, st)| p.pool.create_buffer(w, h, st, f))
            {
                Some(Ok((b, _))) => {
                    frame.copy(b.wl_buffer(), 1);
                    cur.3 = Some(b);
                    false
                }
                _ => true,
            },
            Event::Ready { .. } => {
                let (Some((f, w, h, st)), flip, Some(b)) = (cur.1, cur.2, cur.3.take()) else {
                    return;
                };
                if let Some(src) = b.canvas(&mut p.pool) {
                    let rgb = matches!(f, Format::Abgr8888 | Format::Xbgr8888);
                    p.wins[p.next].1 = Some(shrink(src, (w, h, st), rgb, flip, tw, th));
                    p.dirty = true;
                }
                true
            }
            Event::Failed => true,
            _ => false,
        };
        if done {
            frame.destroy();
            p.frame = None;
            p.next += 1;
            bar.capture_next(qh);
        }
    }
}

/// Downscale a captured frame to `tw`x`th` opaque BGRA, averaging 4 samples
/// per output pixel. Reads only ~4 source pixels per output pixel.
fn shrink(
    src: &[u8],
    (w, h, st): (i32, i32, i32),
    rgb: bool,
    flip: bool,
    tw: usize,
    th: usize,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(tw * th * 4);
    for dy in 0..th {
        for dx in 0..tw {
            let mut acc = [0u32; 3];
            for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let sx = (((dx as f32 + ox) * w as f32 / tw as f32) as i32).min(w - 1);
                let sy = (((dy as f32 + oy) * h as f32 / th as f32) as i32).min(h - 1);
                let sy = if flip { h - 1 - sy } else { sy };
                let i = (sy * st + sx * 4) as usize;
                acc.iter_mut()
                    .zip(&src[i..i + 3])
                    .for_each(|(a, &v)| *a += v as u32);
            }
            let [a, b, c] = acc.map(|v| (v / 4) as u8);
            out.extend(if rgb { [c, b, a, 255] } else { [a, b, c, 255] });
        }
    }
    out
}
