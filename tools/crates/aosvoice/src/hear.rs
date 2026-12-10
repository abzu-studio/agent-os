//! Speech to text, 16 kHz mono f32. Whisper large-v3-turbo on the GPU
//! (whisper.cpp, Vulkan) normally; Parakeet TDT v3 on the CPU (ONNX Runtime)
//! while a game runs, so the game keeps the GPU.

use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub enum Ear {
    Whisper(WhisperContext),
    Parakeet(Parakeet),
}

impl Ear {
    pub fn load(dir: &Path, gpu: bool) -> Res<Ear> {
        Ok(if gpu {
            whisper_rs::install_logging_hooks(); // whisper.cpp's log goes nowhere
            let mut p = WhisperContextParameters::default();
            p.use_gpu(true).flash_attn(true);
            let f = dir.join("whisper/ggml-large-v3-turbo-q5_0.bin");
            Ear::Whisper(WhisperContext::new_with_params(f.to_str().unwrap_or_default(), p)?)
        } else {
            Ear::Parakeet(Parakeet::load(&dir.join("parakeet"))?)
        })
    }

    pub fn gpu(&self) -> bool {
        matches!(self, Ear::Whisper(_))
    }

    pub fn text(&mut self, pcm: &[f32]) -> Res<String> {
        match self {
            Ear::Whisper(ctx) => {
                let mut st = ctx.create_state()?;
                let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
                p.set_language(Some("auto"));
                p.set_no_context(true);
                p.set_single_segment(true);
                p.set_print_progress(false);
                p.set_print_realtime(false);
                p.set_print_timestamps(false);
                p.set_suppress_blank(true);
                st.full(p, pcm)?;
                // Only English or Spanish is speech to act on; anything else is room noise.
                if !matches!(whisper_rs::get_lang_str(st.full_lang_id_from_state()), Some("en" | "es")) {
                    return Ok(String::new());
                }
                Ok(st.as_iter().map(|s| s.to_string()).collect::<String>().trim().to_string())
            }
            Ear::Parakeet(p) => p.text(pcm),
        }
    }
}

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
        },
    };
    let b = Session::builder(env)?.with_intra_threads(threads).map_err(|e| e.to_string())?;
    Ok({ b }.commit_from_file(f)?)
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).min(8)
}

impl Parakeet {
    fn load(d: &Path) -> Res<Parakeet> {
        let mut vocab = Vec::new();
        for l in std::fs::read_to_string(d.join("vocab.txt"))?.lines() {
            let (tok, id) = l.rsplit_once(' ').ok_or("bad vocab.txt")?;
            let id: usize = id.parse()?;
            vocab.resize(vocab.len().max(id + 1), String::new());
            vocab[id] = tok.replace('\u{2581}', " ");
        }
        let blank = vocab.iter().position(|t| t == "<blk>").unwrap_or(vocab.len() - 1);
        Ok(Parakeet {
            mel: session(&d.join("nemo128.onnx"), 2)?,
            enc: session(&d.join("encoder-model.int8.onnx"), cores())?,
            dec: session(&d.join("decoder_joint-model.int8.onnx"), 1)?,
            vocab,
            blank,
        })
    }

    fn text(&mut self, pcm: &[f32]) -> Res<String> {
        let n = pcm.len();
        let out = self.mel.run(ort::inputs![
            "waveforms" => Tensor::from_array(([1usize, n], pcm.to_vec()))?,
            "waveforms_lens" => Tensor::from_array(([1usize], vec![n as i64]))?,
        ])?;
        let (shape, feats) = out["features"].try_extract_tensor::<f32>()?;
        let (fshape, flen) = (shape.to_vec(), out["features_lens"].try_extract_tensor::<i64>()?.1[0]);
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

        let sdim = |i: usize| self.dec.inputs()[i].dtype().tensor_shape().map_or(640, |s| s[2].max(1) as usize);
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
            let argmax = |v: &[f32]| v.iter().enumerate().fold(0, |b, (i, x)| if *x > v[b] { i } else { b });
            let tok = argmax(&logits[..vsize]);
            let step = argmax(&logits[vsize..]);
            if tok != self.blank {
                s1 = out["output_states_1"].try_extract_tensor::<f32>()?.1.to_vec();
                s2 = out["output_states_2"].try_extract_tensor::<f32>()?.1.to_vec();
                toks.push(tok);
                emitted += 1;
            }
            if step > 0 {
                (t, emitted) = (t + step, 0);
            } else if tok == self.blank || emitted == 10 {
                (t, emitted) = (t + 1, 0);
            }
        }
        Ok(toks.iter().map(|&i| self.vocab[i].as_str()).collect::<String>().trim().to_string())
    }
}
