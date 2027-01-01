//! Whisper, through whisper-rs (whisper.cpp), with the model loaded once: the
//! old script loaded it again for every press, which was most of its wait.

use std::path::PathBuf;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::audio;
use crate::config;
use crate::text;

/// whisper.cpp warns about and may drop less than a second of sound, so a
/// short recording is padded with silence to this.
const SHORTEST: usize = audio::RATE as usize * 11 / 10;

pub struct Whisper {
    context: WhisperContext,
    path: PathBuf,
    gpu: bool,
}

impl Whisper {
    pub fn load(model: &config::Model) -> Result<Whisper, String> {
        let path = model.path();
        whisper_rs::install_logging_hooks();
        if !path.is_file() {
            return Err(format!("No speech model at {} (run get-model.sh)", path.display()));
        }
        let file = path.to_str().ok_or("the model's path is not UTF-8")?;
        // Said either way: built with Vulkan, whisper-rs would use the card by
        // default. Flash attention is whisper-cli's default, and off in whisper-rs.
        let mut parameters = WhisperContextParameters::default();
        parameters.use_gpu(model.gpu).flash_attn(model.gpu);
        let context = WhisperContext::new_with_params(file, parameters)
            .map_err(|error| format!("Could not load {}: {error}", path.display()))?;
        Ok(Whisper { context, path, gpu: model.gpu })
    }

    /// Whether this is the model `model` asks for, where it asks for it.
    pub fn is(&self, model: &config::Model) -> bool {
        self.path == model.path() && self.gpu == model.gpu
    }

    /// Hears a moment of silence, so the card's driver builds its shaders now
    /// and not at the first dictation: seconds on the first run ever, about
    /// one on each later start. The processor has nothing to prepare.
    pub fn warm_up(&self, model: &config::Model) {
        if self.gpu {
            let _ = self.transcribe(&[], model);
        }
    }

    /// The words in `samples` (16 kHz mono), cleaned for typing.
    pub fn transcribe(&self, samples: &[f32], model: &config::Model) -> Result<String, String> {
        let mut padded = samples.to_vec();
        if padded.len() < SHORTEST {
            padded.resize(SHORTEST, 0.0);
        }
        // Beam search with five beams, as whisper-cli does by default.
        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_language(Some("en"));
        params.set_n_threads(model.thread_count() as i32);
        params.set_no_timestamps(true);
        params.set_no_context(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if !model.prompt.is_empty() {
            params.set_initial_prompt(&model.prompt);
        }
        let mut state = self.context.create_state().map_err(|error| format!("Whisper: {error}"))?;
        state.full(params, &padded).map_err(|error| format!("Whisper: {error}"))?;
        let mut heard = String::new();
        for segment in state.as_iter() {
            heard.push_str(&segment.to_str_lossy().map_err(|error| format!("Whisper: {error}"))?);
            heard.push(' ');
        }
        Ok(text::clean(&heard))
    }
}
