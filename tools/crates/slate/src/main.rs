//! `slate`: the Agent OS desktop. Files, folders and app shortcuts from the Desktop
//! folder on a grid over the wallpaper, wherever no window covers it: drag them
//! about, open them, drop files on it from any app and drag them out again. Its
//! Hyprland part (dotfiles/hypr/slate.lua) adds free workspaces, where every window
//! floats as on a stacking desktop.

mod feed;
mod items;
mod paint;
mod win;

use std::process::ExitCode;

fn main() -> ExitCode {
    ink::log_panics("slate");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => win::run(),
        Some("--feed") => feed::run(),
        Some("--preview") => preview(
            &args.next().unwrap_or_else(|| "slate.ppm".into()),
            args.next(),
        ),
        Some(_) => {
            print!(
                "usage: slate [--feed | --preview FILE.ppm [WxH@SCALE]]\n\n\
                 The Agent OS desktop: the Desktop folder's files, folders and app shortcuts\n\
                 on every empty workspace. Drag to arrange, double-click to open, right-click\n\
                 for more; drop files on it from any app. Super+Shift+V frees a workspace\n\
                 (its windows float), Super+D goes to an empty one.\n\
                 --feed     the companion app's view: JSON lines out, commands in\n\
                 --preview  draw sample items over a dark backdrop to a PPM image\n"
            );
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            ink::journal("slate", 3, &e.to_string());
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

/// Render a sample desktop to a PPM image, for checking the look and for the docs.
fn preview(out: &str, size: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    use items::{Item, Kind};
    let (w, h, s) = size
        .and_then(|v| {
            let (wh, s) = v.split_once('@').unwrap_or((&v, "1"));
            let (a, b) = wh.split_once('x')?;
            Some((a.parse().ok()?, b.parse().ok()?, s.parse().ok()?))
        })
        .unwrap_or((900.0f32, 460.0f32, 2.0f32));
    let it = |n: &str, kind: Kind, cell: (u16, u16)| Item {
        name: n.into(),
        label: n.trim_end_matches(".desktop").into(),
        kind,
        glyph: match kind {
            Kind::Dir => items::FOLDER,
            Kind::App => items::Entry {
                name: n.into(),
                exec: n.to_lowercase(),
                ..Default::default()
            }
            .glyph(),
            Kind::File => items::file_glyph(n),
        },
        cell,
        time: 0,
    };
    let list = [
        it("Firefox.desktop", Kind::App, (0, 0)),
        it("Steam.desktop", Kind::App, (0, 1)),
        it("Kitty.desktop", Kind::App, (0, 2)),
        it("Projects", Kind::Dir, (1, 0)),
        it("Screenshots", Kind::Dir, (1, 1)),
        it("quarterly report final.pdf", Kind::File, (1, 2)),
        it("holiday.jpg", Kind::File, (2, 0)),
        it("notes.md", Kind::File, (2, 1)),
        it("mix.flac", Kind::File, (3, 0)),
        it("backup.tar.zst", Kind::File, (3, 1)),
    ];
    let mut sel = vec![false; list.len()];
    sel[4] = true;
    let t = ink::theme::Theme::load();
    let font = ink::font("").ok_or("no font found")?;
    let menu = paint::Menu {
        at: (560.0, 60.0),
        rows: vec![
            paint::Act::NewFolder,
            paint::Act::Terminal,
            paint::Act::Files,
            paint::Act::SortName,
            paint::Act::Free,
        ],
        hover: Some(1),
    };
    let (pw, ph) = ((w * s) as usize, (h * s) as usize);
    let mut buf = vec![0u8; pw * ph * 4];
    let mut c = ink::draw::Canvas {
        buf: &mut buf,
        w: pw,
        h: ph,
    };
    paint::paint(
        &mut c,
        &paint::View {
            items: &list,
            sel: &sel,
            hover: Some(3),
            focus: None,
            target: Some(3),
            ghosts: &[],
            band: None,
            menu: Some(&menu),
            free: false,
            rename: None,
            t: &t,
            font: &font,
            unit: s,
        },
    );
    // Over a dark wash like the wallpaper's (Depth), as it shows on the desktop.
    let mut ppm = format!("P6 {pw} {ph} 255\n").into_bytes();
    for (i, px) in buf.as_chunks::<4>().0.iter().enumerate() {
        let bg = ink::mix(
            t.dark,
            ink::deep(t.accent),
            (i / pw) as f32 / ph as f32 * 0.6,
        );
        let a = 1.0 - px[3] as f32 / 255.0;
        let o = |p: u8, sh: u32| (p as f32 + ((bg >> sh) & 255) as f32 * a).min(255.0) as u8;
        ppm.extend([o(px[2], 16), o(px[1], 8), o(px[0], 0)]);
    }
    Ok(std::fs::write(out, ppm)?)
}
