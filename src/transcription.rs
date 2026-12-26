//! Transcripts, and the audio they are made from. The speech model itself is
//! Soniox's ([`crate::soniox`]).

pub(crate) mod auto_languages;
pub(crate) mod background_priority;
pub(crate) mod chunks;
pub(crate) mod cjk_spacing;
pub(crate) mod file_transcript;
pub(crate) mod hotwords;
pub(crate) mod languages;
pub(crate) mod models;
mod partials;
pub(crate) mod pause_casing;
pub(crate) mod pause_segmenter;
pub(crate) mod pieces;
pub(crate) mod remote;
pub(crate) mod remote_worker;
pub(crate) mod service;
pub(crate) mod transcript;

pub use partials::Partial;
pub(crate) use partials::Partials;
pub use transcript::Transcript;

use color_eyre::eyre::{Result, eyre};

use crate::soniox::{StreamOptions, clip};
use models::{TranscriptionModelId, TranscriptionSelection};

/// A dictation's text, on its way to processing and paste.
#[derive(Debug)]
pub struct Transcribed {
    pub model: Option<TranscriptionModelId>,
    pub text: String,
    /// The one language heard, when the model reported it.
    pub language: Option<String>,
    pub source: Source,
    /// Time from the finish request to the final text.
    pub finish_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    /// Soniox, streamed while the person spoke.
    Stream,
    /// A whole clip transcribed by a Remote dictation backend.
    Remote,
}

impl Source {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Remote => "remote",
        }
    }
}

/// A transcription whose result is waited on once by the inference worker.
/// Implementations consume the pending value so each submission is waited
/// once.
pub(crate) trait PendingTranscription: Send + 'static {
    fn wait(self: Box<Self>) -> Result<Transcribed, String>;
}

/// Transcribes complete 16 kHz audio: a meeting's chunk, a file, or an
/// Annotate piece. It hears the shared vocabulary, never a mode's.
pub(crate) fn transcribe(
    selection: &TranscriptionSelection,
    samples: &[f32],
    cancelled: &dyn Fn() -> bool,
) -> Result<Transcript> {
    if holds_no_speech(samples) {
        return Ok(Transcript::default());
    }
    let options = StreamOptions::new(
        &selection.language,
        crate::dictation::vocabulary::shared_terms(),
    );
    let quitting = || cancelled() || crate::desktop::process_exit::quitting();
    clip::transcribe(samples, &options, &quitting)
        .map(|finished| {
            let mut transcript = finished.transcript;
            transcript.text = cjk_spacing::tidy(&transcript.text);
            crate::dictation::vocabulary::correct(&mut transcript, &selection.language);
            transcript
        })
        .map_err(|error| eyre!(error))
}

/// Refuses work that needs Soniox while no API key is saved.
pub(crate) fn require_key() -> Result<()> {
    if crate::soniox::key::is_saved() {
        Ok(())
    } else {
        Err(eyre!(crate::soniox::Error::MissingKey))
    }
}

/// Whether dictation is recording or finishing, so meetings and the summary
/// model give way to it.
pub(crate) fn dictation_busy() -> bool {
    crate::parakeet::dictation_busy()
}

/// Whether every 20 ms of `samples` is below -60 dBFS, so there is nothing
/// worth sending.
pub(crate) fn holds_no_speech(samples: &[f32]) -> bool {
    const SILENCE_POWER: f64 = 1e-6;
    samples.chunks(320).all(|frame| {
        let power: f64 = frame.iter().map(|sample| f64::from(*sample).powi(2)).sum();
        power / (frame.len() as f64) < SILENCE_POWER
    })
}

#[cfg(test)]
mod tests {
    use super::holds_no_speech;

    #[test]
    fn only_audio_with_nothing_in_it_is_never_sent() {
        assert!(holds_no_speech(&[]));
        assert!(holds_no_speech(&[0.0005; 32_000]));
        let mut quiet_word = vec![0.0; 32_000];
        quiet_word[16_000..16_320].fill(0.01);
        assert!(!holds_no_speech(&quiet_word));
    }
}
