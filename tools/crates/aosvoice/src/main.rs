//! `aosvoice`: talk to Agent OS. Hold Super+Space and speak, or tap it to
//! start and tap again to stop. Speech becomes text on this machine, Claude
//! Code acts through the Agent OS MCP server (`aosvoice mcp`) and answers
//! aloud, and the screen's edges show what is happening.
//!
//! No service: the key press starts the daemon (`aosvoice down`), which exits
//! a minute after the last exchange, taking the models and Claude with it.

mod brain;
#[allow(dead_code)]
mod conf;
use aosglass::draw;
mod hear;
mod hypr;
mod mcp;
mod say;
mod ui;

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay_client_toolkit::reexports::client::{Connection, backend::WaylandError};
use ui::{Look, Phase, Ui};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Mic sample rate (what both speech models take).
const MIC: u32 = 16_000;
/// A press shorter than this is a tap: recording goes on until the next tap.
const TAP: Duration = Duration::from_millis(300);
/// The daemon leaves this long after the last exchange.
const LINGER: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        Some(c @ ("down" | "up" | "cancel")) => send(c),
        Some("daemon") => daemon(),
        Some("mcp") => mcp::serve().map_err(Into::into),
        // Say something in the configured voice, on screen too (the module's voice preview).
        Some("speak") => send(&format!("say {}", args.collect::<Vec<_>>().join(" "))),
        // Checks without the mic or speakers: raw f32 mono files.
        Some("--tts") => (|| -> Res<()> {
            let (f, t) = (
                args.next().ok_or("--tts FILE TEXT")?,
                args.collect::<Vec<_>>().join(" "),
            );
            let pcm = say::Voice::load(&data())
                .map_err(|e| e.to_string())?
                .say(say::mood(&t).1, say::mood(&t).0, &conf::Conf::load().voice)
                .map_err(|e| e.to_string())?;
            Ok(std::fs::write(
                f,
                pcm.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>(),
            )?)
        })(),
        Some("--stt") => (|| -> Res<()> {
            let raw = std::fs::read(args.next().ok_or("--stt FILE")?)?;
            let pcm: Vec<f32> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            let t = Instant::now();
            let mut ear = hear::Parakeet::load(&data()).map_err(|e| e.to_string())?;
            let l = t.elapsed();
            let text = ear.text(&pcm).map_err(|e| e.to_string())?;
            println!("{text}\n(load {l:?}, transcribe {:?})", t.elapsed() - l);
            Ok(())
        })(),
        Some("--preview") => preview(
            &args.next().unwrap_or_else(|| "aosvoice.ppm".into()),
            &args.next().unwrap_or_default(),
        ),
        _ => {
            print!(
                "usage: aosvoice down|up|cancel | speak TEXT | mcp | --preview FILE.ppm [listen|hear|think|act|speak]\n\
                    \x20      aosvoice --tts FILE.f32 TEXT (24 kHz) | --stt FILE.f32 (16 kHz)\n\n\
                    Push-to-talk voice control: `down` on key press, `up` on release.\n"
            );
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("aosvoice: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn sock() -> PathBuf {
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    PathBuf::from(rt).join("aosvoice.sock")
}

fn data() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    std::env::var_os("XDG_DATA_HOME")
        .map_or_else(|| PathBuf::from(home).join(".local/share"), PathBuf::from)
        .join("aosvoice")
}

/// Hand a key event to the daemon, starting it if needed. It inherits
/// Hyprland's environment because Hyprland runs this.
fn send(cmd: &str) -> Res<()> {
    let mut started = false;
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        match UnixStream::connect(sock()) {
            Ok(mut s) => return Ok(s.write_all(format!("{cmd}\n").as_bytes())?),
            Err(_) if cmd == "up" || cmd == "cancel" => return Ok(()), // nothing to stop
            Err(e) if Instant::now() > end => return Err(e.into()),
            Err(_) => {
                if !started {
                    Command::new(std::env::current_exe()?)
                        .arg("daemon")
                        .process_group(0)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .spawn()?;
                    started = true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Accent colours from the theme: (deep, accent, red).
fn theme() -> (draw::Rgba, draw::Rgba, draw::Rgba) {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let f = std::fs::read_to_string(
        std::path::Path::new(&home).join(".config/agent-os/theme/colors.toml"),
    )
    .unwrap_or_default();
    let get = |k: &str| {
        f.lines().find_map(|l| {
            let (a, b) = l.split_once('=')?;
            (a.trim() == k).then(|| {
                u32::from_str_radix(b.trim().trim_matches('"').trim_start_matches('#'), 16).ok()
            })?
        })
    };
    let accent = get("accent").unwrap_or(0x7d87f5);
    let c = |v| draw::Rgba::hex(v, 1.0);
    (
        c(get("accent_deep").unwrap_or_else(|| aosglass::deep(accent))),
        c(accent),
        c(get("red").unwrap_or(0xff5f7a)),
    )
}

fn font() -> Res<ab_glyph::FontVec> {
    let fc = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", "sans-serif:medium"])
        .output()?;
    let fc = String::from_utf8_lossy(&fc.stdout);
    let (f, i) = fc.split_once('\n').unwrap_or_default();
    Ok(ab_glyph::FontVec::try_from_vec_and_index(
        std::fs::read(f)?,
        i.parse().unwrap_or(0),
    )?)
}

// ---- The worker: model loading and inference off the drawing thread. ----

/// Hear and Say carry the turn they belong to: a result from a turn the user
/// talked over is dropped.
enum Job {
    Warm,
    Hear(Vec<f32>, u32),
    /// A sentence, its pace and the voice.
    Say(String, f32, String, u32),
}

enum Done {
    Heard(Result<String, String>, u32),
    Said(Vec<f32>, u32),
}

fn worker(jobs: Receiver<Job>, done: Sender<Done>, mut wake: UnixStream) {
    let dir = data();
    let mut ear: Option<hear::Parakeet> = None;
    let mut voice: Option<say::Voice> = None;
    let ear_for = |ear: &mut Option<hear::Parakeet>| -> hear::Res<()> {
        if ear.is_none() {
            *ear = Some(hear::Parakeet::load(&dir)?);
        }
        Ok(())
    };
    for job in jobs {
        let out = match job {
            Job::Warm => {
                let _ = ear_for(&mut ear);
                continue;
            }
            Job::Hear(pcm, turn) => Done::Heard(
                ear_for(&mut ear)
                    .and_then(|()| ear.as_mut().unwrap().text(&pcm))
                    .map_err(|e| e.to_string()),
                turn,
            ),
            Job::Say(text, speed, spec, turn) => {
                if voice.is_none() {
                    voice = say::Voice::load(&data())
                        .map_err(|e| eprintln!("aosvoice: voice: {e}"))
                        .ok();
                }
                let pcm = voice.as_mut().map(|v| {
                    v.say(&text, speed, &spec)
                        .map_err(|e| eprintln!("aosvoice: say: {e}"))
                });
                Done::Said(pcm.and_then(Result::ok).unwrap_or_default(), turn)
            }
        };
        if done.send(out).is_err() || wake.write_all(b".").is_err() {
            return;
        }
    }
}

// ---- The daemon. ----

struct Mic {
    child: Child,
    out: ChildStdout,
    rest: Vec<u8>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_pw(cmd: &str, rate: u32) -> std::io::Result<Child> {
    let mut c = Command::new(cmd);
    c.args([
        "--raw",
        "--rate",
        &rate.to_string(),
        "--channels",
        "1",
        "--format",
        "f32",
    ]);
    if cmd == "pw-play" {
        // Its own named stream, so the mixer lists it and can move it to any
        // strip; WirePlumber remembers that choice. Until there is one, the
        // mixer's Chat strip (falling back to the default output without aosmix).
        c.args([
            "-P",
            "{ application.name = \"Agent OS voice\" node.description = \"Agent OS voice\" }",
        ]);
        let home = std::env::var_os("HOME").unwrap_or_default();
        let saved = std::fs::read_to_string(
            std::path::Path::new(&home).join(".local/state/wireplumber/restore-stream"),
        )
        .is_ok_and(|s| s.contains("Agent OS voice"));
        if !saved {
            c.args(["--target", "aos.chat"]);
        }
    }
    c.arg("-")
        .stdin(if cmd == "pw-play" {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(if cmd == "pw-record" {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null())
        .spawn()
}

/// One pw-play for the whole session: the stream stays in the mixer between
/// replies (silent), so it can be rerouted any time.
struct Player {
    child: Child,
    /// A reply is playing.
    talking: bool,
    stdin: Option<ChildStdin>,
    /// Everything queued for this reply, and how much has gone to pw-play.
    pcm: Vec<f32>,
    sent: usize,
    start: Instant,
}

struct D {
    phase: Option<Phase>,
    since: Instant,
    pressed: Instant,
    toggle: bool,
    mic: Option<Mic>,
    pcm: Vec<f32>,
    level: f32,
    wave: VecDeque<f32>,
    chip: String,
    caption: String,
    brain: Option<brain::Brain>,
    /// Sentences still being voiced by the worker.
    saying: usize,
    /// This turn; bumped when the user talks over or cancels one.
    turn: u32,
    player: Option<Player>,
    jobs: Sender<Job>,
    conf: conf::Conf,
    vis: aosglass::Spring,
    last: Instant,
}

impl D {
    fn set(&mut self, p: Option<Phase>) {
        if self.phase != p {
            self.phase = p;
            self.since = Instant::now();
            let name = p.map_or("idle", |p| match p {
                Phase::Listen => "listening",
                Phase::Hear => "transcribing",
                Phase::Think => "thinking",
                Phase::Act => "acting",
                Phase::Speak => "speaking",
                Phase::Error => "error",
            });
            conf::state(name);
        }
        self.last = Instant::now();
    }

    fn down(&mut self) {
        if self.phase == Some(Phase::Listen) {
            if self.toggle {
                self.stop_listen(); // the second tap
            }
            return;
        }
        // Talking over Claude cuts it off.
        self.hush();
        self.conf = conf::Conf::load();
        let _ = self.jobs.send(Job::Warm);
        self.pcm.clear();
        self.toggle = false;
        self.pressed = Instant::now();
        self.mic = spawn_pw("pw-record", MIC).ok().and_then(|mut c| {
            let out = c.stdout.take()?;
            rustix::io::ioctl_fionbio(&out, true).ok()?;
            Some(Mic {
                child: c,
                out,
                rest: Vec::new(),
            })
        });
        (self.chip, self.caption) = (String::new(), String::new());
        self.set(Some(if self.mic.is_some() {
            Phase::Listen
        } else {
            Phase::Error
        }));
        if self.mic.is_none() {
            self.caption = "No microphone (pw-record failed)".into();
        }
        if self.brain.is_none() {
            self.brain = brain::Brain::start(&self.conf.model).ok();
        }
    }

    fn up(&mut self) {
        if self.phase == Some(Phase::Listen) && !self.toggle {
            if self.pressed.elapsed() < TAP {
                self.toggle = true;
            } else {
                self.stop_listen();
            }
        }
    }

    fn stop_listen(&mut self) {
        if let Some(mut m) = self.mic.take() {
            self.read_mic(&mut m);
        }
        let pcm = std::mem::take(&mut self.pcm);
        let loud = pcm
            .chunks(MIC as usize / 20)
            .any(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt() > 0.01);
        if pcm.len() < MIC as usize * 3 / 10 || !loud {
            self.set(None);
            return;
        }
        let _ = self.jobs.send(Job::Hear(pcm, self.turn));
        self.set(Some(Phase::Hear));
    }

    fn read_mic(&mut self, m: &mut Mic) {
        let mut buf = [0u8; 16384];
        while let Ok(n @ 1..) = m.out.read(&mut buf) {
            m.rest.extend_from_slice(&buf[..n]);
        }
        let whole = m.rest.len() / 4 * 4;
        let new: Vec<f32> = m
            .rest
            .drain(..whole)
            .collect::<Vec<_>>()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        if !new.is_empty() {
            let rms = (new.iter().map(|x| x * x).sum::<f32>() / new.len() as f32).sqrt();
            let target = (rms * 9.0).sqrt().min(1.0);
            self.level += (target - self.level) * if target > self.level { 0.6 } else { 0.15 };
            self.pcm.extend(new);
        }
    }

    fn done(&mut self, d: Done) {
        match d {
            Done::Heard(_, t) | Done::Said(_, t) if t != self.turn => {}
            Done::Heard(Ok(t), _) if !t.is_empty() => {
                self.caption = t.clone();
                self.set(Some(Phase::Think));
                conf::log("you", &t);
                if self.brain.is_none() {
                    self.brain = brain::Brain::start(&self.conf.model).ok();
                }
                match self.brain.as_mut().map(|b| b.ask(&t)) {
                    Some(Ok(())) => {}
                    _ => self.fail("Claude Code isn't available (is `claude` signed in?)"),
                }
            }
            Done::Heard(Ok(_), _) => self.fail("Didn't catch that"),
            Done::Heard(Err(e), _) => self.fail(&format!("Speech recognition failed: {e}")),
            Done::Said(pcm, _) => {
                self.saying = self.saying.saturating_sub(1);
                if pcm.is_empty() {
                    // Nothing to say aloud: leave the caption up as an error, never hang.
                    if self.saying == 0 && !self.talking() {
                        self.fail(&format!("(no voice) {}", self.caption));
                    }
                    return;
                }
                if self.player.is_none() {
                    let Ok(mut c) = spawn_pw("pw-play", say::RATE) else {
                        return;
                    };
                    let stdin = c.stdin.take();
                    if let Some(s) = &stdin {
                        let _ = rustix::io::ioctl_fionbio(s, true);
                    }
                    self.player = Some(Player {
                        child: c,
                        talking: false,
                        stdin,
                        pcm: Vec::new(),
                        sent: 0,
                        start: Instant::now(),
                    });
                }
                let Some(p) = &mut self.player else { return };
                let first = !p.talking;
                if first {
                    (p.talking, p.sent, p.start) = (true, 0, Instant::now());
                    p.pcm.clear();
                }
                p.pcm.extend(pcm);
                if first {
                    self.set(Some(Phase::Speak));
                }
            }
        }
    }

    fn fail(&mut self, msg: &str) {
        conf::log("err", msg);
        self.caption = msg.into();
        self.chip.clear();
        self.set(Some(Phase::Error));
    }

    fn brain_events(&mut self, evs: Vec<brain::Event>) {
        // The user is talking: nothing from Claude interrupts the recording.
        if self.mic.is_some() {
            return;
        }
        for e in evs {
            match e {
                brain::Event::Act(l) => {
                    conf::log("act", &l);
                    self.chip = l;
                    self.set(Some(Phase::Act));
                    self.since = Instant::now(); // a new flash per action
                }
                brain::Event::Say(t) => {
                    let (speed, t) = say::mood(&t);
                    conf::log("say", t);
                    self.caption = t.to_string();
                    self.chip.clear();
                    if !self.conf.speak {
                        // Caption only: held long enough to read.
                        self.set(Some(Phase::Speak));
                        continue;
                    }
                    for s in say::sentences(t) {
                        self.saying += 1;
                        let _ =
                            self.jobs
                                .send(Job::Say(s, speed, self.conf.voice.clone(), self.turn));
                    }
                    if self.saying == 0 {
                        self.set(None);
                    }
                }
                brain::Event::Fail(m) => self.fail(&m),
            }
        }
    }

    /// Feed pw-play, follow the voice's envelope, end the reply when it's over.
    fn play(&mut self) {
        let Some(p) = self.player.as_mut().filter(|p| p.talking) else {
            return;
        };
        if let Some(s) = &mut p.stdin {
            let bytes: Vec<u8> = p.pcm[p.sent..]
                .iter()
                .take(8192)
                .flat_map(|x| x.to_le_bytes())
                .collect();
            if let Ok(n) = s.write(&bytes) {
                p.sent += n / 4;
            }
        }
        let pos = (p.start.elapsed().as_secs_f32() * say::RATE as f32) as usize;
        let win = &p.pcm[pos.min(p.pcm.len())..(pos + 960).min(p.pcm.len())];
        let rms = if win.is_empty() {
            0.0
        } else {
            (win.iter().map(|x| x * x).sum::<f32>() / win.len() as f32).sqrt()
        };
        let target = (rms * 5.0).sqrt().min(1.0);
        self.level += (target - self.level) * 0.5;
        if pos > p.pcm.len() + say::RATE as usize / 4 && self.saying == 0 {
            p.talking = false;
            self.set(None);
        }
    }
}

impl D {
    /// Stop this turn: its pending transcript and speech are dropped, and a Claude
    /// still working on it is stopped (the next one resumes the session).
    fn hush(&mut self) {
        if matches!(self.phase, Some(Phase::Think | Phase::Act)) {
            self.brain = None;
        }
        self.mic = None;
        self.player = None;
        self.saying = 0;
        self.turn = self.turn.wrapping_add(1);
    }

    fn talking(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.talking)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn listener() -> Res<UnixListener> {
    match UnixListener::bind(sock()) {
        Ok(l) => Ok(l),
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            if UnixStream::connect(sock()).is_ok() {
                return Err("already running".into());
            }
            std::fs::remove_file(sock())?;
            Ok(UnixListener::bind(sock())?)
        }
        Err(e) => Err(e.into()),
    }
}

fn daemon() -> Res<()> {
    // Give big inference buffers back to the system when freed instead of glibc
    // keeping them: peak RSS 1.5 GB to 1.2 GB, 1.0 GB between exchanges.
    #[allow(unsafe_code)]
    {
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        // SAFETY: plain glibc call with constant arguments, before any threads.
        unsafe {
            mallopt(-3, 256 << 10); // M_MMAP_THRESHOLD
            mallopt(-1, 256 << 10); // M_TRIM_THRESHOLD
        }
    }
    let lis = listener()?;
    lis.set_nonblocking(true)?;
    let r = serve(&lis);
    let _ = std::fs::remove_file(sock());
    r
}

fn serve(lis: &UnixListener) -> Res<()> {
    let (jobs, rx) = channel();
    let (tx, done) = channel();
    let (mut wake, wake_w) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    let work = std::thread::spawn(move || worker(rx, tx, wake_w));

    let conn = Connection::connect_to_env()?;
    let (mut ui, mut queue) = Ui::new(&conn)?;
    let qh = queue.handle();
    let now = Instant::now();
    let mut d = D {
        phase: None,
        since: now,
        pressed: now,
        toggle: false,
        mic: None,
        pcm: Vec::new(),
        level: 0.0,
        wave: VecDeque::from(vec![0.0; 48]),
        chip: String::new(),
        caption: String::new(),
        brain: None,
        saying: 0,
        turn: 0,
        player: None,
        jobs,
        conf: conf::Conf::load(),
        vis: aosglass::Spring::default(),
        last: now,
    };
    let mut tick = Instant::now();
    loop {
        queue.dispatch_pending(&mut ui)?;
        // Animation: the fade, the wave history, then a frame if one is due.
        let dt = tick.elapsed().as_secs_f32().min(0.1);
        tick = Instant::now();
        let read = Duration::from_millis(2500 + 60 * d.caption.len() as u64);
        if (d.phase == Some(Phase::Error) && d.since.elapsed() > Duration::from_secs(3))
            || (d.phase == Some(Phase::Speak)
                && !d.talking()
                && d.saying == 0
                && d.since.elapsed() > read)
        {
            d.set(None);
        }
        // Watchdog: a stage that never finishes ends the turn, so the overlay
        // never stays up (and animating) for good.
        let limit = match d.phase {
            Some(Phase::Listen) => 120,
            Some(Phase::Hear) => 30,
            Some(Phase::Think | Phase::Act) => 180,
            Some(Phase::Speak) if !d.talking() && d.saying > 0 => 60,
            _ => u64::MAX,
        };
        if d.since.elapsed() > Duration::from_secs(limit) {
            if d.phase == Some(Phase::Listen) {
                d.stop_listen();
            } else {
                d.hush();
                d.fail("That took too long");
            }
        }
        let moving = d
            .vis
            .step(if d.phase.is_some() { 1.0 } else { 0.0 }, 9.0, 1.0, dt);
        if d.phase.is_some() {
            ui.show(&qh);
        } else if !moving && ui.shown() {
            ui.hide();
        }
        if d.phase != Some(Phase::Listen) && !d.talking() {
            d.level *= 0.9;
        }
        if ui.shown() && ui.frame {
            d.wave.pop_front();
            d.wave.push_back(d.level);
            let look = Look {
                phase: d.phase.unwrap_or(Phase::Hear),
                t: d.since.elapsed().as_secs_f32(),
                level: d.level,
                wave: d.wave.make_contiguous(),
                chip: if d.phase == Some(Phase::Act) || d.phase == Some(Phase::Think) {
                    &d.chip
                } else {
                    ""
                },
                caption: &d.caption,
                vis: d.vis.x.clamp(0.0, 1.0),
            };
            ui.draw(&qh, &look)?;
        }
        queue.flush()?;
        if d.phase.is_none() && !ui.shown() && d.last.elapsed() > LINGER {
            // Close the job queue and let the worker finish and drop its models.
            drop(d);
            let _ = work.join();
            conf::state("");
            return Ok(());
        }

        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let busy = d.mic.is_some() || d.talking();
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: if busy { 15_000_000 } else { 250_000_000 },
        };
        let (wl, li, wk, br) = {
            let wfd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&wfd, PollFlags::IN),
                PollFd::new(lis, PollFlags::IN),
                PollFd::new(&wake, PollFlags::IN),
            ];
            let mfd = d.mic.as_ref().map(|m| m.out.as_fd());
            let bfd = d.brain.as_ref().map(|b| b.fd());
            if let Some(f) = &mfd {
                fds.push(PollFd::new(f, PollFlags::IN));
            }
            if let Some(f) = &bfd {
                fds.push(PollFd::new(f, PollFlags::IN));
            }
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (
                r(0),
                r(1),
                r(2),
                bfd.is_some() && r(if mfd.is_some() { 4 } else { 3 }),
            )
        };
        if wl {
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                r => drop(r?),
            }
        } else {
            drop(guard);
        }
        if li {
            while let Ok((mut s, _)) = lis.accept() {
                let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
                let mut cmd = String::new();
                let _ = s.read_to_string(&mut cmd);
                match cmd.trim() {
                    // Colours as of this press: the theme may have switched while it lingered.
                    "down" => {
                        ui.accent = theme();
                        d.down()
                    }
                    "up" => d.up(),
                    c if c.starts_with("say ") => {
                        d.conf = conf::Conf::load();
                        d.brain_events(vec![brain::Event::Say(c[4..].into())]);
                    }
                    _ => {
                        // cancel: stop everything
                        d.hush();
                        d.set(None);
                    }
                }
            }
        }
        if wk {
            let _ = wake.read(&mut [0u8; 64]);
            while let Ok(x) = done.try_recv() {
                d.done(x);
            }
        }
        // Read the mic every pass: its fd is polled only to wake us.
        if let Some(mut m) = d.mic.take() {
            d.read_mic(&mut m);
            d.mic = Some(m);
        }
        if br {
            let mut evs = Vec::new();
            match d.brain.as_mut().and_then(|b| b.read()) {
                Some(e) => evs.extend(e),
                None => {
                    d.brain = None;
                    if matches!(d.phase, Some(Phase::Think | Phase::Act)) {
                        d.fail("Claude Code stopped");
                    }
                }
            }
            while let Some(b) = d.brain.as_mut().filter(|b| b.pending()) {
                match b.read() {
                    Some(e) => evs.extend(e),
                    None => break,
                }
            }
            d.brain_events(evs);
        }
        d.play();
    }
}

/// Render one phase over a dark screen without Wayland, to check the look.
fn preview(out: &str, phase: &str) -> Res<()> {
    let phase = match phase {
        "listen" => Phase::Listen,
        "hear" => Phase::Hear,
        "think" => Phase::Think,
        "act" => Phase::Act,
        "error" => Phase::Error,
        _ => Phase::Speak,
    };
    let (w, h) = (2560usize, 1440usize);
    let wave: Vec<f32> = (0..48)
        .map(|i| 0.55 + 0.4 * (i as f32 * 0.7).sin().abs())
        .collect();
    let look = Look {
        phase,
        // AOSVOICE_T: the animation clock, in seconds, for frame sequences.
        t: std::env::var("AOSVOICE_T")
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or(0.9),
        level: 0.7,
        wave: &wave,
        chip: if phase == Phase::Act {
            "volume · output 40"
        } else {
            ""
        },
        caption: match phase {
            Phase::Speak => "Volume's at forty percent and Brave is on workspace three.",
            Phase::Think | Phase::Act => "turn the volume down to forty and move brave to three",
            _ => "",
        },
        vis: 1.0,
    };
    let img = ui::preview(&look, w, h, theme(), &font()?);
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    ppm.extend(
        img.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]]),
    );
    Ok(std::fs::write(out, ppm)?)
}
