//! What turns speech into text: the Soniox API key ([`super::api_key`]) and
//! Labs › Remote dictation's providers ([`remote`]), and the dictation
//! language choices Settings offers.

pub(super) mod remote;

use super::Ui;
use crate::app_settings::AppSettings;
use crate::transcription::models as transcription_models;

#[derive(Default)]
pub(super) struct Picker {
    /// Remote Dictation's Console, Custom API, and OpenCode state.
    pub(super) remote: remote::State,
    pub(super) api_key: super::api_key::State,
}

impl Picker {
    /// Whether dictation can reach a transcriber: a saved Soniox key, or a
    /// remote provider with a saved model. Catalog and session state stay on
    /// each provider's card, so this never reads the network.
    pub(super) fn selected_ready(&self, settings: &AppSettings) -> bool {
        if crate::app_settings::remote_transcription_enabled(settings) {
            return remote::selection_missing_reason(&settings.remote_transcription).is_none();
        }
        self.api_key.is_saved()
    }
}

/// Every dictation language Settings offers, Auto first, then by name.
pub(super) fn language_choices(ui: &Ui) -> Vec<&'static str> {
    let mut codes: Vec<&'static str> = transcription_models::LANGUAGES
        .iter()
        .map(|(code, _)| *code)
        .collect();
    if let Some(code) = transcription_models::known_language(&ui.settings.transcription.language)
        && !codes.contains(&code)
    {
        codes.push(code);
    }
    transcription_models::menu_order(&codes)
}

/// Saves the dictation language; the next recording uses it.
pub(super) fn choose_language(ui: &mut Ui, language: &str) {
    ui.open = None;
    if ui.settings.transcription.language != language {
        ui.update(|settings| settings.transcription.language = language.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_dictation_needs_a_saved_model_not_a_soniox_key() {
        let mut settings = AppSettings::default();
        settings.labs.remote_dictation = true;
        settings.remote_transcription.use_for.dictation = true;
        settings.remote_transcription.backend =
            crate::app_settings::RemoteTranscriptionBackend::Console;
        let picker = Picker {
            api_key: super::super::api_key::State::fixture(false),
            ..Default::default()
        };
        assert!(
            !picker.selected_ready(&settings),
            "Console without a saved model cannot dictate"
        );
        settings.remote_transcription.console.provider_key = "opencode".into();
        assert!(
            !picker.selected_ready(&settings),
            "a provider without a model cannot dictate"
        );
        settings.remote_transcription.console.model_id = "audio-general".into();
        assert!(
            picker.selected_ready(&settings),
            "Console does not need the Soniox key"
        );
        settings.remote_transcription.backend =
            crate::app_settings::RemoteTranscriptionBackend::OpencodeRemote;
        settings.remote_transcription.opencode_remote.provider_key = "opencode".into();
        settings.remote_transcription.opencode_remote.model_id = "audio-general".into();
        settings.remote_transcription.opencode_remote.base_url = "not a url".into();
        assert!(!picker.selected_ready(&settings));
    }
}
