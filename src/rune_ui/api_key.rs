//! The Soniox API key: General's row, the sheet it opens, and the form the
//! first run shows until a key is saved. The key goes straight from the
//! masked field to the Keychain (`soniox::key`) and is never shown again.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};
use zeroize::Zeroize as _;

use super::controls::{
    ButtonKind, DESCRIPTION, METRICS, ModalWidth, Paint, PushSize as _, button, icon_described_row,
    modal_panel, modal_sheet, value_button,
};
use super::{Modal, Ui};
use crate::desktop::i18n::tr;
use crate::soniox::{self, key};

const FIELD_WIDTH: f32 = 360.0;

#[derive(Default)]
pub(super) struct State {
    pub(super) edit: TextEdit,
    error: Option<String>,
    saving: Option<Receiver<Result<(), String>>>,
    /// Whether a key is saved, for fixtures; live windows ask the Keychain.
    pub(super) saved: Option<bool>,
}

impl State {
    #[cfg(test)]
    pub(super) fn fixture(saved: bool) -> Self {
        Self {
            saved: Some(saved),
            ..Self::default()
        }
    }

    pub(super) fn is_saved(&self) -> bool {
        self.saved.unwrap_or_else(key::is_saved)
    }

    fn forget_entry(&mut self) {
        self.edit.text.zeroize();
        self.edit = TextEdit::default();
        self.error = None;
    }
}

/// Whether Hex can't listen because no key is saved. Fixtures that don't say
/// never claim it.
pub(super) fn missing(ui: &Ui) -> bool {
    if crate::app_settings::remote_transcription_enabled(&ui.settings) {
        return false;
    }
    (ui.live() || ui.picker.api_key.saved.is_some()) && !ui.picker.api_key.is_saved()
}

pub(super) fn open(ui: &mut Ui) {
    ui.picker.api_key.forget_entry();
    ui.open_modal(Modal::ApiKey);
}

fn close(ui: &mut Ui) {
    ui.close_modal_if(Modal::ApiKey);
}

pub(super) fn on_close(ui: &mut Ui) {
    ui.picker.api_key.forget_entry();
}

/// Saves the entered key off the UI thread: the Keychain may ask first.
fn save(ui: &mut Ui) {
    if !key::is_plausible(&ui.picker.api_key.edit.text) {
        ui.picker.api_key.error = Some(tr("That doesn't look like an API key").to_owned());
        return;
    }
    let entered = zeroize::Zeroizing::new(ui.picker.api_key.edit.text.clone());
    store(ui, move || key::save(&entered));
}

fn remove(ui: &mut Ui) {
    store(ui, || key::save(""));
}

fn store(ui: &mut Ui, work: impl FnOnce() -> Result<(), soniox::Error> + Send + 'static) {
    if !ui.live() || ui.picker.api_key.saving.is_some() {
        return;
    }
    ui.picker.api_key.error = None;
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let _ = sender.send(work().map_err(|error| error.to_string()));
    });
    ui.picker.api_key.saving = Some(receiver);
}

/// Adopts a finished save; true when something changed.
pub(super) fn poll(ui: &mut Ui) -> bool {
    let state = &mut ui.picker.api_key;
    let Some(receiver) = &state.saving else {
        return false;
    };
    let result = match receiver.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err(tr("Couldn't save the key").to_owned()),
    };
    state.saving = None;
    match result {
        Ok(()) => {
            state.forget_entry();
            close(ui);
        }
        Err(error) => state.error = Some(error),
    }
    true
}

/// General's row: whether a key is saved, and the sheet to change it.
pub(super) fn general_row(ui: &Ui, p: Paint) -> El {
    let missing = missing(ui);
    let description = if missing {
        (
            tr("Hex can't listen until you add your Soniox API key").to_owned(),
            p.danger(),
        )
    } else {
        (
            tr("Hex sends what you say to Soniox to turn it into text").to_owned(),
            p.muted(),
        )
    };
    icon_described_row(
        p,
        "soniox-key",
        &super::icons::WAVE,
        tr("Soniox API key"),
        Some(description),
        value_button(
            p,
            "soniox-key-control",
            tr("Soniox API key"),
            if missing { tr("Add") } else { tr("Saved") },
            &rune_theme_opencode::icons::CHEVRON_RIGHT,
            open,
        ),
    )
}

/// The masked field, where to get a key, and what went wrong.
pub(super) fn form(ui: &Ui, p: Paint) -> El {
    let state = &ui.picker.api_key;
    let input = TextInput::new(&state.edit)
        .secure()
        .label(tr("Soniox API key"))
        .placeholder(tr("Paste your Soniox API key"))
        .width(Some(FIELD_WIDTH))
        .invalid(state.error.is_some())
        .on_edit(|ui: &mut Ui| &mut ui.picker.api_key.edit)
        .build(p.k)
        .key("soniox-key-field");
    let mut form = col()
        .key("soniox-key-form")
        .gap(8.0)
        .min_w(0.0)
        .child(input)
        .child(
            text(tr("Hex keeps the key in your Mac's Keychain."))
                .key("where")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );
    if let Some(error) = &state.error {
        form = form.child(
            text(error.clone())
                .key("soniox-key-error")
                .font(DESCRIPTION)
                .color(p.danger())
                .wrap(),
        );
    }
    form
}

pub(super) fn get_key_button(p: Paint) -> El {
    button(
        p,
        "soniox-key-get",
        tr("Get a key"),
        ButtonKind::Secondary,
        |ui: &mut Ui, _: &mut Tx| {
            if ui.live()
                && let Err(error) = crate::desktop::opencode_catalog::open_url(soniox::CONSOLE_URL)
            {
                ui.picker.api_key.error = Some(format!("{error:#}"));
            }
        },
    )
}

pub(super) fn save_button(ui: &Ui, p: Paint) -> El {
    Button::new(if ui.picker.api_key.saving.is_some() {
        tr("Saving…")
    } else {
        tr("Save")
    })
    .variant(ButtonVariant::Contrast)
    .on_press(save)
    .build_push(p.k)
    .key("soniox-key-save")
    .default_button()
}

/// The first run's form with its two actions.
pub(super) fn first_run_form(ui: &Ui, p: Paint) -> El {
    col()
        .key("soniox-key-first-run")
        .gap(16.0)
        .items_center()
        .child(form(ui, p))
        .child(
            row()
                .key("actions")
                .gap(8.0)
                .center_y()
                .child(get_key_button(p))
                .child(save_button(ui, p)),
        )
}

pub(super) fn modal(ui: &Ui, p: Paint) -> [El; 2] {
    let mut footer = Vec::new();
    if ui.picker.api_key.is_saved() {
        footer.push(button(
            p,
            "soniox-key-remove",
            tr("Remove"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _: &mut Tx| remove(ui),
        ));
    }
    footer.push(get_key_button(p));
    footer.push(save_button(ui, p));
    let panel = modal_panel(
        p,
        "soniox-key-dialog",
        tr("Soniox API key"),
        ModalWidth::Narrow,
        vec![form(ui, p).mx(METRICS.row_px)],
        footer,
    );
    modal_sheet(p, "soniox-key", panel, close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::AppSettings;

    fn ui(saved: bool) -> Ui {
        let mut ui = Ui::with(
            AppSettings::default(),
            super::super::Service::Fixture(Vec::new()),
        );
        ui.picker.api_key.saved = Some(saved);
        ui
    }

    #[test]
    fn a_missing_key_is_named_only_while_soniox_transcribes() {
        assert!(!missing(&ui(true)));
        let mut ui = ui(false);
        assert!(missing(&ui));
        ui.settings.labs.remote_dictation = true;
        ui.settings.remote_transcription.use_for.dictation = true;
        assert!(!missing(&ui));
    }

    #[test]
    fn closing_the_sheet_forgets_what_was_typed() {
        let mut ui = ui(false);
        open(&mut ui);
        ui.picker.api_key.edit = TextEdit::new("not a key");
        save(&mut ui);
        assert!(ui.picker.api_key.error.is_some());
        close(&mut ui);
        assert!(ui.picker.api_key.edit.text.is_empty());
        assert!(ui.picker.api_key.error.is_none());
    }
}
