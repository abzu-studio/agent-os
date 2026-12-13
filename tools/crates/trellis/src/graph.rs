//! The graph: every place, folder and file shown is a node linked to the folder
//! it is in, laid out by a force simulation (nodes push apart, links pull to a
//! length, a weak pull to the centre). The simulation cools as it settles and
//! stops: a still graph costs nothing until something is opened or dragged.

use crate::src::Item;

pub const NONE: usize = usize::MAX;
/// Entries shown a folder at a time; the rest wait behind a "+N more" node.
pub const BATCH: usize = 150;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// This machine: the centre.
    Root,
    /// A place on it (home, a drive) or a share on the network.
    Place,
    /// The network: shares found or saved hang from it.
    Net,
    Dir,
    File,
    /// The rest of a long folder.
    More,
}

/// What a file is, for its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Plain,
    Media,
    Code,
}

pub struct Node {
    pub name: String,
    /// The place it stands for (a path or URL); empty for the root, network and more.
    pub url: String,
    pub kind: Kind,
    pub parent: usize,
    pub p: (f32, f32),
    pub v: (f32, f32),
    /// Its entries are shown.
    pub open: bool,
    /// Listing it failed: why.
    pub err: Option<String>,
    /// Children shown.
    pub kids: u32,
    pub size: u64,
    pub group: Group,
    /// Held under the pointer: the simulation leaves it where it is.
    pub pin: bool,
    /// A more node's entries still to show.
    pub rest: Vec<Item>,
}

pub struct Graph {
    pub n: Vec<Node>,
    /// The simulation's heat: forces scale with it; below [`COLD`] it stops.
    pub alpha: f32,
    seed: u32,
}

const COLD: f32 = 0.002;

pub fn group(name: &str) -> Group {
    let ext = name
        .rsplit_once('.')
        .map_or("", |e| e.1)
        .to_ascii_lowercase();
    const MEDIA: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "svg", "bmp", "tif", "tiff", "raw",
        "mp4", "mkv", "webm", "mov", "avi", "m4v", "mp3", "flac", "ogg", "opus", "wav", "m4a",
        "aac",
    ];
    const CODE: &[&str] = &[
        "rs", "c", "h", "cpp", "hpp", "py", "js", "ts", "tsx", "jsx", "go", "java", "kt", "swift",
        "rb", "lua", "sh", "zig", "toml", "json", "yaml", "yml", "html", "css", "sql", "md", "nix",
    ];
    if MEDIA.contains(&ext.as_str()) {
        Group::Media
    } else if CODE.contains(&ext.as_str()) {
        Group::Code
    } else {
        Group::Plain
    }
}

impl Graph {
    pub fn new(name: &str) -> Self {
        let mut g = Graph {
            n: Vec::new(),
            alpha: 1.0,
            seed: 0x9e37_79b9,
        };
        g.add(NONE, name, "", Kind::Root, 0);
        g
    }

    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    /// Add a node under `parent`, just outside it, away from where it hangs.
    pub fn add(&mut self, parent: usize, name: &str, url: &str, kind: Kind, size: u64) -> usize {
        let (p, out) = match self.n.get(parent) {
            Some(q) => {
                let gp = self.n.get(q.parent).map_or((0.0, 0.0), |g| g.p);
                let (dx, dy) = (q.p.0 - gp.0, q.p.1 - gp.1);
                let l = dx.hypot(dy).max(1e-3);
                (q.p, (dx / l, dy / l))
            }
            None => ((0.0, 0.0), (0.0, 0.0)),
        };
        let a = self.rand() * std::f32::consts::TAU;
        let r = 8.0 + 10.0 * self.rand();
        if let Some(q) = self.n.get_mut(parent) {
            q.kids += 1;
        }
        self.n.push(Node {
            name: name.into(),
            url: url.into(),
            kind,
            parent,
            p: (
                p.0 + out.0 * 14.0 + a.cos() * r,
                p.1 + out.1 * 14.0 + a.sin() * r,
            ),
            v: (0.0, 0.0),
            open: false,
            err: None,
            kids: 0,
            size,
            group: if kind == Kind::File {
                group(name)
            } else {
                Group::Plain
            },
            pin: false,
            rest: Vec::new(),
        });
        self.heat(0.6);
        self.n.len() - 1
    }

    pub fn heat(&mut self, a: f32) {
        self.alpha = self.alpha.max(a);
    }

    /// Show `items` under folder `at`, a batch at a time.
    pub fn fill(&mut self, at: usize, mut items: Vec<Item>) {
        let base = self.n[at].url.clone();
        let rest = items.split_off(items.len().min(BATCH));
        for i in &items {
            let kind = if i.dir { Kind::Dir } else { Kind::File };
            self.add(at, &i.name, &crate::src::join(&base, &i.name), kind, i.size);
        }
        if !rest.is_empty() {
            let m = self.add(at, &format!("+{} more", rest.len()), "", Kind::More, 0);
            self.n[m].rest = rest;
        }
        let n = &mut self.n[at];
        (n.open, n.err) = (true, None);
    }

    /// Show the next batch behind more node `m`.
    pub fn more(&mut self, m: usize) {
        let (at, rest) = (self.n[m].parent, std::mem::take(&mut self.n[m].rest));
        // Its folder comes before it, so keeps its number.
        self.prune(|i, _| i == m);
        self.fill(at, rest);
    }

    /// Hide what is under `at`.
    pub fn close(&mut self, at: usize) {
        self.prune(|_, n| n.parent == at);
        let n = &mut self.n[at];
        (n.open, n.kids) = (false, 0);
        self.heat(0.3);
    }

    /// Remove the nodes `gone` picks and everything under them. Parents always come
    /// before their children, so one pass in order finds every descendant.
    fn prune(&mut self, gone: impl Fn(usize, &Node) -> bool) {
        let mut map = vec![NONE; self.n.len()];
        let mut keep = 0;
        for i in 0..self.n.len() {
            let p = self.n[i].parent;
            let dead = gone(i, &self.n[i]) || (p != NONE && map[p] == NONE);
            if !dead {
                map[i] = keep;
                keep += 1;
            }
        }
        let mut k = 0;
        self.n.retain(|_| {
            k += 1;
            map[k - 1] != NONE
        });
        for n in &mut self.n {
            if n.parent != NONE {
                n.parent = map[n.parent];
            }
            n.kids = 0;
        }
        for i in 0..self.n.len() {
            let p = self.n[i].parent;
            if p != NONE {
                self.n[p].kids += 1;
            }
        }
    }

    /// The node for `url`, if shown.
    pub fn find(&self, url: &str) -> Option<usize> {
        self.n
            .iter()
            .position(|n| !n.url.is_empty() && n.url == url)
    }

    pub fn radius(&self, i: usize) -> f32 {
        let n = &self.n[i];
        match n.kind {
            Kind::Root => 9.0,
            Kind::Net | Kind::Place => 6.5,
            Kind::Dir => (3.5 + (n.kids as f32).sqrt() * 0.7).min(10.0),
            Kind::File => 2.2 + ((n.size as f32 + 1.0).log10() / 4.0).min(1.5),
            Kind::More => 3.5,
        }
    }

    /// The shown node nearest `p` within `r` (world units).
    pub fn at(&self, p: (f32, f32), r: f32, shows: impl Fn(usize) -> bool) -> Option<usize> {
        (0..self.n.len())
            .filter(|&i| shows(i))
            .map(|i| {
                let q = self.n[i].p;
                ((q.0 - p.0).hypot(q.1 - p.1) - self.radius(i), i)
            })
            .filter(|x| x.0 <= r)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }

    /// Linked to `i`: its folder or one of its entries.
    pub fn near(&self, i: usize, j: usize) -> bool {
        i == j || self.n[j].parent == i || self.n[i].parent == j
    }

    /// One tick of the simulation; false once it has cooled (stop asking for frames).
    #[allow(clippy::needless_range_loop)] // pairs: both ends by index
    pub fn step(&mut self, c: &crate::cfg::Cfg) -> bool {
        use crate::cfg::Knob;
        let (repel, pull) = (
            c.scale(Knob::Repel, 0.1, 4.0),
            c.scale(Knob::Pull, 0.1, 3.0),
        );
        let (dist, center) = (
            c.scale(Knob::Dist, 0.3, 4.0),
            0.015 * c.scale(Knob::Center, 0.0, 4.0),
        );
        let held = self.n.iter().any(|n| n.pin);
        if self.alpha < COLD && !held {
            return false;
        }
        let a = self.alpha;
        let n = self.n.len();
        // Many-body: every pair pushes apart, more for busy folders.
        let charge: Vec<f32> = self
            .n
            .iter()
            .map(|n| repel * (60.0 + 3.0 * (n.kids.min(40) as f32)))
            .collect();
        for i in 0..n {
            let (pi, ci) = (self.n[i].p, charge[i]);
            let mut f = (0.0, 0.0);
            for j in i + 1..n {
                let pj = self.n[j].p;
                let (dx, dy) = (pi.0 - pj.0, pi.1 - pj.1);
                let l2 = (dx * dx + dy * dy).max(1.0);
                if l2 > 640_000.0 {
                    continue;
                }
                let k = a * (ci + charge[j]) * 0.5 / l2;
                f.0 += dx * k;
                f.1 += dy * k;
                let vj = &mut self.n[j].v;
                vj.0 -= dx * k;
                vj.1 -= dy * k;
            }
            let vi = &mut self.n[i].v;
            vi.0 += f.0;
            vi.1 += f.1;
        }
        // Links: each pulls toward its length, the lighter end moving more.
        for c in 1..n {
            let p = self.n[c].parent;
            if p == NONE {
                continue;
            }
            let (s, t) = (&self.n[p], &self.n[c]);
            let len = dist
                * match t.kind {
                    Kind::Place | Kind::Net => 70.0,
                    Kind::Dir => 40.0 + (t.kids as f32).sqrt() * 5.0,
                    _ => 34.0,
                };
            let (dx, dy) = (t.p.0 + t.v.0 - s.p.0 - s.v.0, t.p.1 + t.v.1 - s.p.1 - s.v.1);
            let l = dx.hypot(dy).max(1e-3);
            let (ds, dt) = (s.kids as f32 + 1.0, t.kids as f32 + 1.0);
            let k = (l - len) / l * a * pull.min(1.8) / ds.min(dt).sqrt();
            let bias = ds / (ds + dt);
            let (fx, fy) = (dx * k, dy * k);
            let t = &mut self.n[c].v;
            (t.0, t.1) = (t.0 - fx * bias, t.1 - fy * bias);
            let s = &mut self.n[p].v;
            (s.0, s.1) = (s.0 + fx * (1.0 - bias), s.1 + fy * (1.0 - bias));
        }
        for n in &mut self.n {
            if n.pin {
                n.v = (0.0, 0.0);
                continue;
            }
            n.v.0 = (n.v.0 - n.p.0 * center * a) * 0.6;
            n.v.1 = (n.v.1 - n.p.1 * center * a) * 0.6;
            n.p.0 += n.v.0;
            n.p.1 += n.v.1;
        }
        // Cool toward still; held, stay warm so the rest follows the pointer.
        let target = if held { 0.25 } else { 0.0 };
        self.alpha += (target - self.alpha) * 0.0228;
        true
    }

    /// Grow the graph again from the centre, each node from its folder.
    pub fn replay(&mut self) {
        for i in 0..self.n.len() {
            let p = self.n[i].parent;
            let q = self.n.get(p).map_or((0.0, 0.0), |q| q.p);
            let a = self.rand() * std::f32::consts::TAU;
            self.n[i].p = (q.0 + a.cos() * 4.0, q.1 + a.sin() * 4.0);
            self.n[i].v = (0.0, 0.0);
        }
        self.alpha = 1.0;
    }

    /// The box around every node: (x0, y0, x1, y1).
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        self.n
            .iter()
            .fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, n| {
                (
                    b.0.min(n.p.0),
                    b.1.min(n.p.1),
                    b.2.max(n.p.0),
                    b.3.max(n.p.1),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, dir: bool) -> Item {
        Item {
            name: name.into(),
            dir,
            size: 1,
        }
    }

    #[test]
    fn open_close_more() {
        let mut g = Graph::new("pc");
        let h = g.add(0, "home", "/h", Kind::Place, 0);
        let items: Vec<Item> = (0..BATCH + 5)
            .map(|i| item(&format!("f{i}"), i == 0))
            .collect();
        g.fill(h, items);
        assert_eq!(g.n[h].kids as usize, BATCH + 1);
        let m = g.n.iter().position(|n| n.kind == Kind::More).unwrap();
        assert_eq!(g.n[m].name, "+5 more");
        let d = g.find("/h/f0").unwrap();
        g.fill(d, vec![item("deep", false)]);
        g.more(m);
        assert_eq!(g.n[h].kids as usize, BATCH + 5);
        assert!(g.find("/h/f0/deep").is_some());
        g.close(h);
        assert_eq!(g.n.len(), 2);
        // It settles, then stops.
        let mut ticks = 0;
        while g.step(&crate::cfg::Cfg::default()) {
            ticks += 1;
        }
        assert!(ticks < 400 && g.n[0].p.0.is_finite());
    }
}
