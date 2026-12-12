//! The media graph. One canvas and one encode, shared by every output:
//!
//!   screen, camera, images ─ GL compositor (the scene) ─ H.264 (NVENC / VA-API / x264) ─ tee v ─┬─ record: fragmented MP4
//!   desktop + mic ─ mix ─ AAC ──────────────────────────────────────────────────────── tee a ─┴─ live: FLV/RTMP(S) or TS/SRT
//!
//! Sources are uploaded to OpenGL (the portal's DMA-BUFs without a copy) and
//! placed by the compositor at the canvas size, so scaling and scenes cost the
//! GPU, not the CPU.
//!
//! Outputs come and go while it runs: each is a bin hung off the two tees,
//! started on the next keyframe and closed with its own end-of-stream, so a
//! stream can start or drop without touching the recording.

use crate::cfg::Cfg;
use crate::portal::Screen;
use crate::scene::{Kind, Scenes};
use gst::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub const REC: usize = 0;
pub const LIVE: usize = 1;

pub struct Out {
    pub bin: gst::Bin,
    pub t0: Instant,
    /// The file, or the server without its key.
    pub to: String,
    pub bytes: Arc<AtomicU64>,
    /// Times the live queue was full and shed data (a slow network).
    pub drops: Arc<AtomicU64>,
    pub stopping: bool,
}

pub struct Sess {
    pub pipe: gst::Pipeline,
    pub enc: &'static str,
    pub out: [Option<Out>; 2],
    v: gst::Element,
    a: gst::Element,
    /// The compositor's input per source, and where each is now and is going:
    /// [x, y, w, h, alpha] in pixels.
    pads: Vec<gst::Pad>,
    now: Vec<[f32; 5]>,
    from: Vec<[f32; 5]>,
    to: Vec<[f32; 5]>,
    glide: Option<Instant>,
    canvas: (f32, f32),
    pub scenes: Scenes,
    pub scene: usize,
    _bus: gst::bus::BusWatchGuard,
    /// The agents' state (0 idle, 1 working, 2 asking) and its watch, while this runs.
    pub agent: (u8, Option<gio::FileMonitor>),
    // Last: the portal session closes after the graph has stopped.
    _cast: Option<Screen>,
}

fn has(n: &str) -> bool {
    gst::ElementFactory::find(n).is_some()
}

/// Set a property only where this element has it and takes this value:
/// encoder elements name their knobs differently across versions.
fn set(e: &gst::Element, k: &str, v: &str) {
    if let Some(p) = e.find_property(k)
        && let Ok(val) = gst::glib::Value::deserialize(v, p.value_type())
    {
        e.set_property_from_value(k, &val);
    }
}

fn set_pad(p: &gst::Pad, k: &str, v: &str) {
    if let Some(sp) = p.find_property(k)
        && let Ok(val) = gst::glib::Value::deserialize(v, sp.value_type())
    {
        p.set_property_from_value(k, &val);
    }
}

/// The encoder after the GL canvas: the GPU's own where there is one.
fn video(cfg: &Cfg) -> Result<(&'static str, String), String> {
    let want = |n: &str| cfg.encoder == "auto" || cfg.encoder == n;
    if want("nvenc") && has("nvh264enc") {
        // NVENC reads the GL texture.
        return Ok(("nvenc", "nvh264enc name=venc".into()));
    }
    if want("vaapi") && has("vapostproc") {
        for e in ["vah264enc", "vah264lpenc"] {
            if has(e) {
                return Ok((
                    "vaapi",
                    format!(
                        "gldownload ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12 ! {e} name=venc"
                    ),
                ));
            }
        }
    }
    if want("x264") && has("x264enc") {
        return Ok((
            "x264",
            "gldownload ! videoconvert ! video/x-raw,format=I420 ! x264enc name=venc tune=zerolatency speed-preset=veryfast".into(),
        ));
    }
    Err("no H.264 encoder for this GPU (encoder = auto, nvenc, vaapi or x264)".into())
}

/// One source into the compositor's pad `i`. The screen is the portal's
/// stream, or a test pattern for checks without one.
fn source(i: usize, k: &Kind, cast: bool) -> String {
    let src = match k {
        Kind::Screen if cast => format!("pipewiresrc name=s{i} do-timestamp=true"),
        Kind::Screen => {
            format!(
                "videotestsrc name=s{i} is-live=true pattern=ball ! video/x-raw,width=1280,height=720"
            )
        }
        Kind::Camera(_) => format!("v4l2src name=s{i} ! decodebin"),
        Kind::Image(_) => format!("filesrc name=s{i} ! decodebin ! imagefreeze is-live=true"),
        Kind::Agent => format!(
            "appsrc name=s{i} is-live=true format=time caps=video/x-raw,format=BGRA,width={},height={},framerate=0/1 ! imagefreeze is-live=true allow-replace=true",
            crate::agent::W,
            crate::agent::H
        ),
        Kind::Color(_) => format!(
            "videotestsrc name=s{i} is-live=true pattern=solid-color ! video/x-raw,width=16,height=16"
        ),
    };
    format!(
        "{src} ! glupload ! glcolorconvert ! queue max-size-buffers=2 leaky=downstream ! comp.sink_{i}  "
    )
}

fn audio(cfg: &Cfg) -> Result<String, String> {
    let aac = ["fdkaacenc", "avenc_aac", "voaacenc"]
        .into_iter()
        .find(|e| has(e))
        .ok_or("no AAC encoder (gst-libav)")?;
    let leg = |name: &str| {
        format!(
            "pulsesrc name={name} ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! queue max-size-time=200000000 ! mix. "
        )
    };
    let mut s = String::new();
    if cfg.desktop != "off" {
        s += &leg("desktop");
    }
    if cfg.mic != "off" {
        s += &leg("mic");
    }
    if s.is_empty() {
        s += "audiotestsrc is-live=true wave=silence ! audio/x-raw,rate=48000,channels=2 ! mix. ";
    }
    Ok(format!(
        "{s}audiomixer name=mix ! audioconvert ! {aac} name=aenc ! aacparse ! tee name=a allow-not-linked=true"
    ))
}

impl Sess {
    /// Build and start the graph. `cast` None captures a test pattern.
    pub fn new(
        cast: Option<Screen>,
        cfg: &Cfg,
        on_bus: impl FnMut(&gst::Message) + 'static,
    ) -> Result<Self, String> {
        gst::init().map_err(|e| e.to_string())?;
        let (enc, chain) = video(cfg)?;
        let scenes = crate::scene::load();
        let (w, h) = cfg
            .size
            .or(cast.as_ref().and_then(|c| c.size))
            .unwrap_or((1920, 1080));
        let sources: String = (scenes.sources.iter().enumerate())
            .map(|(i, k)| source(i, k, cast.is_some()))
            .collect();
        let desc = format!(
            "{sources}glvideomixer name=comp background=black ! video/x-raw(memory:GLMemory),format=RGBA,width={w},height={h},framerate={fps}/1,pixel-aspect-ratio=1/1 ! {chain} ! h264parse config-interval=-1 ! video/x-h264,stream-format=byte-stream,alignment=au ! tee name=v allow-not-linked=true  {}",
            audio(cfg)?,
            fps = cfg.fps,
        );
        let pipe = gst::parse::launch(&desc)
            .map_err(|e| e.to_string())?
            .downcast::<gst::Pipeline>()
            .map_err(|_| "not a pipeline")?;
        let el = |n: &str| pipe.by_name(n).ok_or(format!("no {n}"));
        for (i, k) in scenes.sources.iter().enumerate() {
            let src = el(&format!("s{i}"))?;
            match k {
                Kind::Screen => {
                    if let Some(c) = &cast {
                        use std::os::fd::AsRawFd;
                        src.set_property("fd", c.fd.as_raw_fd());
                        src.set_property("path", c.node.to_string());
                    }
                }
                Kind::Camera(d) => set(&src, "device", d),
                Kind::Image(f) => set(&src, "location", f),
                Kind::Color(c) => src.set_property("foreground-color", 0xff00_0000 | c),
                Kind::Agent => {}
            }
        }
        let comp = el("comp")?;
        let pads: Vec<gst::Pad> = (0..scenes.sources.len())
            .map(|i| {
                comp.static_pad(&format!("sink_{i}"))
                    .ok_or(format!("no pad {i}"))
            })
            .collect::<Result<_, _>>()?;
        // Pictures keep their shape; a colour fills its box.
        for (p, k) in pads.iter().zip(&scenes.sources) {
            if !matches!(k, Kind::Color(_)) {
                set_pad(p, "sizing-policy", "keep-aspect-ratio");
            }
        }
        for (n, dev) in [("desktop", &cfg.desktop), ("mic", &cfg.mic)] {
            if let Some(s) = pipe.by_name(n) {
                match dev.as_str() {
                    "default" if n == "desktop" => set(&s, "device", "@DEFAULT_MONITOR@"),
                    "default" => {}
                    d => set(&s, "device", d),
                }
            }
        }
        let venc = el("venc")?;
        let gop = (cfg.fps * 2).to_string();
        for (k, v) in [
            ("bitrate", cfg.bitrate.to_string().as_str()),
            // Constant bitrate, a keyframe every 2 s, no B-frames: what live
            // services want, and every output can start on any keyframe.
            ("rate-control", "cbr"),
            ("rc-mode", "cbr"),
            ("gop-size", &gop),
            ("key-int-max", &gop),
            ("bframes", "0"),
            ("b-frames", "0"),
            ("preset", "p4"),
            ("preset", "low-latency-hq"),
            ("tune", "low-latency"),
        ] {
            set(&venc, k, v);
        }
        set(&el("aenc")?, "bitrate", &(cfg.audio * 1000).to_string());

        let bus = pipe.bus().ok_or("no bus")?;
        let mut on_bus = on_bus;
        let watch = bus
            .add_watch_local(move |_, m| {
                on_bus(m);
                gst::glib::ControlFlow::Continue
            })
            .map_err(|e| e.to_string())?;
        if pipe.set_state(gst::State::Playing).is_err() {
            // Say which part failed (the sound server, the encoder...).
            let why = std::iter::from_fn(|| bus.pop()).find_map(|m| match m.view() {
                gst::MessageView::Error(e) => Some(format!(
                    "{}: {}",
                    m.src().map_or("capture".into(), |s| s.name().to_string()),
                    e.error().message()
                )),
                _ => None,
            });
            let _ = pipe.set_state(gst::State::Null);
            return Err(why.unwrap_or_else(|| format!("could not start the {enc} encoder")));
        }
        let n = pads.len();
        let mut s = Sess {
            v: el("v")?,
            a: el("a")?,
            pipe,
            enc,
            out: [None, None],
            pads,
            now: vec![[0.0; 5]; n],
            from: vec![[0.0; 5]; n],
            to: vec![[0.0; 5]; n],
            glide: None,
            canvas: (w as f32, h as f32),
            scenes,
            scene: 0,
            _bus: watch,
            agent: (0, None),
            _cast: cast,
        };
        s.show(0);
        s.now = s.to.clone();
        s.glide = None;
        s.place();
        Ok(s)
    }

    /// Switch to scene `n`: sources glide to their places, others fade out.
    /// Draw the agent source (if a scene has one) for `state`: one frame, which
    /// the compositor keeps showing until the next.
    pub fn draw_agent(&self, state: u8) {
        let Some(i) = self.scenes.sources.iter().position(|k| *k == Kind::Agent) else {
            return;
        };
        if let Some(src) = self.pipe.by_name(&format!("s{i}")) {
            let mut b = gst::Buffer::from_mut_slice(crate::agent::frame(state));
            // Stamped here, not by appsrc: the first frame goes in before the
            // graph has a clock, and an unstamped frame stops the muxer.
            if let Some(b) = b.get_mut() {
                b.set_pts(
                    self.pipe
                        .current_running_time()
                        .unwrap_or(gst::ClockTime::ZERO),
                );
            }
            let _ = src.emit_by_name::<gst::FlowReturn>("push-buffer", &[&b]);
        }
    }

    /// Glide to scene `n`; true when no glide was running (start the timer).
    pub fn show(&mut self, n: usize) -> bool {
        let Some((_, items)) = self.scenes.scenes.get(n) else {
            return false;
        };
        self.scene = n;
        let (cw, ch) = self.canvas;
        for (i, t) in self.to.iter_mut().enumerate() {
            // Out of the scene: keep the place, fade.
            t[4] = 0.0;
            if let Some((_, r)) = items.iter().find(|x| x.0 == i) {
                *t = [
                    r[0] * cw / 100.0,
                    r[1] * ch / 100.0,
                    r[2] * cw / 100.0,
                    r[3] * ch / 100.0,
                    1.0,
                ];
            }
        }
        for (now, to) in self.now.iter_mut().zip(&self.to) {
            // Coming in from nothing: start where it lands.
            if now[4] == 0.0 {
                *now = [to[0], to[1], to[2], to[3], 0.0];
            }
        }
        // Stacking: the scene's order, the rest underneath.
        for (z, (i, _)) in items.iter().enumerate() {
            self.pads[*i].set_property("zorder", z as u32 + 1);
        }
        self.from = self.now.clone();
        self.glide.replace(Instant::now()).is_none()
    }

    /// One step of the glide (critically damped, ~300 ms); false once settled.
    pub fn step(&mut self) -> bool {
        let Some(t0) = self.glide else { return false };
        let t = t0.elapsed().as_secs_f32() * 14.0;
        let k = 1.0 - (1.0 + t) * (-t).exp();
        for ((now, from), to) in self.now.iter_mut().zip(&self.from).zip(&self.to) {
            for j in 0..5 {
                now[j] = from[j] + (to[j] - from[j]) * k;
            }
        }
        if t > 8.0 {
            self.now = self.to.clone();
            self.glide = None;
        }
        self.place();
        self.glide.is_some()
    }

    fn place(&self) {
        for (p, v) in self.pads.iter().zip(&self.now) {
            p.set_property("xpos", v[0].round() as i32);
            p.set_property("ypos", v[1].round() as i32);
            p.set_property("width", v[2].round() as i32);
            p.set_property("height", v[3].round() as i32);
            p.set_property("alpha", f64::from(v[4]));
        }
    }

    pub fn idle(&self) -> bool {
        self.out.iter().all(Option::is_none)
    }

    /// Start an output: a file at `to` (REC), or a server URL with its key
    /// (LIVE; `shown` is the URL without the key).
    pub fn attach(&mut self, i: usize, to: &str, shown: &str) -> Result<(), String> {
        // (muxer and sink, the muxer's video and audio pads)
        let (tail, vp, ap) = if i == REC {
            (
                "mp4mux name=mux fragment-duration=1000 ! filesink name=sink",
                "video_%u",
                "audio_%u",
            )
        } else if to.starts_with("srt://") {
            (
                "mpegtsmux name=mux alignment=7 ! srtsink name=sink wait-for-connection=false",
                "sink_%d",
                "sink_%d",
            )
        } else if to.starts_with("rtmp://") || to.starts_with("rtmps://") {
            (
                "flvmux name=mux streamable=true ! rtmp2sink name=sink",
                "video",
                "audio",
            )
        } else {
            return Err("server must be rtmp://, rtmps:// or srt://".into());
        };
        // A recording keeps everything; a stream sheds data rather than hold
        // the recording up when the network is slow.
        let q = if i == REC {
            "queue max-size-time=4000000000 max-size-buffers=0 max-size-bytes=0"
        } else {
            "queue leaky=downstream max-size-time=2000000000 max-size-buffers=0 max-size-bytes=0"
        };
        let bin = gst::parse::bin_from_description(
            &format!(
                "{q} name=vq ! h264parse ! mux.{vp}  {q} name=aq ! aacparse ! mux.{ap}  {tail}"
            ),
            false,
        )
        .map_err(|e| e.to_string())?;
        let el = |n: &str| bin.by_name(n).ok_or(format!("no {n}"));
        let sink = el("sink")?;
        set(&sink, "location", to);
        set(&sink, "uri", to);
        if sink.find_property("host").is_some()
            && sink
                .property::<Option<String>>("host")
                .is_none_or(|h| h.is_empty())
        {
            return Err("the server needs a stream key: aoscast key".into());
        }
        bin.set_property("message-forward", true);

        let o = Out {
            t0: Instant::now(),
            to: shown.into(),
            bytes: Arc::default(),
            drops: Arc::default(),
            stopping: false,
            bin: bin.clone(),
        };
        let b = o.bytes.clone();
        sink.static_pad("sink").ok_or("no sink pad")?.add_probe(
            gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST,
            move |_, info| {
                let n = match &info.data {
                    Some(gst::PadProbeData::Buffer(b)) => b.size(),
                    Some(gst::PadProbeData::BufferList(l)) => l.calculate_size(),
                    _ => 0,
                };
                b.fetch_add(n as u64, Relaxed);
                gst::PadProbeReturn::Ok
            },
        );
        // Start on a keyframe; audio waits for it so both start together.
        let go = Arc::new(AtomicBool::new(false));
        for (q, video) in [("vq", true), ("aq", false)] {
            let q = el(q)?;
            if i == LIVE {
                let d = o.drops.clone();
                q.connect("overrun", false, move |_| {
                    d.fetch_add(1, Relaxed);
                    None
                });
            }
            let pad = q.static_pad("sink").ok_or("no queue pad")?;
            let go = go.clone();
            pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if go.load(Relaxed) {
                    return gst::PadProbeReturn::Remove;
                }
                let key = info
                    .buffer()
                    .is_some_and(|b| !b.flags().contains(gst::BufferFlags::DELTA_UNIT));
                if video && key {
                    go.store(true, Relaxed);
                    return gst::PadProbeReturn::Remove;
                }
                // Take the buffer and say it was handled: dropping it here.
                info.data.take();
                gst::PadProbeReturn::Handled
            });
            let g = gst::GhostPad::builder_with_target(&pad)
                .map_err(|e| e.to_string())?
                .name(if video { "v" } else { "a" })
                .build();
            bin.add_pad(&g).map_err(|e| e.to_string())?;
        }
        self.pipe.add(&bin).map_err(|e| e.to_string())?;
        bin.sync_state_with_parent().map_err(|e| e.to_string())?;
        for (tee, n) in [(&self.v, "v"), (&self.a, "a")] {
            let src = tee.request_pad_simple("src_%u").ok_or("tee")?;
            let sinkpad = bin.static_pad(n).ok_or("ghost")?;
            src.link(&sinkpad).map_err(|e| format!("{e:?}"))?;
        }
        // Ask the encoder for a keyframe now rather than at the next 2 s mark.
        if let Some(p) = self.v.static_pad("sink") {
            let s = gst::Structure::builder("GstForceKeyUnit")
                .field("all-headers", true)
                .build();
            p.push_event(gst::event::CustomUpstream::new(s));
        }
        self.out[i] = Some(o);
        Ok(())
    }

    /// Close an output: unhook it from the tees and send it end-of-stream, so
    /// the file is finished properly. `done` follows when it arrives.
    pub fn detach(&mut self, i: usize) {
        let Some(o) = self.out[i].as_mut().filter(|o| !o.stopping) else {
            return;
        };
        o.stopping = true;
        for n in ["v", "a"] {
            let Some(g) = o.bin.static_pad(n) else {
                continue;
            };
            let Some(src) = g.peer() else {
                g.send_event(gst::event::Eos::new());
                continue;
            };
            src.add_probe(gst::PadProbeType::IDLE, move |src, _| {
                if let Some(tee) = src.parent_element() {
                    let _ = src.unlink(&g);
                    tee.release_request_pad(src);
                }
                g.send_event(gst::event::Eos::new());
                gst::PadProbeReturn::Remove
            });
        }
    }

    /// Which output a bus message came from, if any.
    pub fn owner(&self, m: &gst::Message) -> Option<usize> {
        let src = m.src()?;
        (0..2).find(|&i| {
            self.out[i].as_ref().is_some_and(|o| {
                src == o.bin.upcast_ref::<gst::Object>() || src.has_as_ancestor(&o.bin)
            })
        })
    }

    /// The output has finished (or failed): take it out of the graph.
    pub fn done(&mut self, i: usize) -> Option<Out> {
        let o = self.out[i].take()?;
        for n in ["v", "a"] {
            if let Some(src) = o.bin.static_pad(n).and_then(|g| g.peer())
                && let Some(tee) = src.parent_element()
            {
                tee.release_request_pad(&src);
            }
        }
        let _ = o.bin.set_state(gst::State::Null);
        let _ = self.pipe.remove(&o.bin);
        Some(o)
    }
}

impl Drop for Sess {
    fn drop(&mut self) {
        let _ = self.pipe.set_state(gst::State::Null);
    }
}
