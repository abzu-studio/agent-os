//! The liquid-glass controls' lens (Switch, Slider, Checkbox of the liquid-glass kit,
//! controls/glass/runtime.ts), ported to the CPU and made square.
//!
//! A control paints what sits under its glass (track, fill) into its buffer, then
//! [`lens`] bends that picture through the glass: refraction at the bevel with a slight
//! colour split, blur from a small mip chain, top reflection, the frosted resting state,
//! inner shading, rim light, caustic and the drop shadow. Labels go on top afterwards.
//! Only the lens's box is touched, so a redraw costs its area, not the window's.
//!
//! Lengths in [`Lens`] are design units; `unit` is device pixels per design unit.
//! Buffers are ARGB8888 premultiplied, little endian (B G R A in memory).

pub mod draw;
pub mod theme;

/// A damped spring: position and velocity.
#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    /// One step toward `target` (`omega` speed, `zeta` damping, 1 = critical).
    /// False once it has settled there.
    pub fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) -> bool {
        let d = self.x - target;
        if zeta > 0.9995 {
            let b = self.v + omega * d;
            let e = (-omega * dt).exp();
            self.x = target + (d + b * dt) * e;
            self.v = (self.v - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.v + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let x = (d * c + b * s) * e;
            self.x = target + x;
            self.v = e * wd * (b * c - d * s) - zeta * omega * x;
        }
        let settled =
            (self.x - target).abs() < 5e-4 * target.abs().max(1.0) && self.v.abs() < 0.005;
        if settled {
            *self = Spring { x: target, v: 0.0 };
        }
        !settled
    }
}

/// How frosted a resting knob is: frosted glass that still shows the track through
/// it, so rest and held are one material (the kit's knob is opaque white).
pub const REST_FROST: f32 = 0.75;

/// The press spring of every control (speed 16, bounce 0.4).
pub const PRESS: (f32, f32) = (16.0, 0.6);

// The Agent OS design language, shared by every surface (panels, bar, cards,
// and mirrored in hyprland.lua and the wofi and aospad styles):
// minimal and seamless, square, no borders, content first, glass motion.

/// Something that glides to a new place (a selection, a marker): quick, a hint of bounce.
/// Same feel as the `glass` spring in hyprland.lua.
pub const MOVE: (f32, f32) = (20.0, 0.8);
/// A tint fading in or out (hover, focus): critically damped, no overshoot.
pub const FADE: (f32, f32) = (26.0, 1.0);
/// Spacing step in logical pixels: every gap and padding is a multiple of it.
pub const STEP: f32 = 4.0;
/// Hover and selection tints: foreground at this alpha over the glass.
pub const HOVER: f32 = 0.07;
pub const SELECTED: f32 = 0.13;

/// `a` to `b` by `t` (0..1), per channel of 0xRRGGBB.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    (0..3).fold(0, |o, i| {
        let (x, y) = ((a >> (16 - 8 * i)) & 255, (b >> (16 - 8 * i)) & 255);
        o | ((lerp(x as f32, y as f32, t) + 0.5) as u32) << (16 - 8 * i)
    })
}

/// The deep end of the accent gradient for a theme without `accent_deep`: the accent
/// sunk halfway to black, so active fills still rise from pigment to light.
pub fn deep(accent: u32) -> u32 {
    mix(accent, 0, 0.55)
}

/// The glass's optics, in design units of a 120-unit-tall lens.
#[derive(Clone, Copy)]
pub struct Optics {
    pub refraction: f32,
    pub rest_refraction: f32,
    pub bevel: f32,
    pub magnification: f32,
    pub dispersion: f32,
    pub blur_center: f32,
    pub blur_edge: f32,
    pub frost_blur: f32,
    pub rim: f32,
    pub top_reflection: f32,
    pub inner: f32,
    pub caustic: f32,
    pub shadow_opacity: f32,
    pub shadow_softness: f32,
    pub shadow_offset: f32,
}

/// The kit's slider optics, which the switch and checkbox scale.
pub const SLIDER: Optics = Optics {
    refraction: 37.0,
    rest_refraction: 6.0,
    bevel: 62.0,
    magnification: 0.0,
    dispersion: 0.12,
    blur_center: 0.35,
    blur_edge: 2.2,
    frost_blur: 4.0,
    rim: 0.55,
    top_reflection: 0.3,
    inner: 0.1,
    caustic: 0.08,
    shadow_opacity: 0.12,
    shadow_softness: 34.0,
    shadow_offset: 22.0,
};

impl Optics {
    /// The spatial optics scaled for another lens size (`k` = its height / 120).
    pub fn scaled(self, k: f32) -> Self {
        Optics {
            refraction: self.refraction * k,
            rest_refraction: self.rest_refraction * k,
            bevel: self.bevel * k,
            shadow_softness: self.shadow_softness * k,
            shadow_offset: self.shadow_offset * k,
            ..self
        }
    }
}

/// One lens, in design units. Square: no corner radius anywhere.
#[derive(Clone, Copy)]
pub struct Lens {
    pub x: f32,
    pub y: f32,
    pub hx: f32,
    pub hy: f32,
    pub bevel: f32,
    pub refract: f32,
    pub mag: f32,
    pub disp: f32,
    pub blur_center: f32,
    pub blur_edge: f32,
    pub frost: f32,
    pub rim: f32,
    pub caustic: f32,
    pub inner: f32,
    pub top: f32,
    pub shadow_opacity: f32,
    pub shadow_softness: f32,
    pub shadow_offset: f32,
    /// Colours of the frosted resting knob, middle and edge (0xRRGGBB).
    pub frost_center: u32,
    pub frost_edge: u32,
    /// A colour laid through the glass (tinted buttons) and how much (0 = clear).
    pub tint: (u32, f32),
    /// The tint's colour at the right edge: the tint runs from `tint.0` on the left
    /// to this (the accent gradient); equal to `tint.0` for a flat tint.
    pub tint_to: u32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The morph from a small frosted resting knob to the big clear lens (the kit's
/// `pressedLens`). `press` may overshoot 0..1 with its spring.
pub fn pressed(
    press: f32,
    rest: (f32, f32),
    held: (f32, f32),
    frost_at_rest: f32,
    o: &Optics,
) -> Lens {
    let p = press.clamp(-0.12, 1.15);
    let pc = press.clamp(0.0, 1.0);
    let frost = frost_at_rest * (1.0 - pc);
    let clear = 1.0 - frost;
    Lens {
        x: 0.0,
        y: 0.0,
        hx: lerp(rest.0 / 2.0, held.0 / 2.0, p),
        hy: lerp(rest.1 / 2.0, held.1 / 2.0, p),
        bevel: lerp(rest.1 * 0.42, o.bevel, pc).max(2.0),
        refract: lerp(o.rest_refraction, o.refraction, pc) * lerp(0.06, 1.0, clear),
        mag: o.magnification * pc,
        disp: o.dispersion * clear,
        blur_center: lerp(o.blur_center, o.frost_blur, frost),
        blur_edge: lerp(o.blur_edge, o.frost_blur, frost),
        frost,
        // A soft rim: the glass reads by its body, not by an outline.
        rim: o.rim * 0.45 * lerp(0.04, 1.0, clear),
        caustic: o.caustic * clear,
        inner: o.inner * clear,
        top: o.top_reflection * clear,
        shadow_opacity: o.shadow_opacity * lerp(0.55, 1.0, pc) * clear,
        shadow_softness: o.shadow_softness * lerp(0.6, 1.0, pc),
        shadow_offset: o.shadow_offset * lerp(0.5, 1.0, pc),
        frost_center: 0xffffff,
        frost_edge: 0xe9ebef,
        // A breath of white so the clear lens still reads as glass on a dark panel.
        tint: (0xffffff, 0.1 * pc),
        tint_to: 0xffffff,
    }
}

/// The Slider's thumb, minimal: none at rest, where the fill's end is the value.
/// A clear lens of the bar's own thickness: hovering draws it out of that point
/// along the bar, a press to its full `(w, h)` (design units), and letting go
/// draws it back in. Never wider than the bar, so it casts no shadow past it.
/// `None` while there is nothing to draw.
pub fn thumb(press: f32, (w, h): (f32, f32), vertical: bool) -> Option<Lens> {
    (press > 0.01).then(|| {
        let rest = if vertical { (w, 0.0) } else { (0.0, h) };
        let mut l = pressed(press, rest, (w, h), 0.0, &SLIDER.scaled(w.min(h) / 120.0));
        if vertical {
            l.hx = w / 2.0;
        } else {
            l.hy = h / 2.0;
        }
        l.shadow_opacity = 0.0;
        l
    })
}

/// The kit's GlassButton, square: a clear slab over `(x, y, w, h)` (design units)
/// that swells a little under the pointer and more when pressed. `tint` colours it
/// (an active button); the label goes on top afterwards.
pub fn button(
    (x, y, w, h): (f32, f32, f32, f32),
    hover: f32,
    press: f32,
    tint: (u32, f32),
) -> Lens {
    let grow = 1.0 + 0.04 * hover + 0.06 * press;
    let o = SLIDER.scaled(h / 120.0);
    let mut l = pressed(1.0, (w, h), (w * grow, h * grow), 0.0, &o);
    (l.x, l.y) = (x + w / 2.0, y + h / 2.0);
    l.bevel = l.bevel.min(h * 0.45);
    // Under a button sits the flat panel: blurring it shows nothing, so skip the mips.
    (l.blur_center, l.blur_edge) = (0.0, 0.0);
    l.shadow_opacity *= 0.6 + 0.4 * hover;
    l.tint = tint;
    l.tint_to = tint.0;
    // No rim line and lighter edge shading: a pane, not an outlined box.
    l.rim = 0.0;
    l.inner *= 0.4;
    l
}

type V3 = [f32; 3];

fn rgb(c: u32) -> V3 {
    [
        (c >> 16 & 255) as f32 / 255.0,
        (c >> 8 & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The picture under the lens and its mip chain, premultiplied RGBA floats.
struct Mips {
    x0: f32,
    y0: f32,
    levels: Vec<(usize, usize, Vec<[f32; 4]>)>,
}

impl Mips {
    fn new(
        buf: &[u8],
        w: usize,
        h: usize,
        (x0, y0, x1, y1): (usize, usize, usize, usize),
        n: usize,
    ) -> Self {
        let (lw, lh) = (x1 - x0, y1 - y0);
        if n == 0 {
            return Mips {
                x0: 0.0,
                y0: 0.0,
                levels: Vec::new(),
            };
        }
        let mut l0 = Vec::with_capacity(lw * lh);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
                let b = &buf[i..i + 4];
                l0.push([
                    b[2] as f32 / 255.0,
                    b[1] as f32 / 255.0,
                    b[0] as f32 / 255.0,
                    b[3] as f32 / 255.0,
                ]);
            }
        }
        let mut levels = vec![(lw, lh, l0)];
        for _ in 1..n {
            let (pw, ph, p) = levels.last().unwrap();
            let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
            let mut v = Vec::with_capacity(nw * nh);
            for y in 0..nh {
                for x in 0..nw {
                    let mut s = [0.0; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let q = p[(2 * y + dy).min(ph - 1) * pw + (2 * x + dx).min(pw - 1)];
                        for k in 0..4 {
                            s[k] += q[k] * 0.25;
                        }
                    }
                    v.push(s);
                }
            }
            levels.push((nw, nh, v));
        }
        Mips {
            x0: x0 as f32,
            y0: y0 as f32,
            levels,
        }
    }

    fn bilinear(&self, l: usize, x: f32, y: f32) -> [f32; 4] {
        let (w, h, v) = &self.levels[l];
        let k = (1 << l) as f32;
        let (fx, fy) = ((x - self.x0) / k - 0.5, (y - self.y0) / k - 0.5);
        let (ix, iy) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - ix, fy - iy);
        let at = |a: f32, b: f32| {
            v[(b.clamp(0.0, *h as f32 - 1.0) as usize) * w + a.clamp(0.0, *w as f32 - 1.0) as usize]
        };
        let (a, b, c, d) = (
            at(ix, iy),
            at(ix + 1.0, iy),
            at(ix, iy + 1.0),
            at(ix + 1.0, iy + 1.0),
        );
        std::array::from_fn(|i| lerp(lerp(a[i], b[i], tx), lerp(c[i], d[i], tx), ty))
    }

    /// A pixel point at mip `lod` (trilinear), as the shader's textureLod.
    fn sample(&self, x: f32, y: f32, lod: f32) -> [f32; 4] {
        let top = self.levels.len() - 1;
        let lod = lod.clamp(0.0, top as f32);
        let l = lod.floor() as usize;
        let a = self.bilinear(l, x, y);
        if l == top || lod == l as f32 {
            return a;
        }
        let b = self.bilinear(l + 1, x, y);
        std::array::from_fn(|i| lerp(a[i], b[i], lod - l as f32))
    }
}

/// Square-box signed distance (negative inside).
fn sd(l: (f32, f32), h: (f32, f32)) -> f32 {
    let q = (l.0.abs() - h.0, l.1.abs() - h.1);
    q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0)
}

/// Bend the picture already in `buf` (w x h px) through `lens`. `surface` is the colour
/// the glass shows where nothing was drawn. Writes only the lens and its shadow.
pub fn lens(buf: &mut [u8], w: usize, h: usize, unit: f32, l: &Lens, surface: u32) {
    let surface = rgb(surface);
    let (fc, fe) = (rgb(l.frost_center), rgb(l.frost_edge));
    let half = (l.hx, l.hy);
    // How far the lens reaches: its box, its shadow below, the picture it bends in.
    let reach = l.refract.abs() + 2.0;
    // The glass and its two shadows (offset down, softened): their union, no more.
    let (so, ss) = (l.shadow_offset, l.shadow_softness);
    let side = ss * 1.5 + 1.0;
    let up = (l.hy + 1.0)
        .max(l.hy + ss - so)
        .max(l.hy + ss * 1.5 - so * 1.6);
    let down = l.hy + so * 1.6 + ss * 1.5 + 1.0;
    let bx = |v: f32| (v * unit).max(0.0) as usize;
    let (x0, y0) = (bx(l.x - l.hx - side), bx(l.y - up));
    let (x1, y1) = (
        (bx(l.x + l.hx + side) + 1).min(w),
        (bx(l.y + down) + 1).min(h),
    );
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let blur_shift = (unit / 2.27).log2();
    let top_lod = (l.blur_center.max(l.blur_edge) + blur_shift)
        .clamp(0.0, 6.0)
        .ceil() as usize;
    let pad = (reach * unit) as usize + if top_lod > 0 { 2 << top_lod } else { 1 };
    let src = (
        x0.saturating_sub(pad),
        y0.saturating_sub(pad),
        (x1 + pad).min(w),
        (y1 + pad).min(h),
    );
    // A fully frosted knob shows none of the picture under it: no mips to build.
    let clear = l.frost < 0.999;
    let mips = Mips::new(buf, w, h, src, if clear { top_lod + 1 } else { 0 });
    let e = 1.25;
    // The bevel's height field over depth into the glass: 0 at the rim, 1 across the
    // flat middle. Square glass: the bevel bends straight in from each side and meets
    // its neighbour on the diagonal, a mitred corner, like a cut glass slab.
    let height = |dist: f32| {
        let t = (-dist / l.bevel).clamp(0.0, 1.0);
        (1.0 - (1.0 - t.powf(1.0 / 1.4)).powi(2)).max(0.0).sqrt()
    };
    // The shader's pow(x, 1/2.2), from a table made once.
    static LUT: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| {
        (0..=1024)
            .map(|i| (i as f32 / 1024.0).powf(1.0 / 2.2))
            .collect()
    });
    let gamma = |v: f32| lut[(v.clamp(0.0, 1.0) * 1024.0 + 0.5) as usize];
    let aa = 1.0 / unit;
    // Everything that hangs on depth alone, tabled per quarter pixel of depth:
    // height, normal tilt, bend, blur level, frost mix, inner-shading bands, caustic.
    struct Row {
        hh: f32,
        nrm: f32,
        edge16: f32,
        lod: f32,
        f: f32,
        s1: f32,
        s2: f32,
        s3: f32,
        caustic: f32,
    }
    let q = 4.0 * unit;
    let rows: Vec<Row> = (0..=(l.hx.min(l.hy) * q) as usize + 1)
        .map(|n| {
            let dist = -(n as f32) / q;
            let hh = height(dist);
            let edge = smooth(l.bevel * 0.35, 0.0, -dist);
            let depth = (1.0 - hh).clamp(0.0, 1.0);
            Row {
                hh,
                nrm: 1.0 / (((height(dist + e) - hh) / e * 42.0).powi(2) + 1.0).sqrt(),
                edge16: edge.powf(1.6),
                lod: (lerp(l.blur_center, l.blur_edge, edge.powf(1.3)) + blur_shift).max(0.0),
                f: depth.powf(1.6),
                s1: smooth(l.bevel * -0.19, l.bevel * -0.024, dist),
                s2: smooth(l.bevel * -0.73, l.bevel * -0.13, dist),
                s3: (-((dist + l.bevel * 0.45) / (l.bevel * 0.26)).powi(2)).exp(),
                caustic: smooth(0.72, 0.98, depth),
            }
        })
        .collect();
    let (tc, tc2) = (rgb(l.tint.0), rgb(l.tint_to));
    for py in y0..y1 {
        for px in x0..x1 {
            let p = ((px as f32 + 0.5) / unit, (py as f32 + 0.5) / unit);
            let local = (p.0 - l.x, p.1 - l.y);
            let dist = sd(local, half);
            let i = (py * w + px) * 4;
            let base = [
                buf[i + 2] as f32 / 255.0,
                buf[i + 1] as f32 / 255.0,
                buf[i] as f32 / 255.0,
                buf[i + 3] as f32 / 255.0,
            ];
            // Shadow: tight and ambient, below the glass.
            let near = sd((local.0, local.1 - l.shadow_offset), half);
            let far = sd((local.0, local.1 - l.shadow_offset * 1.6), half);
            let mask = smooth(aa, -aa, dist);
            if mask == 0.0 && near >= l.shadow_softness && far >= l.shadow_softness * 1.5 {
                continue; // nothing of the glass or its shadow here
            }
            let border = (px.min(py).min(w - px).min(h - py)) as f32;
            let keep = gamma(
                1.0 - ((((1.0 - smooth(-6.0, l.shadow_softness, near)) * l.shadow_opacity
                    + (1.0 - smooth(-10.0, l.shadow_softness * 1.5, far)) * l.shadow_opacity)
                    * (smooth(-0.1, 0.9, local.1 / l.hy) * 0.92 + 0.08)
                    * smooth(-4.0, 14.0, dist))
                .clamp(0.0, 0.85)
                    * smooth(0.0, 14.0, border)),
            );
            let mut out = [
                base[0] * keep,
                base[1] * keep,
                base[2] * keep,
                base[3] + (1.0 - base[3]) * (1.0 - keep),
            ];
            if mask > 0.0 {
                let row = &rows[((-dist * q) as usize).min(rows.len() - 1)];
                let (hh, nrm) = (row.hh, row.nrm);
                // Outward direction: toward the nearest side.
                let dir = if local.0.abs() - l.hx > local.1.abs() - l.hy {
                    (local.0.signum(), 0.0)
                } else {
                    (0.0, local.1.signum())
                };
                let k = -l.refract * row.edge16;
                let refr = (dir.0 * k, dir.1 * k);
                let m = 1.0 / (l.mag * hh + 1.0);
                let at = (l.x + local.0 * m, l.y + local.1 * m);
                let lod = row.lod;
                let d = l.disp * 0.35;
                let tap = |s: f32| {
                    let t =
                        mips.sample((at.0 + refr.0 * s) * unit, (at.1 + refr.1 * s) * unit, lod);
                    move |c: usize| t[c] + (1.0 - t[3]) * surface[c]
                };
                let nx = local.0 / l.hx;
                let mut g = [0.0; 3];
                if clear {
                    g = [tap(1.0 + d)(0), tap(1.0)(1), tap(1.0 - d)(2)];
                    // Top reflection.
                    let r =
                        (smooth(0.75, -0.05, local.1 / l.hy) * (nx * -0.12 + 1.0) * l.top * 0.6)
                            + 0.02;
                    for (c, k) in g.iter_mut().zip([1.0, 1.0, 0.72]) {
                        *c *= gamma(1.0 - k * r);
                    }
                }
                // Frosted resting state.
                let f = row.f;
                for c in 0..3 {
                    g[c] = lerp(g[c], lerp(fc[c], fe[c], f), l.frost);
                }
                let tx = (local.0 / l.hx * 0.5 + 0.5).clamp(0.0, 1.0);
                for c in 0..3 {
                    g[c] = lerp(g[c], lerp(tc[c], tc2[c], tx), l.tint.1);
                }
                // Inner shading.
                let (up, left, right, down) = (
                    (-dir.1).max(0.0),
                    (-dir.0).max(0.0),
                    dir.0.max(0.0),
                    dir.1.max(0.0),
                );
                let s1 = gamma(
                    1.0 - row.s1 * (up + left * 0.6 + right * 0.3 + down * 0.15) * l.inner * 2.2,
                );
                let s2 = gamma(1.0 - row.s2 * left * l.inner * 2.0);
                let s3 = gamma(
                    1.0 - row.s3
                        * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3)
                        * l.inner
                        * 1.5,
                );
                // Rim light and fresnel, studio-lit (no pointer).
                let warm = smooth(0.1, -0.5, nx);
                let cool = [
                    lerp(0.82, 1.2, warm),
                    lerp(0.9, 0.95, warm),
                    lerp(1.08, 0.78, warm),
                ];
                let rw = (aa * 1.1).max(1.0);
                let rim_line = smooth(rw * 1.6, 0.0, (dist + rw * 1.8).abs());
                let lit = if right > 0.0 {
                    (-(local.1 / 30.0).powi(2)).exp() * 0.9
                } else {
                    0.0
                } + down * down * 0.2
                    + left * left * 0.55;
                let fres = (1.0 - nrm).clamp(0.0, 1.0).powi(6) * right * 0.02;
                let caustic = row.caustic * down * l.caustic;
                for c in 0..3 {
                    // The rim is white, warm or cool along the bottom, blue on the far left.
                    let rim = lerp(
                        lerp(1.0, cool[c], down * 0.6),
                        [0.12, 0.6, 1.2][c],
                        left * 0.85,
                    );
                    g[c] = g[c] * s1 * s2 * s3
                        + rim * (rim_line * lit * l.rim + fres)
                        + [1.0, 0.92, 0.86][c] * caustic;
                    out[c] = lerp(out[c], g[c].clamp(0.0, 1.0), mask);
                }
                out[3] = lerp(out[3], 1.0, mask);
            }
            let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            buf[i..i + 4].copy_from_slice(&[q(out[2]), q(out[1]), q(out[0]), q(out[3])]);
        }
    }
}

/// Wakes when the Agent OS theme changes: inotify on `~/.config/agent-os`,
/// where `scripts/theme` relinks `theme`. Poll it beside the Wayland socket;
/// when it is readable call [`ThemeWatch::fired`], then reload the colours.
/// Without that folder it never fires.
pub struct ThemeWatch(rustix::fd::OwnedFd);

impl ThemeWatch {
    pub fn new() -> rustix::io::Result<Self> {
        use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
        let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let dir = std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
            .join(".config/agent-os");
        let _ = add_watch(&fd, dir, WatchFlags::CREATE | WatchFlags::MOVED_TO);
        Ok(Self(fd))
    }

    /// Drain the events; true if there were any.
    pub fn fired(&self) -> bool {
        let mut b = [0u8; 1024];
        let mut any = false;
        while rustix::io::read(&self.0, &mut b).is_ok_and(|n| n > 0) {
            any = true;
        }
        any
    }
}

impl rustix::fd::AsFd for ThemeWatch {
    fn as_fd(&self) -> rustix::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}
