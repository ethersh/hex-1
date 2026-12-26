# Soniox transcription

This fork replaces Hex's local speech models with
[Soniox](https://soniox.com/docs) real-time transcription (`src/soniox/`).
**Audio leaves your Mac**: dictations, meetings, Annotate voice notes, and files
given to `hex transcribe` are all sent to Soniox. Silent clips are not. The fork
builds for macOS only and never updates itself.

## API key

Paste it in Settings › General › Soniox API key, or pipe it in:

```sh
pbpaste | /Applications/Hex.app/Contents/MacOS/hex key set
```

It is stored in the login Keychain (service `anomaly.hex.soniox`, account
`api-key`) and nowhere else. Hex never logs or prints it.

## How a dictation runs

1. Pressing the shortcut starts the recording and opens
   `wss://stt-rt.soniox.com/transcribe-websocket` with model `stt-rt-v6`.
   Audio (16 kHz mono signed 16-bit PCM) is queued while the socket opens, so
   the first words are kept.
2. Letting go sends the rest of the audio and an empty text frame, then reads
   until Soniox answers `finished: true`.
3. Only final tokens are pasted, after the usual Output steps. On any error Hex
   shows a message and pastes nothing; it never pastes partial text.

Every dictation has its own connection and its own place in the paste queue.
Pressing the shortcut while the last one is still finishing starts a new
recording at once; the first still pastes, and pastes first
(`src/parakeet/overlap_tests.rs`).

Vocabulary and names visible in the focused window go to Soniox as context terms.
Any vocabulary strength other than Off does the same thing.

## Shortcut

The default is hold Fn/Globe. Record another in Settings › General; a single
right Command or right Option works and is told apart from the left one. Set
System Settings › Keyboard › Press 🌐 key to › Do Nothing, or macOS also acts on
the key.

## Building

```sh
HEX_RELEASE_UNSIGNED=1 HEX_LOCAL_BUILD=1 scripts/build-app.sh   # target/app/Hex.app
```

This signs ad hoc. macOS ties permissions and Keychain access to the exact build,
so after installing a rebuilt app you may have to grant them again.

## What stays on the Mac

"Clean up what I say" (its small tagging model still downloads on first use),
Apple Intelligence rewrites, History, meeting speaker labels, and screenshot OCR.
