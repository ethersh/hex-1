//! What dictation is transcribed with: Soniox's real-time model, in a chosen
//! language. There is one model, and nothing to install.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

use color_eyre::eyre::{Result, bail, eyre};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use super::languages::{LANGUAGES, language_name, menu_order};

/// Soniox detects the language.
pub const AUTO_LANGUAGE: &str = "auto";

/// The speech model. Settings from a build with local models name others;
/// those load as this one, so the language beside them is kept.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TranscriptionModelId {
    #[default]
    Soniox,
}

impl TranscriptionModelId {
    pub const fn as_str(&self) -> &'static str {
        "soniox"
    }

    /// The model's name for people.
    pub const fn name(self) -> &'static str {
        crate::soniox::MODEL_NAME
    }
}

impl FromStr for TranscriptionModelId {
    type Err = color_eyre::Report;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "soniox" => Ok(Self::Soniox),
            _ => Err(eyre!("unknown transcription model: {value}")),
        }
    }
}

impl Serialize for TranscriptionModelId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TranscriptionModelId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|_| Self::Soniox)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TranscriptionSelection {
    pub model: TranscriptionModelId,
    pub language: String,
}

impl Default for TranscriptionSelection {
    fn default() -> Self {
        Self {
            model: TranscriptionModelId::default(),
            language: "en".into(),
        }
    }
}

/// Whether `language` is a code Hex knows.
pub fn is_known_language(language: &str) -> bool {
    known_language(language).is_some()
}

/// `language` as Hex's own `'static` code, when Hex knows it.
pub(crate) fn known_language(language: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .chain(super::languages::OTHER_LANGUAGES)
        .map(|(code, _)| *code)
        .find(|code| *code == language)
}

/// The languages offered: Auto, then every one Soniox hears.
pub fn language_choices() -> Vec<&'static str> {
    std::iter::once(AUTO_LANGUAGE)
        .chain(LANGUAGES.iter().map(|(code, _)| *code))
        .collect()
}

pub fn validate(selection: &TranscriptionSelection) -> Result<()> {
    if !is_known_language(&selection.language) {
        bail!("unsupported transcription language: {}", selection.language);
    }
    Ok(())
}

/// Where the optional helpers that are not speech models live: Clean up what
/// I say's tagger, and Speaker names' voice model.
pub fn models_dir() -> Result<PathBuf> {
    crate::app_paths::models_dir()
}

/// Stream `path` through SHA-256 and return the lowercase hex digest,
/// honoring `canceled` between chunks.
pub(crate) fn sha256_hex(path: &Path, canceled: Option<&AtomicBool>) -> Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        if canceled.is_some_and(|canceled| canceled.load(Ordering::Relaxed)) {
            bail!("download canceled");
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retired_local_model_loads_as_soniox_and_keeps_its_language() {
        let selection: TranscriptionSelection =
            serde_json::from_str(r#"{"model":"parakeet_v3","language":"de"}"#).unwrap();
        assert_eq!(selection.model, TranscriptionModelId::Soniox);
        assert_eq!(selection.language, "de");
        validate(&selection).unwrap();
        assert!("parakeet_v3".parse::<TranscriptionModelId>().is_err());
    }
}
