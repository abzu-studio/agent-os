//! `scope`: talk to Agent OS. Hold Super+Space and speak, or tap it to
//! start and tap again to stop. Speech becomes text on this machine, Claude
//! Code acts through the Agent OS MCP server (`scope mcp`) and answers
//! aloud, while the whole screen shows what is happening (Scope, `scope.rs`).
//!
//! No service: the key press starts the daemon (`scope down`), which exits
//! a minute after the last exchange, taking the models and Claude with it.

mod beam;
mod brain;
#[allow(dead_code)]
mod conf;
mod glyph;
mod hear;
mod hypr;
mod mcp;
mod say;
mod scope;
mod tag;
mod ui;
mod view;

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
use scope::{Lane, Look};
use smithay_client_toolkit::reexports::client::{Connection, backend::WaylandError};
use ui::{Phase, Ui};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Mic sample rate (what both speech models take).
const MIC: u32 = 16_000;
/// A press shorter than this is a tap: recording goes on until the next tap.
const TAP: Duration = Duration::from_millis(300);
/// The daemon leaves this long after the last exchange.
const LINGER: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    ink::log_panics("scope");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        Some(c @ ("down" | "up" | "cancel")) => send(c),
        Some("daemon") => daemon(),
        Some("mcp") => mcp::serve().map_err(Into::into),
        // Say something in the configured voice, on screen too (the module's voice preview).
        Some("speak") => send(&format!("say {}", args.collect::<Vec<_>>().join(" "))),
        // A typed request, answered as a spoken one.
        Some("ask") => send(&format!("ask {}", args.collect::<Vec<_>>().join(" "))),
        // Checks without the mic or speakers: raw f32 mono files.
        Some("--tts") => (|| -> Res<()> {
            let (f, t) = (
                args.next().ok_or("--tts FILE TEXT")?,
                args.collect::<Vec<_>>().join(" "),
            );
            let pcm = say::Voice::load(&data())
                .map_err(|e| e.to_string())?
                .say(
                    &say::tags(&t).1,
                    say::tags(&t)
                        .0
                        .into_iter()
                        .find_map(say::mood)
                        .unwrap_or(1.0),
                    &conf::Conf::load().voice,
                )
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
            &args.next().unwrap_or_else(|| "scope.pam".into()),
            &args.next().unwrap_or_default(),
        ),
        _ => {
            print!(
                "usage: scope down|up|cancel | ask TEXT | speak TEXT | mcp | --preview FILE.pam [listen|think|peek|map|far|level|media|radar|procs|plan|speak|answer|error|'[cue]']\n\
                    \x20      scope --tts FILE.f32 TEXT (24 kHz) | --stt FILE.f32 (16 kHz)\n\n\
                    Push-to-talk voice control: `down` on key press, `up` on release.\n"
            );
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("scope: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn sock() -> PathBuf {
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    PathBuf::from(rt).join("scope.sock")
}

fn data() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    std::env::var_os("XDG_DATA_HOME")
        .map_or_else(|| PathBuf::from(home).join(".local/share"), PathBuf::from)
        .join("scope")
}

/// Hand a key event to the daemon, starting it if needed, and wait for its word
/// that it took it: a daemon that is just leaving takes nothing, and the event
/// goes to a fresh one. The daemon inherits Hyprland's environment because
/// Hyprland runs this.
fn send(cmd: &str) -> Res<()> {
    let mut started = false;
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(mut s) = UnixStream::connect(sock()) {
            let took = s
                .set_read_timeout(Some(Duration::from_millis(1500)))
                .and_then(|()| s.write_all(format!("{cmd}\n").as_bytes()))
                .and_then(|()| s.shutdown(std::net::Shutdown::Write))
                .and_then(|()| s.read(&mut [0]));
            if matches!(took, Ok(1)) {
                return Ok(());
            }
        } else if cmd == "up" || cmd == "cancel" {
            return Ok(()); // nothing to stop
        } else if !started {
            Command::new(std::env::current_exe()?)
                .arg("daemon")
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()?;
            started = true;
        }
        if Instant::now() > end {
            return Err("the voice daemon did not answer".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Voice's own typeface: Inter Light at its display cut (the distro's sans, as
/// its variable file or whatever fontconfig finds), else the kit's.
fn font() -> Res<ab_glyph::FontVec> {
    use ab_glyph::{FontVec, VariableFont};
    let load = |p: &str, i: u32| FontVec::try_from_vec_and_index(std::fs::read(p).ok()?, i).ok();
    let sans = load("/usr/share/fonts/inter/InterVariable.ttf", 0)
        .map(|mut f| {
            f.set_variation(b"wght", 300.0);
            f.set_variation(b"opsz", 32.0);
            f
        })
        .or_else(|| {
            let o = std::process::Command::new("fc-match")
                .args(["-f", "%{file}\n%{index}", "Inter Display:light"])
                .output()
                .ok()?;
            let p = String::from_utf8(o.stdout).ok()?;
            let (f, i) = p.split_once('\n')?;
            f.contains("Inter")
                .then(|| load(f, i.parse::<u32>().ok()? & 0xffff))?
        });
    Ok(sans.or_else(|| ink::font("")).ok_or("no font found")?)
}

// ---- The worker: model loading and inference off the drawing thread. ----

/// Hear and Say carry the turn they belong to: a result from a turn the user
/// talked over is dropped.
enum Job {
    Warm,
    Hear(Vec<f32>, u32),
    /// What has been said so far, while still recording: the words on screen.
    Partial(Vec<f32>, u32),
    /// A sentence, its pace and the voice.
    Say(String, f32, String, u32),
}

enum Done {
    Heard(Result<String, String>, u32),
    Partial(String, u32),
    Said(Vec<f32>, u32),
    /// A fresh reading of the view on screen, for the tool call it belongs to.
    /// A reading of the view (none: it could not be read), for the lane count it was asked at.
    View(Option<view::Data>, usize),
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
            Job::Partial(pcm, turn) => Done::Partial(
                ear_for(&mut ear)
                    .and_then(|()| ear.as_mut().unwrap().text(&pcm))
                    .unwrap_or_default(),
                turn,
            ),
            Job::Hear(pcm, turn) => Done::Heard(
                ear_for(&mut ear)
                    .and_then(|()| ear.as_mut().unwrap().text(&pcm))
                    .map_err(|e| e.to_string()),
                turn,
            ),
            Job::Say(text, speed, spec, turn) => {
                if voice.is_none() {
                    voice = say::Voice::load(&data())
                        .map_err(|e| eprintln!("scope: voice: {e}"))
                        .ok();
                }
                let pcm = voice.as_mut().map(|v| {
                    v.say(&text, speed, &spec)
                        .map_err(|e| eprintln!("scope: say: {e}"))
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
        // mixer's Chat strip (falling back to the default output without fader).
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
    /// The last one: what voice shows as it leaves.
    face: Phase,
    since: Instant,
    pressed: Instant,
    toggle: bool,
    mic: Option<Mic>,
    pcm: Vec<f32>,
    level: f32,
    wave: VecDeque<f32>,
    caption: String,
    /// Your words with what they point at, and the snapshot they are matched against.
    words: Vec<tag::Word>,
    vocab: Option<tag::Vocab>,
    /// The monitor voice is on and its focused window, as of the key press.
    home: Option<view::Rect>,
    focus: Option<(String, view::Rect)>,
    /// A partial transcript is being made; when the last one was asked for.
    partial: bool,
    partial_at: Instant,
    /// This turn's tool calls (with their ids and start), and the view of the last one.
    lanes: Vec<(String, Instant, Lane)>,
    kind: view::Kind,
    arg: serde_json::Value,
    target: String,
    first: Option<view::Data>,
    data: Option<view::Data>,
    hist: Vec<(String, Vec<f32>)>,
    act_at: Instant,
    probe_at: Instant,
    probing: bool,
    /// How busy the agent is right now (0..1): each piece of its output adds to it.
    energy: f32,
    /// This request's own number: no two get the same thinking figure or sway.
    seed: f32,
    /// A theme tool finished: draw in the new colours.
    retheme: bool,
    /// For readings made on their own threads.
    tx: Sender<Done>,
    wake_w: UnixStream,
    brain: Option<brain::Brain>,
    /// Sentences still being voiced by the worker.
    saying: usize,
    /// This turn; bumped when the user talks over or cancels one.
    turn: u32,
    player: Option<Player>,
    jobs: Sender<Job>,
    conf: conf::Conf,
    last: Instant,
}

impl D {
    fn set(&mut self, p: Option<Phase>) {
        if self.phase != p {
            self.phase = p;
            self.face = p.unwrap_or(self.face);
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
        self.begin();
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
        self.partial_at = Instant::now();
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

    /// A new request: what was going on stops (talking over Claude cuts it
    /// off), the screen is cleared and the desktop read.
    fn begin(&mut self) {
        self.hush();
        self.conf = conf::Conf::load();
        self.caption.clear();
        self.words.clear();
        self.lanes.clear();
        (self.kind, self.first, self.data) = (view::Kind::Plan, None, None);
        self.hist.clear();
        let v = tag::Vocab::load();
        (self.home, self.focus) = (v.home, v.focus.clone());
        self.vocab = Some(v);
    }

    /// A typed request, taken as if it had just been heard.
    fn ask(&mut self, t: &str) {
        self.begin();
        self.done(Done::Heard(Ok(t.into()), self.turn));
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

    /// Put `kind`'s view up now, read with `arg`.
    fn peek(&mut self, kind: view::Kind, arg: serde_json::Value) {
        (self.kind, self.first, self.data) = (kind, None, None);
        self.target = arg["match"].as_str().unwrap_or("output").into();
        self.arg = arg;
        (self.act_at, self.probe_at) = (Instant::now(), Instant::now());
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
            Done::Heard(_, t) | Done::Said(_, t) | Done::Partial(_, t) if t != self.turn => {
                self.partial = false;
            }
            Done::Partial(t, _) => {
                self.partial = false;
                if self.phase == Some(Phase::Listen) && !t.is_empty() {
                    self.words = self.vocab.as_ref().map(|v| v.tag(&t)).unwrap_or_default();
                }
            }
            Done::View(data, n) => {
                self.probing = false;
                if let Some(data) = data.filter(|_| n == self.lanes.len()) {
                    if let view::Data::Procs(p) = &data {
                        let mut hist: Vec<(String, Vec<f32>)> = Vec::new();
                        for (n, v) in p {
                            let mut h = self
                                .hist
                                .iter()
                                .find(|x| &x.0 == n)
                                .map(|x| x.1.clone())
                                .unwrap_or_default();
                            h.push(*v);
                            let k = h.len().saturating_sub(24);
                            hist.push((n.clone(), h.split_off(k)));
                        }
                        self.hist = hist;
                    }
                    if self.first.is_none() {
                        self.first = Some(data.clone());
                    }
                    self.data = Some(data);
                }
            }
            Done::Heard(Ok(t), _) if !t.is_empty() => {
                self.words = self.vocab.as_ref().map(|v| v.tag(&t)).unwrap_or_default();
                self.seed = t.bytes().map(f32::from).sum::<f32>() % 97.0;
                // What you named is on screen before the agent gets to it.
                let named = self.words.iter().find_map(|w| {
                    Some(match w.tag.as_ref()?.0.as_str() {
                        "AUDIO" => view::Kind::Level,
                        "BLUETOOTH" => view::Kind::Radar,
                        "MEDIA" => view::Kind::Media,
                        "SYSTEM" => view::Kind::Procs,
                        _ => return None,
                    })
                });
                if let Some(kind) = named {
                    self.peek(kind, serde_json::json!({ "device": "output" }));
                }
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
        self.set(Some(Phase::Error));
    }

    fn brain_events(&mut self, evs: Vec<brain::Event>) {
        // The user is talking: nothing from Claude interrupts the recording.
        if self.mic.is_some() {
            return;
        }
        for e in evs {
            match e {
                brain::Event::Pulse => self.energy = (self.energy + 0.22).min(1.0),
                brain::Event::Act(id, name, input, l) => {
                    conf::log("act", &l);
                    self.end_lane(None);
                    self.lanes.push((
                        id,
                        Instant::now(),
                        Lane {
                            label: l,
                            secs: 0.0,
                            state: 0,
                        },
                    ));
                    let kind = view::Kind::of(&name);
                    if kind != self.kind || kind == view::Kind::Map {
                        (self.first, self.data) = (None, None);
                    }
                    self.kind = kind;
                    self.target = ["device", "match", "app"]
                        .iter()
                        .find_map(|k| input[*k].as_str())
                        .unwrap_or(if input["device"].is_null() {
                            ""
                        } else {
                            "output"
                        })
                        .to_string();
                    self.arg = input;
                    self.act_at = Instant::now();
                    self.probe_at = Instant::now();
                    self.set(Some(Phase::Act));
                }
                brain::Event::Done(id, ok) => self.end_lane(Some((id, ok))),
                brain::Event::Say(t) => {
                    // Its tags, wherever it put them: the mood, and the picture it chose
                    // for this answer or the window it points at. Nothing is left of the
                    // picture before.
                    let (tags, t) = say::tags(&t);
                    let t = t.as_str();
                    let speed = tags.iter().copied().find_map(say::mood).unwrap_or(1.0);
                    match tags.into_iter().find_map(view::cue) {
                        Some(view::Data::Show { glyph, .. }) if glyph.0 == "window" => {
                            self.peek(view::Kind::Map, serde_json::json!({ "match": glyph.1 }));
                        }
                        Some(d) => {
                            if let view::Data::Show { value, label, .. } = &d {
                                let fig = [&**value, label].map(str::trim).join("  ");
                                if !fig.trim().is_empty() {
                                    conf::log("show", fig.trim());
                                }
                            }
                            (self.kind, self.first, self.data) = (view::Kind::Show, None, Some(d));
                            self.act_at = Instant::now();
                        }
                        None if self.kind == view::Kind::Show => {
                            (self.kind, self.data) = (view::Kind::Plan, None);
                        }
                        None => {}
                    }
                    conf::log("say", t);
                    self.caption = t.to_string();
                    self.end_lane(None);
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

    /// Close the running tool call: `Some((id, ok))` as Claude reports it, `None`
    /// when the turn moves on (it worked, or it would not have).
    fn end_lane(&mut self, r: Option<(String, bool)>) {
        let Some((_, at, ln)) = self
            .lanes
            .iter_mut()
            .rev()
            .find(|x| x.2.state == 0 && r.as_ref().is_none_or(|r| r.0 == x.0))
        else {
            return;
        };
        ln.secs = at.elapsed().as_secs_f32();
        ln.state = if r.is_none_or(|r| r.1) { 1 } else { 2 };
        self.retheme |= ln.label.starts_with("theme");
        // One more reading: the state the tool left behind.
        self.probe_at = Instant::now();
    }

    /// A view that is read live is on screen.
    fn probes(&self) -> bool {
        matches!(self.phase, Some(Phase::Think | Phase::Act | Phase::Speak))
            && !matches!(self.kind, view::Kind::Plan | view::Kind::Show)
    }

    /// Ask for a partial transcript or a fresh reading of the view when one is due.
    fn tick(&mut self) {
        if self.mic.is_some()
            && !self.partial
            && self.partial_at.elapsed() > Duration::from_millis(700)
            && self.pcm.len() > MIC as usize / 2
        {
            // The last 20 seconds at most: the words on screen, not the whole speech.
            let from = self.pcm.len().saturating_sub(MIC as usize * 20);
            let _ = self
                .jobs
                .send(Job::Partial(self.pcm[from..].to_vec(), self.turn));
            (self.partial, self.partial_at) = (true, Instant::now());
        }
        if self.probes() && !self.probing && Instant::now() >= self.probe_at {
            self.probing = true;
            self.probe_at = Instant::now() + self.kind.every();
            let (kind, arg, n, tx) = (
                self.kind,
                self.arg.clone(),
                self.lanes.len(),
                self.tx.clone(),
            );
            let Ok(mut wake) = self.wake_w.try_clone() else {
                return;
            };
            std::thread::spawn(move || {
                let _ = tx.send(Done::View(view::read(kind, &arg), n));
                let _ = wake.write_all(b".");
            });
        }
    }

    /// How much of the caption has been voiced (about fifteen characters a second).
    fn said(&self) -> f32 {
        match &self.player {
            Some(p) if p.talking => {
                let secs = p.start.elapsed().as_secs_f32();
                (secs / (self.caption.len() as f32 * 0.066).max(0.5)).min(1.0)
            }
            _ => 1.0,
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
    // A daemon that leaves on its own has taken its socket with it already.
    serve(&lis).inspect_err(|_| {
        let _ = std::fs::remove_file(sock());
    })
}

fn serve(lis: &UnixListener) -> Res<()> {
    let (jobs, rx) = channel();
    let (tx, done) = channel();
    let (mut wake, wake_w) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    let (tx2, wake_w2) = (tx.clone(), wake_w.try_clone()?);
    let work = std::thread::spawn(move || worker(rx, tx, wake_w));

    let conn = Connection::connect_to_env()?;
    let (mut ui, mut queue) = Ui::new(&conn)?;
    let qh = queue.handle();
    let now = Instant::now();
    let mut d = D {
        phase: None,
        face: Phase::Listen,
        since: now,
        pressed: now,
        toggle: false,
        mic: None,
        pcm: Vec::new(),
        level: 0.0,
        wave: VecDeque::from(vec![0.0; 160]),
        caption: String::new(),
        words: Vec::new(),
        vocab: None,
        home: None,
        focus: None,
        partial: false,
        partial_at: now,
        lanes: Vec::new(),
        kind: view::Kind::Plan,
        arg: serde_json::Value::Null,
        target: String::new(),
        first: None,
        data: None,
        hist: Vec::new(),
        act_at: now,
        probe_at: now,
        probing: false,
        energy: 0.0,
        seed: 0.0,
        retheme: false,
        tx: tx2,
        wake_w: wake_w2,
        brain: None,
        saying: 0,
        turn: 0,
        player: None,
        jobs,
        conf: conf::Conf::load(),
        last: now,
    };
    let opened = Instant::now();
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
        d.tick();
        if std::mem::take(&mut d.retheme) {
            ui.retheme();
        }
        if d.phase.is_some() {
            ui.show(&qh);
        }
        if d.phase != Some(Phase::Listen) && !d.talking() {
            d.level *= 0.9;
        }
        d.energy *= 0.5f32.powf(dt * 4.0);
        if ui.shown() && ui.frame {
            d.wave.pop_front();
            d.wave.push_back(d.level);
            let still = ink::a11y::still();
            let lanes: Vec<Lane> = d
                .lanes
                .iter()
                .map(|x| {
                    let mut l = x.2.clone();
                    if l.state == 0 {
                        l.secs = x.1.elapsed().as_secs_f32();
                    }
                    l
                })
                .collect();
            let said = d.said();
            let look = Look {
                phase: d.face,
                // Reduced motion: the beam holds its first pose.
                t: d.since.elapsed().as_secs_f32(),
                act_t: if still {
                    0.0
                } else {
                    d.act_at.elapsed().as_secs_f32()
                },
                clock: if still {
                    0.0
                } else {
                    opened.elapsed().as_secs_f32()
                },
                wave: d.wave.make_contiguous(),
                words: &d.words,
                // Marks are placed by the monitor's own size: only where voice is on it.
                home: d
                    .home
                    .as_ref()
                    .filter(|m| (m.w as u32, m.h as u32) == ui.size),
                focus: d.focus.as_ref(),
                seed: d.seed,
                energy: d.energy,
                caption: &d.caption,
                said,
                lanes: &lanes,
                kind: d.kind,
                first: d.first.as_ref(),
                data: d.data.as_ref(),
                hist: &d.hist,
                target: &d.target,
                toggle: d.toggle,
            };
            if ui.draw(&qh, &look, d.phase.is_none())? {
                ui.hide();
            }
        }
        queue.flush()?;
        if d.phase.is_none() && !ui.shown() && d.last.elapsed() > LINGER {
            // Leaving: the socket goes first, so the next key press finds none and
            // starts a fresh daemon. Then close the job queue and let the worker
            // finish and drop its models.
            let _ = std::fs::remove_file(sock());
            conf::state("");
            drop(d);
            let _ = work.join();
            return Ok(());
        }

        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let busy = d.mic.is_some() || d.talking();
        let mut wait = ui
            .wait()
            .unwrap_or(Duration::from_millis(if busy { 15 } else { 250 }));
        if d.probes() && !d.probing {
            wait = wait.min(
                d.probe_at
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(5)),
            );
        }
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: wait.as_nanos().min(250_000_000) as _,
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
                        ui.retheme();
                        d.down()
                    }
                    "up" => d.up(),
                    c if c.starts_with("ask ") => {
                        ui.retheme();
                        d.ask(&c[4..]);
                    }
                    c if c.starts_with("say ") => {
                        d.begin();
                        // Open at once: the voice takes a moment to make.
                        if d.phase.is_none() {
                            d.set(Some(Phase::Think));
                        }
                        d.brain_events(vec![brain::Event::Say(c[4..].into())]);
                    }
                    "cancel" => {
                        d.hush();
                        d.set(None);
                    }
                    _ => continue, // a probe (is one running?): nothing to take
                }
                let _ = s.write_all(b"k");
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

/// Draw one moment without Wayland, to check the look: `listen`, `think`, a view
/// (`map`, `level`, `media`, `radar`, `procs`, `plan`), `speak` or `error`.
fn preview(out: &str, what: &str) -> Res<()> {
    use view::{Data, Dev, Kind, Mon, Rect, Win};
    let r = |x, y, w, h| Rect { x, y, w, h };
    // Voice on the right monitor: a browser and a terminal side by side.
    let home = r(2560.0, 0.0, 3440.0, 1440.0);
    let (web, term) = (
        r(2570.0, 50.0, 1700.0, 1380.0),
        r(4280.0, 50.0, 1710.0, 1380.0),
    );
    let said = say::tags(what).1;
    let (phase, kind, data) = match what {
        "listen" => (Phase::Listen, Kind::Plan, None),
        "think" => (Phase::Think, Kind::Plan, None),
        "error" => (Phase::Error, Kind::Plan, None),
        "speak" | "answer" => (Phase::Speak, Kind::Plan, None),
        // An answer as the agent writes it: "[sun|22°|clear tonight] It's clear."
        c if c.starts_with('[') => match say::tags(c).0.into_iter().find_map(view::cue) {
            d @ Some(_) => (Phase::Speak, Kind::Show, d),
            None => (Phase::Speak, Kind::Plan, None),
        },
        // What you named, up while the agent still thinks.
        "peek" => (Phase::Think, Kind::Level, Some(Data::Level(0.4, false))),
        "map" | "far" => (
            Phase::Act,
            Kind::Map,
            Some(Data::Map(
                vec![
                    Mon {
                        name: "DP-1".into(),
                        r: r(0.0, 0.0, 2560.0, 1440.0),
                        ws: 1,
                        on: false,
                    },
                    Mon {
                        name: "DP-2".into(),
                        r: home,
                        ws: 2,
                        on: true,
                    },
                ],
                vec![
                    Win {
                        addr: "a".into(),
                        class: "discord".into(),
                        r: r(10.0, 50.0, 2540.0, 1380.0),
                        ws: 1,
                    },
                    Win {
                        addr: "b".into(),
                        class: "Alacritty".into(),
                        r: term,
                        ws: 2,
                    },
                    Win {
                        addr: "c".into(),
                        class: "brave-browser".into(),
                        r: web,
                        ws: 2,
                    },
                ],
                if what == "far" { "a" } else { "b" }.into(),
            )),
        ),
        "level" => (Phase::Act, Kind::Level, Some(Data::Level(0.4, false))),
        "media" => (
            Phase::Act,
            Kind::Media,
            Some(Data::Media(
                "Glass Harbour".into(),
                "Nora Vale".into(),
                true,
            )),
        ),
        "radar" => (
            Phase::Act,
            Kind::Radar,
            Some(Data::Radar(
                true,
                vec![
                    Dev {
                        name: "Bose QC 45".into(),
                        rssi: Some(-52),
                        paired: true,
                        connected: false,
                    },
                    Dev {
                        name: "Pixel 8".into(),
                        rssi: Some(-71),
                        paired: true,
                        connected: false,
                    },
                    Dev {
                        name: "MX Keys".into(),
                        rssi: None,
                        paired: true,
                        connected: true,
                    },
                ],
            )),
        ),
        "procs" => (
            Phase::Act,
            Kind::Procs,
            Some(Data::Procs(vec![
                ("brave".into(), 0.38),
                ("Hyprland".into(), 0.07),
                ("scope".into(), 0.05),
                ("pipewire".into(), 0.02),
            ])),
        ),
        _ => (Phase::Act, Kind::Plan, None),
    };
    let (w, h) = (3440usize, 1440usize);
    let t: f32 = std::env::var("SCOPE_T")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(1.3);
    let wave: Vec<f32> = (0..160)
        .map(|i| (0.55 + 0.4 * (i as f32 * 0.21).sin()) * (i as f32 * 0.05).sin().abs())
        .collect();
    let words: Vec<tag::Word> = "move alacritty to my left monitor"
        .split(' ')
        .map(|x| {
            let (tag, at) = match x {
                "alacritty" => (
                    Some(("WINDOW".into(), "Alacritty · ~/build".into())),
                    Some(term.local(&home)),
                ),
                "left" => (Some(("DISPLAY".into(), "DP-1".into())), None),
                _ => (None, None),
            };
            tag::Word {
                text: x.into(),
                tag,
                at,
            }
        })
        .collect();
    let lanes = vec![
        Lane {
            label: "windows".into(),
            secs: 0.2,
            state: 1,
        },
        Lane {
            label: "window · move Alacritty".into(),
            secs: 0.4,
            state: if phase == Phase::Act { 0 } else { 1 },
        },
    ];
    let hist: Vec<(String, Vec<f32>)> = match &data {
        Some(Data::Procs(p)) => p
            .iter()
            .map(|(n, v)| {
                (
                    n.clone(),
                    (0..24)
                        .map(|i| v * (0.7 + 0.6 * beam::noise(i as f32 * 0.7)))
                        .collect(),
                )
            })
            .collect(),
        _ => Vec::new(),
    };
    let focus = ("brave-browser  Agent OS".to_string(), web.local(&home));
    let look = Look {
        phase,
        t,
        act_t: t,
        clock: t,
        wave: &wave,
        words: &words,
        home: Some(&home),
        focus: Some(&focus),
        seed: t * 10.0,
        energy: 0.6,
        caption: match phase {
            Phase::Speak if what.starts_with('[') && !said.is_empty() => &said,
            Phase::Speak if what == "answer" || kind == Kind::Show => {
                "It's 22 degrees and clear tonight, with a light wind from the east."
            }
            Phase::Speak => "Done, Alacritty is on your left monitor.",
            Phase::Error => "Claude Code isn't available (is `claude` signed in?)",
            _ => "",
        },
        said: if what == "answer" || kind == Kind::Show {
            0.6
        } else {
            1.0
        },
        lanes: if phase == Phase::Act || what == "speak" {
            &lanes
        } else {
            &[]
        },
        kind,
        first: if kind == Kind::Level {
            Some(&Data::Level(0.62, false))
        } else {
            None
        },
        data: data.as_ref(),
        hist: &hist,
        target: match kind {
            Kind::Radar => "Bose",
            Kind::Level => "output",
            _ => "",
        },
        toggle: false,
    };
    let img = ui::preview(&look, w, h, &font()?, 120);
    // A PAM: RGBA, premultiplied, to lay over a picture of a desktop.
    let mut pam =
        format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n")
            .into_bytes();
    pam.extend(
        img.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]]),
    );
    Ok(std::fs::write(out, pam)?)
}
