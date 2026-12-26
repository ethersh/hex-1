//! A cancel has exactly one possible destination: retained words. No
//! paste worker, context, script, recorder or route is available here.
use crate::history::History;
use std::sync::mpsc::{self, SyncSender};

pub(crate) struct Writer {
    history: History,
    queue: SyncSender<(u64, Vec<f32>)>,
}
impl Writer {
    pub(crate) fn start(history: History) -> Option<Self> {
        let (queue, rx) = mpsc::sync_channel::<(u64, Vec<f32>)>(2);
        let owner = history.clone();
        std::thread::Builder::new()
            .name("cancelled-words".into())
            .spawn(move || {
                while let Ok((generation, samples)) = rx.recv() {
                    if owner.cancel_generation() != Some(generation)
                        || crate::desktop::process_exit::quitting()
                    {
                        continue;
                    }
                    if let Err(error) = recover(&owner, generation, samples) {
                        tracing::warn!(%error,"could not recover cancelled words");
                    }
                }
            })
            .ok()?;
        Some(Self { history, queue })
    }
    /// Called only for the physical cancel decision of a shortcut recording.
    pub(crate) fn cancel(
        &self,
        input: &crate::dictation::audio::DictationAudio,
        at: crate::audio::CaptureInstant,
    ) -> color_eyre::Result<()> {
        let samples = input.cancel_spoken(at)?;
        if !samples.is_empty()
            && let Some(generation) = self.history.cancel_generation()
        {
            let _ = self.queue.try_send((generation, samples));
        }
        Ok(())
    }
}

fn recover(owner: &History, generation: u64, samples: Vec<f32>) -> color_eyre::Result<()> {
    if crate::transcription::holds_no_speech(&samples) {
        return Ok(());
    }
    let duration = samples.len() as u64 / 16;
    let (_, selection) = crate::app_settings::transcription_selection();
    let stale = || owner.cancel_generation() != Some(generation);
    let transcript = crate::transcription::transcribe(&selection, &samples, &stale)?;
    owner.keep_cancelled_words(generation, transcript.text, duration)?;
    Ok(())
}
