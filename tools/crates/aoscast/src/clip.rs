//! `aoscast clips [FILE]`: a highlight clip for each mark of a recording,
//! from 20 s before the mark to 10 s after, copied without re-encoding
//! (cut on the keyframes the recorder puts every 2 s).

use gst::prelude::*;
use std::path::{Path, PathBuf};

const BEFORE: u64 = 20;
const AFTER: u64 = 10;

/// The newest recording in `dir` that has marks.
fn newest(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "marks") && p.with_extension("mp4").exists())
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        .map(|p| p.with_extension("mp4"))
}

/// "HH:MM:SS label" lines.
fn marks(text: &str) -> Vec<(u64, String)> {
    text.lines()
        .filter_map(|l| {
            let (t, label) = l.split_once(' ').unwrap_or((l, "mark"));
            let mut n = t.split(':').map(|v| v.parse::<u64>().ok());
            let (h, m, s) = (n.next()??, n.next()??, n.next()??);
            Some((h * 3600 + m * 60 + s, label.trim().to_string()))
        })
        .collect()
}

/// Copy [start, stop] seconds of `from` into `to`. The recording is
/// fragmented MP4, which seeks poorly, so the demuxer reads from the top and
/// a probe on each stream keeps only the window: video from the first
/// keyframe at or after `start`, audio from that same time, both shifted to
/// begin at zero, and each stream ends as soon as it passes `stop`.
/// One window per mark, [t - BEFORE, t + AFTER]; marks whose windows overlap
/// (an agent that starts, asks and finishes within seconds) share one clip,
/// named after its marks in order.
fn windows(marks: Vec<(u64, String)>) -> Vec<(u64, u64, String)> {
    let mut w: Vec<(u64, u64, String)> = Vec::new();
    for (t, label) in marks {
        match w.last_mut() {
            Some(last) if t.saturating_sub(BEFORE) <= last.1 => {
                last.1 = last.1.max(t + AFTER);
                last.2 = format!("{}, {label}", last.2);
            }
            _ => w.push((t.saturating_sub(BEFORE), t + AFTER, label)),
        }
    }
    w
}

fn cut(from: &Path, to: &Path, start: u64, stop: u64) -> Result<(), String> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let p = gst::parse::launch(
        "filesrc name=src ! qtdemux name=d  mp4mux name=m faststart=true ! filesink name=out  \
         d.video_0 ! queue name=qv ! h264parse ! m.video_0  \
         d.audio_0 ! queue name=qa ! aacparse ! m.audio_0",
    )
    .map_err(|e| e.to_string())?
    .downcast::<gst::Pipeline>()
    .map_err(|_| "not a pipeline")?;
    let by = |n| p.by_name(n).ok_or("pipeline");
    by("src")?.set_property("location", from);
    by("out")?.set_property("location", to);
    let (start, stop) = (start * 1_000_000_000, stop * 1_000_000_000);
    // The first kept keyframe's time; MAX until it comes.
    let t0 = Arc::new(AtomicU64::new(u64::MAX));
    for (q, video) in [("qv", true), ("qa", false)] {
        let pad = by(q)?.static_pad("sink").ok_or("pad")?;
        let t0 = t0.clone();
        let ended = std::sync::atomic::AtomicBool::new(false);
        pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
            // Drop: take the buffer and say it was handled (a plain Drop
            // unrefs it a second time).
            let drop = |info: &mut gst::PadProbeInfo| {
                info.data.take();
                gst::PadProbeReturn::Handled
            };
            let Some(gst::PadProbeData::Buffer(b)) = info.data.as_mut() else {
                return gst::PadProbeReturn::Ok;
            };
            let pts = b.pts().map_or(0, gst::ClockTime::nseconds);
            if ended.load(Relaxed) {
                return drop(info);
            }
            if pts > stop {
                ended.store(true, Relaxed);
                pad.send_event(gst::event::Eos::new());
                return drop(info);
            }
            let mut first = t0.load(Relaxed);
            if video
                && first == u64::MAX
                && pts >= start
                && !b.flags().contains(gst::BufferFlags::DELTA_UNIT)
            {
                t0.store(pts, Relaxed);
                first = pts;
            }
            if first == u64::MAX || pts < first {
                return drop(info);
            }
            let b = b.make_mut();
            b.set_pts(gst::ClockTime::from_nseconds(pts - first));
            if let Some(d) = b.dts() {
                b.set_dts(gst::ClockTime::from_nseconds(
                    d.nseconds().saturating_sub(first),
                ));
            }
            gst::PadProbeReturn::Ok
        });
    }
    let bus = p.bus().ok_or("no bus")?;
    p.set_state(gst::State::Playing)
        .map_err(|e| e.to_string())?;
    let r = bus
        .iter_timed(gst::ClockTime::NONE)
        .find_map(|m| match m.view() {
            gst::MessageView::Eos(_) => Some(Ok(())),
            gst::MessageView::Error(e) => Some(Err(e.error().message().to_string())),
            _ => None,
        })
        .unwrap_or(Ok(()));
    let _ = p.set_state(gst::State::Null);
    r
}

pub fn run(file: Option<&str>) -> Result<(), String> {
    gst::init().map_err(|e| e.to_string())?;
    let f = match file {
        Some(f) => PathBuf::from(f),
        None => newest(&crate::cfg::load().dir).ok_or("no recording with marks")?,
    };
    let text = std::fs::read_to_string(f.with_extension("marks"))
        .map_err(|_| format!("{} has no marks: aoscast mark while recording", f.display()))?;
    let stem = f
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    for (n, (start, stop, label)) in windows(marks(&text)).into_iter().enumerate() {
        let safe: String = label
            .chars()
            .filter(|c| !matches!(c, '/' | '\0'))
            .take(40)
            .collect();
        let to = f.with_file_name(format!("{stem} · {:02} {safe}.mp4", n + 1));
        cut(&f, &to, start, stop)?;
        println!("{}", to.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_marks() {
        assert_eq!(
            super::marks("00:01:05 agent asks\n01:00:00 mark\nbad\n"),
            [(65, "agent asks".into()), (3600, "mark".into())]
        );
        let w = super::windows(super::marks("00:00:01 a\n00:00:03 b\n00:01:00 c\n"));
        assert_eq!(w, [(0, 13, "a, b".into()), (40, 70, "c".into())]);
    }
}
