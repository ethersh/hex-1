//! Complete audio over a stream of its own.

use super::Error;
use super::protocol::{Finished, StreamOptions};
use super::session::Stream;

/// Transcribes a complete 16 kHz clip. Soniox hears it faster than real time.
/// `cancelled` is asked while it waits.
pub(crate) fn transcribe(
    samples: &[f32],
    options: &StreamOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<Finished, Error> {
    if samples.is_empty() {
        return Ok(Finished::default());
    }
    let once = || {
        let mut stream = Stream::open(options.clone());
        stream.feed(samples);
        stream.end();
        stream.wait_unless(cancelled)
    };
    match once() {
        Err(error) if error.is_transient() && !cancelled() => {
            tracing::warn!(%error, "soniox stream failed; sending the audio again");
            once()
        }
        result => result,
    }
}
