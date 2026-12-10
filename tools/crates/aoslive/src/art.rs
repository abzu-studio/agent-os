//! Album art from MPRIS `mpris:artUrl`: file:// read directly, http(s)
//! fetched with curl. Loading and decoding run on a short-lived thread per
//! image, which wakes the main loop through a socket pair, so a slow server
//! never stalls the cards. Kept small: decoded once, downscaled to 128 px.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

const MAX: usize = 128;

/// Square, premultiplied BGRA, ready to blit.
pub struct Art {
    pub n: usize,
    pub px: Vec<[u8; 4]>,
}

/// A finished load: its URL and the image, if it decoded.
type Done = (String, Option<Art>);

pub struct Arts {
    pub wake: UnixStream,
    tx: UnixStream,
    done: Arc<Mutex<Vec<Done>>>,
    /// None while loading or when it failed.
    pub got: HashMap<String, Option<Art>>,
}

impl Arts {
    pub fn new() -> std::io::Result<Arts> {
        let (wake, tx) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        Ok(Arts {
            wake,
            tx,
            done: Arc::default(),
            got: HashMap::new(),
        })
    }

    /// Start loading the URLs not seen yet, and forget the ones no card uses.
    pub fn want<'a>(&mut self, urls: impl Iterator<Item = &'a str> + Clone) {
        self.got.retain(|k, _| urls.clone().any(|u| u == k));
        for u in urls.filter(|u| !u.is_empty()) {
            if self.got.contains_key(u) {
                continue;
            }
            self.got.insert(u.into(), None);
            let (u, done, tx) = (u.to_owned(), self.done.clone(), self.tx.try_clone());
            std::thread::spawn(move || {
                let a = load(&u);
                done.lock().unwrap().push((u, a));
                if let Ok(mut t) = tx {
                    let _ = t.write_all(b"!");
                }
            });
        }
    }

    /// Take what the threads finished. True when anything arrived.
    pub fn collect(&mut self) -> bool {
        let mut b = [0u8; 64];
        while matches!(self.wake.read(&mut b), Ok(n) if n > 0) {}
        let done = std::mem::take(&mut *self.done.lock().unwrap());
        let any = !done.is_empty();
        for (u, a) in done {
            if let Some(slot) = self.got.get_mut(&u) {
                *slot = a;
            }
        }
        any
    }

    pub fn get(&self, url: &str) -> Option<&Art> {
        self.got.get(url)?.as_ref()
    }
}

fn load(url: &str) -> Option<Art> {
    let data = if let Some(path) = url.strip_prefix("file://") {
        std::fs::read(path).ok()?
    } else if url.starts_with("https://") || url.starts_with("http://") {
        let out = std::process::Command::new("curl")
            .args([
                "-sfL",
                "--max-time",
                "8",
                "--max-filesize",
                "8000000",
                "--",
                url,
            ])
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)?
    } else {
        return None;
    };
    decode(&data)
}

pub fn decode(data: &[u8]) -> Option<Art> {
    use zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let cur = std::io::Cursor::new(data);
    let (px, w, h) = if data.starts_with(b"\x89PNG") {
        let o = DecoderOptions::default()
            .png_set_strip_to_8bit(true)
            .png_set_add_alpha_channel(true);
        let mut d = zune_png::PngDecoder::new_with_options(cur, o);
        let px = d.decode().ok()?.u8()?;
        let (w, h) = d.dimensions()?;
        (px, w, h)
    } else {
        let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(cur, o);
        let px = d.decode().ok()?;
        let i = d.info()?;
        (px, i.width as usize, i.height as usize)
    };
    square(&px, w, h, px.len() / (w * h).max(1))
}

/// The centre square of `w` x `h` pixels of `ch` channels (grey, grey+alpha,
/// RGB or RGBA), box-filtered down to at most 128 px.
pub fn square(px: &[u8], w: usize, h: usize, ch: usize) -> Option<Art> {
    if w == 0 || h == 0 || ch == 0 || px.len() < w * h * ch {
        return None;
    }
    let side = w.min(h);
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    let n = side.min(MAX);
    let mut out = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let (sx0, sx1) = (
                x0 + x * side / n,
                x0 + ((x + 1) * side / n).max(x * side / n + 1),
            );
            let (sy0, sy1) = (
                y0 + y * side / n,
                y0 + ((y + 1) * side / n).max(y * side / n + 1),
            );
            let mut acc = [0u32; 4];
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let p = &px[(sy * w + sx) * ch..][..ch];
                    let rgba = match ch {
                        1 => [p[0], p[0], p[0], 255],
                        2 => [p[0], p[0], p[0], p[1]],
                        3 => [p[0], p[1], p[2], 255],
                        _ => [p[0], p[1], p[2], p[3]],
                    };
                    let a = rgba[3] as u32;
                    for k in 0..3 {
                        acc[k] += rgba[k] as u32 * a / 255;
                    }
                    acc[3] += a;
                }
            }
            let c = ((sx1 - sx0) * (sy1 - sy0)) as u32;
            out.push([acc[2] / c, acc[1] / c, acc[0] / c, acc[3] / c].map(|v| v as u8));
        }
    }
    Some(Art { n, px: out })
}

#[test]
fn decodes_a_png() {
    // 2x1 PNG: a red and a blue pixel, RGB 8-bit.
    let png = [
        0x89, 0x50, 0x4e, 0x47, 0xd, 0xa, 0x1a, 0xa, 0x0, 0x0, 0x0, 0xd, 0x49, 0x48, 0x44, 0x52,
        0x0, 0x0, 0x0, 0x2, 0x0, 0x0, 0x0, 0x1, 0x8, 0x2, 0x0, 0x0, 0x0, 0x7b, 0x40, 0xe8, 0xdd,
        0x0, 0x0, 0x0, 0xd, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0x0, 0x4, 0xff,
        0x1, 0x7, 0x0, 0x1, 0xff, 0xe2, 0x23, 0x9e, 0x59, 0x0, 0x0, 0x0, 0x0, 0x49, 0x45, 0x4e,
        0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let a = decode(&png).expect("decodes");
    assert_eq!(a.n, 1);
    // The centre square of 2x1 is its first column: red, as BGRA.
    assert_eq!(a.px[0], [0, 0, 255, 255]);
}

/// Draws album art onto the shared canvas.
pub trait Image {
    /// `art` scaled into the square at (x, y), `size` px wide.
    fn image(&mut self, x: f32, y: f32, size: f32, art: &Art);
}

impl Image for aosglass::draw::Canvas<'_> {
    fn image(&mut self, x: f32, y: f32, size: f32, art: &Art) {
        let (x0, y0, n) = (
            x.round() as usize,
            y.round() as usize,
            size.round() as usize,
        );
        for dy in 0..n {
            for dx in 0..n {
                let (px, py) = (x0 + dx, y0 + dy);
                if px >= self.w || py >= self.h {
                    continue;
                }
                let s = art.px[(dy * art.n / n) * art.n + dx * art.n / n];
                let i = (py * self.w + px) * 4;
                let inv = 255 - s[3] as u32;
                for (d, s) in self.buf[i..i + 4].iter_mut().zip(s) {
                    *d = (s as u32 + *d as u32 * inv / 255).min(255) as u8;
                }
            }
        }
    }
}
