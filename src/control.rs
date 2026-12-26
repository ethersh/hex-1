//! `hex` control: the typed command/reply protocol an agent uses to drive the
//! one running Hex, the settings registry behind `hex settings`, and the CLI
//! client. Transports (the macOS local API's `POST /control`) only move
//! [`ControlRequest`]s and [`ControlResponse`]s; the app's host carries out
//! each command, and every rule shared between the window and the CLI lives
//! here or in the app's own setters.

pub mod cli;
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) mod dashboard;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod developer_control;
#[cfg(not(target_os = "macos"))]
pub(crate) mod host;
/// `hex meetings record|stop` and `hex status`'s meeting state, as the
/// state the app mirrors answers them.
pub(crate) mod meetings;
pub mod settings;
pub(crate) mod transcript_cli;

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::app_settings::{RemoteReadiness, RemoteTranscriptionBackend, RemoteUseFor};
use crate::dictation::vocabulary::{self, VocabularyEntry};

/// The wire version of [`ControlRequest`] and [`ControlResponse`]. A change
/// that breaks either shape increments it.
pub const CONTROL_VERSION: u32 = 7;

/// What a capture command does. Commands are idempotent: starting while
/// recording or stopping while idle changes nothing and succeeds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureAction {
    /// Start recording, locked as after a double tap: the shortcut or
    /// `stop` finishes it.
    Start,
    /// Finish the recording and transcribe it.
    Stop,
    /// Start when idle, otherwise stop.
    Toggle,
    /// Discard the recording: nothing is transcribed, pasted, or saved.
    /// Dictations already transcribing finish.
    Cancel,
}

/// What `hex capture` does (the `capture` experiment).
/// Idempotent like [`CaptureAction`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ScrawlCaptureAction {
    Start,
    /// End the capture and write its bundle in the background.
    Stop,
    /// End the capture and discard its bundle.
    Cancel,
    /// Stop the capture that records, else start one: for keybindings that
    /// fire on the press only (GNOME's custom shortcuts, #781).
    Toggle,
    Status,
    /// Export the last 15 s from the rolling clip buffer into a capture bundle
    /// (`labs.annotate_replay`, macOS 27+).
    Replay,
}

/// The window's panes, by the names `hex window show` takes.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Pane {
    Settings,
    #[value(alias = "replacements")]
    Modes,
    History,
    Meetings,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum ControlCommand {
    Status,
    Quit {
        #[serde(default)]
        force: bool,
    },
    Restart {
        #[serde(default)]
        force: bool,
    },
    Dictation {
        action: CaptureAction,
        /// `start` (macOS) and `stop`: answer with the transcript instead
        /// of pasting it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        print: bool,
        /// `start` and `toggle` only: the dictation this starts pastes the
        /// transcript as heard, skipping the Output pane's steps.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        raw: bool,
        /// `start` and `toggle` only (macOS): the dictation this starts
        /// records from this connected microphone ([`resolve_microphone`]);
        /// the saved `microphone` setting stays as it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mic: Option<String>,
    },
    PasteLast,
    /// Labs › Transform typed text (Linux): runs the focused field's text
    /// through its Output steps and replaces it, as its shortcut does.
    TypedText,
    /// Labs › Screenshots (macOS): the display under the pointer, or with
    /// `pick` the picker its shortcut opens.
    Screenshot {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pick: bool,
    },
    MeetingRecord {
        #[serde(default)]
        title: Option<String>,
    },
    /// Stop & Transcribe. With `id` (the id `hex status` and
    /// `hex meetings list --json` print), only that meeting: another one
    /// recording answers `meeting-mismatch` and keeps recording.
    MeetingStop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Labs › Mute the microphone while recording (macOS): leave the
    /// recording meeting's microphone out (`muted`) or bring it back; the
    /// call's audio keeps recording. With `id`, only that meeting: another
    /// one recording answers `meeting-mismatch`. Nothing recording answers
    /// `not-recording`.
    MeetingMicrophone {
        muted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    MeetingCopyLast,
    /// Move a finished meeting to the Trash, as the Meetings pane's Delete
    /// does: its exported Markdown and notes file, then its recording folder.
    MeetingDelete {
        /// The exact id `hex meetings list --json` prints.
        id: String,
    },
    /// Labs › Transcribe meetings again: transcribe finished or failed
    /// meeting `id` again from its saved audio, in `language` or
    /// dictation's. Answers once it is under way.
    MeetingRetranscribe {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    /// Stop meeting `id`'s run of Transcribe again; nothing changes.
    MeetingRetranscribeCancel {
        id: String,
    },
    /// Swap meeting `id`'s transcript with the one Transcribe again replaced.
    MeetingRestoreTranscript {
        id: String,
    },
    /// Labs › Import audio from the command line (macOS): import the audio
    /// file at absolute `path` as a meeting, as Meetings › Import audio…
    /// does. Answers with the new meeting's id once the import is under way.
    MeetingImport {
        path: std::path::PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Where the meeting sits in the list, in Unix milliseconds; the
        /// moment of import when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at_ms: Option<u64>,
    },
    SettingsGet {
        #[serde(default)]
        key: Option<String>,
    },
    SettingsSet {
        key: String,
        value: String,
    },
    /// Several settings at once, all or none (`hex settings apply`).
    SettingsApply {
        values: serde_json::Map<String, serde_json::Value>,
    },
    WindowShow {
        #[serde(default)]
        pane: Option<Pane>,
    },
    WindowHide,
    /// Replay the first-run onboarding in the window (dev, test, and local
    /// builds); settings, history, models, and permissions stay.
    OnboardingReset,
    HistoryClear,
    CheckForUpdates,
    /// Report Launch at Login, or turn it on or off.
    LaunchAtLogin {
        #[serde(default)]
        enabled: Option<bool>,
    },
    /// The shared vocabulary.
    VocabularyList,
    VocabularyAdd {
        term: String,
        #[serde(default)]
        sounds_like: Vec<String>,
    },
    VocabularyRemove {
        term: String,
    },
    /// A Scrawl capture (the `capture` experiment).
    ScrawlCapture {
        action: ScrawlCaptureAction,
    },
    /// The newest captures in the captures folder, newest first.
    ScrawlCaptureList {
        #[serde(default)]
        limit: Option<usize>,
    },
    /// One capture, by bundle name, path, or `latest`.
    ScrawlCaptureShow {
        capture: String,
    },
    /// Sends a capture to an OpenCode session: `to`, or where its route or
    /// its last send says.
    ScrawlCaptureSend {
        capture: String,
        #[serde(default)]
        to: Option<String>,
        /// Also save a rule sending the capture's site or app there (the
        /// newest routed capture only).
        #[serde(default)]
        always: bool,
    },
    /// Takes the newest send back while it can be undone.
    ScrawlCaptureUndo,
    /// What routing sees for a capture and what it decides. `ask_jev` asks
    /// Jev again (one call).
    ScrawlCaptureRoute {
        capture: String,
        #[serde(default)]
        ask_jev: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ControlRequest {
    pub version: u32,
    #[serde(flatten)]
    pub command: ControlCommand,
}

impl ControlRequest {
    pub fn new(command: ControlCommand) -> Self {
        Self {
            version: CONTROL_VERSION,
            command,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ControlReply {
    /// The command ran. `changed` is false when it was already so.
    Done {
        message: String,
        changed: bool,
        /// `meeting-record`: the recording's id, once it is confirmed
        /// recording (absent on a reply sent before then).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Status(Box<StatusReport>),
    Settings {
        settings: Vec<settings::SettingValue>,
    },
    Vocabulary {
        entries: Vec<VocabularyEntry>,
    },
    ScrawlCapture(Box<ScrawlCaptureReport>),
    ScrawlCaptures {
        captures: Vec<ScrawlCaptureSummary>,
    },
    ScrawlCaptureDetail(Box<ScrawlCaptureDetail>),
    ScrawlCaptureRoute {
        explanation: String,
    },
    /// `hex dictation start|stop --print` or `hex transcribe`: the
    /// transcript.
    Transcript {
        text: String,
    },
    Error {
        code: String,
        message: String,
    },
}

impl ControlReply {
    pub fn done(message: impl Into<String>) -> Self {
        Self::Done {
            message: message.into(),
            changed: true,
            id: None,
        }
    }

    /// A done reply naming what it acted on, such as the recording a
    /// `meeting-record` confirmed.
    pub fn done_with_id(message: impl Into<String>, id: impl Into<String>) -> Self {
        Self::Done {
            message: message.into(),
            changed: true,
            id: Some(id.into()),
        }
    }

    pub fn unchanged(message: impl Into<String>) -> Self {
        Self::Done {
            message: message.into(),
            changed: false,
            id: None,
        }
    }

    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<ControlError> for ControlReply {
    fn from(error: ControlError) -> Self {
        Self::error(error.code, error.message)
    }
}

/// `hex meetings delete`: the meeting module's typed answer as a reply, so
/// the refusal codes travel with the reply the wire and the CLI print.
pub fn meeting_deleted(
    answer: Result<crate::meeting::TrashedMeeting, crate::meeting::DeleteError>,
) -> ControlReply {
    match answer {
        Ok(meeting) => {
            ControlReply::done(format!("Deleted “{}”; moved to the Trash", meeting.title))
        }
        Err(error) => ControlReply::error(error.code(), error.message()),
    }
}

/// `hex meetings retranscribe` and `restore-transcript`: the meeting
/// module's answer as a reply, with its refusal code.
pub fn meeting_again(request: crate::meeting::retranscribe::Request) -> ControlReply {
    use crate::meeting::retranscribe::Request;
    let message = match &request {
        Request::Start {
            language: Some(language),
            ..
        } => format!(
            "Transcribing the meeting again in {}; Meetings shows its progress",
            crate::transcription::models::language_name(language)
        ),
        Request::Start { .. } => {
            "Transcribing the meeting again; Meetings shows its progress".to_string()
        }
        Request::Cancel(_) => "Stopped transcribing the meeting again".to_string(),
        Request::Restore(_) => "Restored the previous transcript".to_string(),
        Request::Dismiss(_) => String::new(),
    };
    match crate::meeting::retranscribe::perform_typed(request) {
        Ok(()) => ControlReply::done(message),
        Err(refusal) => ControlReply::error(refusal.code(), refusal.message()),
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ControlResponse {
    pub version: u32,
    #[serde(flatten)]
    pub reply: ControlReply,
}

impl From<ControlReply> for ControlResponse {
    fn from(reply: ControlReply) -> Self {
        Self {
            version: CONTROL_VERSION,
            reply,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScrawlCaptureState {
    #[default]
    Idle,
    Recording,
}

/// A `scrawl-capture` command's answer.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ScrawlCaptureReport {
    /// False when the command found nothing to do.
    pub changed: bool,
    pub state: ScrawlCaptureState,
    /// The recording capture's bundle, or the one `stop`/`cancel` just ended.
    pub bundle: Option<std::path::PathBuf>,
    pub elapsed_ms: Option<u64>,
    /// Stopped captures still transcribing or writing.
    #[serde(default)]
    pub finishing: Vec<std::path::PathBuf>,
    /// The most recent capture that finished, failed, or was cancelled.
    pub last: Option<ScrawlCaptureOutcome>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScrawlCaptureOutcome {
    pub bundle: std::path::PathBuf,
    /// done, failed, or cancelled.
    pub stage: String,
    pub words: Option<usize>,
    /// Spans of a written capture's audio that went missing.
    #[serde(default)]
    pub gaps: Option<usize>,
    /// Where a written capture's audio stops (ms on its clock), when Hex had
    /// to stop keeping it; the rest is silence.
    #[serde(default)]
    pub audio_stopped_at_ms: Option<u64>,
    /// Why a written capture has no transcript: `no_audio`, or the engine's
    /// reason.
    #[serde(default)]
    pub missing_transcript: Option<String>,
}

/// A capture on disk, as `hex capture list` shows it.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScrawlCaptureSummary {
    /// The bundle's folder name, which `show`, `send`, and `route` take.
    pub id: String,
    pub bundle: std::path::PathBuf,
    pub created_at_ms: u64,
    pub duration_ms: u64,
    /// `screen`, `window`, `area`, or `iphone`.
    pub mode: String,
    pub app: Option<String>,
    pub words: usize,
    /// The session it was sent to, if it was.
    pub sent_to: Option<ScrawlCaptureSession>,
    /// OpenCode didn't take its send yet; Hex retries it.
    #[serde(default)]
    pub queued: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScrawlCaptureSession {
    pub session: String,
    pub title: String,
}

/// `hex capture show`: a capture's summary with its words and files.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScrawlCaptureDetail {
    #[serde(flatten)]
    pub summary: ScrawlCaptureSummary,
    pub window_title: Option<String>,
    pub transcript: String,
    pub note: Option<String>,
    /// Why there is no transcript although there was audio.
    pub missing_transcript: Option<String>,
    /// Where the capture's audio stops (ms on its clock), when Hex had to
    /// stop keeping it; the rest is silence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_stopped_at_ms: Option<u64>,
    pub marks: usize,
    pub keyframes: usize,
    pub video: Option<std::path::PathBuf>,
    pub audio: Option<std::path::PathBuf>,
    pub contact_sheet: Option<std::path::PathBuf>,
}

/// A refused or failed command, with a stable code (see `docs/cli.md`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ControlError {
    pub code: &'static str,
    pub message: String,
}

impl ControlError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// How long `hex dictation start --print` waits for its recording to end
/// (its recording cap). A printing stop has no fixed deadline.
pub const PRINT_START_WAIT: Duration = Duration::from_secs(31 * 60);
/// How long the app may take to carry out any other control command.
const CONTROL_DEADLINE: Duration = Duration::from_secs(10);

impl ControlCommand {
    /// How long a transport waits for the app's answer to this command. None
    /// waits until the transcript, a cancelled/failed dictation, or a dropped
    /// reply; a printing start keeps its recording bound.
    pub fn deadline(&self) -> Option<Duration> {
        match self {
            Self::Dictation {
                action: CaptureAction::Start,
                print: true,
                ..
            } => Some(PRINT_START_WAIT + Duration::from_secs(5)),
            Self::Dictation { print: true, .. } => None,
            _ => Some(CONTROL_DEADLINE),
        }
    }
}

/// What a printing start or stop gets back from the listener once its
/// dictation finishes: the transcript, processed as a paste would be, or why
/// there is none. A printed transcript is never pasted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PrintedTranscript {
    Text(String),
    NoSpeech,
    /// The dictation was cancelled before delivery.
    Cancelled,
    /// The Linux and Windows listeners stop by themselves without a recording.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    NotRecording,
    Failed(String),
}

/// The channel a printing start or stop rides through the listener's queue.
/// One transcript can answer more than one command: a `stop --print` of a
/// print-only dictation joins the start's reply.
#[derive(Clone, Debug)]
pub enum PrintReply {
    Commands(Vec<SyncSender<PrintedTranscript>>),
    /// A private capture. A concurrent `stop --print` must not receive it.
    #[cfg(target_os = "macos")]
    Translation(u64),
}

impl PrintReply {
    pub fn channel() -> (Self, Receiver<PrintedTranscript>) {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        (Self::Commands(vec![sender]), receiver)
    }

    #[cfg(target_os = "macos")]
    pub fn is_translation(&self) -> bool {
        matches!(self, Self::Translation(_))
    }

    /// Answers both this reply's command and `other`'s with one transcript.
    pub fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Commands(mut replies), Self::Commands(extra)) => {
                replies.extend(extra);
                Self::Commands(replies)
            }
            #[cfg(target_os = "macos")]
            (private @ Self::Translation(_), command)
            | (command, private @ Self::Translation(_)) => {
                command.send(PrintedTranscript::NotRecording);
                private
            }
        }
    }

    /// Answers every waiting command; one that gave up is not told.
    pub fn send(self, transcript: PrintedTranscript) {
        match self {
            Self::Commands(replies) => {
                for reply in replies {
                    let _ = reply.send(transcript.clone());
                }
            }
            #[cfg(target_os = "macos")]
            Self::Translation(id) => crate::translate::transcript(id, transcript),
        }
    }
}

/// Shortcut events compare by kind; where a reply goes is not part of it.
impl PartialEq for PrintReply {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for PrintReply {}

/// Waits up to `wait` for a printing stop's transcript, or until the reply
/// arrives when there is no deadline (a remote request may take as long as
/// its provider needs). A dropped reply means the dictation was cancelled or
/// failed before it had text.
pub fn await_printed(
    receiver: &Receiver<PrintedTranscript>,
    wait: Option<Duration>,
) -> ControlReply {
    let received = match wait {
        Some(wait) => receiver.recv_timeout(wait),
        None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    match received {
        Ok(PrintedTranscript::Text(text)) => ControlReply::Transcript { text },
        Ok(PrintedTranscript::NoSpeech) => {
            ControlReply::error("no-speech", "no speech was recorded; nothing to print")
        }
        Ok(PrintedTranscript::Cancelled) => {
            ControlReply::error("failed", "the dictation was cancelled; nothing to print")
        }
        Ok(PrintedTranscript::NotRecording) => ControlReply::error(
            "not-recording",
            "dictation isn't recording; nothing to print",
        ),
        Ok(PrintedTranscript::Failed(error)) => {
            ControlReply::error("failed", format!("couldn't transcribe it: {error}"))
        }
        Err(RecvTimeoutError::Timeout) => ControlReply::error(
            "failed",
            match wait {
                Some(wait) => format!(
                    "no transcript within {} s; nothing was printed or pasted",
                    wait.as_secs()
                ),
                None => "no transcript arrived; nothing was printed or pasted".to_owned(),
            },
        ),
        Err(RecvTimeoutError::Disconnected) => ControlReply::error(
            "failed",
            "the dictation was cancelled or failed; nothing to print",
        ),
    }
}

/// The action a request asks for; `print` applies only to `start` and
/// `stop`, `raw` and `mic` only to `start` and `toggle`.
pub fn check_flags(
    action: CaptureAction,
    print: bool,
    raw: bool,
    mic: bool,
) -> Result<CaptureAction, ControlError> {
    if print && !matches!(action, CaptureAction::Start | CaptureAction::Stop) {
        return Err(ControlError::new(
            "invalid-value",
            "--print works only with `hex dictation start` and `hex dictation stop`",
        ));
    }
    if raw && !matches!(action, CaptureAction::Start | CaptureAction::Toggle) {
        return Err(ControlError::new(
            "invalid-value",
            "--raw works only with `hex dictation start` and `hex dictation toggle`",
        ));
    }
    if mic && !matches!(action, CaptureAction::Start | CaptureAction::Toggle) {
        return Err(ControlError::new(
            "invalid-value",
            "--mic works only with `hex dictation start` and `hex dictation toggle`",
        ));
    }
    Ok(action)
}

/// `hex dictation start --mic`: the connected microphone `requested` names,
/// exactly as Settings lists it, else ignoring case, else the only one whose
/// name contains it.
pub fn resolve_microphone(requested: &str, connected: &[String]) -> Result<String, ControlError> {
    let wanted = requested.trim();
    let lower = wanted.to_lowercase();
    let listed = || match connected {
        [] => "no microphone is connected".to_owned(),
        names => format!("connected: {}", names.join(", ")),
    };
    if wanted.is_empty() {
        return Err(ControlError::new(
            "invalid-value",
            format!("--mic needs a microphone name; {}", listed()),
        ));
    }
    let found = connected
        .iter()
        .find(|name| *name == wanted)
        .or_else(|| connected.iter().find(|name| name.to_lowercase() == lower));
    if let Some(name) = found {
        return Ok(name.clone());
    }
    let partial = connected
        .iter()
        .filter(|name| name.to_lowercase().contains(&lower))
        .collect::<Vec<_>>();
    match partial.as_slice() {
        [name] => Ok((*name).clone()),
        [] => Err(ControlError::new(
            "not-found",
            format!("no connected microphone is named “{wanted}”; {}", listed()),
        )),
        several => Err(ControlError::new(
            "invalid-value",
            format!(
                "“{wanted}” matches several microphones ({}); name one exactly",
                several
                    .iter()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

/// One request from a transport to the app's control host.
pub struct ControlCall {
    pub request: ControlRequest,
    pub reply: SyncSender<ControlResponse>,
}

/// Rejects a request from a `hex` built for another protocol version.
pub fn check_version(request: &ControlRequest) -> Result<(), ControlError> {
    if request.version == CONTROL_VERSION {
        return Ok(());
    }
    Err(version_mismatch(request.version.into()))
}

pub fn version_mismatch(version: u64) -> ControlError {
    ControlError::new(
        "version-mismatch",
        format!(
            "this hex speaks control version {version}, but the running Hex speaks \
             {CONTROL_VERSION}; use the hex inside the running app or restart Hex"
        ),
    )
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct StatusReport {
    pub app_version: String,
    pub pid: u32,
    /// The process's physical memory footprint, as Activity Monitor shows it.
    pub memory_footprint_bytes: Option<u64>,
    pub listener: ListenerReport,
    pub capture: CaptureReport,
    pub meeting: MeetingReport,
    pub model: ModelReport,
    pub features: FeatureReport,
    pub permissions: PermissionReport,
    pub window: WindowReport,
    /// current, checking, available, or unavailable.
    pub update: String,
    /// The Labs features turned on (`crate::labs`), by `hex labs` name.
    #[serde(default)]
    pub labs: Vec<String>,
    /// What this OS's Hex can do, by capability name (`rune_ui::platform`).
    /// A command for one it can't do answers `unsupported`.
    #[serde(default)]
    pub capabilities: std::collections::BTreeMap<String, bool>,
    /// Remote Dictation state when Labs › Remote dictation is available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteStatusReport>,
}

/// The selected remote backend, model, readiness, and explicit use_for routes
/// when Labs › Remote dictation is available.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RemoteStatusReport {
    pub backend: RemoteTranscriptionBackend,
    pub model: Option<String>,
    pub readiness: RemoteReadiness,
    pub use_for: RemoteUseFor,
}

/// `StatusReport::update` for an updater status.
pub fn update_label(status: &crate::desktop::host::DesktopUpdateStatus) -> &'static str {
    use crate::desktop::host::DesktopUpdateStatus;
    match status {
        DesktopUpdateStatus::Checking | DesktopUpdateStatus::Downloading => "checking",
        DesktopUpdateStatus::Available
        | DesktopUpdateStatus::ReadyToRestart
        | DesktopUpdateStatus::SwitchAvailable { .. }
        | DesktopUpdateStatus::PackageUpdate { .. } => "available",
        DesktopUpdateStatus::Unavailable
        | DesktopUpdateStatus::Managed
        | DesktopUpdateStatus::Failed => "unavailable",
        DesktopUpdateStatus::Current
        | DesktopUpdateStatus::SourceBuild
        | DesktopUpdateStatus::PackageManager => "current",
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ListenerReport {
    pub running: bool,
    pub status: String,
    /// What a Wayland shortcuts portal granted, in the desktop's own keys,
    /// including keys changed only in its settings (#723); empty elsewhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shortcuts: Vec<GrantedShortcutReport>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct GrantedShortcutReport {
    pub name: String,
    /// `None` when the desktop refused it or names no key.
    pub trigger: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureState {
    #[default]
    Idle,
    Recording,
    Transcribing,
    /// The listener did not answer in time.
    Unknown,
}

/// What is recording.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureKind {
    Dictation,
    /// A host-audio dictation through the local API (`POST /dictations`).
    Service,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CaptureReport {
    pub state: CaptureState,
    pub recording: Option<CaptureKind>,
    /// Accepted dictations still transcribing, processing, or pasting.
    pub pending_jobs: usize,
}

/// The listener's capture state, as it answers a status query.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CaptureSnapshot {
    pub recording: Option<CaptureKind>,
    pub pending_jobs: usize,
    /// No microphone is open: none was found, or the stream is reopening.
    pub microphone_unavailable: bool,
}

impl From<CaptureSnapshot> for CaptureReport {
    fn from(snapshot: CaptureSnapshot) -> Self {
        Self {
            state: if snapshot.recording.is_some() {
                CaptureState::Recording
            } else if snapshot.pending_jobs > 0 {
                CaptureState::Transcribing
            } else {
                CaptureState::Idle
            },
            recording: snapshot.recording,
            pending_jobs: snapshot.pending_jobs,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct MeetingReport {
    /// idle, starting, recording, stopping, or transcribing.
    pub state: String,
    /// The recording's meeting id (recording or stopping, and with Labs ›
    /// Meeting events for other apps transcribing), as
    /// `hex meetings list --json` prints it.
    pub id: Option<String>,
    pub title: Option<String>,
    pub elapsed_seconds: Option<u64>,
    /// While recording or stopping with Labs › Meeting status in the API
    /// on: when the recording started, in Unix epoch milliseconds, the same
    /// on every poll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<u64>,
    /// While `transcribing` with Labs › Meeting status in the API on: how
    /// much of the recording the final transcript has covered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<TranscriptionProgress>,
    /// While recording or stopping with Labs › Mute the microphone while
    /// recording on (macOS): whether the meeting's microphone is muted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphone_muted: Option<bool>,
}

/// The audio a meeting's final transcript has covered, out of what it reads
/// again after the stop (tracks the live transcript finished count for none).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct TranscriptionProgress {
    pub transcribed_ms: u64,
    pub total_ms: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ModelReport {
    pub id: String,
    pub name: String,
    pub language: String,
    /// Whether a Soniox API key is saved. Never the key.
    #[serde(default)]
    pub api_key: bool,
}

impl ModelReport {
    pub fn saved(selection: &crate::transcription::models::TranscriptionSelection) -> Self {
        Self {
            id: selection.model.as_str().into(),
            name: selection.model.name().into(),
            language: selection.language.clone(),
            api_key: crate::soniox::key::is_saved(),
        }
    }
}

/// The transcription `model` (Soniox, by default) and `language` (the saved
/// one, by default) name.
pub fn model_selection(
    settings: &crate::app_settings::AppSettings,
    model: Option<&str>,
    language: Option<&str>,
) -> Result<crate::transcription::models::TranscriptionSelection, ControlError> {
    let mut selection = settings.transcription.clone();
    if let Some(model) = model {
        selection.model = model.parse().map_err(|_| {
            ControlError::new(
                "unknown-model",
                format!("unknown model `{model}`; Hex transcribes with `soniox`"),
            )
        })?;
    }
    if let Some(language) = language {
        selection.language = language.trim().to_ascii_lowercase();
    }
    crate::transcription::models::validate(&selection)
        .map_err(|error| ControlError::new("invalid-value", error.to_string()))?;
    Ok(selection)
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct FeatureReport {
    pub meetings: bool,
    pub release_microphone_while_idle: bool,
    pub history_retention: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct PermissionReport {
    /// Every permission granted and a Soniox API key saved.
    pub ready: bool,
    /// ready, needs-request, needs-settings, or needs-restart.
    pub microphone: String,
    pub accessibility: String,
    pub transcription_model: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct WindowReport {
    pub open: bool,
    pub pane: Option<String>,
}

/// Refuses to stop Hex while it records, unless forced. `capture` is the
/// listener's answer (idle when no listener runs or setup gates it); a
/// listener that couldn't answer might be recording, so it refuses too.
pub fn check_quit(
    meeting: &MeetingReport,
    capture: Result<CaptureSnapshot, ControlError>,
    force: bool,
) -> Result<(), ControlError> {
    if force {
        return Ok(());
    }
    if meeting.state != "idle" {
        // A stop under way has nothing to stop, and a transcription has
        // already begun: both finish before Hex can quit with them saved.
        let advice = if matches!(meeting.state.as_str(), "stopping" | "transcribing") {
            "wait for it to finish, or pass --force"
        } else {
            "stop it first (`hex meetings stop`) or pass --force"
        };
        return Err(ControlError::new(
            "meeting-active",
            format!("a meeting is {}; {advice}", meeting.state),
        ));
    }
    match capture {
        Ok(capture) if capture.recording.is_some() || capture.pending_jobs > 0 => {
            Err(ControlError::new(
                "busy",
                "a dictation is recording or transcribing; wait for it or pass --force",
            ))
        }
        Ok(_) => Ok(()),
        Err(error) => Err(ControlError::new(
            "busy",
            format!(
                "couldn't confirm nothing is recording ({}); try again or pass --force",
                error.message
            ),
        )),
    }
}

/// Carries out `hex vocabulary add|remove` on the saved list. The reply's
/// `changed` says whether the list needs saving.
pub fn edit_vocabulary(
    list: &mut Vec<VocabularyEntry>,
    command: &ControlCommand,
) -> Result<ControlReply, ControlError> {
    let invalid = |message: String| ControlError::new("invalid-value", message);
    match command {
        ControlCommand::VocabularyAdd { term, sounds_like } => {
            let sounds_like: Vec<String> = sounds_like
                .iter()
                .flat_map(|spellings| vocabulary::parse_sounds_like(spellings))
                .collect();
            let existed = vocabulary::contains(list, term);
            Ok(
                match vocabulary::add(list, term, &sounds_like).map_err(invalid)? {
                    false => ControlReply::unchanged(format!(
                        "“{}” is already in the vocabulary",
                        term.trim()
                    )),
                    true if existed => {
                        ControlReply::done(format!("Added spellings to “{}”", term.trim()))
                    }
                    true => ControlReply::done(format!("Added “{}”", term.trim())),
                },
            )
        }
        ControlCommand::VocabularyRemove { term } => Ok(if vocabulary::remove(list, term) {
            ControlReply::done(format!("Removed “{}”", term.trim()))
        } else {
            ControlReply::unchanged(format!("“{}” isn't in the vocabulary", term.trim()))
        }),
        _ => Err(ControlError::new("internal", "not a vocabulary edit")),
    }
}

/// Process memory footprint on macOS; `None` where unmeasured.
pub fn memory_footprint() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: rusage_info_v4 is plain data that proc_pid_rusage fills.
        let mut info = unsafe { std::mem::zeroed::<libc::rusage_info_v4>() };
        // SAFETY: the pointer refers to a live, correctly sized buffer.
        let status = unsafe {
            libc::proc_pid_rusage(
                std::process::id() as i32,
                libc::RUSAGE_INFO_V4,
                (&mut info as *mut libc::rusage_info_v4).cast(),
            )
        };
        (status == 0).then_some(info.ri_phys_footprint)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn a_printing_stop_cannot_read_a_translation() {
        let (stop, receiver) = PrintReply::channel();
        let destination = PrintReply::Translation(17).join(stop);
        assert!(matches!(destination, PrintReply::Translation(17)));
        assert_eq!(receiver.try_recv(), Ok(PrintedTranscript::NotRecording));
    }

    #[test]
    fn a_printing_stop_answers_through_its_reply_channel() {
        let wait = Duration::from_millis(50);
        let (reply, printed) = PrintReply::channel();
        reply.send(PrintedTranscript::Text("Ship it.".into()));
        assert_eq!(
            await_printed(&printed, Some(wait)),
            ControlReply::Transcript {
                text: "Ship it.".into()
            }
        );
        let (reply, printed) = PrintReply::channel();
        reply.send(PrintedTranscript::NoSpeech);
        assert!(matches!(
            await_printed(&printed, Some(wait)),
            ControlReply::Error { code, .. } if code == "no-speech"
        ));
        // A dictation cancelled or failed before it had text drops the reply.
        let (reply, printed) = PrintReply::channel();
        drop(reply);
        assert!(matches!(
            await_printed(&printed, Some(wait)),
            ControlReply::Error { code, .. } if code == "failed"
        ));
        let (_reply, printed) = PrintReply::channel();
        assert!(matches!(
            await_printed(&printed, Some(wait)),
            ControlReply::Error { code, .. } if code == "failed"
        ));
        // A joined reply answers every waiting command with one transcript.
        let (start, started) = PrintReply::channel();
        let (stop, stopped) = PrintReply::channel();
        start
            .join(stop)
            .send(PrintedTranscript::Text("Ship it.".into()));
        for printed in [&started, &stopped] {
            assert_eq!(
                await_printed(printed, Some(wait)),
                ControlReply::Transcript {
                    text: "Ship it.".into()
                }
            );
        }
        // Both start and stop print; toggle and cancel take no flag.
        assert!(check_flags(CaptureAction::Start, true, false, false).is_ok());
        assert!(check_flags(CaptureAction::Start, true, true, false).is_ok());
        assert!(check_flags(CaptureAction::Stop, true, false, false).is_ok());
        assert!(check_flags(CaptureAction::Toggle, true, false, false).is_err());
        assert!(check_flags(CaptureAction::Cancel, true, false, false).is_err());
        assert!(check_flags(CaptureAction::Toggle, false, true, false).is_ok());
        assert!(check_flags(CaptureAction::Stop, false, true, false).is_err());
        // A printing start waits for the dictation, not for a paste. A
        // printing stop has no deadline: a remote request may take as long
        // as the provider needs.
        assert_eq!(
            ControlCommand::Dictation {
                action: CaptureAction::Start,
                print: true,
                raw: false,
                mic: None,
            }
            .deadline(),
            Some(PRINT_START_WAIT + Duration::from_secs(5))
        );
        assert_eq!(
            ControlCommand::Dictation {
                action: CaptureAction::Stop,
                print: true,
                raw: false,
                mic: None,
            }
            .deadline(),
            None
        );
        assert_eq!(
            serde_json::from_str::<ControlRequest>(&format!(
                r#"{{"version":{CONTROL_VERSION},"command":"dictation","action":"stop"}}"#
            ))
            .unwrap()
            .command,
            ControlCommand::Dictation {
                action: CaptureAction::Stop,
                print: false,
                raw: false,
                mic: None,
            }
        );
    }

    /// `cancel` discards the recording, and takes neither flag.
    #[test]
    fn cancel_parses_and_takes_no_flags() {
        let cancel = serde_json::from_str::<ControlRequest>(&format!(
            r#"{{"version":{CONTROL_VERSION},"command":"dictation","action":"cancel"}}"#
        ))
        .unwrap();
        let ControlCommand::Dictation { action, .. } = cancel.command else {
            panic!("a dictation command");
        };
        assert_eq!(action, CaptureAction::Cancel);
        assert_eq!(
            check_flags(action, false, false, false),
            Ok(CaptureAction::Cancel)
        );
        assert!(check_flags(action, true, false, false).is_err());
        assert!(check_flags(action, false, true, false).is_err());
    }

    /// `--mic` rides only with a start, and an older request without it
    /// still parses.
    #[test]
    fn dictation_mic_is_an_optional_start_field() {
        assert!(check_flags(CaptureAction::Start, false, false, true).is_ok());
        assert!(check_flags(CaptureAction::Start, true, true, true).is_ok());
        assert!(check_flags(CaptureAction::Toggle, false, false, true).is_ok());
        assert!(check_flags(CaptureAction::Stop, false, false, true).is_err());
        assert!(check_flags(CaptureAction::Cancel, false, false, true).is_err());
        let start = ControlCommand::Dictation {
            action: CaptureAction::Start,
            print: false,
            raw: false,
            mic: Some("Shure MV7".into()),
        };
        assert_eq!(
            serde_json::to_value(ControlRequest::new(start.clone())).unwrap(),
            serde_json::json!({"version": CONTROL_VERSION, "command": "dictation",
                "action": "start", "mic": "Shure MV7"}),
        );
        round_trip_request(start);
    }

    #[test]
    fn a_mic_resolves_exactly_then_by_case_then_by_a_unique_part() {
        let connected = [
            "MacBook Pro Microphone".to_owned(),
            "Shure MV7".to_owned(),
            "USB Audio Device".to_owned(),
            "USB Audio Device 2".to_owned(),
        ];
        let resolve = |requested| resolve_microphone(requested, &connected);
        assert_eq!(resolve("Shure MV7").unwrap(), "Shure MV7");
        assert_eq!(resolve("shure mv7").unwrap(), "Shure MV7");
        assert_eq!(resolve(" shure ").unwrap(), "Shure MV7");
        assert_eq!(resolve("macbook").unwrap(), "MacBook Pro Microphone");
        // An exact name wins over the longer names that contain it.
        assert_eq!(resolve("usb audio device").unwrap(), "USB Audio Device");
        let several = resolve("usb").unwrap_err();
        assert_eq!(several.code, "invalid-value");
        assert!(
            several.message.contains("USB Audio Device 2"),
            "{}",
            several.message
        );
        let missing = resolve("Yeti").unwrap_err();
        assert_eq!(missing.code, "not-found");
        assert!(
            missing
                .message
                .contains("connected: MacBook Pro Microphone, Shure MV7"),
            "{}",
            missing.message
        );
        assert_eq!(resolve("").unwrap_err().code, "invalid-value");
        assert!(
            resolve_microphone("Yeti", &[])
                .unwrap_err()
                .message
                .contains("no microphone is connected")
        );
    }

    fn round_trip_request(command: ControlCommand) {
        let request = ControlRequest::new(command);
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<ControlRequest>(&json).unwrap(),
            request
        );
    }

    #[test]
    fn every_command_round_trips() {
        for command in [
            ControlCommand::Status,
            ControlCommand::Quit { force: true },
            ControlCommand::Restart { force: false },
            ControlCommand::Dictation {
                action: CaptureAction::Toggle,
                print: false,
                raw: false,
                mic: None,
            },
            ControlCommand::Dictation {
                action: CaptureAction::Stop,
                print: true,
                raw: false,
                mic: None,
            },
            ControlCommand::Dictation {
                action: CaptureAction::Start,
                print: false,
                raw: true,
                mic: None,
            },
            ControlCommand::PasteLast,
            ControlCommand::TypedText,
            ControlCommand::Screenshot { pick: false },
            ControlCommand::Screenshot { pick: true },
            ControlCommand::MeetingRecord {
                title: Some("Design sync".into()),
            },
            ControlCommand::MeetingStop { id: None },
            ControlCommand::MeetingStop {
                id: Some("1790000500000-1002".into()),
            },
            ControlCommand::MeetingMicrophone {
                muted: true,
                id: None,
            },
            ControlCommand::MeetingMicrophone {
                muted: false,
                id: Some("1790000500000-1002".into()),
            },
            ControlCommand::MeetingCopyLast,
            ControlCommand::MeetingDelete {
                id: "1790000500000-1002".into(),
            },
            ControlCommand::MeetingRetranscribe {
                id: "1790000500000-1002".into(),
                language: Some("nl".into()),
            },
            ControlCommand::MeetingRetranscribeCancel {
                id: "1790000500000-1002".into(),
            },
            ControlCommand::MeetingRestoreTranscript {
                id: "1790000500000-1002".into(),
            },
            ControlCommand::MeetingImport {
                path: "/Users/someone/Recordings/standup.m4a".into(),
                title: Some("Weekly standup".into()),
                started_at_ms: Some(1_790_000_500_000),
            },
            ControlCommand::SettingsGet { key: None },
            ControlCommand::SettingsSet {
                key: "release_microphone_while_idle".into(),
                value: "on".into(),
            },
            ControlCommand::SettingsApply {
                values: serde_json::Map::from_iter([("sound_effects".into(), false.into())]),
            },
            ControlCommand::WindowShow {
                pane: Some(Pane::History),
            },
            ControlCommand::WindowHide,
            ControlCommand::OnboardingReset,
            ControlCommand::HistoryClear,
            ControlCommand::CheckForUpdates,
            ControlCommand::LaunchAtLogin {
                enabled: Some(true),
            },
            ControlCommand::VocabularyList,
            ControlCommand::VocabularyAdd {
                term: "cappuccino".into(),
                sounds_like: vec!["capuchin".into()],
            },
            ControlCommand::VocabularyRemove {
                term: "cappuccino".into(),
            },
        ] {
            round_trip_request(command);
        }
        let request: ControlRequest = serde_json::from_str(&format!(
            r#"{{"version":{CONTROL_VERSION},"command":"vocabulary-add","term":"Rune"}}"#
        ))
        .unwrap();
        assert_eq!(
            request.command,
            ControlCommand::VocabularyAdd {
                term: "Rune".into(),
                sounds_like: vec![],
            }
        );
    }

    #[test]
    fn vocabulary_edits_report_whether_they_changed_the_list() {
        let add = |term: &str, sounds_like: &[&str]| ControlCommand::VocabularyAdd {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|&text| text.into()).collect(),
        };
        let remove = |term: &str| ControlCommand::VocabularyRemove { term: term.into() };
        let mut list = Vec::new();
        assert_eq!(
            edit_vocabulary(&mut list, &add("cappuccino", &["capuchin, cap a chino"])).unwrap(),
            ControlReply::done("Added “cappuccino”")
        );
        assert_eq!(list[0].sounds_like, ["capuchin", "cap a chino"]);
        assert_eq!(
            edit_vocabulary(&mut list, &add("Cappuccino", &[])).unwrap(),
            ControlReply::unchanged("“Cappuccino” is already in the vocabulary")
        );
        assert_eq!(
            edit_vocabulary(&mut list, &add("cappuccino", &["cap you chino"])).unwrap(),
            ControlReply::done("Added spellings to “cappuccino”")
        );
        assert_eq!(
            edit_vocabulary(&mut list, &add(" ", &[])).unwrap_err().code,
            "invalid-value"
        );
        assert_eq!(
            edit_vocabulary(&mut list, &remove("CAPPUCCINO")).unwrap(),
            ControlReply::done("Removed “CAPPUCCINO”")
        );
        assert_eq!(
            edit_vocabulary(&mut list, &remove("cappuccino")).unwrap(),
            ControlReply::unchanged("“cappuccino” isn't in the vocabulary")
        );
        assert!(list.is_empty());
    }

    #[test]
    fn requests_are_flat_and_versioned() {
        let json = serde_json::to_value(ControlRequest::new(ControlCommand::MeetingRecord {
            title: Some("Standup".into()),
        }))
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"version": CONTROL_VERSION, "command": "meeting-record",
                "title": "Standup"})
        );
        // A plain stop stays as it was; one naming a meeting adds its id.
        let stop: ControlRequest = serde_json::from_value(
            serde_json::json!({"version": CONTROL_VERSION, "command": "meeting-stop"}),
        )
        .unwrap();
        assert_eq!(stop.command, ControlCommand::MeetingStop { id: None });
        assert_eq!(
            serde_json::to_value(ControlRequest::new(ControlCommand::MeetingStop {
                id: None
            }))
            .unwrap(),
            serde_json::json!({"version": CONTROL_VERSION, "command": "meeting-stop"})
        );
        // A meeting delete names its id, and nothing else.
        let json = serde_json::to_value(ControlRequest::new(ControlCommand::MeetingDelete {
            id: "1790000500000-1002".into(),
        }))
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"version": CONTROL_VERSION, "command": "meeting-delete",
                "id": "1790000500000-1002"})
        );
        // Optional fields may be left out.
        let request: ControlRequest = serde_json::from_str(&format!(
            r#"{{"version":{CONTROL_VERSION},"command":"quit"}}"#
        ))
        .unwrap();
        assert_eq!(request.command, ControlCommand::Quit { force: false });
        assert!(
            serde_json::from_str::<ControlRequest>(&format!(
                r#"{{"version":{CONTROL_VERSION},"command":"x"}}"#
            ))
            .is_err()
        );
        let capture: ControlRequest = serde_json::from_str(&format!(
            r#"{{"version":{CONTROL_VERSION},"command":"scrawl-capture","action":"stop"}}"#
        ))
        .unwrap();
        assert_eq!(
            capture.command,
            ControlCommand::ScrawlCapture {
                action: ScrawlCaptureAction::Stop
            }
        );
        let send: ControlRequest = serde_json::from_str(&format!(
            r#"{{"version":{CONTROL_VERSION},"command":"scrawl-capture-send","capture":"latest"}}"#
        ))
        .unwrap();
        assert_eq!(
            send.command,
            ControlCommand::ScrawlCaptureSend {
                capture: "latest".into(),
                to: None,
                always: false,
            }
        );
    }

    #[test]
    fn deleting_a_meeting_answers_its_refusal_code() {
        let deleted = meeting_deleted(Ok(crate::meeting::TrashedMeeting {
            id: "1790000500000-1002".into(),
            title: "Design sync".into(),
            markdown: true,
        }));
        assert_eq!(
            deleted,
            ControlReply::done("Deleted “Design sync”; moved to the Trash")
        );
        for (refusal, code) in [
            (crate::meeting::DeleteRefusal::Unknown, "not-found"),
            (
                crate::meeting::DeleteRefusal::Recording,
                "meeting-recording",
            ),
            (
                crate::meeting::DeleteRefusal::Transcribing,
                "meeting-transcribing",
            ),
            (crate::meeting::DeleteRefusal::Notes, "meeting-notes"),
            (
                crate::meeting::DeleteRefusal::FinalPending,
                "meeting-final-pending",
            ),
            (crate::meeting::DeleteRefusal::Busy, "busy"),
        ] {
            assert_eq!(
                meeting_deleted(Err(refusal.into())),
                ControlReply::error(code, refusal.message()),
                "{refusal:?}"
            );
        }
    }

    #[test]
    fn done_names_an_id_only_when_it_has_one() {
        let plain = ControlResponse::from(ControlReply::done("Started"));
        let plain = serde_json::to_value(plain).unwrap();
        assert_eq!(plain.get("id"), None);
        let named = serde_json::to_value(ControlResponse::from(ControlReply::done_with_id(
            "Recording “Design sync”",
            "1790000500000-1002",
        )))
        .unwrap();
        assert_eq!(named["id"], "1790000500000-1002");
        assert_eq!(named["changed"], true);
        let old: ControlResponse = serde_json::from_value(serde_json::json!(
            {"version": CONTROL_VERSION, "status": "done", "message": "Started", "changed": true}
        ))
        .unwrap();
        assert_eq!(old.reply, ControlReply::done("Started"));
    }

    #[test]
    fn every_reply_round_trips() {
        for reply in [
            ControlReply::done("Started dictation"),
            ControlReply::unchanged("Already recording"),
            ControlReply::done_with_id("Recording “Design sync”", "1790000500000-1002"),
            ControlReply::Status(Box::default()),
            ControlReply::Settings {
                settings: vec![settings::SettingValue {
                    key: "sound_effects".into(),
                    value: serde_json::json!(true),
                    kind: "bool".into(),
                    choices: vec![],
                    writable: true,
                    about: "Play tones".into(),
                    available: true,
                }],
            },
            ControlReply::Vocabulary {
                entries: vec![VocabularyEntry {
                    term: "cappuccino".into(),
                    sounds_like: vec!["capuchin".into()],
                }],
            },
            ControlReply::ScrawlCapture(Box::new(ScrawlCaptureReport {
                changed: true,
                state: ScrawlCaptureState::Idle,
                bundle: Some("/tmp/1.capture".into()),
                elapsed_ms: None,
                finishing: vec!["/tmp/1.capture".into()],
                last: Some(ScrawlCaptureOutcome {
                    bundle: "/tmp/0.capture".into(),
                    stage: "done".into(),
                    words: Some(3),
                    gaps: Some(1),
                    audio_stopped_at_ms: None,
                    missing_transcript: None,
                }),
            })),
            ControlReply::ScrawlCaptures {
                captures: vec![ScrawlCaptureSummary {
                    id: "1.scrawl".into(),
                    sent_to: Some(ScrawlCaptureSession {
                        session: "ses_1".into(),
                        title: "Hex".into(),
                    }),
                    ..ScrawlCaptureSummary::default()
                }],
            },
            ControlReply::ScrawlCaptureDetail(Box::new(ScrawlCaptureDetail {
                summary: ScrawlCaptureSummary {
                    id: "1.scrawl".into(),
                    words: 3,
                    ..ScrawlCaptureSummary::default()
                },
                transcript: "make it blue".into(),
                video: Some("/tmp/1.scrawl/video.mp4".into()),
                ..ScrawlCaptureDetail::default()
            })),
            ControlReply::ScrawlCaptureRoute {
                explanation: "Capture   1.scrawl".into(),
            },
            ControlReply::Transcript {
                text: "Ship it.".into(),
            },
            ControlReply::error("busy", "Hex is busy"),
        ] {
            let response = ControlResponse::from(reply);
            let json = serde_json::to_string(&response).unwrap();
            assert_eq!(
                serde_json::from_str::<ControlResponse>(&json).unwrap(),
                response
            );
        }
        let json = serde_json::to_value(ControlResponse::from(ControlReply::Transcript {
            text: "Ship it.".into(),
        }))
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"version": CONTROL_VERSION, "status": "transcript",
                "text": "Ship it."})
        );
        let json =
            serde_json::to_value(ControlResponse::from(ControlReply::error("busy", "x"))).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"version": CONTROL_VERSION, "status": "error", "code": "busy",
                "message": "x"})
        );
    }

    #[test]
    fn a_request_from_another_version_is_refused() {
        let mut request = ControlRequest::new(ControlCommand::Status);
        assert!(check_version(&request).is_ok());
        request.version = 99;
        assert_eq!(
            check_version(&request).unwrap_err().code,
            "version-mismatch"
        );
    }

    #[test]
    fn quitting_waits_for_recordings_unless_forced() {
        let idle = MeetingReport {
            state: "idle".into(),
            ..Default::default()
        };
        let recording = MeetingReport {
            state: "recording".into(),
            ..Default::default()
        };
        let quiet = || Ok(CaptureSnapshot::default());
        assert!(check_quit(&idle, quiet(), false).is_ok());
        assert_eq!(
            check_quit(&recording, quiet(), false).unwrap_err().code,
            "meeting-active"
        );
        // A stop under way still holds the recorder, and a transcription has
        // nothing left to stop: both wait rather than name a stop.
        for waiting in ["stopping", "transcribing"] {
            let state = MeetingReport {
                state: waiting.into(),
                ..Default::default()
            };
            let refusal = check_quit(&state, quiet(), false).unwrap_err();
            assert_eq!(refusal.code, "meeting-active");
            assert!(refusal.message.contains("wait for it to finish"));
        }
        assert!(check_quit(&recording, quiet(), true).is_ok());
        let busy = CaptureSnapshot {
            recording: None,
            pending_jobs: 1,
            microphone_unavailable: false,
        };
        assert_eq!(check_quit(&idle, Ok(busy), false).unwrap_err().code, "busy");
        // A listener that can't answer may be recording: only --force quits.
        let unanswered = || {
            Err(ControlError::new(
                "unavailable",
                "the listener didn't answer",
            ))
        };
        assert_eq!(
            check_quit(&idle, unanswered(), false).unwrap_err().code,
            "busy"
        );
        assert!(check_quit(&idle, unanswered(), true).is_ok());
    }

    #[test]
    fn capture_reports_derive_their_state() {
        let report = CaptureReport::from(CaptureSnapshot {
            recording: Some(CaptureKind::Dictation),
            pending_jobs: 2,
            microphone_unavailable: false,
        });
        assert_eq!(report.state, CaptureState::Recording);
        let report = CaptureReport::from(CaptureSnapshot {
            recording: None,
            pending_jobs: 2,
            microphone_unavailable: true,
        });
        assert_eq!(report.state, CaptureState::Transcribing);
    }
}
