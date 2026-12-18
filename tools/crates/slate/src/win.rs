//! The desktop surface: a layer-shell surface on the bottom layer, over the wallpaper
//! and under every window, so it shows wherever no window covers it (an empty or
//! new workspace, or around floating windows). Clicks there are ours; everything
//! else stays the windows'. Single-threaded: it sleeps in poll(2) on the Wayland
//! socket, the Desktop folder's inotify and the theme watch, and draws only when
//! something changed, paced by frame callbacks. Still, it costs no CPU.
//!
//! Dragging items is Wayland drag and drop throughout: our own drop lands them on
//! the grid (or in a folder), a drop anywhere else hands the files over as
//! `text/uri-list`, and files dropped on us from another app come in the same way.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ab_glyph::FontVec;
use ink::draw::Canvas;
use ink::shm::Pool;
use ink::theme::Theme;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::inotify;
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle, WEnum,
    backend::WaylandError,
    globals::registry_queue_init,
    protocol::{
        wl_data_device::WlDataDevice, wl_data_device_manager::DndAction,
        wl_data_source::WlDataSource, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm,
        wl_surface,
    },
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    data_device_manager::{
        DataDeviceManagerState, ReadPipe, WritePipe,
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::{DataSourceHandler, DragSource},
    },
    delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            BTN_LEFT, BTN_RIGHT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler},
};
use xkbcommon::xkb::{self, Keysym};

use crate::items::{self, Grid, Item, Jobs, Kind, Layout};
use crate::paint::{self, Act, Menu};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const URIS: &str = "text/uri-list";
/// The dragged picture's side, logical.
const GHOST: i32 = 64;

/// The desktop's contents and what is going on with them, apart from Wayland.
pub struct Desk {
    pub dir: PathBuf,
    pub items: Vec<Item>,
    pub sel: Vec<bool>,
    pub layout: Layout,
    pub grid: Grid,
    /// Names about to appear (dropped, made, renamed) and the cell each should take.
    soon: Vec<(String, (u16, u16))>,
    /// A new folder, renamed as soon as it shows.
    name_next: Option<String>,
    pub jobs: Jobs,
}

impl Desk {
    pub fn new() -> Self {
        let dir = items::dir();
        let _ = std::fs::create_dir_all(&dir);
        Desk {
            dir,
            items: Vec::new(),
            sel: Vec::new(),
            layout: Layout::load(),
            grid: Grid { cols: 1, rows: 1 },
            soon: Vec::new(),
            name_next: None,
            jobs: Jobs::default(),
        }
    }

    /// Read the folder again and place everything; the selection follows names.
    pub fn rescan(&mut self) {
        let chosen: Vec<String> = self
            .selected()
            .map(|i| self.items[i].name.clone())
            .collect();
        self.items = items::scan(&self.dir);
        for (n, c) in &self.soon {
            self.layout.at.insert(n.clone(), *c);
        }
        // Still on their way while a copy runs; the rest have landed (or failed).
        let busy = self.jobs.busy();
        let items = &self.items;
        self.soon
            .retain(|(n, _)| busy && !items.iter().any(|i| &i.name == n));
        self.place();
        self.sel = self
            .items
            .iter()
            .map(|i| chosen.contains(&i.name))
            .collect();
    }

    pub fn place(&mut self) {
        items::place(&mut self.items, &self.layout.at, self.grid);
        self.layout.keep(&self.items, &self.soon);
    }

    pub fn selected(&self) -> impl Iterator<Item = usize> + '_ {
        self.sel.iter().enumerate().filter(|s| *s.1).map(|s| s.0)
    }

    pub fn only(&mut self, i: usize) {
        self.sel.iter_mut().for_each(|s| *s = false);
        if let Some(s) = self.sel.get_mut(i) {
            *s = true;
        }
    }

    /// The item drawn at logical point `p`.
    pub fn at(&self, p: (f32, f32)) -> Option<usize> {
        let c = paint::cell_at(p);
        self.items.iter().position(|i| i.cell == c).filter(|&i| {
            let (x, y, w, h) = paint::cell_rect(self.items[i].cell);
            p.0 >= x + 3.0 && p.1 >= y + 3.0 && p.0 < x + w - 3.0 && p.1 < y + h - 3.0
        })
    }

    pub fn open_selected(&self) {
        for i in self.selected() {
            items::open(&self.dir, &self.items[i], &[]);
        }
    }

    pub fn trash_selected(&mut self) {
        let names: Vec<String> = self
            .selected()
            .map(|i| self.items[i].name.clone())
            .collect();
        items::trash(&self.dir, &names);
    }

    /// Our own items `moved` dropped with the pointer on `cell`, the anchor item having
    /// been under it at the start: each keeps its place relative to the anchor; one
    /// that lands on a taken cell takes the nearest free one.
    pub fn land(&self, moved: &[usize], anchor: (u16, u16), cell: (u16, u16)) -> Vec<(u16, u16)> {
        let g = self.grid;
        let mut taken: Vec<(u16, u16)> = (0..self.items.len())
            .filter(|i| !moved.contains(i))
            .map(|i| self.items[i].cell)
            .collect();
        moved
            .iter()
            .map(|&i| {
                let c = self.items[i].cell;
                let f = |v: u16, a: u16, to: u16, n: u16| {
                    (v as i32 + to as i32 - a as i32).clamp(0, n.max(1) as i32 - 1) as u16
                };
                let want = (
                    f(c.0, anchor.0, cell.0, g.cols),
                    f(c.1, anchor.1, cell.1, g.rows),
                );
                let got = if taken.contains(&want) {
                    items::nearest(want, &taken, g)
                } else {
                    want
                };
                taken.push(got);
                got
            })
            .collect()
    }

    /// Files and links dropped from elsewhere onto `cell`, or onto item `on` (a folder
    /// takes them in, a shortcut opens them).
    pub fn take(&mut self, uris: &str, on: Option<usize>, cell: (u16, u16), mv: bool) {
        let (files, links) = items::parse_uris(uris);
        if let Some(i) = on {
            let it = self.items[i].clone();
            match it.kind {
                Kind::Dir => _ = self.jobs.bring(&files, &self.dir.join(&it.name), mv),
                Kind::App => items::open(&self.dir, &it, &files),
                Kind::File => {}
            }
            return;
        }
        let mut taken: Vec<(u16, u16)> = self.items.iter().map(|i| i.cell).collect();
        let g = self.grid;
        let mut spot = || {
            let c = items::nearest(cell, &taken, g);
            taken.push(c);
            c
        };
        let mut names = Vec::new();
        for f in files
            .iter()
            .filter(|f| f.parent() == Some(self.dir.as_path()))
        {
            // Already on the desktop (from a file manager showing it): it just moves.
            if let Some(n) = f.file_name() {
                names.push((n.to_string_lossy().into_owned(), spot()));
            }
        }
        let dir = self.dir.clone();
        for n in self.jobs.bring(&files, &dir, mv) {
            names.push((n, spot()));
        }
        for l in &links {
            names.push((items::link(&self.dir, l), spot()));
        }
        for (n, c) in names {
            self.layout.at.insert(n.clone(), c);
            self.soon.push((n, c));
        }
        self.rescan();
    }

    pub fn sort(&mut self, by: Act) {
        match by {
            Act::SortType => self.items.sort_by_key(|i| {
                let ext = i.name.rsplit_once('.').map_or("", |e| e.1).to_lowercase();
                (
                    i.kind != Kind::Dir,
                    i.kind != Kind::App,
                    ext,
                    i.label.to_lowercase(),
                )
            }),
            Act::SortDate => self.items.sort_by_key(|i| std::cmp::Reverse(i.time)),
            _ => self
                .items
                .sort_by_key(|i| (i.kind != Kind::Dir, i.label.to_lowercase())),
        }
        self.layout.at.clear();
        self.place();
        self.sel = vec![false; self.items.len()];
    }
}

/// Is the active workspace a free one (its windows float)? Slate's Hyprland part
/// keeps them in `~/.config/slate/free`.
pub fn free_here() -> bool {
    let ws = dial::hypr("j/activeworkspace").unwrap_or_default();
    let name = ws
        .split_once("\"name\": \"")
        .and_then(|(_, r)| r.split_once('"'))
        .map_or("", |n| n.0);
    std::fs::read_to_string(items::cfg().join("free"))
        .unwrap_or_default()
        .lines()
        .any(|l| l == name)
}

/// A press: where, on what, and the serial a drag needs.
struct Down {
    pos: (f32, f32),
    item: Option<usize>,
    serial: u32,
    /// The selection before a rubber band with Ctrl, which adds to it.
    base: Vec<bool>,
}

/// A drop from elsewhere being read.
struct Incoming {
    pipe: ReadPipe,
    buf: Vec<u8>,
    offer: DragOffer,
    on: Option<usize>,
    cell: (u16, u16),
    mv: bool,
}

struct App {
    qh: QueueHandle<App>,
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    shell: LayerShell,
    layer: LayerSurface,
    lost: bool,
    scaler: ink::scale::Scaler,
    sc: ink::scale::Scale,
    pool: Pool,
    ghost_pool: Pool,
    ghost: Option<wl_surface::WlSurface>,
    ddm: DataDeviceManagerState,
    device: Option<DataDevice>,
    source: Option<DragSource>,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keymap: Option<xkb::State>,
    ctrl: bool,

    d: Desk,
    theme: Theme,
    font: FontVec,
    size: (u32, u32),
    dirty: bool,
    shown: bool,

    pos: (f32, f32),
    down: Option<Down>,
    last: Option<(usize, Instant)>,
    hover: Option<usize>,
    focus: Option<usize>,
    band: Option<(f32, f32, f32, f32)>,
    menu: Option<Menu>,
    free: bool,
    rename: Option<(usize, String)>,
    /// Our own items being dragged, and the cell the anchor item sat on.
    ours: Option<(Vec<usize>, (u16, u16))>,
    target: Option<usize>,
    ghosts: Vec<(u16, u16)>,
    action: DndAction,
    incoming: Option<Incoming>,
}

pub fn run() -> Res<()> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shell = LayerShell::bind(&globals, &qh)?;
    let layer = new_layer(&compositor, &shell, &qh);
    let scaler = ink::scale::Scaler::bind(&globals, &qh);
    let sc = scaler.surface(layer.wl_surface(), &qh);
    let mut app = App {
        qh: qh.clone(),
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        shm: Shm::bind(&globals, &qh)?,
        ddm: DataDeviceManagerState::bind(&globals, &qh)?,
        compositor,
        shell,
        layer,
        lost: false,
        scaler,
        sc,
        pool: Pool::default(),
        ghost_pool: Pool::default(),
        ghost: None,
        device: None,
        source: None,
        pointer: None,
        keyboard: None,
        keymap: None,
        ctrl: false,
        d: Desk::new(),
        theme: Theme::load(),
        font: ink::font("").ok_or("no font found")?,
        size: (0, 0),
        dirty: false,
        shown: true,
        pos: (0.0, 0.0),
        down: None,
        last: None,
        hover: None,
        focus: None,
        band: None,
        menu: None,
        free: false,
        rename: None,
        ours: None,
        target: None,
        ghosts: Vec::new(),
        action: DndAction::Copy,
        incoming: None,
    };

    let ino = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
    let watch = |dir: &Path| {
        use inotify::WatchFlags as W;
        inotify::add_watch(
            &ino,
            dir,
            W::CREATE | W::DELETE | W::MOVED_FROM | W::MOVED_TO | W::CLOSE_WRITE | W::ATTRIB,
        )
    };
    watch(&app.d.dir)?;
    let theme = ink::ThemeWatch::new()?;
    loop {
        queue.dispatch_pending(&mut app)?;
        if app.dirty && app.shown && app.size.0 > 0 {
            app.draw(&qh);
        }
        app.pool.trim();
        app.ghost_pool.trim();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (wl, folder, th, pipe) = {
            let fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&ino, PollFlags::IN),
                PollFd::new(&theme, PollFlags::IN),
            ];
            if let Some(i) = &app.incoming {
                fds.push(PollFd::new(&i.pipe, PollFlags::IN));
            }
            let wait = app.pool.wait(app.ghost_pool.due());
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(0), r(1), r(2), r(3))
        };
        if wl {
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                r => drop(r?),
            }
        } else {
            drop(guard);
        }
        if folder {
            let mut b = [0u8; 4096];
            while rustix::io::read(&ino, &mut b).is_ok_and(|n| n > 0) {}
            // The folder itself replaced (moved away and made again): watch it again.
            let _ = watch(&app.d.dir);
            app.d.rescan();
            app.renamed();
            app.dirty = true;
        }
        if th && theme.fired() {
            app.theme = Theme::load();
            app.dirty = true;
        }
        if pipe {
            app.read_drop();
        }
    }
}

/// The desktop layer: full screen beside the bar (it keeps the bar's space), over the
/// wallpaper, under every window; keys only once it is clicked.
fn new_layer(c: &CompositorState, shell: &LayerShell, qh: &QueueHandle<App>) -> LayerSurface {
    let layer =
        shell.create_layer_surface(qh, c.create_surface(qh), Layer::Bottom, Some("slate"), None);
    layer.set_anchor(Anchor::all());
    layer.set_size(0, 0);
    layer.set_exclusive_zone(0);
    layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    layer.commit();
    layer
}

impl App {
    fn reopen(&mut self, qh: &QueueHandle<Self>) {
        self.lost = self.output.outputs().next().is_none();
        if !self.lost {
            self.layer = new_layer(&self.compositor, &self.shell, qh);
            self.sc = self.scaler.surface(self.layer.wl_surface(), qh);
            self.size = (0, 0);
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        self.dirty = false;
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let (pw, ph) = self.sc.px(w, h);
        let mut pool = std::mem::take(&mut self.pool);
        let Ok((buffer, buf)) = pool.buffer(&self.shm, pw, ph, wl_shm::Format::Argb8888) else {
            self.pool = pool;
            return;
        };
        let ghosts = if self.target.is_some() {
            &[][..]
        } else {
            &self.ghosts
        };
        paint::paint(
            &mut Canvas {
                buf,
                w: pw as usize,
                h: ph as usize,
            },
            &paint::View {
                items: &self.d.items,
                sel: &self.d.sel,
                hover: self.hover,
                focus: self.focus,
                target: self.target,
                ghosts,
                band: self.band,
                menu: self.menu.as_ref(),
                free: self.free,
                rename: self.rename.as_ref().map(|(i, s)| (*i, s.as_str())),
                t: &self.theme,
                font: &self.font,
                unit: self.sc.get(),
            },
        );
        let surface = self.layer.wl_surface();
        self.sc.set(surface, w, h);
        surface.damage_buffer(0, 0, pw, ph);
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
            self.shown = false;
        }
        pool.shown(buffer);
        self.pool = pool;
    }

    /// The grid that fits the surface; everything placed again when it changes.
    fn regrid(&mut self) {
        let k = ink::a11y::text();
        let f = |v: u32, c: f32| (((v as f32 - 2.0 * paint::PAD) / (c * k)).floor() as u16).max(1);
        let g = Grid {
            cols: f(self.size.0, paint::CELL.0),
            rows: f(self.size.1, paint::CELL.1),
        };
        if g != self.d.grid {
            self.d.grid = g;
            self.d.rescan();
        }
    }

    fn set_cursor(&self, conn: &Connection, icon: CursorIcon) {
        if let Some(p) = &self.pointer {
            let _ = p.set_cursor(conn, icon);
        }
    }

    /// A new folder showed up: rename it at once.
    fn renamed(&mut self) {
        if let Some(n) = self.d.name_next.take() {
            match self.d.items.iter().position(|i| i.name == n) {
                Some(i) => {
                    self.d.only(i);
                    self.rename = Some((i, self.d.items[i].label.clone()));
                }
                None => self.d.name_next = Some(n),
            }
        }
        if self
            .rename
            .as_ref()
            .is_some_and(|r| r.0 >= self.d.items.len())
        {
            self.rename = None;
        }
    }

    fn commit_rename(&mut self) {
        if let Some((i, to)) = self.rename.take()
            && let Some(it) = self.d.items.get(i).cloned()
            && items::rename(&self.d.dir, &it, &to)
        {
            let name = if it.kind == Kind::App {
                it.name
            } else {
                to.trim().to_owned()
            };
            self.d.layout.at.insert(name.clone(), it.cell);
            self.d.soon.push((name, it.cell));
        }
        self.dirty = true;
    }

    fn open_menu(&mut self, on: Option<usize>) {
        self.free = free_here();
        let rows = match on {
            Some(_) => vec![Act::Open, Act::Rename, Act::Trash],
            None => vec![
                Act::NewFolder,
                Act::Terminal,
                Act::Files,
                Act::SortName,
                Act::SortType,
                Act::SortDate,
                Act::Free,
            ],
        };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let mh = rows.len() as f32 * paint::ROW;
        let at = (
            self.pos.0.min(w - paint::MENU_W - 4.0).max(0.0),
            self.pos.1.min(h - mh - 4.0).max(0.0),
        );
        self.menu = Some(Menu {
            at,
            rows,
            hover: None,
        });
        self.dirty = true;
    }

    fn act(&mut self, a: Act) {
        let dir = self.d.dir.clone();
        let menu_at = self.menu.as_ref().map_or(self.pos, |m| m.at);
        match a {
            Act::Open => self.d.open_selected(),
            Act::Rename => {
                if let Some(i) = self.d.selected().next() {
                    self.rename = Some((i, self.d.items[i].label.clone()));
                }
            }
            Act::Trash => self.d.trash_selected(),
            Act::NewFolder => {
                if let Some(n) = items::new_folder(&dir) {
                    let taken: Vec<_> = self.d.items.iter().map(|i| i.cell).collect();
                    let c = items::nearest(paint::cell_at(menu_at), &taken, self.d.grid);
                    self.d.layout.at.insert(n.clone(), c);
                    self.d.soon.push((n.clone(), c));
                    self.d.name_next = Some(n);
                }
            }
            Act::Terminal => {
                let t = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
                let _ = dial::exec(&format!(
                    "{t} --directory {}",
                    dial::sh(&dir.to_string_lossy())
                ));
            }
            Act::Files => {
                let _ = dial::exec(&format!("xdg-open {}", dial::sh(&dir.to_string_lossy())));
            }
            Act::SortName | Act::SortType | Act::SortDate => self.d.sort(a),
            Act::Free => {
                let _ = dial::hypr("eval Slate.toggle()");
            }
        }
        self.dirty = true;
    }

    fn motion(&mut self, conn: &Connection) {
        let pos = self.pos;
        if let Some(m) = &mut self.menu {
            let h = m.row_at(pos);
            if h != m.hover {
                m.hover = h;
                self.dirty = true;
            }
            return;
        }
        let Some(dn) = &self.down else {
            let h = self.d.at(pos);
            if h != self.hover {
                self.hover = h;
                self.dirty = true;
            }
            return;
        };
        let far = (pos.0 - dn.pos.0).hypot(pos.1 - dn.pos.1) > 6.0;
        match dn.item {
            Some(i) if far => self.start_drag(i),
            Some(_) => {}
            None => {
                let (a, b) = (dn.pos, pos);
                let band = (
                    a.0.min(b.0),
                    a.1.min(b.1),
                    (a.0 - b.0).abs(),
                    (a.1 - b.1).abs(),
                );
                let base = dn.base.clone();
                for (i, it) in self.d.items.iter().enumerate() {
                    let (x, y, w, h) = paint::cell_rect(it.cell);
                    let hit = x < band.0 + band.2
                        && x + w > band.0
                        && y < band.1 + band.3
                        && y + h > band.1;
                    self.d.sel[i] = base.get(i) == Some(&true) || hit;
                }
                self.band = Some(band);
                self.set_cursor(conn, CursorIcon::Default);
                self.dirty = true;
            }
        }
    }

    fn press(&mut self, serial: u32) {
        if let Some(m) = self.menu.take() {
            if let Some(r) = m.row_at(self.pos) {
                self.menu = Some(m);
                self.act(self.menu.as_ref().unwrap().rows[r]);
                self.menu = None;
            }
            self.dirty = true;
            return;
        }
        let hit = self.d.at(self.pos);
        if self.rename.is_some() && hit != self.rename.as_ref().map(|r| r.0) {
            self.commit_rename();
        }
        let base = if self.ctrl {
            self.d.sel.clone()
        } else {
            Vec::new()
        };
        match hit {
            Some(i) => {
                let double = self
                    .last
                    .is_some_and(|(j, t)| j == i && t.elapsed().as_millis() < 450);
                self.last = (!double).then(|| (i, Instant::now()));
                if self.ctrl {
                    self.d.sel[i] ^= true;
                } else if !self.d.sel[i] {
                    self.d.only(i);
                }
                self.focus = Some(i);
                if double {
                    self.d.only(i);
                    self.d.open_selected();
                    self.dirty = true;
                    return;
                }
            }
            None if !self.ctrl => {
                self.d.sel.iter_mut().for_each(|s| *s = false);
                self.focus = None;
            }
            None => {}
        }
        self.down = Some(Down {
            pos: self.pos,
            item: hit,
            serial,
            base,
        });
        self.dirty = true;
    }

    fn release(&mut self) {
        if let Some(dn) = self.down.take()
            && let Some(i) = dn.item
            && !self.ctrl
            && self.ours.is_none()
        {
            // A click on one of several chosen: just that one.
            self.d.only(i);
        }
        self.band = None;
        self.dirty = true;
    }

    /// Start dragging the chosen items (the one under the pointer among them).
    fn start_drag(&mut self, anchor: usize) {
        let Some(dn) = self.down.take() else { return };
        let (Some(dev), qh) = (&self.device, self.qh.clone()) else {
            return;
        };
        let moved: Vec<usize> = self.d.selected().collect();
        let src =
            self.ddm
                .create_drag_and_drop_source(&qh, [URIS], DndAction::Copy | DndAction::Move);
        let ghost = self.compositor.create_surface(&qh);
        let s = self.sc.get().ceil().max(1.0) as i32;
        if let Ok((b, buf)) =
            self.ghost_pool
                .buffer(&self.shm, GHOST * s, GHOST * s, wl_shm::Format::Argb8888)
        {
            paint::ghost(
                &mut Canvas {
                    buf,
                    w: (GHOST * s) as usize,
                    h: (GHOST * s) as usize,
                },
                &self.theme,
                &self.font,
                &self.d.items[anchor],
                moved.len().saturating_sub(1),
                s as f32,
            );
            ghost.set_buffer_scale(s);
            if b.attach_to(&ghost).is_ok() {
                ghost.damage_buffer(0, 0, GHOST * s, GHOST * s);
                ghost.commit();
            }
            self.ghost_pool.shown(b);
        }
        src.start_drag(dev, self.layer.wl_surface(), Some(&ghost), dn.serial);
        self.ours = Some((moved, self.d.items[anchor].cell));
        self.source = Some(src);
        self.ghost = Some(ghost);
        self.hover = None;
    }

    fn end_drag(&mut self) {
        self.source = None;
        self.ours = None;
        if let Some(g) = self.ghost.take() {
            g.destroy();
        }
        (self.target, self.ghosts) = (None, Vec::new());
        self.dirty = true;
    }

    /// Where a drag over us would land: in an item (a folder or shortcut that isn't
    /// itself dragged), or on cells.
    fn drag_over(&mut self, p: (f32, f32)) {
        self.pos = p;
        let moved: &[usize] = self.ours.as_ref().map_or(&[], |o| &o.0);
        self.target = self
            .d
            .at(p)
            .filter(|&i| !moved.contains(&i) && self.d.items[i].kind != Kind::File);
        self.ghosts = match &self.ours {
            Some((m, a)) => self.d.land(m, *a, paint::cell_at(p)),
            None => vec![paint::cell_at(p)],
        };
        self.dirty = true;
    }

    fn read_drop(&mut self) {
        let Some(inc) = &mut self.incoming else {
            return;
        };
        let mut b = [0u8; 65536];
        match inc.pipe.read(&mut b) {
            Ok(n @ 1..) => return inc.buf.extend_from_slice(&b[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted => {
                return;
            }
            _ => {}
        }
        let inc = self.incoming.take().unwrap();
        inc.offer.finish();
        inc.offer.destroy();
        let uris = String::from_utf8_lossy(&inc.buf).into_owned();
        self.d.take(&uris, inc.on, inc.cell, inc.mv);
        self.dirty = true;
    }

    fn key(&mut self, key: u32) {
        if self.rename.is_some() {
            return self.typed(key);
        }
        let n = self.d.items.len();
        match key {
            1 => {
                self.menu = None;
                self.d.sel.iter_mut().for_each(|s| *s = false);
            }
            28 | 96 => self.d.open_selected(),
            111 => self.d.trash_selected(),
            60 => self.act(Act::Rename),
            30 if self.ctrl => self.d.sel.iter_mut().for_each(|s| *s = true),
            103 | 108 | 105 | 106 if n > 0 => {
                let from = self.focus.or_else(|| self.d.selected().next());
                let c = from.map_or((0, 0), |i| self.d.items[i].cell);
                let (dc, dr): (i32, i32) = match key {
                    103 => (0, -1),
                    108 => (0, 1),
                    105 => (-1, 0),
                    _ => (1, 0),
                };
                // The nearest item that way: along the axis first, then across it.
                let next = (0..n)
                    .filter(|&i| Some(i) != from)
                    .filter_map(|i| {
                        let o = self.d.items[i].cell;
                        let (x, y) = (o.0 as i32 - c.0 as i32, o.1 as i32 - c.1 as i32);
                        let along = x * dc + y * dr;
                        let across = (x * dr).abs() + (y * dc).abs();
                        (from.is_none() || along > 0).then_some((along + across * 4, i))
                    })
                    .min();
                if let Some((_, i)) = next {
                    self.focus = Some(i);
                    self.d.only(i);
                }
            }
            _ => return,
        }
        self.dirty = true;
    }

    fn typed(&mut self, key: u32) {
        let Some(st) = &self.keymap else { return };
        let kc = xkb::Keycode::new(key + 8);
        let Some((_, s)) = &mut self.rename else {
            return;
        };
        match st.key_get_one_sym(kc) {
            Keysym::Escape => self.rename = None,
            Keysym::Return | Keysym::KP_Enter => self.commit_rename(),
            Keysym::BackSpace => _ = s.pop(),
            _ => {
                let t = st.key_get_utf8(kc);
                if t.chars().all(|c| !c.is_control() && c != '/') {
                    s.push_str(&t);
                }
            }
        }
        self.dirty = true;
    }
}

impl ink::scale::Scaled for App {
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {
        self.dirty = true;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        s: &wl_surface::WlSurface,
        f: i32,
    ) {
        if s == self.layer.wl_surface() {
            self.sc.whole(f);
            self.dirty = true;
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
        self.shown = true;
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

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: wl_output::WlOutput) {
        if self.lost {
            self.reopen(qh);
        }
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &LayerSurface) {
        self.reopen(qh);
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        cfg: LayerSurfaceConfigure,
        _: u32,
    ) {
        let size = (cfg.new_size.0.max(1), cfg.new_size.1.max(1));
        if size != self.size {
            self.size = size;
            self.regrid();
        }
        // Configured again (a new surface): its first frame must go out.
        self.shown = true;
        self.dirty = true;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.device.is_none() {
            self.device = Some(self.ddm.get_data_device(qh, &seat));
        }
    }
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if self.device.is_none() {
            self.device = Some(self.ddm.get_data_device(qh, &seat));
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat
                .get_pointer_with_theme::<_, ()>(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    surface,
                    ThemeSpec::default(),
                )
                .ok();
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, Keys));
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            p.pointer().release();
        }
        if cap == Capability::Keyboard
            && let Some(k) = self.keyboard.take()
        {
            k.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

/// Keys while the desktop has the keyboard (after a click on it): evdev codes for the
/// fixed keys, the user's layout (xkb) for typing a new name.
struct Keys;

impl Dispatch2<wl_keyboard::WlKeyboard, App> for Keys {
    fn event(
        &self,
        app: &mut App,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match ev {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                ..
            } => {
                // Every client's fd shares one file offset: read from the start.
                let mut file = File::from(fd);
                let mut s = String::new();
                if file
                    .rewind()
                    .and_then(|_| file.read_to_string(&mut s))
                    .is_ok()
                {
                    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                    app.keymap = xkb::Keymap::new_from_string(
                        &ctx,
                        s.trim_end_matches('\0').to_owned(),
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                    .map(|km| xkb::State::new(&km));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                // Control is the third modifier of every xkb keymap.
                app.ctrl = mods_depressed & 4 != 0;
                if let Some(st) = &mut app.keymap {
                    st.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                app.ctrl = false;
                if app.rename.is_some() {
                    app.commit_rename();
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => app.key(key),
            _ => {}
        }
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            if &ev.surface != self.layer.wl_surface() {
                continue;
            }
            self.pos = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } => {
                    self.set_cursor(conn, CursorIcon::Default);
                    self.motion(conn);
                }
                PointerEventKind::Motion { .. } => self.motion(conn),
                PointerEventKind::Leave { .. } => {
                    if self.hover.take().is_some() {
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT,
                    serial,
                    ..
                } => self.press(serial),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.release(),
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => {
                    if self.rename.is_some() {
                        self.commit_rename();
                    }
                    let on = self.d.at(self.pos);
                    if let Some(i) = on
                        && !self.d.sel[i]
                    {
                        self.d.only(i);
                    }
                    self.open_menu(on);
                }
                _ => {}
            }
        }
    }
}

impl DataDeviceHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        dev: &WlDataDevice,
        x: f64,
        y: f64,
        _: &wl_surface::WlSurface,
    ) {
        let Some(offer) = self
            .device
            .as_ref()
            .filter(|d| d.inner() == dev)
            .and_then(|d| d.data().drag_offer())
        else {
            return;
        };
        if offer.with_mime_types(|m| m.iter().any(|m| m == URIS)) {
            offer.accept_mime_type(offer.serial, Some(URIS.into()));
            if self.ours.is_some() {
                offer.set_actions(DndAction::Move, DndAction::Move);
            } else {
                // A move where the source allows one (a file manager), as Windows does
                // on the same drive; a copy otherwise (a browser's download).
                offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Move);
            }
            self.drag_over((x as f32, y as f32));
        } else {
            offer.accept_mime_type(offer.serial, None);
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        (self.target, self.ghosts) = (None, Vec::new());
        self.dirty = true;
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if self.target.is_some() || !self.ghosts.is_empty() {
            self.drag_over((x as f32, y as f32));
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let Some(offer) = self.device.as_ref().and_then(|d| d.data().drag_offer()) else {
            return;
        };
        let (on, cell) = (self.target, paint::cell_at(self.pos));
        if let Some((moved, anchor)) = self.ours.clone() {
            match on.map(|i| self.d.items[i].clone()) {
                Some(t) => {
                    let paths: Vec<PathBuf> = moved
                        .iter()
                        .map(|&i| self.d.dir.join(&self.d.items[i].name))
                        .collect();
                    match t.kind {
                        Kind::Dir => _ = self.d.jobs.bring(&paths, &self.d.dir.join(&t.name), true),
                        _ => items::open(&self.d.dir, &t, &paths),
                    }
                }
                None => {
                    for (&i, c) in moved.iter().zip(self.d.land(&moved, anchor, cell)) {
                        self.d.items[i].cell = c;
                    }
                    self.d.layout.keep(&self.d.items, &self.d.soon);
                }
            }
            offer.finish();
            offer.destroy();
        } else if self.incoming.is_none()
            && let Ok(pipe) = offer.receive(URIS.into())
        {
            self.incoming = Some(Incoming {
                pipe,
                buf: Vec::new(),
                offer,
                on,
                cell,
                mv: self.action == DndAction::Move,
            });
        }
        (self.target, self.ghosts) = (None, Vec::new());
        self.dirty = true;
    }
}

impl DataOfferHandler for App {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        a: DndAction,
    ) {
        self.action = a;
    }
}

impl DataSourceHandler for App {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        mime: String,
        mut fd: WritePipe,
    ) {
        if mime != URIS {
            return;
        }
        let paths: Vec<PathBuf> = self.ours.as_ref().map_or(Vec::new(), |(m, _)| {
            m.iter()
                .filter_map(|&i| self.d.items.get(i))
                .map(|i| self.d.dir.join(&i.name))
                .collect()
        });
        let _ = fd.write_all(items::uri_list(&paths).as_bytes());
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {
        self.end_drag();
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {
        self.end_drag();
    }
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
