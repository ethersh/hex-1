//! Live text notes for the Labs cards.

use crate::desktop::i18n::tr;
use crate::rune_ui::Ui;

/// Why live words can't show: a Remote dictation backend hears the whole
/// recording at once.
pub(super) fn remote_stream_note(ui: &Ui) -> Option<String> {
    crate::app_settings::remote_transcription_enabled(&ui.settings).then(|| {
        tr("Remote dictations finish as one clip; live words and Stop phrase need Soniox")
            .to_owned()
    })
}
