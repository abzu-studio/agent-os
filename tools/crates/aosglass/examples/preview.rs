//! Renders the Switch and Slider at rest, held and moving to a PPM, dark theme.
//! cargo run --release -p aosglass --example preview -- out.ppm [scale]
use aosglass::{Optics, SLIDER, lens, pressed};

const SURFACE: u32 = 0x17181c;
const TRACK: u32 = 0x34353b;
const ACCENT: u32 = 0x3291ff;

fn rect(b: &mut [u8], w: usize, (x, y, rw, rh): (f32, f32, f32, f32), c: u32, a: f32) {
    let (x0, y0, x1, y1) = (
        x.round() as usize,
        y.round() as usize,
        (x + rw).round() as usize,
        (y + rh).round() as usize,
    );
    for py in y0..y1 {
        for px in x0..x1.min(w) {
            let i = (py * w + px) * 4;
            for (k, s) in [0, 8, 16].into_iter().enumerate() {
                let v = (c >> s & 255) as f32;
                b[i + k] = (v * a + b[i + k] as f32 * (1.0 - a)) as u8;
            }
            b[i + 3] = 255;
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dpr: f32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    // How frosted the resting knob is: 1 white (the kit), lower shows glass.
    let frost: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let (w, h) = ((560.0 * dpr) as usize, (300.0 * dpr) as usize);
    let mut b = vec![0u8; w * h * 4];
    rect(&mut b, w, (0.0, 0.0, w as f32, h as f32), SURFACE, 1.0);

    // Switch, md: 28 px tall track, design units of 137 x 60, knob 81 x 51, lens 1.55x.
    let u = 28.0 / 60.0 * dpr;
    let knob = (81.0, 51.0);
    let held = (knob.0 * 1.55, knob.1 * 1.55);
    let o = Optics {
        refraction: 26.0,
        ..SLIDER.scaled(knob.1 * 1.55 / 120.0)
    };
    for (i, (pos, press)) in [(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)].into_iter().enumerate() {
        let (ox, oy) = (40.0 + i as f32 * 200.0, 120.0);
        let (tx, ty) = (ox / (28.0 / 60.0), oy / (28.0 / 60.0));
        rect(&mut b, w, (tx * u, ty * u, 137.0 * u, 60.0 * u), TRACK, 1.0);
        rect(
            &mut b,
            w,
            (tx * u, ty * u, 137.0 * u, 60.0 * u),
            ACCENT,
            pos,
        );
        let pad = 4.5;
        let mut l = pressed(press, knob, held, frost, &o);
        l.x = tx + pad + knob.0 / 2.0 + pos * (137.0 - knob.0 - pad * 2.0);
        l.y = ty + 30.0;
        let t = std::time::Instant::now();
        lens(&mut b, w, h, u, &l, SURFACE);
        eprintln!("switch {i}: {:?}", t.elapsed());
    }

    // Slider, md: 12 px track (32 units), rest thumb 132 x 68, held lens 245 x 120.
    let u = 12.0 / 32.0 * dpr;
    for (i, (f, press)) in [(0.3, 0.0), (0.55, 1.0)].into_iter().enumerate() {
        let (ox, oy) = (40.0 + i as f32 * 260.0, 230.0);
        let (tx, ty, len) = (
            ox / (12.0 / 32.0),
            oy / (12.0 / 32.0),
            220.0 / (12.0 / 32.0),
        );
        rect(
            &mut b,
            w,
            (tx * u, (ty - 16.0) * u, len * u, 32.0 * u),
            TRACK,
            1.0,
        );
        rect(
            &mut b,
            w,
            (tx * u, (ty - 16.0) * u, len * f * u, 32.0 * u),
            ACCENT,
            1.0,
        );
        let mut l = pressed(press, (132.0, 68.0), (245.0, 120.0), frost, &SLIDER);
        l.x = tx + len * f;
        l.y = ty;
        let t = std::time::Instant::now();
        lens(&mut b, w, h, u, &l, SURFACE);
        eprintln!("slider {i}: {:?}", t.elapsed());
    }

    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for p in b.as_chunks::<4>().0 {
        ppm.extend([p[2], p[1], p[0]]);
    }
    std::fs::write(a.get(1).map_or("preview.ppm", String::as_str), ppm).unwrap();
}
