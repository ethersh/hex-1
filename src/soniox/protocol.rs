//! The wire messages, and the transcript final tokens build up.

use serde::{Deserialize, Serialize};

use super::{Error, MODEL, SAMPLE_RATE};
use crate::transcription::transcript::{Transcript, TranscriptSegment};

/// Codes from <https://docs.soniox.com/stt/concepts/supported-languages>.
/// Soniox refuses the whole stream when a hint is one it doesn't know.
const LANGUAGES: &[&str] = &[
    "af", "sq", "ar", "az", "eu", "be", "bn", "bs", "bg", "ca", "zh", "hr", "cs", "da", "nl", "en",
    "et", "fi", "fr", "gl", "de", "el", "gu", "he", "hi", "hu", "is", "id", "it", "ja", "kn", "kk",
    "ko", "lv", "lt", "mk", "ms", "ml", "mr", "no", "fa", "pl", "pt", "pa", "ro", "ru", "sr", "sk",
    "sl", "es", "su", "sw", "sv", "tl", "ta", "te", "th", "tr", "uk", "ur", "uz", "vi", "cy",
];

/// Most vocabulary terms one stream carries, and their total bytes: well
/// inside Soniox's 8,000-token context limit.
const MAX_TERMS: usize = 256;
const MAX_TERM_BYTES: usize = 6 * 1024;
/// A pause between words that starts a new segment.
const SEGMENT_GAP_MS: i64 = 1_200;

/// What one stream is told about its audio.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct StreamOptions {
    /// Hex's language codes; empty lets Soniox detect the language.
    pub(crate) languages: Vec<String>,
    /// Vocabulary, most important first.
    pub(crate) terms: Vec<String>,
}

impl StreamOptions {
    pub(crate) fn new(language: &str, terms: Vec<String>) -> Self {
        Self {
            languages: vec![language.to_owned()],
            terms,
        }
    }

    fn hints(&self) -> Vec<&'static str> {
        let mut hints = Vec::new();
        for code in &self.languages {
            if let Some(hint) = language_hint(code)
                && !hints.contains(&hint)
            {
                hints.push(hint);
            }
        }
        hints
    }

    fn bounded_terms(&self) -> Vec<&str> {
        let mut bytes = 0;
        self.terms
            .iter()
            .map(|term| term.trim())
            .filter(|term| !term.is_empty())
            .take(MAX_TERMS)
            .take_while(|term| {
                bytes += term.len();
                bytes <= MAX_TERM_BYTES
            })
            .collect()
    }

    /// The first message of a stream. The key travels in the connection's
    /// `Authorization` header, never here.
    pub(super) fn start_message(&self) -> String {
        let hints = self.hints();
        let terms = self.bounded_terms();
        let start = Start {
            model: MODEL,
            audio_format: "pcm_s16le",
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            enable_language_identification: hints.len() != 1,
            language_hints: hints,
            context: (!terms.is_empty()).then_some(Context { terms }),
        };
        serde_json::to_string(&start).expect("a start message always encodes")
    }
}

/// Soniox's code for one of Hex's, or `None` for Auto and for a language
/// Soniox has no hint for.
fn language_hint(code: &str) -> Option<&'static str> {
    let code = match code {
        "yue" => "zh",
        "fil" => "tl",
        "nb" | "nn" => "no",
        code => code,
    };
    LANGUAGES.iter().copied().find(|known| *known == code)
}

#[derive(Serialize)]
struct Start<'a> {
    model: &'a str,
    audio_format: &'a str,
    sample_rate: usize,
    num_channels: u8,
    enable_language_identification: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    language_hints: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<Context<'a>>,
}

#[derive(Serialize)]
struct Context<'a> {
    terms: Vec<&'a str>,
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    tokens: Vec<Token>,
    #[serde(default)]
    finished: bool,
    error_code: Option<u16>,
    error_type: Option<String>,
    #[serde(default)]
    error_message: String,
}

#[derive(Deserialize)]
struct Token {
    text: String,
    #[serde(default)]
    is_final: bool,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    language: Option<String>,
}

/// Collects one stream's tokens. Soniox sends each final token exactly once;
/// the others are guesses it may take back, so they are only ever shown.
#[derive(Default)]
pub(super) struct Collected {
    text: String,
    tentative: String,
    words: Vec<TranscriptSegment>,
    /// The language every final word was heard in, while they agree.
    language: Option<String>,
    mixed: bool,
}

impl Collected {
    /// Takes in one message; `true` once Soniox has finished the stream.
    pub(super) fn consume(&mut self, message: &str) -> Result<bool, Error> {
        let response: Response =
            serde_json::from_str(message).map_err(|_| Error::InvalidResponse)?;
        if response.error_code.is_some() || response.error_type.is_some() {
            return Err(Error::Server {
                code: response.error_code.unwrap_or(0),
                message: response.error_message,
            });
        }
        self.tentative.clear();
        for token in response.tokens {
            if matches!(token.text.as_str(), "<fin>" | "<end>") {
                continue;
            }
            if token.is_final {
                self.push(token);
            } else {
                self.tentative.push_str(&token.text);
            }
        }
        Ok(response.finished)
    }

    fn push(&mut self, token: Token) {
        // A token is a piece of a word; one that starts with a space, or
        // follows one, starts a word. Scripts without spaces get a word a token.
        let starts_word = self.text.is_empty()
            || self.text.ends_with(char::is_whitespace)
            || token.text.starts_with(char::is_whitespace)
            || token.text.chars().any(is_unspaced);
        self.text.push_str(&token.text);
        if token.text.chars().any(char::is_alphanumeric) {
            match (&self.language, token.language) {
                (None, Some(language)) if !self.mixed => self.language = Some(language),
                (Some(known), Some(language)) if *known != language => {
                    self.language = None;
                    self.mixed = true;
                }
                _ => {}
            }
        }
        let (Some(start_ms), Some(end_ms)) = (token.start_ms, token.end_ms) else {
            return;
        };
        let piece = token.text.trim();
        if piece.is_empty() {
            return;
        }
        let is_word = piece.chars().any(char::is_alphanumeric);
        match self.words.last_mut() {
            Some(word) if !starts_word || !is_word => {
                word.text.push_str(piece);
                word.end_ms = end_ms.max(word.end_ms);
            }
            _ => self.words.push(TranscriptSegment {
                start_ms,
                end_ms: end_ms.max(start_ms),
                text: piece.to_owned(),
            }),
        }
    }

    /// The final text so far, and the guess after it.
    pub(super) fn partial(&self) -> (String, String) {
        (self.text.trim_start().to_owned(), self.tentative.clone())
    }

    pub(super) fn finish(self) -> Finished {
        Finished {
            language: self.language,
            transcript: Transcript {
                text: self.text.trim().to_owned(),
                segments: segments(&self.words),
                words: self.words,
            },
        }
    }
}

/// A complete stream's transcript.
#[derive(Clone, Debug, Default)]
pub(crate) struct Finished {
    pub(crate) transcript: Transcript,
    /// The one language heard, when Soniox detected it and every word agrees.
    pub(crate) language: Option<String>,
}

/// Words grouped into sentences, also split at long pauses.
fn segments(words: &[TranscriptSegment]) -> Vec<TranscriptSegment> {
    let mut segments: Vec<TranscriptSegment> = Vec::new();
    let mut open = false;
    for word in words {
        match segments.last_mut() {
            Some(segment) if open && word.start_ms - segment.end_ms < SEGMENT_GAP_MS => {
                let joined =
                    segment.text.ends_with(is_unspaced) && word.text.starts_with(is_unspaced);
                if !joined {
                    segment.text.push(' ');
                }
                segment.text.push_str(&word.text);
                segment.end_ms = word.end_ms;
            }
            _ => segments.push(word.clone()),
        }
        open = !word.text.ends_with(['.', '?', '!', '…', '。', '？', '！']);
    }
    segments
}

/// Characters of scripts written without spaces between words.
fn is_unspaced(character: char) -> bool {
    matches!(character,
        '\u{0E00}'..='\u{0EFF}'      // Thai, Lao
        | '\u{1000}'..='\u{109F}'    // Myanmar
        | '\u{1780}'..='\u{17FF}'    // Khmer
        | '\u{3000}'..='\u{30FF}'    // CJK punctuation, kana
        | '\u{3400}'..='\u{9FFF}'    // Han
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FF65}')
}

/// Float samples in -1...1 as the PCM [`StreamOptions::start_message`] names.
pub(super) fn pcm16(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| {
            let sample = if sample.is_finite() { *sample } else { 0.0 };
            ((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, start: i64, is_final: bool) -> serde_json::Value {
        serde_json::json!({
            "text": text, "start_ms": start, "end_ms": start + 100,
            "confidence": 0.9, "is_final": is_final, "language": "en",
        })
    }

    fn message(tokens: &[serde_json::Value]) -> String {
        serde_json::json!({ "tokens": tokens }).to_string()
    }

    #[test]
    fn the_start_message_describes_the_audio_and_never_carries_a_key() {
        let options = StreamOptions::new("en", vec!["Lentils".into(), "  ".into()]);
        let start: serde_json::Value = serde_json::from_str(&options.start_message()).unwrap();
        assert_eq!(
            start,
            serde_json::json!({
                "model": "stt-rt-v6",
                "audio_format": "pcm_s16le",
                "sample_rate": 16000,
                "num_channels": 1,
                "enable_language_identification": false,
                "language_hints": ["en"],
                "context": { "terms": ["Lentils"] },
            })
        );
    }

    #[test]
    fn auto_and_unknown_languages_send_no_hint() {
        for code in ["auto", "haw"] {
            let start = StreamOptions::new(code, Vec::new()).start_message();
            assert!(!start.contains("language_hints"), "{code}");
            assert!(start.contains("\"enable_language_identification\":true"));
        }
        let options = StreamOptions {
            languages: vec!["yue".into(), "zh".into(), "nb".into()],
            terms: Vec::new(),
        };
        assert_eq!(options.hints(), ["zh", "no"]);
    }

    #[test]
    fn provisional_tokens_never_reach_the_transcript() {
        let mut collected = Collected::default();
        let first = [
            token("Hel", 0, true),
            token("lo", 100, true),
            token(" word", 200, false),
        ];
        assert!(!collected.consume(&message(&first)).unwrap());
        assert_eq!(collected.partial(), ("Hello".into(), " word".into()));
        let second = [
            token(" world", 200, true),
            token(".", 300, true),
            token("<fin>", 300, true),
        ];
        assert!(!collected.consume(&message(&second)).unwrap());
        assert!(
            collected
                .consume(r#"{"tokens":[],"finished":true}"#)
                .unwrap()
        );
        let finished = collected.finish();
        assert_eq!(finished.transcript.text, "Hello world.");
        assert_eq!(finished.language.as_deref(), Some("en"));
        let words: Vec<_> = finished
            .transcript
            .words
            .iter()
            .map(|word| (word.text.as_str(), word.start_ms, word.end_ms))
            .collect();
        assert_eq!(words, [("Hello", 0, 200), ("world.", 200, 400)]);
    }

    #[test]
    fn segments_split_at_sentences_and_long_pauses() {
        let mut collected = Collected::default();
        let tokens = [
            token("One", 0, true),
            token(".", 100, true),
            token(" Two", 200, true),
            token(" three", 2_000, true),
        ];
        collected.consume(&message(&tokens)).unwrap();
        let segments = collected.finish().transcript.segments;
        let texts: Vec<_> = segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert_eq!(texts, ["One.", "Two", "three"]);
    }

    #[test]
    fn a_server_error_is_an_error_even_after_text() {
        let mut collected = Collected::default();
        collected
            .consume(&message(&[token("Hi", 0, true)]))
            .unwrap();
        let error = collected
            .consume(r#"{"tokens":[],"error_code":503,"error_type":"service_unavailable","error_message":"restart"}"#)
            .unwrap_err();
        assert!(error.is_transient());
        assert_eq!(collected.consume("nonsense"), Err(Error::InvalidResponse));
    }

    #[test]
    fn samples_become_little_endian_pcm() {
        assert_eq!(
            pcm16(&[0.0, 1.0, -2.0, f32::NAN]),
            [0, 0, 0xFF, 0x7F, 0x01, 0x80, 0, 0]
        );
    }
}
