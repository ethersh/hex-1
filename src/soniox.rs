//! Speech to text through Soniox's real-time WebSocket API. Every transcript
//! Hex makes comes from here; nothing runs a speech model on this computer.
//!
//! - [`session`]: one stream on its own thread. A dictation opens one while
//!   it records, so a new recording never waits for the last one's text.
//! - [`clip`]: complete audio (meetings, files, Annotate) over the same stream.
//! - [`key`]: the API key, kept in the macOS Keychain.
//!
//! Reference: <https://docs.soniox.com/stt/api-reference/websocket-api>.

pub(crate) mod clip;
mod connection;
pub(crate) mod key;
mod protocol;
pub(crate) mod session;
#[cfg(test)]
pub(crate) mod test_server;

pub(crate) use protocol::StreamOptions;
pub(crate) use session::Stream;

/// The current real-time model.
pub(crate) const MODEL: &str = "stt-rt-v6";
pub(crate) const MODEL_NAME: &str = "Soniox Real-time v6";
pub(crate) const CONSOLE_URL: &str = "https://console.soniox.com";
/// Audio is always sent as 16 kHz mono signed 16-bit little-endian PCM.
pub(crate) const SAMPLE_RATE: usize = 16_000;

/// Why a stream gave no transcript. Never carries the key or any text heard.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    MissingKey,
    #[cfg_attr(test, expect(dead_code, reason = "tests never touch the Keychain"))]
    Keychain(String),
    Connection(String),
    TimedOut,
    EndedEarly,
    InvalidResponse,
    Cancelled,
    Server {
        code: u16,
        message: String,
    },
}

impl Error {
    /// Whether sending the same audio again on a new connection may work.
    pub(crate) fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Connection(_)
                | Self::EndedEarly
                | Self::Server {
                    code: 408 | 500..=599,
                    ..
                }
        )
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingKey => f.write_str("Add your Soniox API key in Settings › General."),
            Self::Keychain(reason) => {
                write!(
                    f,
                    "Couldn't read the Soniox API key from the Keychain: {reason}"
                )
            }
            Self::Connection(reason) => write!(f, "Couldn't reach Soniox: {reason}"),
            Self::TimedOut => f.write_str("Soniox took too long to respond."),
            Self::EndedEarly => f.write_str("Soniox ended the stream early."),
            Self::InvalidResponse => f.write_str("Soniox sent a response Hex couldn't read."),
            Self::Cancelled => f.write_str("The transcription was cancelled."),
            Self::Server { code: 401, .. } => {
                f.write_str("Soniox rejected the API key. Check it in Settings › General.")
            }
            Self::Server { code: 402, .. } => {
                f.write_str("Your Soniox balance or budget has run out.")
            }
            Self::Server { code: 429, .. } => {
                f.write_str("Soniox rate limit reached. Try again in a moment.")
            }
            Self::Server { code, message } if message.is_empty() => {
                write!(f, "Soniox error {code}.")
            }
            Self::Server { code, message } => write!(f, "Soniox error {code}: {message}"),
        }
    }
}

impl std::error::Error for Error {}
