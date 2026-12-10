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
        let tok: serde_json::Value = serde_json::from_slice(&std::fs::read(d.join("tokenizer.json"))?)?;
        let vocab = tok["model"]["vocab"].as_object().ok_or("bad tokenizer.json")?.iter()
            .filter_map(|(k, v)| Some((k.chars().next()?, v.as_i64()?)))
            .collect();
        let model = crate::hear::session(&d.join("model.onnx"), 4)?;
        Ok(Voice { model, vocab, dir: d })
    }

    /// One sentence (or a few short ones) to samples.
    pub fn say(&mut self, text: &str) -> Res<Vec<f32>> {
        let es = spanish(text);
        let ipa = Command::new("espeak-ng")
            .args(["-q", "--ipa", "-v", if es { "es" } else { "en-us" }, text])
            .output()?
            .stdout;
        let ipa = String::from_utf8_lossy(&ipa).split_whitespace().collect::<Vec<_>>().join(" ");
        let mut ids: Vec<i64> = std::iter::once(0)
            .chain(ipa.chars().filter_map(|c| self.vocab.get(&c).copied()).take(510))
            .chain(std::iter::once(0))
            .collect();
        if ids.len() < 3 {
            return Ok(Vec::new());
        }
        // A voice file is 510 style rows of 256; the row is picked by token count.
        let v = std::fs::read(self.dir.join(if es { "ef_dora.bin" } else { "af_heart.bin" }))?;
        let row = (ids.len() - 2).min(v.len() / 1024 - 1);
        let style: Vec<f32> = v[row * 1024..][..1024].chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let n = ids.len();
        let out = self.model.run(ort::inputs![
            "input_ids" => Tensor::from_array(([1usize, n], std::mem::take(&mut ids)))?,
            "style" => Tensor::from_array(([1usize, 256], style))?,
            "speed" => Tensor::from_array(([1usize], vec![1.05f32]))?,
        ])?;
        Ok(out["waveform"].try_extract_tensor::<f32>()?.1.to_vec())
    }
}

/// Spanish if it has Spanish letters or enough common Spanish words.
fn spanish(t: &str) -> bool {
    let l = t.to_lowercase();
    if l.chars().any(|c| "ñ¿¡áéíóú".contains(c)) {
        return true;
    }
    let w: Vec<&str> = l.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let hits = w.iter().filter(|w| ["el", "la", "los", "las", "de", "que", "y", "es", "en", "un", "una", "está", "listo", "ya"].contains(w)).count();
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
