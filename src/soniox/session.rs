//! One stream, on its own thread: audio goes in as it is recorded, and the
//! transcript comes out once Soniox confirms it processed all of it.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use super::connection::{Connection, Endpoint};
use super::protocol::{Collected, Finished, StreamOptions, pcm16};
use super::{Error, SAMPLE_RATE, key};
use crate::transcription::{Partial, Partials, Source, Transcribed, cjk_spacing};

/// Samples in one audio message: at most a second.
const MESSAGE_SAMPLES: usize = SAMPLE_RATE;
/// Longest silence from Soniox after the last audio was sent.
const FINISH_TIMEOUT: Duration = Duration::from_secs(15);

enum Command {
    Audio(Vec<f32>),
    Finish,
}

/// A stream that is recording. Dropping it before [`Self::finish`] cancels it.
pub(crate) struct Stream {
    commands: Sender<Command>,
    result: Receiver<Result<Finished, Error>>,
    partials: Partials,
    seen: u64,
    fed: usize,
    options: StreamOptions,
    endpoint: Endpoint,
}

impl Stream {
    /// Starts connecting. Audio may be fed at once; it waits for the socket.
    pub(crate) fn open(options: StreamOptions) -> Self {
        Self::open_at(Endpoint::Soniox, options)
    }

    pub(crate) fn open_at(endpoint: Endpoint, options: StreamOptions) -> Self {
        let (commands, receiver) = mpsc::channel();
        let (send, result) = mpsc::sync_channel(1);
        let partials = Partials::default();
        let spawned = thread::Builder::new().name("soniox-stream".into()).spawn({
            let options = options.clone();
            let partials = partials.clone();
            let endpoint = endpoint.clone();
            let failed = send.clone();
            move || {
                let _ = failed.send(run(&endpoint, &options, &receiver, &partials));
            }
        });
        if let Err(error) = spawned {
            let _ = send.send(Err(Error::Connection(error.to_string())));
        }
        Self {
            commands,
            result,
            partials,
            seen: 0,
            fed: 0,
            options,
            endpoint,
        }
    }

    /// 16 kHz samples handed over so far.
    pub(crate) fn fed(&self) -> usize {
        self.fed
    }

    pub(crate) fn feed(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        self.fed += samples.len();
        let _ = self.commands.send(Command::Audio(samples.to_vec()));
    }

    /// The text so far when it changed since the last call. It is only ever
    /// shown: Soniox may still take part of it back.
    pub(crate) fn take_partial(&mut self) -> Option<Partial> {
        self.partials.newer_than(&mut self.seen)
    }

    /// Ends the audio with whatever of `clip` the stream has not heard. The
    /// result keeps the clip, to send again if the connection breaks.
    pub(crate) fn finish(mut self, clip: Vec<f32>) -> PendingStream {
        let heard = self.fed.min(clip.len());
        self.feed(&clip[heard..]);
        self.end();
        PendingStream {
            stream: self,
            clip,
            finished_at: Instant::now(),
        }
    }

    /// Ends the audio. Nothing fed later is sent.
    pub(super) fn end(&self) {
        let _ = self.commands.send(Command::Finish);
    }

    fn wait(&self) -> Result<Finished, Error> {
        self.result.recv().unwrap_or(Err(Error::EndedEarly))
    }

    /// Waits for the result while `cancelled` stays false.
    pub(super) fn wait_unless(&self, cancelled: &dyn Fn() -> bool) -> Result<Finished, Error> {
        loop {
            match self.result.recv_timeout(Duration::from_millis(50)) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::EndedEarly),
                Err(RecvTimeoutError::Timeout) if cancelled() => return Err(Error::Cancelled),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// The far end of a stream with no connection: what it was fed, and the
/// partial text a test publishes to it.
#[cfg(test)]
pub(crate) struct Probe {
    commands: Receiver<Command>,
    pub(crate) partials: Partials,
}

#[cfg(test)]
impl Stream {
    pub(crate) fn for_test() -> (Self, Probe) {
        let (commands, receiver) = mpsc::channel();
        let partials = Partials::default();
        let stream = Self {
            commands,
            result: mpsc::sync_channel(1).1,
            partials: partials.clone(),
            seen: 0,
            fed: 0,
            options: StreamOptions::default(),
            endpoint: Endpoint::Soniox,
        };
        let probe = Probe {
            commands: receiver,
            partials,
        };
        (stream, probe)
    }
}

#[cfg(test)]
impl Probe {
    /// The audio fed since the last call.
    pub(crate) fn heard(&self) -> Vec<f32> {
        self.commands
            .try_iter()
            .flat_map(|command| match command {
                Command::Audio(samples) => samples,
                Command::Finish => Vec::new(),
            })
            .collect()
    }

    /// Whether the stream was dropped without being finished.
    pub(crate) fn cancelled(&self) -> bool {
        loop {
            match self.commands.try_recv() {
                Ok(Command::Audio(_)) => {}
                Err(TryRecvError::Disconnected) => return true,
                Ok(Command::Finish) | Err(TryRecvError::Empty) => return false,
            }
        }
    }
}

/// A finished recording waiting for its final text.
pub(crate) struct PendingStream {
    stream: Stream,
    clip: Vec<f32>,
    finished_at: Instant,
}

impl PendingStream {
    /// The complete transcript, or an error and no text at all. A broken
    /// connection gets one more try, with the whole recording.
    pub(crate) fn wait(self) -> Result<Finished, Error> {
        match self.stream.wait() {
            Err(error) if error.is_transient() => {
                tracing::warn!(%error, "soniox stream failed; sending the recording again");
                let Stream {
                    options, endpoint, ..
                } = self.stream;
                Stream::open_at(endpoint, options)
                    .finish(self.clip)
                    .stream
                    .wait()
            }
            result => result,
        }
    }
}

impl crate::transcription::PendingTranscription for PendingStream {
    fn wait(self: Box<Self>) -> Result<Transcribed, String> {
        let finished_at = self.finished_at;
        let language = self
            .stream
            .options
            .languages
            .first()
            .cloned()
            .unwrap_or_default();
        let mut finished = (*self).wait().map_err(|error| error.to_string())?;
        finished.transcript.text = cjk_spacing::tidy(&finished.transcript.text);
        crate::dictation::vocabulary::for_dictation(|| {
            crate::dictation::vocabulary::correct(&mut finished.transcript, &language);
        });
        Ok(Transcribed {
            model: Some(crate::transcription::models::TranscriptionModelId::Soniox),
            text: finished.transcript.text,
            language: finished.language,
            source: Source::Stream,
            finish_ms: finished_at.elapsed().as_millis() as u64,
        })
    }
}

fn run(
    endpoint: &Endpoint,
    options: &StreamOptions,
    commands: &Receiver<Command>,
    partials: &Partials,
) -> Result<Finished, Error> {
    let started = Instant::now();
    let key = key::for_endpoint(endpoint)?;
    let mut connection = Connection::open(endpoint, &key)?;
    drop(key);
    connection.send_text(&options.start_message())?;
    tracing::info!(
        connect_ms = started.elapsed().as_millis() as u64,
        "soniox stream connected"
    );
    let result = exchange(&mut connection, commands, partials);
    connection.close();
    match &result {
        Ok(finished) => tracing::info!(
            stream_ms = started.elapsed().as_millis() as u64,
            chars = finished.transcript.text.chars().count(),
            "soniox stream finished"
        ),
        Err(Error::Cancelled) => tracing::debug!("soniox stream cancelled"),
        Err(error @ Error::Server { code: 401, .. }) => {
            key::forget();
            tracing::warn!(%error, "soniox refused the API key");
        }
        Err(error) => tracing::warn!(%error, "soniox stream failed"),
    }
    result
}

fn exchange(
    connection: &mut Connection,
    commands: &Receiver<Command>,
    partials: &Partials,
) -> Result<Finished, Error> {
    let mut collected = Collected::default();
    let mut audio: Vec<f32> = Vec::new();
    let mut finishing = false;
    // When Soniox last said anything after the end of the audio.
    let mut ended: Option<Instant> = None;
    loop {
        while !finishing {
            match commands.try_recv() {
                Ok(Command::Audio(samples)) => audio.extend(samples),
                Ok(Command::Finish) => finishing = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(Error::Cancelled),
            }
        }
        // One message a pass: a long backlog must not keep Hex from reading,
        // or Soniox closes the connection.
        if !audio.is_empty() {
            let rest = audio.split_off(audio.len().min(MESSAGE_SAMPLES));
            connection.send_audio(pcm16(&std::mem::replace(&mut audio, rest)))?;
        }
        if finishing && audio.is_empty() && ended.is_none() {
            // An empty text frame, not a binary one, ends the audio. Soniox
            // then finalizes every token and says it is finished.
            connection.send_text("")?;
            ended = Some(Instant::now());
        }
        if let Some(message) = connection.read()? {
            let finished = collected.consume(&message)?;
            let (stable, tentative) = collected.partial();
            partials.publish(cjk_spacing::tidy_partial(Partial { stable, tentative }));
            if finished {
                return if ended.is_some() {
                    Ok(collected.finish())
                } else {
                    Err(Error::EndedEarly)
                };
            }
            if let Some(ended) = &mut ended {
                *ended = Instant::now();
            }
        }
        if ended.is_some_and(|ended| ended.elapsed() >= FINISH_TIMEOUT) {
            return Err(Error::TimedOut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_server::{Reply, TestServer};
    use super::*;

    fn options() -> StreamOptions {
        StreamOptions::new("en", Vec::new())
    }

    #[test]
    fn audio_fed_before_and_after_the_release_arrives_once_and_in_order() {
        let server = TestServer::start(vec![Reply::text("All of it.")]);
        let clip: Vec<f32> = (0..40_000).map(|i| (i % 100) as f32 / 200.0).collect();
        let mut stream = Stream::open_at(server.endpoint(), options());
        stream.feed(&clip[..10_000]);
        stream.feed(&clip[10_000..25_000]);
        let finished = stream.finish(clip.clone()).wait().unwrap();
        assert_eq!(finished.transcript.text, "All of it.");
        assert_eq!(server.audio(0), pcm16(&clip));
    }

    #[test]
    fn a_broken_connection_sends_the_whole_recording_again() {
        let server = TestServer::start(vec![Reply::Drop, Reply::text("Second try.")]);
        let clip = vec![0.25; 32_000];
        let mut stream = Stream::open_at(server.endpoint(), options());
        stream.feed(&clip[..16_000]);
        let finished = stream.finish(clip.clone()).wait().unwrap();
        assert_eq!(finished.transcript.text, "Second try.");
        assert_eq!(server.audio(1), pcm16(&clip));
    }

    #[test]
    fn an_error_after_some_final_text_returns_no_text() {
        let server = TestServer::start(vec![Reply::Error {
            text: "Half a sen",
            code: 402,
        }]);
        let error = Stream::open_at(server.endpoint(), options())
            .finish(vec![0.25; 16_000])
            .wait()
            .unwrap_err();
        assert!(matches!(error, Error::Server { code: 402, .. }));
        assert_eq!(server.connections(), 1, "a refusal is not retried");
    }

    #[test]
    fn dropping_a_recording_cancels_it() {
        let server = TestServer::start(vec![Reply::text("Never.")]);
        let mut stream = Stream::open_at(server.endpoint(), options());
        stream.feed(&[0.25; 1_600]);
        drop(stream);
        assert!(server.closed_without_finishing());
    }
}
