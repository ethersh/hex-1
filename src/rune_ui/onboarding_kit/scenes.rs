//! The first run's scenes: the tour state a scene starts from, then the
//! first run played to a page.

use super::super::{Ui, onboarding};
use super::live::Page;

/// The tour state a Linux first-run scene starts from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::rune_ui) enum FirstRun {
    /// No API key saved.
    Fresh,
    /// A key is saved.
    Ready,
    /// A key is saved, and the desktop asks before Hex's first paste (GNOME
    /// and KDE on Wayland).
    PasteAccess,
}

pub(in crate::rune_ui) fn first_run(ui: &mut Ui, state: FirstRun, page: Page) {
    *ui = super::super::portal_fixture();
    onboarding::fixture(ui, crate::desktop::onboarding::Step::Setup);
    ui.picker.api_key.saved = Some(state != FirstRun::Fresh);
    if state == FirstRun::PasteAccess {
        ui.platform.paste = Some(super::super::paste_access::PasteAccess::Ask);
    }
    onboarding::poll(ui);
    super::live::fixture(ui, page);
}

pub(in crate::rune_ui) fn mac_first_run(ui: &mut Ui, step: onboarding::MacStep, page: Page) {
    *ui = super::super::mac_fixture();
    onboarding::mac_fixture(ui, step);
    super::live::fixture(ui, page);
}
