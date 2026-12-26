use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;
use std::time::Instant;

use color_eyre::eyre::Result;

use crate::continuation::InputActivity;
use crate::dictation::context::ContextSnapshot;
use crate::dictation::listener_wake::{ListenerWake, WakingSender};
#[cfg(test)]
use crate::dictation::paste_last::LastDictation;
use crate::dictation::processor::ProcessingObservation;
use crate::dictation::{DictationClip, correction_watch};
use crate::history::History;
#[cfg(test)]
use crate::history::HistoryKind;
#[cfg(test)]
use crate::paste::PasteMode;
use crate::paste::Paster;
use crate::soniox::Stream;
use crate::transcription::PendingTranscription;

const MAX_PENDING_OUTPUTS: usize = 16;

pub enum WorkerEvent {
    Completed {
        job_id: DictationJobId,
        target: TranscriptionTarget,
        result: Result<String, String>,
        processing: Option<ProcessingObservation>,
    },
    Stage {
        job_id: DictationJobId,
        stage: DictationJobStage,
    },
    Pasted {
        kind: PasteKind,
        result: Result<String, String>,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DictationJobId(u64);

impl DictationJobId {
    pub const fn value(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DictationJobStage {
    Transcribing,
    Processing,
}

#[derive(Clone, Copy, Debug)]
pub enum PasteKind {
    LastTranscript,
}

pub use crate::dictation::modes::output::OutputTarget as TranscriptionTarget;

struct InferenceJob {
    ticket: OutputTicket,
    job_id: DictationJobId,
    remote_model: Option<String>,
    control: Arc<JobControl>,
    submitted_at: Instant,
    transcript: Box<dyn PendingTranscription>,
    audio_ms: u64,
    prepare_ms: u128,
    target: TranscriptionTarget,
    context: ContextSnapshot,
    /// Labs › Return to app: the app the capture started in, which the
    /// paste returns to (macOS).
    return_to: Option<i32>,
    /// The language the model was asked for at submission.
    language: String,
    /// The clip, kept for History while Labs › Keep recordings is on.
    recording: Option<crate::history::Recording>,
    /// The clip's 16 kHz mono samples, kept in memory for clipboard paste into
    /// OpenCode Desktop while Labs › Paste dictation audio is on.
    paste_audio: Option<Vec<f32>>,
    /// See [`JobTimings::send_gate`].
    send_gate: Option<crate::dictation::yolo_mode::SendGate>,
    /// Labs › Stop phrase: the words its capture ended with, read when the
    /// phrase was heard, removed from the transcript before processing.
    stop_phrase: Option<String>,
}
struct ProcessorJob {
    ticket: OutputTicket,
    job_id: DictationJobId,
    remote_model: Option<String>,
    control: Arc<JobControl>,
    target: TranscriptionTarget,
    text: String,
    context: ContextSnapshot,
    return_to: Option<i32>,
    language: String,
    timings: JobTimings,
    recording: Option<crate::history::Recording>,
    paste_audio: Option<Vec<f32>>,
}

/// Pipeline timings carried from inference through output for the final log.
#[derive(Clone, Copy)]
struct JobTimings {
    total_started: Instant,
    queue_ms: u128,
    audio_ms: u64,
    prepare_ms: u128,
    inference_ms: u128,
    /// Only a shortcut's processed paste can send. An Escape after
    /// submission lets the text paste but skips Return.
    send_gate: Option<crate::dictation::yolo_mode::SendGate>,
}

struct CompletedTranscript {
    text: String,
    /// Labs › Rewrite by voice asked for nothing: finish without output even if
    /// some later stage left text behind.
    nothing: bool,
    /// Corrected local transcript before mode processing.
    raw: String,
    application: Option<String>,
    /// [`crate::dictation::context::ContextSnapshot::bundle_name`].
    bundle_name: Option<String>,
    /// Labs › Return to app: the app the capture started in, which the
    /// paste returns to (macOS).
    return_to: Option<i32>,
    timings: JobTimings,
    processing: Option<ProcessingObservation>,
    recording: Option<crate::history::Recording>,
    paste_audio: Option<Vec<f32>>,
}

enum OutputJob {
    PreparePaste,
    Skipped {
        sequence: u64,
    },
    #[cfg(hex_capture)]
    Recent {
        ticket: OutputTicket,
        request: crate::paste::recent::Request,
    },
    Completed {
        ticket: OutputTicket,
        job_id: DictationJobId,
        remote_model: Option<String>,
        control: Arc<JobControl>,
        target: TranscriptionTarget,
        result: Box<Result<CompletedTranscript, String>>,
    },
    /// Paste Last's text alone. Every macOS build pastes the newest item
    /// through [`Self::Recent`] now, so only a build without `hex_capture`
    /// and the output-order tests still make one.
    #[cfg_attr(all(hex_capture, not(test)), allow(dead_code))]
    Paste {
        ticket: OutputTicket,
        kind: PasteKind,
    },
}

impl OutputJob {
    fn sequence(&self) -> u64 {
        match self {
            Self::PreparePaste => u64::MAX,
            Self::Skipped { sequence } => *sequence,
            #[cfg(hex_capture)]
            Self::Recent { ticket, .. } => ticket.sequence(),
            Self::Completed { ticket, .. } => ticket.sequence(),
            Self::Paste { ticket, .. } => ticket.sequence(),
        }
    }

    fn disarm_ticket(self) {
        match self {
            Self::PreparePaste | Self::Skipped { .. } => {}
            #[cfg(hex_capture)]
            Self::Recent { ticket, .. } => ticket.disarm(),
            Self::Completed { ticket, .. } => ticket.disarm(),
            Self::Paste { ticket, .. } => ticket.disarm(),
        }
    }
}

#[derive(Default)]
struct JobControl {
    /// A printing stop's reply; dropping the job unanswered tells it the
    /// dictation was cancelled or failed.
    print: Mutex<Option<crate::control::PrintReply>>,
}

impl JobControl {
    fn answer_print(&self, transcript: crate::control::PrintedTranscript) {
        if let Some(reply) = self
            .print
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            reply.send(transcript);
        }
    }
}

mod inference_worker;
mod ordered;
mod process_text;
mod remote;

use inference_worker::{join as join_worker, run as run_inference_worker};
use ordered::{OrderedOutputs, OutputTicket, TicketKind};
use process_text::process_job_text;
use remote::{PendingRemote, RemoteOwner};

pub struct DictationWorker {
    inference_jobs: Option<SyncSender<InferenceJob>>,
    output_jobs: Option<SyncSender<OutputJob>>,
    events: Receiver<WorkerEvent>,
    event_sender: WakingSender<WorkerEvent>,
    state: Arc<Mutex<WorkerState>>,
    inference_worker: Option<thread::JoinHandle<()>>,
    processor_workers: Vec<thread::JoinHandle<()>>,
    output_worker: Option<thread::JoinHandle<()>>,
    remote_worker: Arc<Mutex<RemoteOwner>>,
}

#[derive(Default)]
struct WorkerState {
    next_sequence: u64,
    jobs: BTreeSet<DictationJobId>,
    pending_pastes: usize,
    /// Sequences whose [`OutputTicket`] dropped unsettled; drained by the
    /// output worker so [`OrderedOutputs`] never wedges even if the output
    /// channel was full when the drop occurred.
    skipped: BTreeSet<u64>,
    /// Labs › Return to app: the app in front when the capture started,
    /// which its output returns to (macOS).
    return_to: Option<i32>,
    /// Whether the dictation shortcut, rather than `hex dictation`, started
    /// the capture now recording (Labs › YOLO mode).
    started_by_shortcut: bool,
    /// The hotkey capture's remote choice and its own optional attachments.
    remote: Option<crate::transcription::remote::RemoteCapture>,
}

impl WorkerState {
    fn next_output_sequence(&self) -> Result<u64, &'static str> {
        // Count accepted work even after it leaves a channel for ordered buffering.
        if self.jobs.len() + self.pending_pastes >= MAX_PENDING_OUTPUTS {
            return Err("dictation queue is full");
        }
        Ok(self.next_sequence)
    }
}

impl DictationWorker {
    pub fn start(
        activity: InputActivity,
        transformations: Arc<crate::personal_commands::TransformationClient>,
        history: Option<History>,
        wake: ListenerWake,
    ) -> Self {
        Self::start_with_output(transformations, wake, move |jobs, state, events| {
            run_output_worker(jobs, activity, history, state, events);
        })
    }

    /// [`Self::start`] with its last stage supplied, so a test can take the
    /// place of the frontmost app.
    fn start_with_output(
        transformations: Arc<crate::personal_commands::TransformationClient>,
        wake: ListenerWake,
        output: impl FnOnce(Receiver<OutputJob>, &Mutex<WorkerState>, &WakingSender<WorkerEvent>)
        + Send
        + 'static,
    ) -> Self {
        const PROCESSOR_WORKERS: usize = 2;
        // Admission caps accepted jobs, so a submitted job always has a slot.
        let (inference_jobs, inference_receiver) =
            mpsc::sync_channel::<InferenceJob>(MAX_PENDING_OUTPUTS);
        let (processor_jobs, processor_receiver) = mpsc::sync_channel::<ProcessorJob>(4);
        let (output_jobs, output_receiver) = mpsc::sync_channel::<OutputJob>(8);
        // Every event wakes the listener's idle wait, so a finished job's
        // paste reaches the HUD without waiting out that sleep (#4021).
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, wake);
        let state = Arc::new(Mutex::new(WorkerState::default()));

        let output_worker = thread::spawn({
            let state = state.clone();
            let events = event_sender.clone();
            move || output(output_receiver, &state, &events)
        });

        let processor_receiver = Arc::new(Mutex::new(processor_receiver));
        let processor_workers = (0..PROCESSOR_WORKERS)
            .map(|_| {
                let jobs = processor_receiver.clone();
                let output = output_jobs.clone();
                let events = event_sender.clone();
                let transformations = transformations.clone();
                thread::spawn(move || {
                    run_processor_worker(&jobs, &output, &events, &transformations)
                })
            })
            .collect();

        let inference_worker = thread::spawn({
            let output = output_jobs.clone();
            let events = event_sender.clone();
            move || run_inference_worker(inference_receiver, &processor_jobs, &output, &events)
        });

        Self {
            inference_jobs: Some(inference_jobs),
            output_jobs: Some(output_jobs),
            events,
            event_sender,
            state,
            inference_worker: Some(inference_worker),
            processor_workers,
            output_worker: Some(output_worker),
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
        }
    }

    /// Pins one hotkey capture's backend: a Remote dictation backend, or
    /// Soniox when `remote` is `None`.
    pub fn begin_hotkey(&self, remote: Option<crate::transcription::remote::RemoteCapture>) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remote = remote;
    }

    /// Drops the hotkey capture's pin when its recording is cancelled.
    pub fn cancel_hotkey(&self) {
        self.begin_hotkey(None);
    }

    /// Whether this recording is pinned to a remote backend.
    pub(crate) fn remote_pinned(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remote
            .is_some()
    }

    /// Labs › Return to app (macOS): remembers the app in front as this
    /// capture starts, so its paste can bring it back. Read only while the
    /// lab is on, and never Hex itself.
    pub fn remember_return_to_app(&self) {
        let return_to = crate::paste::return_to_app::capture_start();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.return_to = return_to;
    }

    /// Records who started the capture now recording: a dictation shortcut,
    /// or a `hex dictation` command. Only a shortcut's paste may send
    /// (Labs › YOLO mode).
    pub fn set_started_by_shortcut(&self, by_shortcut: bool) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.started_by_shortcut = by_shortcut;
    }

    #[cfg(hex_capture)]
    pub(crate) fn started_by_shortcut(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .started_by_shortcut
    }

    /// Hands the clip to the engine at once, so its live stream finishes
    /// before any later capture begins one; the job then waits in order.
    pub fn transcribe(
        &self,
        clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(clip, target, context, None, stop_phrase, None, None)
    }

    /// Like [`Self::transcribe`], for a shortcut capture released at
    /// `released_at`: Labs › YOLO mode's Return counts its delay from there,
    /// so a dictation that finished early sends early too.
    pub fn transcribe_released(
        &self,
        clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
        released_at: Instant,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(
            clip,
            target,
            context,
            None,
            stop_phrase,
            Some(released_at),
            None,
        )
    }

    /// Like a paste, but the transcript (processed unless `raw`) goes to
    /// `print`. A translation reply gets raw trimmed words, with no processing
    /// or other output side effects.
    pub fn transcribe_printed(
        &self,
        clip: DictationClip,
        print: crate::control::PrintReply,
        raw: bool,
        context: ContextSnapshot,
        stop_phrase: Option<String>,
    ) -> Result<DictationJobId, &'static str> {
        let translation = if let crate::control::PrintReply::Translation(id) = &print {
            crate::translate::released(*id);
            Some(*id)
        } else {
            None
        };
        let target = if translation.is_some() {
            TranscriptionTarget::Translate
        } else if raw {
            TranscriptionTarget::RawPrint
        } else {
            TranscriptionTarget::Print
        };
        match self.submit(clip, target, context, Some(print), stop_phrase, None, None) {
            Ok(job) => Ok(job),
            Err(error) => {
                if let Some(id) = translation {
                    crate::translate::transcript(id, crate::control::PrintedTranscript::NoSpeech);
                }
                Err(error)
            }
        }
    }

    /// service_remote is a programmatic capture's pinned remote choice;
    /// hotkey captures pass None and take `state.remote` pinned at Start
    /// under this lock, just like `state.ocr`. The output target never
    /// selects a backend.
    #[allow(clippy::too_many_arguments)]
    fn submit(
        &self,
        mut clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
        print: Option<crate::control::PrintReply>,
        stop_phrase: Option<String>,
        released_at: Option<Instant>,
        service_remote: Option<crate::transcription::remote::RemoteCapture>,
    ) -> Result<DictationJobId, &'static str> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let remote = if matches!(target, TranscriptionTarget::Service) {
            service_remote
        } else {
            state.remote.take()
        };
        let job_id = DictationJobId(state.next_output_sequence()?);
        // Labs › Return to app: only a paste returns to an app; a printing
        // stop and the service never paste.
        let return_to = matches!(
            target,
            TranscriptionTarget::Paste | TranscriptionTarget::RawPaste
        )
        .then(|| state.return_to.take())
        .flatten();
        let (Some(jobs), Some(output)) = (&self.inference_jobs, &self.output_jobs) else {
            return Err("dictation worker is unavailable");
        };
        let control = Arc::new(JobControl {
            print: Mutex::new(print),
        });
        let (_, selection) = crate::app_settings::transcription_selection();
        let language = selection.language.clone();
        let submitted_at = Instant::now();
        let audio_ms = clip.duration_ms();
        let send_gate = (matches!(target, TranscriptionTarget::Paste) && state.started_by_shortcut)
            .then(|| {
                let released_at = released_at.unwrap_or_else(Instant::now);
                crate::dictation::yolo_mode::SendGate::open_at(released_at)
            });
        let screen_terms = context.screen_terms.clone();
        let stream = clip.take_stream();
        let _capture = clip.take_capture_marker();
        let samples = clip.into_transcription_samples();
        // Labs › Keep recordings, Labs › Paste dictation audio, and the
        // retained diagnostic WAV all need this audio after the engine takes
        // it, so its copy is made here, and only when one of them is on. Their
        // own work runs once inference is dispatched: nothing a person waits on
        // sits between the release and the model.
        let may_retain_audio = target.may_retain_audio();
        let keep_recording = may_retain_audio
            && !matches!(target, TranscriptionTarget::Service)
            && crate::labs::keep_recordings();
        let paste_audio = matches!(
            target,
            TranscriptionTarget::Paste | TranscriptionTarget::RawPaste
        ) && crate::labs::paste_dictation_audio()
            && crate::paste::audio_fits_wav_cap(samples.len());
        let retain_audio = may_retain_audio && crate::dictation::diagnostics::enabled();
        let copied = (keep_recording || paste_audio || retain_audio).then(|| samples.clone());
        let prepare_ms = submitted_at.elapsed().as_millis();
        let remote_model =
            crate::transcription::remote::RemoteCapture::model_label_of(remote.as_ref());
        // Words on screen already read for this capture join a hotkey
        // remote capture's pinned hotwords at submission. A programmatic
        // capture stays audio-only and ignores them.
        let remote = remote.map(|mut remote| {
            remote.extend_screen_terms(&screen_terms);
            remote
        });
        let transcript: Box<dyn PendingTranscription> = match remote {
            // Waiting for the capture's attachments and submitting the
            // request belong to the inference stage, not the shortcut/hotkey
            // event path.
            Some(remote) => Box::new(PendingRemote {
                capture: Some(remote),
                samples: Some(samples),
                worker: self.remote_worker.clone(),
            }),
            // Each recording has its own stream, so this one finishes on its
            // thread while a later one records. A clip that never opened one
            // (a programmatic capture, a very short hold) opens it now.
            None => Box::new(
                stream
                    .unwrap_or_else(|| {
                        Stream::open(crate::dictation::stream::options(&selection, &screen_terms))
                    })
                    .finish(samples),
            ),
        };
        let ticket = OutputTicket::new(
            job_id.0,
            TicketKind::Dictation { job_id, target },
            self.state.clone(),
            output.clone(),
            self.event_sender.clone(),
        );
        let (recording, paste_audio) = match copied {
            Some(audio) => {
                if retain_audio {
                    crate::dictation::diagnostics::persist_in_background(&audio);
                }
                match (keep_recording, paste_audio) {
                    (true, true) => {
                        let paste_samples = (!audio.is_empty()).then(|| audio.clone());
                        (crate::history::Recording::keep_owned(audio), paste_samples)
                    }
                    (true, false) => (crate::history::Recording::keep_owned(audio), None),
                    (false, true) => (None, (!audio.is_empty()).then_some(audio)),
                    (false, false) => (None, None),
                }
            }
            None => (None, None),
        };
        match jobs.try_send(InferenceJob {
            ticket,
            job_id,
            remote_model,
            control,
            submitted_at,
            transcript,
            audio_ms,
            prepare_ms,
            target,
            context,
            return_to,
            language,
            recording,
            paste_audio,
            send_gate,
            stop_phrase,
        }) {
            Ok(()) => {
                state.next_sequence += 1;
                state.jobs.insert(job_id);
                Ok(job_id)
            }
            Err(error) => {
                let message = match error {
                    TrySendError::Full(job) => {
                        job.ticket.disarm();
                        "dictation queue is full"
                    }
                    TrySendError::Disconnected(job) => {
                        job.ticket.disarm();
                        "dictation worker is unavailable"
                    }
                };
                Err(message)
            }
        }
    }

    pub fn prepare_paste(&self) {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !state.jobs.is_empty() || state.pending_pastes > 0 {
            return;
        }
        drop(state);
        let Some(output_jobs) = &self.output_jobs else {
            return;
        };
        let _ = output_jobs.try_send(OutputJob::PreparePaste);
    }

    /// Pastes the newest dictation or Annotate capture, as a tap of Paste
    /// Last does.
    pub fn paste_last(&self) -> Result<(), &'static str> {
        #[cfg(hex_capture)]
        return self.paste_recent(crate::paste::recent::Request {
            id: None,
            version: Default::default(),
            target: crate::paste::recent::Target::capture()
                .ok_or("could not confirm the paste target")?,
        });
        #[cfg(not(hex_capture))]
        self.submit_paste(PasteKind::LastTranscript)
    }

    #[cfg(not(hex_capture))]
    fn submit_paste(&self, kind: PasteKind) -> Result<(), &'static str> {
        self.enqueue_paste(kind, |ticket| OutputJob::Paste { ticket, kind })
    }

    #[cfg(hex_capture)]
    pub(crate) fn paste_recent(
        &self,
        request: crate::paste::recent::Request,
    ) -> Result<(), &'static str> {
        self.enqueue_paste(PasteKind::LastTranscript, |ticket| OutputJob::Recent {
            ticket,
            request,
        })
    }

    fn enqueue_paste(
        &self,
        kind: PasteKind,
        job: impl FnOnce(OutputTicket) -> OutputJob,
    ) -> Result<(), &'static str> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let sequence = state.next_output_sequence()?;
        let output = self
            .output_jobs
            .as_ref()
            .ok_or("dictation worker is unavailable")?;
        let ticket = OutputTicket::new(
            sequence,
            TicketKind::Paste(kind),
            self.state.clone(),
            output.clone(),
            self.event_sender.clone(),
        );
        match output.try_send(job(ticket)) {
            Ok(()) => {
                state.next_sequence += 1;
                state.pending_pastes += 1;
                Ok(())
            }
            Err(error) => {
                let message = match error {
                    TrySendError::Full(job) => {
                        job.disarm_ticket();
                        "dictation queue is full"
                    }
                    TrySendError::Disconnected(job) => {
                        job.disarm_ticket();
                        "dictation worker is unavailable"
                    }
                };
                Err(message)
            }
        }
    }

    pub fn try_recv(&self) -> Option<WorkerEvent> {
        self.events.try_recv().ok()
    }

    pub fn is_busy(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        !state.jobs.is_empty() || state.pending_pastes > 0
    }

    pub fn pending_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .jobs
            .len()
    }

    fn shutdown(&mut self) {
        // Stop remote work before draining inference: a wait on an HTTP
        // exchange can otherwise keep the inference worker, and Quit,
        // blocked. Marking the owner stopped first makes a submission
        // racing this shutdown fail instead of starting a new worker; the
        // stopped worker is shut down outside the mutex.
        let remote = self
            .remote_worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stop();
        if let Some(mut remote) = remote {
            remote.shutdown();
        }
        // Accepted local jobs still finish: the inference worker drains its
        // queue. Remote work was stopped above, so a remote wait fails now
        // instead of holding this join.
        self.inference_jobs.take();
        join_worker(self.inference_worker.take(), "dictation inference");
        for worker in self.processor_workers.drain(..) {
            join_worker(Some(worker), "dictation processing");
        }
        self.output_jobs.take();
        join_worker(self.output_worker.take(), "dictation output");
    }
}

impl Drop for DictationWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_output_worker(
    jobs: Receiver<OutputJob>,
    activity: InputActivity,
    history: Option<History>,
    state: &Mutex<WorkerState>,
    events: &WakingSender<WorkerEvent>,
) {
    let mut paster = Paster::new(activity);
    let mut last_transcript = None;
    let mut ordered = OrderedOutputs::default();
    let mut pending = PendingSend::default();
    'jobs: loop {
        // A YOLO Return waits out its window here, not in a sleep: the worker
        // keeps taking jobs, and wakes when Return is due.
        let job = match pending.deadline() {
            None => jobs
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(due) => jobs.recv_timeout(due.saturating_duration_since(Instant::now())),
        };
        let job = match job {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                pending.resolve(
                    crate::dictation::context::frontmost_pid(),
                    &mut |text, mode| paster.paste(text, mode),
                    history.as_ref(),
                );
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Any job (a new dictation starting, a paste, a cancel) means the
        // person moved on before Return went.
        pending.cancel(history.as_ref());
        if matches!(job, OutputJob::PreparePaste) {
            paster.prepare();
            continue;
        }
        let skipped = {
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut state.skipped)
        };
        let mut ready = Vec::new();
        for sequence in skipped {
            ready.extend(ordered.skip(sequence));
        }
        ready.extend(ordered.push(job));
        for job in ready {
            let event = match job {
                OutputJob::PreparePaste | OutputJob::Skipped { .. } => continue,
                #[cfg(hex_capture)]
                OutputJob::Recent { ticket, request } => {
                    let result = request
                        .insert(&mut paster, history.as_ref())
                        .map_err(|e| e.to_string());
                    ticket.settle();
                    WorkerEvent::Pasted {
                        kind: PasteKind::LastTranscript,
                        result,
                    }
                }
                job => finish_output(
                    job,
                    &mut |text, mode, audio| paster.paste_with_audio(text, mode, audio),
                    &mut last_transcript,
                    history.as_ref(),
                    &mut pending,
                ),
            };
            if events.send(event).is_err() {
                break 'jobs;
            }
        }
    }
    // Stopping: a waiting Return still gets its window, and History saves
    // what its worker hasn't yet.
    pending.drain(
        crate::dictation::context::frontmost_pid,
        &mut |text, mode| paster.paste(text, mode),
        history.as_ref(),
    );
    if let Some(history) = &history {
        history.flush();
    }
}

fn run_processor_worker(
    jobs: &Mutex<Receiver<ProcessorJob>>,
    output: &SyncSender<OutputJob>,
    events: &WakingSender<WorkerEvent>,
    transformations: &crate::personal_commands::TransformationClient,
) {
    loop {
        let job = jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .recv();
        let Ok(job) = job else { break };
        let mut processed =
            crate::dictation::cleanup::for_capture(job.remote_model.is_some(), || {
                process_job_text(&job, crate::dictation::config::dictation_profiles, || {
                    let _ = events.send(WorkerEvent::Stage {
                        job_id: job.job_id,
                        stage: DictationJobStage::Processing,
                    });
                })
            });
        processed.apply_transformations(
            transformations,
            &job.context,
            &AtomicBool::new(false),
            crate::dictation::processor::Source::Dictation,
        );
        if let Some(observation) = &processed.observation
            && let Some(error) = &observation.fallback
        {
            // Detect leaves a dictation to the English cleanup as heard on
            // purpose; History names why, and the log is no warning (#3767).
            if crate::dictation::cleanup::skipped_on_detect_language(observation) {
                tracing::info!(
                    profile = observation.profile,
                    reason = %error,
                    "dictation cleanup skipped: the dictation language is Detect"
                );
            } else {
                tracing::warn!(
                    profile = observation.profile,
                    %error,
                    "dictation processing fell back to the previous pipeline output"
                );
            }
        }
        if output
            .send(OutputJob::Completed {
                ticket: job.ticket,
                job_id: job.job_id,
                remote_model: job.remote_model,
                control: job.control,
                target: job.target,
                result: Box::new(Ok(CompletedTranscript {
                    text: processed.text,
                    nothing: processed.nothing,
                    raw: job.text,
                    application: job.context.application,
                    bundle_name: job.context.bundle_name,
                    return_to: job.return_to,
                    timings: job.timings,
                    processing: processed.observation,
                    recording: job.recording,
                    paste_audio: job.paste_audio,
                })),
            })
            .is_err()
        {
            break;
        }
    }
}
static DICTATION_INFERENCE: AtomicUsize = AtomicUsize::new(0);

struct DictationInference;

impl DictationInference {
    fn begin() -> Self {
        DICTATION_INFERENCE.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for DictationInference {
    fn drop(&mut self) {
        DICTATION_INFERENCE.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether dictation is capturing or running inference. Meeting
/// transcription starts no chunk while this holds. A capture counts from its
/// press: a chunk already running then finishes during the hold threshold
/// and release tail, before the clip needs the model.
pub(crate) fn dictation_busy() -> bool {
    DICTATION_INFERENCE.load(Ordering::Acquire) > 0
        || crate::audio::recording_environment::capture_active()
        || crate::audio::recording_environment::intentional_recording_active()
}

mod finish_output;
use finish_output::finish_output;

mod output_history;
#[cfg(test)]
use output_history::record_history;
mod pending_return;
use pending_return::PendingSend;

#[cfg(test)]
mod overlap_tests;

#[cfg(test)]
mod tests {
    use color_eyre::eyre::eyre;

    use super::*;

    #[test]
    fn a_service_clip_never_takes_the_hotkey_pin() {
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, ListenerWake::default());
        let worker = DictationWorker {
            inference_jobs: None,
            output_jobs: None,
            events,
            event_sender,
            state: Arc::new(Mutex::new(WorkerState {
                remote: Some(crate::transcription::remote::RemoteCapture::fixture()),
                ..Default::default()
            })),
            inference_worker: None,
            processor_workers: Vec::new(),
            output_worker: None,
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
        };

        // The service path supplies its own pin and never reads the slot.
        assert!(
            worker
                .transcribe_service(
                    DictationClip::for_test(vec![0.25; 1_600]),
                    Some(crate::transcription::remote::RemoteCapture::fixture()),
                )
                .is_err()
        );
        assert!(
            worker.state.lock().unwrap().remote.is_some(),
            "a service clip leaves the hotkey capture's pin alone"
        );

        // A hotkey capture takes its own pin for its one submit.
        assert!(
            worker
                .transcribe(
                    DictationClip::for_test(vec![0.25; 1_600]),
                    TranscriptionTarget::Paste,
                    ContextSnapshot::default(),
                    None,
                )
                .is_err()
        );
        assert!(
            worker.state.lock().unwrap().remote.is_none(),
            "a hotkey clip takes its pin"
        );
    }

    fn processing_job(target: TranscriptionTarget) -> ProcessorJob {
        ProcessorJob {
            ticket: OutputTicket::for_test(0),
            job_id: DictationJobId(0),
            remote_model: None,
            control: Arc::new(JobControl::default()),
            target,
            text: "raw instruction".into(),
            context: ContextSnapshot::default(),
            return_to: None,
            language: "en".into(),
            timings: JobTimings {
                total_started: Instant::now(),
                queue_ms: 0,
                audio_ms: 1000,
                prepare_ms: 0,
                inference_ms: 0,
                send_gate: None,
            },
            recording: None,
            paste_audio: None,
        }
    }

    #[test]
    fn ordinary_processing_snapshots_modes_before_stage_and_keeps_transformations() {
        use crate::dictation::processor::{Profile, Profiles};
        use std::cell::Cell;

        for transformations in [vec![], vec!["fixture-transform".to_string()]] {
            let loaded = Cell::new(false);
            let stage_sent = Cell::new(false);
            let processed = process_job_text(
                &processing_job(TranscriptionTarget::Paste),
                || {
                    assert!(!stage_sent.get());
                    loaded.set(true);
                    Profiles::new(
                        Profile::new("Global", "").transformations(transformations.clone()),
                    )
                },
                || {
                    assert!(loaded.get());
                    stage_sent.set(true);
                },
            );
            assert!(loaded.get());
            assert_eq!(stage_sent.get(), !transformations.is_empty());
            assert_eq!(processed.text, "raw instruction");
            assert_eq!(processed.transformations, transformations);
        }
    }

    #[test]
    fn yolo_sends_yep_only_after_a_successful_paste() {
        use crate::app_settings::LabsSettings;
        use crate::dictation::yolo_mode::{RETURN_DELAY, SendGate};
        use std::sync::atomic::AtomicU64;
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let mut labs = LabsSettings {
            yolo_mode: true,
            yolo_mode_apps: vec!["Messages".into()],
            ..Default::default()
        };
        crate::labs::apply(&labs);

        let deliver = |text: Result<&str, &str>, app: &str, paste_succeeds: bool| {
            let mut calls = Vec::new();
            let mut paste = |text: &str, mode| {
                calls.push(match mode {
                    PasteMode::Return => "Return".into(),
                    PasteMode::CopyOnly => format!("copy {text}"),
                    _ => format!("paste {text}"),
                });
                if !paste_succeeds {
                    return Err(eyre!("failed insertion"));
                }
                Ok(text.to_owned())
            };
            let mut pending = PendingSend::default();
            let result = text
                .map(|text| CompletedTranscript {
                    raw: "yep".into(),
                    text: text.into(),
                    nothing: false,
                    application: Some(app.into()),
                    bundle_name: None,
                    return_to: None,
                    timings: JobTimings {
                        audio_ms: 1_000,
                        send_gate: Some(SendGate::on(
                            &ESCAPES,
                            Instant::now() - RETURN_DELAY,
                            Instant::now(),
                        )),
                        ..processing_job(TranscriptionTarget::Paste).timings
                    },
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })
                .map_err(str::to_owned);
            finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    remote_model: None,
                    control: Arc::new(JobControl::default()),
                    target: TranscriptionTarget::Paste,
                    result: Box::new(result),
                },
                &mut |text, mode, _| paste(text, mode),
                &mut Some(LastDictation::new("older dictation".to_owned(), false)),
                None,
                &mut pending,
            );
            // Return waits on the worker's loop, never inside the delivery.
            // A test names the app the paste landed in, so Return's
            // destination doesn't depend on this machine's front app (a
            // headless runner reports none).
            pending.landing_in(1);
            pending.resolve(Some(1), &mut paste, None);
            calls
        };
        assert_eq!(
            deliver(Ok("yep"), "Messages", true),
            ["paste yep", "Return"]
        );
        assert_eq!(deliver(Ok("yep"), "Messages", false), ["paste yep"]);
        assert_eq!(deliver(Ok("yep"), "Notes", true), ["paste yep"]);
        for no_text in [Ok(""), Ok(" \t\n"), Err("failed transcription")] {
            assert!(deliver(no_text, "Messages", true).is_empty());
        }
        labs.copy_only = true;
        crate::labs::apply(&labs);
        assert_eq!(
            deliver(Ok("yep"), "Messages", true),
            ["paste yep", "Return"],
            "YOLO mode's apps paste and send through Copy dictation only"
        );
        assert_eq!(deliver(Ok("yep"), "Notes", true), ["copy yep"]);
        crate::labs::apply(&LabsSettings::default());
        assert_eq!(deliver(Ok("yep"), "Messages", true), ["paste yep"]);
    }

    #[test]
    fn a_failed_paste_keeps_the_dictation_for_paste_last() {
        let text = "the dictation whose paste failed";
        let mut last_transcript = Some(LastDictation::new("an older dictation".to_string(), false));
        let event = finish_output(
            OutputJob::Completed {
                ticket: OutputTicket::for_test(1),
                job_id: DictationJobId(1),
                remote_model: None,
                control: Arc::new(JobControl::default()),
                target: TranscriptionTarget::Paste,
                result: Box::new(Ok(CompletedTranscript {
                    text: text.into(),
                    nothing: false,
                    raw: text.into(),
                    application: None,
                    bundle_name: None,
                    return_to: None,
                    timings: JobTimings {
                        total_started: Instant::now(),
                        queue_ms: 0,
                        audio_ms: 2_000,
                        prepare_ms: 0,
                        inference_ms: 0,
                        send_gate: None,
                    },
                    processing: None,
                    recording: None,
                    paste_audio: None,
                })),
            },
            &mut |_, _, _| Err(eyre!("clipboard changed while Hex was preserving it")),
            &mut last_transcript,
            None,
            &mut PendingSend::default(),
        );

        assert!(matches!(
            event,
            WorkerEvent::Completed { result: Err(_), .. }
        ));
        assert_eq!(
            last_transcript.as_ref().map(LastDictation::text),
            Some(text)
        );
    }

    #[test]
    fn translation_answers_private_sink_once_for_raw_trimmed_silent_and_failed_text() {
        let crate::dictation::modes::output::PreparedTranscript::Ready(text) =
            crate::dictation::modes::output::prepare_transcript(
                "  raw words  \n".into(),
                None,
                TranscriptionTarget::Translate,
            )
        else {
            panic!("translation was not ready");
        };
        let completed = |text: &str| CompletedTranscript {
            raw: text.into(),
            text: text.into(),
            nothing: false,
            application: None,
            bundle_name: None,
            return_to: None,
            timings: processing_job(TranscriptionTarget::Translate).timings,
            processing: None,
            recording: None,
            paste_audio: None,
        };
        let cases = [
            (
                Ok(completed(&text)),
                crate::control::PrintedTranscript::Text("raw words".into()),
            ),
            (
                Ok(completed("")),
                crate::control::PrintedTranscript::NoSpeech,
            ),
            (
                Err("transcription failed".into()),
                crate::control::PrintedTranscript::Failed("transcription failed".into()),
            ),
        ];
        for (result, expected) in cases {
            let (reply, printed) = crate::control::PrintReply::channel();
            let control = Arc::new(JobControl {
                print: Mutex::new(Some(reply)),
            });
            let mut last = Some(LastDictation::new("older".into(), false));
            let event = finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    remote_model: None,
                    control,
                    target: TranscriptionTarget::Translate,
                    result: Box::new(result),
                },
                &mut |text, _, _| panic!("translation pasted {text}"),
                &mut last,
                None,
                &mut PendingSend::default(),
            );
            assert!(matches!(
                event,
                WorkerEvent::Completed {
                    target: TranscriptionTarget::Translate,
                    ..
                }
            ));
            assert_eq!(printed.try_recv(), Ok(expected));
            assert!(printed.try_recv().is_err());
            assert_eq!(last.as_ref().map(LastDictation::text), Some("older"));
        }
        assert!(!TranscriptionTarget::Translate.may_retain_audio());
    }

    #[test]
    fn paste_last_reinserts_a_signed_dictation_standalone() {
        for (signed, expected) in [(true, "standalone"), (false, "continue")] {
            let mut last_transcript = Some(LastDictation::new(
                "we ship friday\nSent from Hex".to_string(),
                signed,
            ));
            let mut mode = None;
            let event = finish_output(
                OutputJob::Paste {
                    ticket: OutputTicket::for_test(1),
                    kind: PasteKind::LastTranscript,
                },
                &mut |text, paste_mode, _| {
                    assert_eq!(text, "we ship friday\nSent from Hex");
                    mode = Some(match paste_mode {
                        PasteMode::Standalone => "standalone",
                        PasteMode::Continue => "continue",
                        PasteMode::CopyOnly | PasteMode::Send | PasteMode::Return => "other",
                    });
                    Ok(text.to_owned())
                },
                &mut last_transcript,
                None,
                &mut PendingSend::default(),
            );

            assert!(matches!(event, WorkerEvent::Pasted { result: Ok(_), .. }));
            assert_eq!(mode, Some(expected));
        }
    }

    #[test]
    fn a_salvaged_dictation_is_copied_and_kept_for_paste_last_and_history() {
        // A normal salvage is processed before it is copied; a raw one is
        // copied as heard and recorded as raw history. Neither is pasted.
        for (target, kind) in [
            (TranscriptionTarget::CopyOnlyPaste, HistoryKind::Dictation),
            (TranscriptionTarget::RawCopyOnlyPaste, HistoryKind::Raw),
        ] {
            let directory = std::env::temp_dir().join(format!(
                "hex-parakeet-salvage-{}-{target:?}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory).unwrap();
            let history = History::new(crate::history::HistoryStore::open(
                directory.join("history.json"),
                crate::history::HistoryRetention::Week,
                crate::history::now_ms(),
            ));
            let text = "the part of the dictation the microphone heard";
            let mut pasted = None;
            let mut last_transcript = None;
            let event = finish_output(
                OutputJob::Completed {
                    ticket: OutputTicket::for_test(1),
                    job_id: DictationJobId(1),
                    remote_model: None,
                    control: Arc::new(JobControl::default()),
                    target,
                    result: Box::new(Ok(CompletedTranscript {
                        text: text.into(),
                        nothing: false,
                        raw: text.into(),
                        application: Some("Call".into()),
                        bundle_name: None,
                        return_to: None,
                        timings: JobTimings {
                            total_started: Instant::now(),
                            queue_ms: 0,
                            audio_ms: 4_000,
                            prepare_ms: 0,
                            inference_ms: 0,
                            send_gate: None,
                        },
                        processing: None,
                        recording: None,
                        paste_audio: None,
                    })),
                },
                &mut |pasted_text, mode, _| {
                    pasted = Some((pasted_text.to_string(), mode));
                    Ok(pasted_text.to_owned())
                },
                &mut last_transcript,
                Some(&history),
                &mut PendingSend::default(),
            );

            assert!(matches!(
                event,
                WorkerEvent::Completed {
                    result: Ok(ref completed),
                    ..
                } if completed.as_str() == text
            ));
            let (pasted_text, mode) = pasted.expect("the transcript reaches the clipboard");
            assert_eq!(pasted_text, text);
            assert!(
                matches!(mode, PasteMode::CopyOnly),
                "{target:?}: an interrupted dictation is copied, never pasted"
            );
            assert_eq!(
                last_transcript.as_ref().map(LastDictation::text),
                Some(text)
            );
            let entries = history.recent(1);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].kind, kind, "{target:?}");
            assert_eq!(entries[0].final_text, text);
            assert_eq!(entries[0].application.as_deref(), Some("Call"));
            let _ = std::fs::remove_dir_all(&directory);
        }
    }

    /// Labs › YOLO mode: Escape after the release keeps the paste and skips
    /// the Return, so History records a dictation rather than a send.
    #[test]
    fn escape_after_release_pastes_a_yolo_dictation_without_return() {
        use crate::dictation::yolo_mode::SendGate;
        // Escape, a moved app, and a cancel are `pending_return`'s tests;
        // here History tells a send from a dictation.
        let directory =
            std::env::temp_dir().join(format!("hex-parakeet-yolo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let history = History::new(crate::history::HistoryStore::open(
            directory.join("history.json"),
            crate::history::HistoryRetention::Week,
            crate::history::now_ms(),
        ));
        for sent in [false, true] {
            let mut completed = CompletedTranscript {
                text: "a long message".into(),
                nothing: false,
                raw: "a long message".into(),
                application: None,
                bundle_name: None,
                return_to: None,
                timings: JobTimings {
                    total_started: Instant::now(),
                    queue_ms: 0,
                    audio_ms: 3_000,
                    prepare_ms: 0,
                    inference_ms: 0,
                    send_gate: Some(SendGate::open_at(Instant::now())),
                },
                processing: None,
                recording: None,
                paste_audio: None,
            };
            record_history(&history, TranscriptionTarget::Paste, sent, &mut completed);
        }
        let kinds: Vec<_> = history
            .recent(2)
            .into_iter()
            .map(|entry| entry.kind)
            .collect();
        assert!(kinds.contains(&HistoryKind::Dictation) && kinds.contains(&HistoryKind::Send));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn parallel_processing_results_are_released_in_submission_order() {
        let mut outputs = OrderedOutputs::default();
        let job = |sequence| OutputJob::Paste {
            ticket: OutputTicket::for_test(sequence),
            kind: PasteKind::LastTranscript,
        };

        assert!(outputs.push(job(1)).is_empty());
        assert_eq!(
            outputs
                .push(job(0))
                .into_iter()
                .map(|job| job.sequence())
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            outputs
                .push(job(2))
                .into_iter()
                .map(|job| job.sequence())
                .collect::<Vec<_>>(),
            [2]
        );
    }

    #[test]
    fn ordered_waiting_outputs_remain_bounded_after_channel_drain() {
        let (output_sender, output_receiver) = mpsc::sync_channel(1);
        let (event_sender, events) = mpsc::channel();
        let event_sender = WakingSender::new(event_sender, ListenerWake::default());
        let worker = DictationWorker {
            inference_jobs: None,
            output_jobs: Some(output_sender),
            events,
            event_sender,
            state: Arc::new(Mutex::new(WorkerState {
                next_sequence: 1,
                jobs: BTreeSet::from([DictationJobId(0)]),
                pending_pastes: 0,
                skipped: BTreeSet::new(),
                return_to: None,
                started_by_shortcut: false,
                remote: None,
            })),
            inference_worker: None,
            processor_workers: Vec::new(),
            output_worker: None,
            remote_worker: Arc::new(Mutex::new(RemoteOwner::default())),
        };
        let mut ordered = OrderedOutputs::default();
        // Paste Last itself now names a live front app to paste into (#3737),
        // so this test of the output queue enqueues the paste as a build
        // without capture does, as the `OutputJob::Paste` docs say.
        let enqueue = || {
            worker.enqueue_paste(PasteKind::LastTranscript, |ticket| OutputJob::Paste {
                ticket,
                kind: PasteKind::LastTranscript,
            })
        };
        for _ in 1..MAX_PENDING_OUTPUTS {
            enqueue().unwrap();
            assert!(ordered.push(output_receiver.try_recv().unwrap()).is_empty());
        }
        assert_eq!(enqueue(), Err("dictation queue is full"));
        assert_eq!(ordered.waiting.len(), MAX_PENDING_OUTPUTS - 1);
        assert_eq!(
            worker.state.lock().unwrap().next_sequence,
            MAX_PENDING_OUTPUTS as u64
        );

        worker.state.lock().unwrap().jobs.remove(&DictationJobId(0));
        enqueue().unwrap();
        assert_eq!(
            output_receiver.try_recv().unwrap().sequence(),
            MAX_PENDING_OUTPUTS as u64
        );
    }
}
