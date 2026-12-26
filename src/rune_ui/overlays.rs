//! The one modal sheet and the one anchored menu a window has open at a time.

/// The one modal sheet currently open over the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Modal {
    /// The Soniox API key.
    ApiKey,
    RemoteDictation,
    Explainer,
    SoundSets,
    Vocabulary,
    Calls,
    HistoryStats,
    /// General's Agent setup, from the Control with an agent card.
    AgentSetup,
    #[cfg(hex_capture)]
    RoutingRules,
}

/// The one anchored menu or popover that is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Menu {
    Microphone,
    /// The language of History's Transcribe again, for that run.
    HistoryAgain,
    /// The OpenCode thinking variant.
    Variant,
    /// The selected meeting's overflow menu.
    MeetingActions,
    /// The Recordings list's tag filter (Labs › Meeting tags).
    MeetingTagFilter,
    /// The language a meeting is transcribed again in.
    MeetingAgainLanguage,
    /// The calendars meeting reminders read.
    Calendars,
    /// The transformations a mode can add (the Modes pane).
    Transformations,
    /// How long annotations are kept (the Annotate pane).
    #[cfg(hex_capture)]
    CaptureRetention,
    /// A settings row's quiet select, by the row's key.
    Pick(&'static str),
    /// A detected call provider's policy, by its row.
    Call(usize),
}
