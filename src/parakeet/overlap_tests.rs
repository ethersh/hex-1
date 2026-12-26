//! A press while the previous dictation still waits for Soniox's final text:
//! both are heard whole and pasted in the order they were spoken.

use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::audio::CaptureInstant;
use crate::dictation::{DictationCapture, Finish};
use crate::soniox::test_server::{Reply, TestServer};
use crate::soniox::{Stream, StreamOptions};

const RATE: usize = 16_000;
const WAIT: Duration = Duration::from_secs(10);

/// A worker whose pastes arrive on the returned channel instead of in an app.
fn worker() -> (DictationWorker, Receiver<String>) {
    let (pasted, pastes) = mpsc::channel();
    let worker = DictationWorker::start_with_output(
        Arc::default(),
        ListenerWake::default(),
        move |jobs, state, events| {
            let mut ordered = OrderedOutputs::default();
            let mut last = None;
            let mut pending = PendingSend::default();
            for job in jobs {
                let skipped = std::mem::take(&mut state.lock().unwrap().skipped);
                let mut ready: Vec<_> = skipped
                    .into_iter()
                    .flat_map(|sequence| ordered.skip(sequence))
                    .collect();
                ready.extend(ordered.push(job));
                for job in ready {
                    if matches!(job, OutputJob::PreparePaste | OutputJob::Skipped { .. }) {
                        continue;
                    }
                    let mut paste = |text: &str, _, _: Option<&[f32]>| {
                        let _ = pasted.send(text.trim().to_owned());
                        Ok(Default::default())
                    };
                    let event = finish_output(job, &mut paste, &mut last, None, &mut pending);
                    let _ = events.send(event);
                }
            }
        },
    );
    (worker, pastes)
}

/// Speaks `level` for a second into `capture`, from a press at `pressed` to
/// its release, in the blocks a microphone delivers.
fn dictate(
    capture: &mut DictationCapture,
    server: &TestServer,
    pressed: CaptureInstant,
    level: f32,
) -> DictationClip {
    capture.start_at(pressed);
    assert!(capture.is_recording(), "a press records at once");
    capture.begin_stream_with(|| Stream::open_at(server.endpoint(), StreamOptions::default()));
    for block in 1..=100_u32 {
        capture.ingest(
            &[level; RATE / 100],
            pressed + Duration::from_millis(10) * block,
        );
    }
    let Finish::Transcribe(clip) = capture.finish(pressed + Duration::from_secs(1)) else {
        panic!("a second of speech is transcribed");
    };
    clip
}

fn submit(worker: &DictationWorker, clip: DictationClip) {
    let context = ContextSnapshot::default();
    worker
        .transcribe(clip, TranscriptionTarget::Paste, context, None)
        .unwrap();
}

/// How many samples of `level` the server was sent.
fn heard(server: &TestServer, connection: usize, level: f32) -> usize {
    let expected = (level * f32::from(i16::MAX)) as i16;
    server
        .audio(connection)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
        .filter(|sample| (sample - expected).abs() <= 1)
        .count()
}

#[test]
fn a_press_while_the_previous_dictation_finishes_loses_nothing_and_pastes_in_order() {
    let (first, release) = Reply::held("First dictation.");
    let server = TestServer::start(vec![first, Reply::text("Second dictation.")]);
    let (worker, pastes) = worker();
    let mut capture = DictationCapture::new(RATE as u32);
    let pressed = CaptureInstant::from_nanos(60_000_000_000);

    submit(&worker, dictate(&mut capture, &server, pressed, 0.25));
    server.wait_finished(0);
    assert!(worker.is_busy(), "the first still waits for its final text");

    // Pressed again 50 ms after the release, with the first unanswered.
    let again = pressed + Duration::from_millis(1_050);
    submit(&worker, dictate(&mut capture, &server, again, 0.5));
    server.wait_finished(1);
    assert_eq!(worker.pending_count(), 2, "the press cancelled nothing");
    assert!(
        pastes.recv_timeout(Duration::from_millis(300)).is_err(),
        "the second waits its turn"
    );

    release.send(()).unwrap();
    assert_eq!(pastes.recv_timeout(WAIT).unwrap(), "First dictation.");
    assert_eq!(pastes.recv_timeout(WAIT).unwrap(), "Second dictation.");
    assert_eq!(heard(&server, 0, 0.25), RATE, "all of the first was heard");
    assert_eq!(heard(&server, 1, 0.5), RATE, "all of the second was heard");
}

#[test]
fn a_failed_dictation_pastes_nothing_and_lets_the_next_one_through() {
    let refused = Reply::Error {
        text: "Half a sen",
        code: 402,
    };
    let server = TestServer::start(vec![refused, Reply::text("Second dictation.")]);
    let (worker, pastes) = worker();
    let mut capture = DictationCapture::new(RATE as u32);
    let pressed = CaptureInstant::from_nanos(60_000_000_000);
    submit(&worker, dictate(&mut capture, &server, pressed, 0.25));
    server.wait_finished(0);
    let again = pressed + Duration::from_millis(1_050);
    submit(&worker, dictate(&mut capture, &server, again, 0.5));

    assert_eq!(pastes.recv_timeout(WAIT).unwrap(), "Second dictation.");
    assert!(pastes.try_recv().is_err(), "no partial text is pasted");
}
