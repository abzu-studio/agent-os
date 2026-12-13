//! The graph's settings, in the panels a graph view has: filters (search, files),
//! groups (colour by kind), display (arrows, text fade, node size, link thickness)
//! and forces (centre, repel, link force, link distance). Kept in
//! `~/.config/trellis/graph` (`name value` a line); the search is not kept.

use crate::graph::{Graph, Kind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flag {
    Files,
    Groups,
    Arrows,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Knob {
    Fade,
    Node,
    Link,
    Center,
    Repel,
    Pull,
    Dist,
}

/// Each switch: its file key, its label, on by default.
pub const FLAGS: [(Flag, &str, &str, bool); 3] = [
    (Flag::Files, "files", "files", true),
    (Flag::Groups, "groups", "colour by kind", false),
    (Flag::Arrows, "arrows", "arrows", false),
];

/// Each slider (0..1): its file key, its label, its default.
pub const KNOBS: [(Knob, &str, &str, f32); 7] = [
    (Knob::Fade, "fade", "text fade threshold", 0.5),
    (Knob::Node, "node", "node size", 0.3),
    (Knob::Link, "link", "link thickness", 0.3),
    (Knob::Center, "center", "center force", 0.5),
    (Knob::Repel, "repel", "repel force", 0.5),
    (Knob::Pull, "pull", "link force", 0.5),
    (Knob::Dist, "dist", "link distance", 0.4),
];

#[derive(Clone)]
pub struct Cfg {
    pub search: String,
    flags: [bool; 3],
    knobs: [f32; 7],
}

fn file() -> std::path::PathBuf {
    crate::src::config().join("graph")
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg {
            search: String::new(),
            flags: FLAGS.map(|f| f.3),
            knobs: KNOBS.map(|k| k.3),
        }
    }
}

impl Cfg {
    pub fn load() -> Self {
        let mut c = Cfg::default();
        for l in std::fs::read_to_string(file()).unwrap_or_default().lines() {
            let Some((k, v)) = l.split_once(' ') else {
                continue;
            };
            if let Some(i) = FLAGS.iter().position(|f| f.1 == k) {
                c.flags[i] = v.trim() == "1";
            } else if let (Some(i), Ok(v)) =
                (KNOBS.iter().position(|f| f.1 == k), v.trim().parse::<f32>())
            {
                c.knobs[i] = v.clamp(0.0, 1.0);
            }
        }
        c
    }

    pub fn save(&self) {
        let mut s = String::new();
        for (i, f) in FLAGS.iter().enumerate() {
            s += &format!("{} {}\n", f.1, self.flags[i] as u8);
        }
        for (i, k) in KNOBS.iter().enumerate() {
            s += &format!("{} {:.3}\n", k.1, self.knobs[i]);
        }
        let _ = std::fs::create_dir_all(crate::src::config());
        let _ = std::fs::write(file(), s);
    }

    pub fn flag(&self, f: Flag) -> bool {
        self.flags[f as usize]
    }

    pub fn toggle(&mut self, f: Flag) {
        self.flags[f as usize] ^= true;
    }

    /// A slider's place, 0..1.
    pub fn get(&self, k: Knob) -> f32 {
        self.knobs[k as usize]
    }

    pub fn set(&mut self, k: Knob, v: f32) {
        self.knobs[k as usize] = v.clamp(0.0, 1.0);
    }

    /// A slider as a factor: 1 at its default, from `lo` to `hi` across.
    pub fn scale(&self, k: Knob, lo: f32, hi: f32) -> f32 {
        let (v, d) = (self.get(k), KNOBS[k as usize].3);
        if v < d {
            lo + (1.0 - lo) * v / d
        } else {
            1.0 + (hi - 1.0) * (v - d) / (1.0 - d)
        }
    }

    /// Whether node `i` shows: files can be hidden, and a search keeps only matching files.
    pub fn shows(&self, g: &Graph, i: usize) -> bool {
        let n = &g.n[i];
        if n.kind != Kind::File {
            return true;
        }
        self.flag(Flag::Files)
            && (self.search.is_empty()
                || n.name.to_lowercase().contains(&self.search.to_lowercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales() {
        let mut c = Cfg::default();
        assert_eq!(c.scale(Knob::Repel, 0.1, 4.0), 1.0);
        c.set(Knob::Repel, 1.0);
        assert_eq!(c.scale(Knob::Repel, 0.1, 4.0), 4.0);
        c.set(Knob::Repel, 0.0);
        assert!((c.scale(Knob::Repel, 0.1, 4.0) - 0.1).abs() < 1e-6);
    }
}
