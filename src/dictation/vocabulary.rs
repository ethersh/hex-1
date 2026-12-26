//! The shared vocabulary: names Hex should know (people, projects,
//! products), each with spellings a transcript may show instead ("sounds
//! like"). Search uses it to find a term's likely mis-transcriptions,
//! prompts can read it through [`terms`], Soniox reads it as each stream's
//! context terms ([`dictation_terms`]), and a finished transcript has its
//! "sounds like" spellings replaced through [`correct`].

use std::cell::Cell;
use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::dictation::context::ContextSnapshot;
use crate::dictation::text_replacements::{ReplacementSet, TextReplacement};

pub(crate) mod csv;

/// Longest term or "sounds like" entry, in characters.
pub(crate) const MAX_TERM_CHARS: usize = 64;
/// Most entries in the list, and most "sounds like" spellings per entry.
pub const MAX_ENTRIES: usize = 500;
pub(crate) const MAX_SOUNDS_LIKE: usize = 16;
/// Read limit for settings.json when reading it without loading `AppSettings`.
const SETTINGS_READ_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "SavedEntry")]
pub struct VocabularyEntry {
    pub term: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds_like: Vec<String>,
}

/// An entry as `settings.json` holds it: a plain term, or the term with its
/// "sounds like" spellings.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum SavedEntry {
    Term(String),
    Entry {
        term: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sounds_like: Vec<String>,
    },
}

impl From<SavedEntry> for VocabularyEntry {
    fn from(saved: SavedEntry) -> Self {
        match saved {
            SavedEntry::Term(term) => Self {
                term,
                sounds_like: Vec::new(),
            },
            SavedEntry::Entry { term, sounds_like } => Self { term, sounds_like },
        }
    }
}

/// Writes a list for `settings.json`: a term with no "sounds like"
/// spellings as a plain string. Either form loads.
pub(crate) fn serialize_saved<S: serde::Serializer>(
    entries: &[VocabularyEntry],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(entries.iter().map(|entry| {
        if entry.sounds_like.is_empty() {
            SavedEntry::Term(entry.term.clone())
        } else {
            SavedEntry::Entry {
                term: entry.term.clone(),
                sounds_like: entry.sounds_like.clone(),
            }
        }
    }))
}

/// How readily transcription swaps heard words for a vocabulary term that
/// sounds like them.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VocabularyBoost {
    /// Transcripts are left as the model heard them.
    Off,
    Light,
    #[default]
    Normal,
    Strong,
}

impl VocabularyBoost {
    pub const ALL: [Self; 4] = [Self::Off, Self::Light, Self::Normal, Self::Strong];

    fn from_index(index: u8) -> Self {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .unwrap_or_default()
    }
}

static SAVED: OnceLock<RwLock<Vec<VocabularyEntry>>> = OnceLock::new();
static BOOST: AtomicU8 = AtomicU8::new(VocabularyBoost::Normal as u8);
/// The focused app and page as last seen (macOS), whose mode's own terms a
/// dictation hears with ahead of the shared list.
static FOCUS: OnceLock<RwLock<Option<ContextSnapshot>>> = OnceLock::new();

thread_local! {
    static DICTATING: Cell<bool> = const { Cell::new(false) };
}

/// Records the focused app and page, so the next dictation's transcription
/// hears with its mode's vocabulary.
pub(crate) fn focus(context: &ContextSnapshot) {
    *FOCUS
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = Some(context.clone());
}

/// Runs `work` as a dictation's transcription on this thread: its runs hear
/// with the focused mode's terms too. Meetings, captures, and other hosts'
/// audio hear with the shared list alone.
pub(crate) fn for_dictation<R>(work: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DICTATING.with(|flag| flag.set(self.0));
        }
    }
    let _restore = Restore(DICTATING.with(|flag| flag.replace(true)));
    work()
}

/// The terms a dictation's stream is told: the focused mode's, the shared
/// list's, then `screen_terms`. Empty while the boost is off.
pub(crate) fn dictation_terms(screen_terms: &[String]) -> Vec<String> {
    if !uses_terms() {
        return Vec::new();
    }
    let saved = for_dictation(transcription_entries);
    prioritize_screen(&saved, screen_terms)
        .into_iter()
        .map(|entry| entry.term)
        .collect()
}

/// The shared terms, for audio that is not a dictation.
pub(crate) fn shared_terms() -> Vec<String> {
    if uses_terms() { terms() } else { Vec::new() }
}

/// The saved list, after a dictation's focused mode's own terms.
fn transcription_entries() -> Vec<VocabularyEntry> {
    let shared = entries();
    if !DICTATING.with(Cell::get) {
        return shared;
    }
    let focused = FOCUS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    #[cfg(target_os = "macos")]
    let shared = match &focused {
        Some(context) => {
            let own = crate::dictation::config::dictation_profiles().vocabulary_for(context);
            merged(&own, &shared)
        }
        None => shared,
    };
    #[cfg(not(target_os = "macos"))]
    let _ = focused;
    shared
}

/// Saved and mode vocabulary owns the first slots. Screen terms use only
/// remaining capacity, never displacing a saved spelling or pronunciation.
pub(crate) fn prioritize_screen(
    base: &[VocabularyEntry],
    screen_terms: &[String],
) -> Vec<VocabularyEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<_> = base
        .iter()
        .filter(|entry| seen.insert(entry.term.to_lowercase()))
        .cloned()
        .collect();
    for raw in screen_terms {
        let term = clean(raw);
        if !term.is_empty() && seen.insert(term.to_lowercase()) {
            out.push(VocabularyEntry {
                term,
                sounds_like: Vec::new(),
            });
        }
    }
    out
}

/// `first`, then the entries of `then` whose term `first` lacks, in any case.
pub(crate) fn merged(first: &[VocabularyEntry], then: &[VocabularyEntry]) -> Vec<VocabularyEntry> {
    if first.is_empty() {
        return then.to_vec();
    }
    let mut list = first.to_vec();
    for entry in then {
        if !contains(&list, &entry.term) {
            list.push(entry.clone());
        }
    }
    list
}

/// The saved terms, as last applied from settings.
pub fn terms() -> Vec<String> {
    entries().into_iter().map(|entry| entry.term).collect()
}

/// The saved entries, as last applied from settings.
pub fn entries() -> Vec<VocabularyEntry> {
    SAVED
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Whether transcription is told the vocabulary at all: with any boost other
/// than Off.
pub(crate) fn uses_terms() -> bool {
    VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed)) != VocabularyBoost::Off
}

/// The whole-word, case-insensitive "sounds like" corrections a prompt-based
/// transcript needs, while the boost is not Off: each listed spelling
/// replaced by its term. `None` when the boost is off or the list holds no
/// usable spelling.
pub(crate) fn sounds_like_corrections() -> Option<SoundsLikeCorrections> {
    let boost = VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed));
    corrections_for_boost(boost, &transcription_entries())
}

/// `sounds_like_corrections` without the globals, with the boost check.
fn corrections_for_boost(
    boost: VocabularyBoost,
    entries: &[VocabularyEntry],
) -> Option<SoundsLikeCorrections> {
    if boost == VocabularyBoost::Off {
        return None;
    }
    corrections_for(entries)
}

/// The spelling corrections one run applies, split by where they can match.
pub(crate) struct SoundsLikeCorrections {
    /// Every listed spelling, for the text and its segments.
    phrases: ReplacementSet,
    /// Only single-word spellings, for the timed words: a multi-word spelling
    /// cannot match inside one word.
    words: ReplacementSet,
}

/// Every usable spelling replaced by its term, for entries that list one.
/// Each entry's term is a protection rule, so a spelling inside its own term
/// cannot win the longest match: "next" never turns "Next.js" into
/// "Next.js.js", and "open code" never turns "Open Code Hub" into
/// "Open Code Hub Hub". A protection rule writes back the text it matched, so
/// other occurrences of the term keep their own casing too. The bias cap is
/// Parakeet's and does not apply: these replace text after a run instead of
/// steering its decode.
fn corrections_for(entries: &[VocabularyEntry]) -> Option<SoundsLikeCorrections> {
    let mut phrases = Vec::new();
    let mut words = Vec::new();
    // Every entry's term is protected, even one that lists no spellings, so
    // a spelling from another entry cannot rewrite it or change its casing.
    let protected = entries
        .iter()
        .map(|entry| entry.term.trim())
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    for entry in entries {
        let term = entry.term.trim();
        // An empty term would compile as a deletion rule.
        if term.is_empty() {
            continue;
        }
        let spellings = entry
            .sounds_like
            .iter()
            .filter(|spelling| spelling_is_usable(spelling) && !same(spelling, term))
            .collect::<Vec<_>>();
        if spellings.is_empty() {
            continue;
        }
        for spelling in spellings {
            let replacement = TextReplacement {
                matched_phrase: spelling.clone(),
                output: term.to_string(),
            };
            if !spelling.contains(char::is_whitespace) {
                words.push(replacement.clone());
            }
            phrases.push(replacement);
        }
    }
    (!phrases.is_empty()).then(|| SoundsLikeCorrections {
        phrases: ReplacementSet::new(&phrases).protecting(&protected),
        words: ReplacementSet::new(&words).protecting(&protected),
    })
}

/// Whether a spelling is long enough for the engine's exact-spelling pass: at
/// least two characters, counting ASCII letters and digits and every non-ASCII
/// code point, after dropping ASCII spaces and punctuation. The engine never
/// lowercases, so `İ` counts once; it ignores a shorter spelling, so this does.
fn spelling_is_usable(spelling: &str) -> bool {
    spelling
        .chars()
        .filter(|character| !character.is_ascii() || character.is_ascii_alphanumeric())
        .count()
        >= 2
}

/// Corrects a finished transcript: each listed "sounds like" spelling becomes
/// its term, then, with Labs › Sound-alike vocabulary, names and split
/// compounds take the vocabulary's spelling. The text and its segments get
/// every spelling; a timed word is corrected alone and keeps its times.
pub(crate) fn correct(
    transcript: &mut crate::transcription::transcript::Transcript,
    language: &str,
) {
    if let Some(corrections) = sounds_like_corrections() {
        correct_hex(transcript, &corrections);
    }
    if let Some(terms) = sound_alike_terms() {
        let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
        sound_alike_texts(
            &terms,
            language,
            &mut transcript.text,
            transcript
                .segments
                .iter_mut()
                .map(|segment| &mut segment.text),
            transcript.words.iter_mut().map(|word| &mut word.text),
        );
    }
}

/// Labs › Sound-alike vocabulary: the saved and mode terms (never screen
/// terms, which nobody chose) a transcript's names and split compounds are
/// spelled as. `None` while the lab or the boost is off or the list is empty.
fn sound_alike_terms() -> Option<Vec<String>> {
    if !crate::labs::sound_alike_vocabulary() || !uses_terms() {
        return None;
    }
    let terms: Vec<String> = transcription_entries()
        .into_iter()
        .map(|entry| entry.term)
        .collect();
    (!terms.is_empty()).then_some(terms)
}

fn sound_alike_texts<'a>(
    terms: &[&str],
    language: &str,
    text: &'a mut String,
    segments: impl Iterator<Item = &'a mut String>,
    words: impl Iterator<Item = &'a mut String>,
) {
    // Prepared on the first nonempty field and shared by the rest, since a
    // long saved list costs far more to prepare than one timed word to check.
    let mut matcher = None;
    for part in std::iter::once(text).chain(segments).chain(words) {
        if part.is_empty() {
            continue;
        }
        let matcher = matcher
            .get_or_insert_with(|| crate::dictation::sound_alike::Matcher::new(terms, language));
        *part = matcher.apply(part);
    }
}

fn correct_hex(
    transcript: &mut crate::transcription::transcript::Transcript,
    corrections: &SoundsLikeCorrections,
) {
    correct_texts(
        &mut transcript.text,
        transcript
            .segments
            .iter_mut()
            .map(|segment| &mut segment.text),
        transcript.words.iter_mut().map(|word| &mut word.text),
        corrections,
    );
}

fn correct_texts<'a>(
    text: &mut String,
    segments: impl Iterator<Item = &'a mut String>,
    words: impl Iterator<Item = &'a mut String>,
    corrections: &SoundsLikeCorrections,
) {
    *text = corrections.phrases.replace(text);
    for segment in segments {
        *segment = corrections.phrases.replace(segment);
    }
    for word in words {
        *word = corrections.words.replace(word);
    }
}

/// Adds each name in recognition hints saved before they merged into the
/// vocabulary (comma, semicolon, or line separated), skipping names already
/// listed in any case. Returns whether the list changed.
pub(crate) fn fold_hints(list: &mut Vec<VocabularyEntry>, hints: &str) -> bool {
    let before = list.len();
    for hint in hints.split([',', ';', '\n']) {
        add_clamped(list, hint, &[]);
    }
    list.len() != before
}

/// Called by `AppSettings` whenever settings load or save.
pub(crate) fn apply(entries: &[VocabularyEntry], boost: VocabularyBoost) {
    *SAVED
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = entries.to_vec();
    BOOST.store(boost as u8, Ordering::Relaxed);
}

/// The entries saved in `root/settings.json`, read without loading
/// `AppSettings` (which migrates and writes), for read-only commands. Empty
/// when the file is missing or unreadable.
pub fn read_saved(root: &Path) -> Vec<VocabularyEntry> {
    match read_from(&root.join("settings.json")) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%error, "could not read the vocabulary; searching without it");
            Vec::new()
        }
    }
}

fn read_from(path: &Path) -> Result<Vec<VocabularyEntry>, String> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default)]
        vocabulary: Vec<VocabularyEntry>,
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(SETTINGS_READ_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > SETTINGS_READ_LIMIT {
        return Err("settings file exceeds the read limit".into());
    }
    let settings: Settings = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    Ok(settings.vocabulary)
}

/// Splits a comma-separated "sounds like" field into trimmed spellings.
pub fn parse_sounds_like(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(clean)
        .filter(|spelling| !spelling.is_empty())
        .collect()
}

pub(crate) fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn same(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Adds `term`, or adds new `sounds_like` spellings to an existing entry with
/// the same term in any case. Returns whether the list changed.
pub fn add(
    list: &mut Vec<VocabularyEntry>,
    term: &str,
    sounds_like: &[String],
) -> Result<bool, String> {
    let term = clean(term);
    if term.is_empty() {
        return Err("a vocabulary term can't be empty".into());
    }
    let mut spellings: Vec<String> = Vec::new();
    for spelling in sounds_like.iter().map(|spelling| clean(spelling)) {
        if spelling.is_empty()
            || same(&spelling, &term)
            || spellings.iter().any(|kept| same(kept, &spelling))
        {
            continue;
        }
        spellings.push(spelling);
    }
    if let Some(long) = std::iter::once(&term)
        .chain(&spellings)
        .find(|text| text.chars().count() > MAX_TERM_CHARS)
    {
        return Err(format!(
            "“{long}” is longer than {MAX_TERM_CHARS} characters"
        ));
    }
    let existing = list.iter().position(|entry| same(&entry.term, &term));
    if existing.is_none() && list.len() >= MAX_ENTRIES {
        return Err(format!("the vocabulary holds at most {MAX_ENTRIES} terms"));
    }
    let mut merged = existing
        .map(|index| list[index].sounds_like.clone())
        .unwrap_or_default();
    let before = merged.len();
    for spelling in spellings {
        if !merged.iter().any(|kept| same(kept, &spelling)) {
            merged.push(spelling);
        }
    }
    if merged.len() > MAX_SOUNDS_LIKE {
        return Err(format!(
            "a term takes at most {MAX_SOUNDS_LIKE} “sounds like” spellings"
        ));
    }
    match existing {
        Some(index) => {
            list[index].sounds_like = merged;
            Ok(list[index].sounds_like.len() != before)
        }
        None => {
            list.push(VocabularyEntry {
                term,
                sounds_like: merged,
            });
            Ok(true)
        }
    }
}

/// Like [`add`], but keeps what fits instead of refusing: a long term is cut
/// to its first 64 characters, and a long spelling or one past the 16th is
/// left out. A full list still takes no new term. Returns whether anything
/// was cut or left out.
pub fn add_clamped(list: &mut Vec<VocabularyEntry>, term: &str, sounds_like: &[String]) -> bool {
    let mut term = clean(term);
    let mut clamped = false;
    if term.chars().count() > MAX_TERM_CHARS {
        term = clean(&term.chars().take(MAX_TERM_CHARS).collect::<String>());
        clamped = true;
    }
    if term.is_empty() {
        return clamped;
    }
    if add(list, &term, &[]).is_err() {
        return true;
    }
    for spelling in sounds_like {
        clamped |= add(list, &term, std::slice::from_ref(spelling)).is_err();
    }
    clamped
}

/// Whether the list has an entry for `term`, in any case.
pub fn contains(list: &[VocabularyEntry], term: &str) -> bool {
    let term = clean(term);
    list.iter().any(|entry| same(&entry.term, &term))
}

/// Removes the entry for `term`, in any case. Returns whether it was there.
pub fn remove(list: &mut Vec<VocabularyEntry>, term: &str) -> bool {
    let term = clean(term);
    let before = list.len();
    list.retain(|entry| !same(&entry.term, &term));
    list.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::transcript::{Transcript, TranscriptSegment};

    fn entry(term: &str, sounds_like: &[&str]) -> VocabularyEntry {
        VocabularyEntry {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|&text| text.into()).collect(),
        }
    }

    #[test]
    fn plain_terms_load_and_save_as_strings() {
        #[derive(Deserialize, Serialize)]
        struct File {
            #[serde(serialize_with = "serialize_saved")]
            vocabulary: Vec<VocabularyEntry>,
        }
        let file: File = serde_json::from_str(
            "{\"vocabulary\": [\"Rune\", {\"term\": \"OpenCode\", \"sounds_like\": [\"open code\"]}, {\"term\": \"Kaffar\"}]}",
        )
        .unwrap();
        assert_eq!(
            file.vocabulary,
            [
                entry("Rune", &[]),
                entry("OpenCode", &["open code"]),
                entry("Kaffar", &[])
            ]
        );
        assert_eq!(
            serde_json::to_string(&file).unwrap(),
            r#"{"vocabulary":["Rune",{"term":"OpenCode","sounds_like":["open code"]},"Kaffar"]}"#
        );
        // Replies to `hex vocabulary` keep the object form.
        assert_eq!(
            serde_json::to_string(&entry("Rune", &[])).unwrap(),
            r#"{"term":"Rune"}"#
        );
    }

    #[test]
    fn a_modes_terms_come_first_and_each_term_once() {
        let own = [entry("useEffect", &[]), entry("Rune", &["rooney"])];
        let shared = [entry("rune", &[]), entry("OpenCode", &[])];
        assert_eq!(
            merged(&own, &shared),
            [
                entry("useEffect", &[]),
                entry("Rune", &["rooney"]),
                entry("OpenCode", &[])
            ]
        );
        assert_eq!(merged(&[], &shared), shared);
    }

    #[test]
    fn only_dictation_hears_with_the_focused_modes_terms() {
        apply(&[entry("OpenCode", &[])], VocabularyBoost::Normal);
        assert_eq!(transcription_entries(), [entry("OpenCode", &[])]);
        let inside = for_dictation(|| {
            assert!(DICTATING.with(Cell::get));
            transcription_entries()
        });
        assert!(inside.iter().any(|entry| entry.term == "OpenCode"));
        assert!(!DICTATING.with(Cell::get));
    }

    #[test]
    fn adding_dedupes_by_case_and_merges_spellings() {
        let mut list = Vec::new();
        assert!(add(&mut list, "  Cappuccino ", &["capuchin".into(), "".into()]).unwrap());
        assert_eq!(list, [entry("Cappuccino", &["capuchin"])]);
        assert!(!add(&mut list, "cappuccino", &["Capuchin".into()]).unwrap());
        assert!(add(&mut list, "CAPPUCCINO", &["cap a chino".into()]).unwrap());
        assert_eq!(list, [entry("Cappuccino", &["capuchin", "cap a chino"])]);
        // A spelling identical to its term adds nothing.
        assert!(!add(&mut list, "Cappuccino", &["cappuccino".into()]).unwrap());
        assert!(add(&mut list, "   ", &[]).is_err());
        assert!(add(&mut list, &"x".repeat(65), &[]).is_err());
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn clamped_adds_keep_the_term_and_the_spellings_that_fit() {
        let spellings: Vec<String> = (0..20).map(|index| format!("spelling {index}")).collect();
        let mut list = Vec::new();
        let mut with_long = spellings[..2].to_vec();
        with_long.push("y".repeat(65));
        assert!(add_clamped(&mut list, "Cappuccino", &with_long));
        assert_eq!(list, [entry("Cappuccino", &["spelling 0", "spelling 1"])]);
        assert!(add_clamped(&mut list, "cappuccino", &spellings));
        assert_eq!(list[0].sounds_like, spellings[..MAX_SOUNDS_LIKE]);

        assert!(add_clamped(&mut list, &"x".repeat(70), &["ex".into()]));
        assert_eq!(list[1], entry(&"x".repeat(MAX_TERM_CHARS), &["ex"]));
        assert!(!add_clamped(&mut list, "Rune", &["roon".into()]));
        assert!(!add_clamped(&mut list, "  ", &[]));
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn removing_ignores_case() {
        let mut list = vec![entry("OpenCode", &[]), entry("Rune", &[])];
        assert!(remove(&mut list, "opencode"));
        assert!(!remove(&mut list, "opencode"));
        assert_eq!(list, [entry("Rune", &[])]);
    }

    #[test]
    fn sounds_like_spellings_become_their_terms_after_transcription() {
        let entries = [
            entry("GitHub", &["JetHub", "гитхаб"]),
            entry("OpenCode", &["open code"]),
        ];
        let corrections = corrections_for_boost(VocabularyBoost::Normal, &entries).unwrap();
        assert_eq!(
            corrections.phrases.replace("push to JetHub"),
            "push to GitHub"
        );
        assert_eq!(corrections.phrases.replace("jethub"), "GitHub");
        assert_eq!(
            corrections.phrases.replace("JETHUB, jEtHuB."),
            "GitHub, GitHub."
        );
        assert_eq!(
            corrections.phrases.replace("запушить в гитхаб"),
            "запушить в GitHub"
        );
        assert_eq!(corrections.phrases.replace("open code"), "OpenCode");
        // Only a whole word: a longer word keeps its spelling, and so does a
        // spelling split across two words that is not listed.
        assert_eq!(corrections.phrases.replace("JetHubber"), "JetHubber");
        assert_eq!(corrections.phrases.replace("Jet Hub"), "Jet Hub");
    }

    #[test]
    fn a_spelling_inside_its_own_term_keeps_the_term() {
        // The term is a longer match than the spelling inside it.
        let next = corrections_for(&[entry("Next.js", &["next"])]).unwrap();
        assert_eq!(next.phrases.replace("Next.js"), "Next.js");
        assert_eq!(next.phrases.replace("next.js"), "next.js");
        assert_eq!(
            next.phrases.replace("deploy Next.js now"),
            "deploy Next.js now"
        );
        assert_eq!(
            next.phrases.replace("wait for next week"),
            "wait for Next.js week"
        );

        let hub = corrections_for(&[entry("Open Code Hub", &["open code"])]).unwrap();
        assert_eq!(hub.phrases.replace("Open Code Hub"), "Open Code Hub");
        assert_eq!(hub.phrases.replace("open code"), "Open Code Hub");
    }

    fn corrected_text(boost: VocabularyBoost, entries: &[VocabularyEntry], text: &str) -> String {
        corrections_for_boost(boost, entries).map_or_else(
            || text.to_owned(),
            |corrections| corrections.phrases.replace(text),
        )
    }

    #[test]
    fn a_term_without_spellings_still_protects_itself() {
        let corrections =
            corrections_for(&[entry("Next.js", &[]), entry("Nest", &["next"])]).unwrap();
        assert_eq!(corrections.phrases.replace("next.js"), "next.js");
        assert_eq!(corrections.phrases.replace("Next.js"), "Next.js");
        assert_eq!(
            corrections.phrases.replace("wait for next"),
            "wait for Nest"
        );
    }

    #[test]
    fn an_entry_without_a_term_is_skipped() {
        assert!(corrections_for(&[entry("  ", &["next"])]).is_none());
        let corrections =
            corrections_for(&[entry("", &["next"]), entry("Rust", &["rost"])]).unwrap();
        assert_eq!(
            corrections.phrases.replace("wait for next"),
            "wait for next"
        );
        assert_eq!(corrections.phrases.replace("push to rost"), "push to Rust");
    }

    #[test]
    fn a_term_keeps_its_casing_outside_its_spellings() {
        let corrections = corrections_for(&[entry("Rust", &["rost"])]).unwrap();
        assert_eq!(
            corrections.phrases.replace("rust on the car"),
            "rust on the car"
        );
        assert_eq!(
            corrections.phrases.replace("RUST on the car"),
            "RUST on the car"
        );
        assert_eq!(corrections.phrases.replace("push to rost"), "push to Rust");
    }

    #[test]
    fn a_timed_word_keeps_its_casing_and_takes_a_spelling() {
        let corrections = corrections_for(&[entry("Rust", &["rost"])]).unwrap();
        let mut transcript = timed_transcript("rust or rost", &["rust", "or", "rost"]);
        correct_hex(&mut transcript, &corrections);
        assert_eq!(timed_words(&transcript), ["rust", "or", "Rust"]);
    }

    #[test]
    fn a_one_letter_spelling_is_ignored() {
        // The engine ignores a spelling under two letters, counted after
        // dropping ASCII spaces and punctuation, so "I" for "AI" leaves
        // "I think" alone.
        assert_eq!(
            corrected_text(VocabularyBoost::Normal, &[entry("AI", &["I"])], "I think"),
            "I think"
        );
        assert_eq!(
            corrected_text(VocabularyBoost::Normal, &[entry("AI", &["a."])], "a. test"),
            "a. test"
        );
        assert!(!spelling_is_usable("Ж"), "a non-ASCII letter counts once");
        assert!(
            !spelling_is_usable("İ"),
            "the engine never lowercases, so İ stays one character"
        );
        assert!(spelling_is_usable("Жж"));
        assert_eq!(
            corrections_for(&[entry("AI", &["a.b"])])
                .unwrap()
                .phrases
                .replace("a.b test"),
            "AI test"
        );
    }

    #[test]
    fn sounds_like_corrections_need_a_boost_and_skip_the_terms_own_spelling() {
        let entries = [
            entry("GitHub", &["jethub", "GitHub", "JETHUB"]),
            entry("Rune", &[]),
        ];
        let corrected = corrections_for_boost(VocabularyBoost::Normal, &entries).unwrap();
        assert_eq!(
            corrected.phrases.replace("GitHub is jethub"),
            "GitHub is GitHub"
        );
        assert!(corrections_for_boost(VocabularyBoost::Off, &entries).is_none());
        assert_eq!(
            corrected_text(VocabularyBoost::Off, &entries, "push to jethub"),
            "push to jethub"
        );
        assert!(corrections_for(&[entry("Rune", &[])]).is_none());
        // An entry whose only spelling restates its term adds nothing, so no
        // identity rule survives on its own.
        assert!(corrections_for(&[entry("Next.js", &["next.js"])]).is_none());
    }

    fn timed_transcript(text: &str, words: &[&str]) -> Transcript {
        let segment = |text: &str| TranscriptSegment {
            start_ms: 0,
            end_ms: 0,
            text: text.into(),
        };
        Transcript {
            text: text.into(),
            segments: vec![segment(text)],
            words: words.iter().map(|word| segment(word)).collect(),
        }
    }

    fn timed_words(transcript: &Transcript) -> Vec<&str> {
        transcript
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect()
    }

    #[test]
    fn a_transcripts_text_segments_and_words_are_corrected() {
        let replacement = || TextReplacement {
            matched_phrase: "JetHub".into(),
            output: "GitHub".into(),
        };
        let corrections = SoundsLikeCorrections {
            phrases: ReplacementSet::new(&[replacement()]),
            words: ReplacementSet::new(&[replacement()]),
        };
        let mut transcript = timed_transcript("push to JetHub.", &["push", "to", "JetHub."]);
        correct_hex(&mut transcript, &corrections);
        assert_eq!(transcript.text, "push to GitHub.");
        assert_eq!(transcript.segments[0].text, "push to GitHub.");
        assert_eq!(timed_words(&transcript), ["push", "to", "GitHub."]);
    }

    #[test]
    fn a_multi_word_spelling_corrects_text_and_segments_but_not_words() {
        let corrections = corrections_for(&[entry("OpenCode", &["open code"])]).unwrap();
        let mut transcript = timed_transcript("use open code now", &["use", "open", "code", "now"]);
        correct_hex(&mut transcript, &corrections);
        assert_eq!(transcript.text, "use OpenCode now");
        assert_eq!(transcript.segments[0].text, "use OpenCode now");
        // A multi-word spelling cannot match inside one timed word.
        assert_eq!(timed_words(&transcript), ["use", "open", "code", "now"]);
    }

    #[test]
    fn hints_fold_into_the_list_without_duplicates() {
        let mut list = vec![entry("OpenCode", &["open code"])];
        assert!(fold_hints(&mut list, "opencode, Effect;Rune\n  ,Effect"));
        assert_eq!(
            list,
            [
                entry("OpenCode", &["open code"]),
                entry("Effect", &[]),
                entry("Rune", &[]),
            ]
        );
        assert!(!fold_hints(&mut list, "Rune, effect"));
        assert!(!fold_hints(&mut list, "  "));
    }

    #[test]
    fn boost_reads_and_writes_as_its_name() {
        for boost in VocabularyBoost::ALL {
            assert_eq!(VocabularyBoost::from_index(boost as u8), boost);
        }
        assert_eq!(
            serde_json::to_value(VocabularyBoost::Strong).unwrap(),
            serde_json::json!("strong")
        );
    }

    #[test]
    fn sounds_like_splits_on_commas() {
        assert_eq!(
            parse_sounds_like(" capuchin,, cap  a chino ,"),
            ["capuchin", "cap a chino"]
        );
        assert!(parse_sounds_like(" , ").is_empty());
    }

    #[test]
    fn saved_entries_read_without_loading_settings() {
        let directory = std::env::temp_dir().join(format!("hex-vocabulary-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        assert_eq!(read_from(&path).unwrap(), []);
        std::fs::write(&path, r#"{"sound_effects": false}"#).unwrap();
        assert_eq!(read_from(&path).unwrap(), []);
        std::fs::write(
            &path,
            r#"{"vocabulary": [{"term": "Rune"}, {"term": "Cappuccino", "sounds_like": ["capuchin"]}]}"#,
        )
        .unwrap();
        assert_eq!(
            read_from(&path).unwrap(),
            [entry("Rune", &[]), entry("Cappuccino", &["capuchin"])]
        );
        std::fs::write(&path, "{").unwrap();
        assert!(read_from(&path).is_err());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
