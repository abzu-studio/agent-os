//! Text to speech: Kokoro 82M (ONNX, CPU), phonemes from espeak-ng.
//! English or Spanish voice, picked from the reply's words. 24 kHz mono f32.

use crate::hear::Res;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const RATE: u32 = 24_000;

pub struct Voice {
    model: Session,
    vocab: HashMap<char, i64>,
    dir: PathBuf,
}

impl Voice {
    pub fn load(dir: &Path) -> Res<Voice> {
        let d = dir.join("kokoro");
        let tok: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.join("tokenizer.json"))?)?;
        let vocab = tok["model"]["vocab"]
            .as_object()
            .ok_or("bad tokenizer.json")?
            .iter()
            .filter_map(|(k, v)| Some((k.chars().next()?, v.as_i64()?)))
            .collect();
        // fp32: on CPU, ONNX Runtime runs it about 2.4x faster than the int8/fp16 exports.
        let model = crate::hear::session(&d.join("model.fp32.onnx"), crate::hear::cores())?;
        Ok(Voice {
            model,
            vocab,
            dir: d,
        })
    }

    /// One sentence (or a few short ones) to samples.
    pub fn say(&mut self, text: &str, speed: f32, voice: &str) -> Res<Vec<f32>> {
        let es = spanish(text);
        let ipa = Command::new("espeak-ng")
            .args([
                "-q",
                "--ipa",
                "-v",
                if es { "es-419" } else { "en-us" },
                "--",
                text,
            ])
            .output()?
            .stdout;
        // espeak breaks lines at commas: keep the pause.
        let ipa = String::from_utf8_lossy(&ipa)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        let mut ids: Vec<i64> = std::iter::once(0)
            .chain(
                ipa.chars()
                    .filter_map(|c| self.vocab.get(&c).copied())
                    .take(510),
            )
            .chain(std::iter::once(0))
            .collect();
        if ids.len() < 3 {
            return Ok(Vec::new());
        }
        let style = self.style(ids.len() - 2, voice)?;
        let n = ids.len();
        let out = self.model.run(ort::inputs![
            "input_ids" => Tensor::from_array(([1usize, n], std::mem::take(&mut ids)))?,
            "style" => Tensor::from_array(([1usize, 256], style))?,
            "speed" => Tensor::from_array(([1usize], vec![speed]))?,
        ])?;
        Ok(out["waveform"].try_extract_tensor::<f32>()?.1.to_vec())
    }
}

impl Voice {
    /// The voice: a blend of Kokoro voices ("af_kore:0.6 af_nicole:0.25 ..."),
    /// the same in every language. A voice file is 510 style rows of 256
    /// floats, picked by token count.
    fn style(&self, tokens: usize, spec: &str) -> Res<Vec<f32>> {
        let mut style = vec![0f32; 256];
        let mut total = 0.0;
        for part in spec.split_whitespace() {
            let (name, w) = part.split_once(':').unwrap_or((part, "1"));
            let w: f32 = w.parse().unwrap_or(1.0);
            let v = std::fs::read(self.dir.join(format!("{name}.bin")))?;
            let row = tokens.min((v.len() / 1024).checked_sub(1).ok_or("short voice file")?);
            for (s, b) in style
                .iter_mut()
                .zip(v[row * 1024..][..1024].as_chunks::<4>().0.iter())
            {
                *s += w * f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            }
            total += w;
        }
        if total <= 0.0 {
            return Err("empty voice".into());
        }
        Ok(style.into_iter().map(|x| x / total).collect())
    }
}

/// A reply's [tags], wherever the agent put them, and its words without them.
pub fn tags(t: &str) -> (Vec<&str>, String) {
    let (mut tags, mut words, mut rest) = (Vec::new(), String::new(), t);
    while let Some((before, (tag, after))) = rest
        .split_once('[')
        .and_then(|(b, r)| Some((b, r.split_once(']')?)))
    {
        tags.push(tag.trim());
        words.push_str(before);
        rest = after;
    }
    words.push_str(rest);
    (tags, words.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The pace a mood tag asks for. Kokoro has no emotion input; pace and the
/// reply's punctuation carry it.
pub fn mood(tag: &str) -> Option<f32> {
    Some(match tag {
        "calm" => 0.92,
        "warm" => 0.97,
        "upbeat" => 1.08,
        "serious" => 0.95,
        _ => return None,
    })
}

/// Spanish if it has Spanish letters or enough common Spanish words.
fn spanish(t: &str) -> bool {
    let l = t.to_lowercase();
    if l.chars().any(|c| "ñ¿¡áéíóú".contains(c)) {
        return true;
    }
    let w: Vec<&str> = l
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let hits = w
        .iter()
        .filter(|w| {
            [
                "el", "la", "los", "las", "de", "que", "y", "es", "en", "un", "una", "está",
                "listo", "ya",
            ]
            .contains(w)
        })
        .count();
    hits * 4 >= w.len().max(1)
}

/// Split a reply into sentences, so the first is spoken while the rest are made.
pub fn sentences(t: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in t.chars() {
        cur.push(c);
        if matches!(c, '.' | '!' | '?' | '\n') && cur.trim().len() > 1 {
            out.push(std::mem::take(&mut cur).trim().to_string());
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}
