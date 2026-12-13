//! Speech to text, 16 kHz mono f32: NVIDIA Parakeet TDT 0.6B v3 on the CPU
//! (ONNX Runtime, int8). One model for every language it knows (English and
//! Spanish among 25), fast enough on the CPU that the GPU stays free.

use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// NVIDIA Parakeet TDT 0.6B v3 (istupakov's ONNX export): log-mel features
/// (nemo128.onnx), the encoder, then greedy token-and-duration decoding.
pub struct Parakeet {
    mel: Session,
    enc: Session,
    dec: Session,
    vocab: Vec<String>,
    blank: usize,
}

/// An ONNX Runtime session on the system's libonnxruntime (one environment per process).
pub fn session(f: &Path, threads: usize) -> Res<Session> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    let env = match ENV.get() {
        Some(e) => e,
        None => {
            let e = ort::init().build().map_err(|e| e.to_string())?;
            ENV.get_or_init(|| e)
        }
    };
    // Lean on memory: no CPU arena or memory pattern, so buffers are freed after
    // each run instead of held at their peak for the daemon's life.
    let e = |e: ort::Error<_>| e.to_string();
    let b = Session::builder(env)?
        .with_intra_threads(threads)
        .map_err(e)?;
    let b = b
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(e)?;
    let b = b.with_memory_pattern(false).map_err(e)?;
    // No prepacked weight copies: 0.23 GB less, transcription ~15% slower (0.18 s).
    let b = b
        .with_config_entry("session.disable_prepacking", "1")
        .map_err(e)?;
    Ok({ b }.commit_from_file(f)?)
}

pub fn cores() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
}

impl Parakeet {
    pub fn load(dir: &Path) -> Res<Parakeet> {
        let d = &dir.join("parakeet");
        let mut vocab = Vec::new();
        for l in std::fs::read_to_string(d.join("vocab.txt"))?.lines() {
            let (tok, id) = l.rsplit_once(' ').ok_or("bad vocab.txt")?;
            let id: usize = id.parse()?;
            vocab.resize(vocab.len().max(id + 1), String::new());
            vocab[id] = tok.replace('\u{2581}', " ");
        }
        let blank = vocab
            .iter()
            .position(|t| t == "<blk>")
            .or(vocab.len().checked_sub(1))
            .ok_or("empty vocab.txt")?;
        Ok(Parakeet {
            mel: session(&d.join("nemo128.onnx"), 2)?,
            enc: session(&d.join("encoder-model.int8.onnx"), cores())?,
            dec: session(&d.join("decoder_joint-model.int8.onnx"), 1)?,
            vocab,
            blank,
        })
    }

    pub fn text(&mut self, pcm: &[f32]) -> Res<String> {
        let n = pcm.len();
        let out = self.mel.run(ort::inputs![
            "waveforms" => Tensor::from_array(([1usize, n], pcm.to_vec()))?,
            "waveforms_lens" => Tensor::from_array(([1usize], vec![n as i64]))?,
        ])?;
        let (shape, feats) = out["features"].try_extract_tensor::<f32>()?;
        let (fshape, flen) = (
            shape.to_vec(),
            out["features_lens"].try_extract_tensor::<i64>()?.1[0],
        );
        let feats = feats.to_vec();
        drop(out);
        let out = self.enc.run(ort::inputs![
            "audio_signal" => Tensor::from_array((fshape.iter().map(|&x| x as usize).collect::<Vec<_>>(), feats))?,
            "length" => Tensor::from_array(([1usize], vec![flen]))?,
        ])?;
        // [1, D, T]: frame t is column t.
        let (shape, enc) = out["outputs"].try_extract_tensor::<f32>()?;
        let (dim, frames) = (shape[1] as usize, shape[2] as usize);
        let t_len = (out["encoded_lengths"].try_extract_tensor::<i64>()?.1[0] as usize).min(frames);
        let enc = enc.to_vec();
        drop(out);

        let sdim = |i: usize| {
            self.dec.inputs()[i]
                .dtype()
                .tensor_shape()
                .map_or(640, |s| s[2].max(1) as usize)
        };
        let (h1, h2) = (sdim(3), sdim(4));
        let (mut s1, mut s2) = (vec![0f32; 2 * h1], vec![0f32; 2 * h2]);
        let (mut toks, mut t, mut emitted) = (Vec::new(), 0, 0);
        let vsize = self.vocab.len();
        while t < t_len {
            let frame: Vec<f32> = (0..dim).map(|d| enc[d * frames + t]).collect();
            let last = toks.last().copied().unwrap_or(self.blank) as i32;
            let out = self.dec.run(ort::inputs![
                "encoder_outputs" => Tensor::from_array(([1usize, dim, 1], frame))?,
                "targets" => Tensor::from_array(([1usize, 1], vec![last]))?,
                "target_length" => Tensor::from_array(([1usize], vec![1i32]))?,
                "input_states_1" => Tensor::from_array(([2usize, 1, h1], s1.clone()))?,
                "input_states_2" => Tensor::from_array(([2usize, 1, h2], s2.clone()))?,
            ])?;
            let logits = out["outputs"].try_extract_tensor::<f32>()?.1;
            let argmax = |v: &[f32]| {
                v.iter()
                    .enumerate()
                    .fold(0, |b, (i, x)| if *x > v[b] { i } else { b })
            };
            let tok = argmax(&logits[..vsize]);
            let step = argmax(&logits[vsize..]);
            if tok != self.blank {
                s1 = out["output_states_1"]
                    .try_extract_tensor::<f32>()?
                    .1
                    .to_vec();
                s2 = out["output_states_2"]
                    .try_extract_tensor::<f32>()?
                    .1
                    .to_vec();
                toks.push(tok);
                emitted += 1;
            }
            if step > 0 {
                (t, emitted) = (t + step, 0);
            } else if tok == self.blank || emitted == 10 {
                (t, emitted) = (t + 1, 0);
            }
        }
        Ok(toks
            .iter()
            .map(|&i| self.vocab[i].as_str())
            .collect::<String>()
            .trim()
            .to_string())
    }
}
