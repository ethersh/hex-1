//! What a dictation's Soniox stream is told: the language, and the words the
//! person has taught Hex.

use crate::dictation::vocabulary;
use crate::soniox::StreamOptions;
use crate::transcription::models::{AUTO_LANGUAGE, TranscriptionSelection};

/// The options for a dictation in `selection`: the focused mode's vocabulary,
/// then the shared list, then `screen_terms`.
pub(crate) fn options(
    selection: &TranscriptionSelection,
    screen_terms: &[String],
) -> StreamOptions {
    let terms = vocabulary::dictation_terms(screen_terms);
    let mut options = StreamOptions::new(&selection.language, terms);
    // Labs › Only my languages.
    if selection.language == AUTO_LANGUAGE
        && let Some(languages) = crate::labs::auto_languages()
    {
        options.languages = languages;
    }
    options
}

/// [`options`] for the capture recording now, with the words its screen read
/// found.
pub(crate) fn options_now() -> StreamOptions {
    let (_, selection) = crate::app_settings::transcription_selection();
    options(&selection, &crate::dictation::screen_vocabulary::live())
}
