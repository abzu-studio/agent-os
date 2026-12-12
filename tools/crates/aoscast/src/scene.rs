//! Scenes: ~/.config/aoscast/scenes. Each scene places sources on the
//! canvas; switching glides them to their new places (or fades them in and
//! out) on the GPU compositor. Without the file there is one scene, the
//! screen filling the canvas.
//!
//!   scene Screen
//!   screen 0 0 100 100
//!   scene Camera
//!   screen 0 0 100 100
//!   camera 74 70 24 26 /dev/video0
//!   image  2 2 12 12 ~/Pictures/logo.png
//!   color  0 0 100 100 #0e0e10
//!
//! A source line is `<kind> x y w h [arg]` in percent of the canvas; later
//! lines sit on top. The same kind and arg in two scenes is one source.

/// What a source shows.
#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Screen,
    /// A V4L2 device.
    Camera(String),
    /// A picture file.
    Image(String),
    /// 0xRRGGBB.
    Color(u32),
    /// Your agents' state, drawn by Cast.
    Agent,
}

/// A source in a scene: its index and [x, y, w, h] in percent.
pub type Place = (usize, [f32; 4]);
/// A scene: its name and its sources, bottom first.
pub type Scene = (String, Vec<Place>);

#[derive(Debug, Default)]
pub struct Scenes {
    pub sources: Vec<Kind>,
    pub scenes: Vec<Scene>,
    /// The scene to show when your agents go idle, start working, or ask you.
    pub on: [Option<String>; 3],
}

/// Agent states, as `on` lines name them.
pub const STATES: [&str; 3] = ["idle", "working", "asking"];

pub fn path() -> std::path::PathBuf {
    crate::home().join(".config/aoscast/scenes")
}

pub fn load() -> Scenes {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

pub fn parse(text: &str) -> Scenes {
    let mut s = Scenes::default();
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let (word, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        if word == "on" {
            if let Some((ev, name)) = rest.trim().split_once(char::is_whitespace)
                && let Some(i) = STATES.iter().position(|e| *e == ev)
            {
                s.on[i] = Some(name.trim().to_string());
            }
            continue;
        }
        if word == "scene" {
            if !rest.trim().is_empty() {
                s.scenes.push((rest.trim().to_string(), Vec::new()));
            }
            continue;
        }
        let mut f = rest.split_whitespace();
        let mut r = [0f32; 4];
        if r.iter_mut().any(|v| {
            f.next()
                .and_then(|n| n.parse().ok())
                .map(|n| *v = n)
                .is_none()
        }) {
            continue;
        }
        let arg = f.collect::<Vec<_>>().join(" ");
        let home = |p: &str| {
            p.strip_prefix("~/").map_or(p.into(), |r| {
                crate::home().join(r).to_string_lossy().into_owned()
            })
        };
        let kind = match word {
            "screen" => Kind::Screen,
            "agent" => Kind::Agent,
            "camera" => Kind::Camera(if arg.is_empty() {
                "/dev/video0".into()
            } else {
                arg
            }),
            "image" if !arg.is_empty() => Kind::Image(home(&arg)),
            "color" => match u32::from_str_radix(arg.trim_start_matches('#'), 16) {
                Ok(c) => Kind::Color(c),
                Err(_) => continue,
            },
            _ => continue,
        };
        let i = s
            .sources
            .iter()
            .position(|k| *k == kind)
            .unwrap_or_else(|| {
                s.sources.push(kind);
                s.sources.len() - 1
            });
        if s.scenes.is_empty() {
            s.scenes.push(("Scene".into(), Vec::new()));
        }
        if let Some(sc) = s.scenes.last_mut() {
            sc.1.push((i, r));
        }
    }
    s.scenes.retain(|sc| !sc.1.is_empty());
    if s.scenes.is_empty() {
        s.sources = vec![Kind::Screen];
        s.scenes = vec![("Screen".into(), vec![(0, [0.0, 0.0, 100.0, 100.0])])];
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scenes() {
        let s = parse(
            "on working Camera\non bogus X\nscene Screen\nscreen 0 0 100 100\n# note\nscene Camera\nscreen 0 0 100 100\ncamera 74 70 24 26\ncolor 0 0 1 1 #ff0000\nbogus 1 2\n",
        );
        assert_eq!(
            s.sources,
            [
                Kind::Screen,
                Kind::Camera("/dev/video0".into()),
                Kind::Color(0xff0000)
            ]
        );
        assert_eq!(s.scenes.len(), 2);
        assert_eq!(s.scenes[1].1[1], (1, [74.0, 70.0, 24.0, 26.0]));
        assert_eq!(s.on, [None, Some("Camera".into()), None]);
        let d = parse("");
        assert_eq!(d.scenes[0].0, "Screen");
    }
}
