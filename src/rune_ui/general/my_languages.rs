//! Labs › Only my languages under General › Language: while Language is
//! Auto, the languages Soniox expects.

use rune::El;

use super::super::controls::{
    CardRow, Choice, Paint, SELECT_WIDTH, SelectAction, nested, select_sized, setting_row,
};
use super::super::settings::toggle_menu;
use super::super::{Menu, Ui};
use crate::desktop::i18n::{tr, tr_fill};
use crate::labs::Feature;
use crate::transcription::models::{AUTO_LANGUAGE, LANGUAGES, language_name, menu_order};

const KEY: &str = "auto-languages";
const MENU: Menu = Menu::Pick(KEY);

pub(in crate::rune_ui) fn shown(ui: &Ui) -> bool {
    Feature::OnlyMyLanguages.on(&ui.settings) && ui.settings.transcription.language == AUTO_LANGUAGE
}

/// What the closed select reads: the chosen languages,
/// by name while two fit, else how many.
fn label(chosen: &[&str]) -> String {
    match chosen {
        [] => tr("Any language").to_owned(),
        [_] | [_, _] => chosen
            .iter()
            .map(|code| language_name(code))
            .collect::<Vec<_>>()
            .join(", "),
        _ => tr_fill("{} languages", &chosen.len().to_string()),
    }
}

pub(super) fn rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    if !shown(ui) {
        return Vec::new();
    }
    let saved = &ui.settings.labs.auto_languages;
    let offered = menu_order(&LANGUAGES.iter().map(|(code, _)| *code).collect::<Vec<_>>());
    let chosen: Vec<&str> = saved
        .iter()
        .filter_map(|code| offered.iter().copied().find(|known| known == code))
        .collect();
    let choices = offered
        .iter()
        .map(|&code| Choice {
            label: language_name(code).to_owned(),
            detail: None,
            selected: chosen.contains(&code),
            choose: Box::new(move |ui: &mut Ui| {
                ui.update(|settings| {
                    let list = &mut settings.labs.auto_languages;
                    match list.iter().position(|saved| saved == code) {
                        Some(index) => {
                            list.remove(index);
                        }
                        None => list.push(code.to_owned()),
                    }
                });
            }),
        })
        .collect();
    let actions = if chosen.is_empty() {
        Vec::new()
    } else {
        vec![SelectAction {
            key: "deselect-all",
            label: tr("Deselect all").to_owned(),
            choose: Box::new(|ui: &mut Ui| {
                ui.update(|settings| settings.labs.auto_languages.clear());
            }),
        }]
    };
    let control = select_sized(
        p,
        &format!("{KEY}-control"),
        tr("Your languages"),
        &label(&chosen),
        None,
        ui.open == Some(MENU),
        choices,
        actions,
        |ui: &mut Ui| toggle_menu(ui, MENU),
        layer,
        SELECT_WIDTH,
    );
    vec![
        nested(setting_row(
            p,
            KEY,
            tr("Your languages"),
            Some(tr("Auto only picks from these")),
            control,
        ))
        .into(),
    ]
}
