//! A transcript with segment and word timings, as the speech model gives it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
    /// Word timings, when the model produces them.
    #[serde(default)]
    pub words: Vec<TranscriptSegment>,
}

/// The timing level a caller asked a model for. It is always native: nothing
/// estimates one from text length, chunk boundaries, or the other level.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TimestampLevel {
    /// No timings at all, as every request was before this option existed.
    #[default]
    None,
    Segment,
    Word,
}

impl TimestampLevel {
    /// The value a response names in `timestampGranularity`; `None` adds no
    /// timing fields.
    pub const fn granularity(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Segment => Some("segment"),
            Self::Word => Some("word"),
        }
    }
}
