//! `hex key`: the Soniox API key in the Keychain. The key is read from
//! standard input, never from an argument, and never printed.

use std::io::{IsTerminal as _, Read as _};

use zeroize::Zeroizing;

use super::{EXIT_REFUSED, Output, print};
use crate::control::ControlReply;
use crate::soniox::key;

/// Far longer than any Soniox key.
const MAX_KEY_BYTES: u64 = 4 * 1024;

#[derive(clap::Subcommand, Debug)]
pub enum KeyCommand {
    /// Save the key read from standard input:
    /// `pbpaste | hex key set`.
    Set {
        #[command(flatten)]
        output: Output,
    },
    /// Whether a key is saved. Exits 1 when none is.
    Status {
        #[command(flatten)]
        output: Output,
    },
    /// Remove the saved key.
    Clear {
        #[command(flatten)]
        output: Output,
    },
}

pub(super) fn run(command: KeyCommand) -> u8 {
    match command {
        KeyCommand::Set { output } => print(set(), output),
        KeyCommand::Status { output } => {
            let saved = key::is_saved();
            let code = print(
                ControlReply::done(if saved {
                    "A Soniox API key is saved"
                } else {
                    "No Soniox API key is saved"
                }),
                output,
            );
            if saved { code } else { EXIT_REFUSED }
        }
        KeyCommand::Clear { output } => print(
            match key::save("") {
                Ok(()) => ControlReply::done("Removed the Soniox API key"),
                Err(error) => ControlReply::error("failed", error.to_string()),
            },
            output,
        ),
    }
}

fn set() -> ControlReply {
    let input = std::io::stdin();
    if input.is_terminal() {
        return ControlReply::error(
            "invalid-value",
            "pipe the key in, such as `pbpaste | hex key set`, or paste it in Hex's Settings",
        );
    }
    let mut entered = Zeroizing::new(String::new());
    if input
        .take(MAX_KEY_BYTES)
        .read_to_string(&mut entered)
        .is_err()
        || !key::is_plausible(&entered)
    {
        return ControlReply::error("invalid-value", "standard input held no API key");
    }
    match key::save(&entered) {
        Ok(()) => ControlReply::done("Saved the Soniox API key in the Keychain"),
        Err(error) => ControlReply::error("failed", error.to_string()),
    }
}
