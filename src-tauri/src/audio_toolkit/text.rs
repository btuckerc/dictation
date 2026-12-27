use once_cell::sync::Lazy;
use regex::Regex;
use std::sync::{Arc, Mutex};

mod vocabulary;
use vocabulary::{soundex_code, Candidate};

#[cfg(test)]
mod vocabulary_tests;

fn build_match_key(word: &str) -> String {
    let mut key = String::with_capacity(word.len());
    append_match_key(&mut key, word);
    key
}

fn append_match_key(key: &mut String, word: &str) {
    if word.is_ascii() {
        key.extend(
            word.bytes()
                .filter(u8::is_ascii_alphanumeric)
                .map(|b| b.to_ascii_lowercase() as char),
        );
    } else {
        key.extend(
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase),
        );
    }
}

// Normalized keys contain only ASCII digits and lowercase letters.
fn character_set(key: &str) -> u64 {
    key.bytes().fold(0, |set, byte| {
        let bit = if byte.is_ascii_digit() {
            byte - b'0'
        } else {
            10 + (byte.to_ascii_lowercase() - b'a')
        };
        set | (1u64 << bit)
    })
}

struct CustomWordMatchKey {
    characters: u64,
    word_index: usize,
    key: String,
    soundex: Option<u32>,
}

fn build_custom_word_match_keys(word: &str, word_index: usize) -> Vec<CustomWordMatchKey> {
    let primary_key = build_match_key(word);
    let mut keys = Vec::with_capacity(2);

    // The fallback matcher is intentionally limited to ASCII terms. Its
    // whitespace tokenization and Soundex scoring are not suitable for CJK
    // scripts. Unicode custom words remain available to models that accept
    // them as native decode prompts; they are simply skipped by this fallback.
    if is_supported_fuzzy_key(&primary_key) {
        keys.push(CustomWordMatchKey {
            word_index,
            soundex: soundex_code(&primary_key),
            characters: character_set(&primary_key),
            key: primary_key.clone(),
        });
    }

    if word.contains('&') {
        let expanded_key = build_match_key(&word.replace('&', " and "));
        if is_supported_fuzzy_key(&expanded_key) && expanded_key != primary_key {
            keys.push(CustomWordMatchKey {
                word_index,
                soundex: soundex_code(&expanded_key),
                characters: character_set(&expanded_key),
                key: expanded_key,
            });
        }
    }

    keys
}

fn is_supported_fuzzy_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Finds the best matching custom word for a candidate string
///
/// Uses Levenshtein distance and Soundex phonetic matching to find
/// the best match below the given threshold.
///
/// # Arguments
/// * `candidate` - The cleaned/lowercased candidate string to match
/// * `custom_words` - Original custom words (for returning the replacement)
/// * `custom_word_match_keys` - Normalized custom-word keys for comparison
/// * `threshold` - Maximum similarity score to accept
///
/// # Returns
/// The best matching custom word and its score, if any match was found
fn find_best_match<'a>(
    candidate: &str,
    custom_words: &'a [String],
    custom_word_match_keys: &VocabularyIndex,
    threshold: f64,
) -> Option<(&'a String, f64)> {
    let pattern = Candidate::new(candidate)?;

    let mut best_match: Option<&String> = None;
    let mut best_score = f64::MAX;

    // Supported keys are ASCII. Compute candidate properties once per
    // n-gram, and skip edit distance when even the best score cannot win.
    let candidate_len = candidate.len();
    let phonetic = soundex_code(candidate);
    let characters = character_set(candidate);
    for &slot in &custom_word_match_keys.by_len[candidate_len] {
        let custom_word_key = &custom_word_match_keys.keys[slot];
        let custom_word_len = custom_word_key.key.len();
        let len_diff = candidate_len.abs_diff(custom_word_len) as f64;
        let max_len = candidate_len.max(custom_word_len) as f64;

        if candidate == custom_word_key.key && threshold > 0.0 {
            return Some((&custom_words[custom_word_key.word_index], 0.0));
        }
        // Numeric keys never receive a phonetic boost.
        let phonetic_match = phonetic.is_some() && phonetic == custom_word_key.soundex;
        let weight = if phonetic_match { 0.3 } else { 1.0 };
        // One edit can remove and introduce at most one distinct character
        // each. A substitution can do both, so take the larger count.
        let missing = (custom_word_key.characters & !characters).count_ones();
        let extra = (characters & !custom_word_key.characters).count_ones();
        let min_distance = len_diff.max(missing.max(extra) as f64);
        let minimum = (min_distance / max_len) * weight;
        if minimum >= threshold || minimum >= best_score {
            continue;
        }
        let combined_score = (pattern.distance(&custom_word_key.key) as f64 / max_len) * weight;

        // Accept if the score is good enough (configurable threshold)
        if combined_score < threshold && combined_score < best_score {
            best_match = Some(&custom_words[custom_word_key.word_index]);
            best_score = combined_score;
        }
    }

    best_match.map(|m| (m, best_score))
}

#[derive(Default)]
struct VocabularyIndex {
    keys: Box<[CustomWordMatchKey]>,
    by_len: Vec<Vec<usize>>,
}

impl VocabularyIndex {
    fn new(words: &[String]) -> Self {
        let keys: Box<[_]> = words
            .iter()
            .enumerate()
            .flat_map(|(index, word)| build_custom_word_match_keys(word, index))
            .collect();
        let mut by_len = vec![Vec::new(); Candidate::MAX_LEN + 1];
        // Append in dictionary order so equal scores keep the first key.
        for (slot, key) in keys.iter().enumerate() {
            let len = key.key.len();
            // Allow two edits or 25% of the longer length. For a longer
            // candidate n, n - len <= n / 4 means n <= len + len / 3.
            let first = len.saturating_sub(2.max(len / 4)).max(1);
            let last = (len + 2.max(len / 3)).min(Candidate::MAX_LEN);
            for bucket in by_len.iter_mut().take(last + 1).skip(first) {
                bucket.push(slot);
            }
        }
        Self { keys, by_len }
    }
}

#[derive(Default)]
struct CustomVocabulary {
    words: Vec<String>,
    index: Arc<VocabularyIndex>,
}

fn custom_word_keys(words: &[String]) -> Arc<VocabularyIndex> {
    static CACHE: Lazy<Mutex<CustomVocabulary>> = Lazy::new(Mutex::default);
    let mut cached = CACHE.lock().unwrap_or_else(|err| err.into_inner());
    // Key indices and ties depend on the exact order of the configured words.
    if cached.words != words {
        *cached = CustomVocabulary {
            words: words.to_vec(),
            index: Arc::new(VocabularyIndex::new(words)),
        };
    }
    // Keep this snapshot valid across settings changes without locking during matching.
    Arc::clone(&cached.index)
}

/// Applies custom word corrections to transcribed text using fuzzy matching
///
/// This function corrects words in the input text by finding the best matches
/// from a list of custom words using a combination of:
/// - Levenshtein distance for string similarity
/// - Soundex phonetic matching for pronunciation similarity
/// - N-gram matching for multi-word speech artifacts (e.g., "Charge B" -> "ChargeBee")
///
/// # Arguments
/// * `text` - The input text to correct
/// * `custom_words` - List of custom words to match against
/// * `threshold` - Maximum similarity score to accept (exclusive, so 0.0 disables matching)
///
/// # Returns
/// The corrected text with custom words applied
pub fn apply_custom_words(text: &str, custom_words: &[String], threshold: f64) -> String {
    let custom_word_match_keys = custom_word_keys(custom_words);
    if custom_words.is_empty() {
        return text.to_string();
    }

    struct Fragment<'a> {
        original: &'a str,
        key: std::ops::Range<usize>,
        prefix: &'a str,
        suffix: &'a str,
    }

    // Normalize each fragment once. Byte offsets into this buffer let
    // overlapping n-grams share their keys, including Unicode expansions.
    let mut normalized = String::with_capacity(text.len());
    let words: Vec<_> = text
        .split_whitespace()
        .map(|word| {
            let start = normalized.len();
            append_match_key(&mut normalized, word);
            let (prefix, suffix) = extract_punctuation(word);
            Fragment {
                original: word,
                key: start..normalized.len(),
                prefix,
                suffix,
            }
        })
        .collect();
    let mut result = String::with_capacity(text.len());
    let mut i = 0;

    while i < words.len() {
        if i != 0 {
            result.push(' ');
        }
        let mut best_match: Option<(usize, &String, f64)> = None;

        // Consider n-grams up to three words and choose the closest match. A
        // longest-first match can consume a following ordinary word when both
        // candidates happen to share a Soundex code (for example,
        // "Charge B, che" matching "ChargeBee").
        // A trailing punctuation mark closes the candidate at that word.
        let window = &words[i..words.len().min(i + 3)];
        let limit = window
            .iter()
            .position(|word| !word.suffix.is_empty())
            .map_or(window.len(), |end| end + 1);
        for n in (1..=limit).rev() {
            let ngram = &normalized[window[0].key.start..window[n - 1].key.end];

            if let Some((replacement, score)) =
                find_best_match(ngram, custom_words, &custom_word_match_keys, threshold)
            {
                let is_better = best_match
                    .as_ref()
                    .is_none_or(|(_, _, best_score)| score < *best_score);
                if is_better {
                    best_match = Some((n, replacement, score));
                }
            }
        }

        if let Some((n, replacement, _)) = best_match {
            result.push_str(window[0].prefix);
            result.push_str(&preserve_case_pattern(window[0].original, replacement));
            result.push_str(window[n - 1].suffix);
            i += n;
        } else {
            result.push_str(words[i].original);
            i += 1;
        }
    }

    result
}

/// Preserves the case pattern of the original word when applying a replacement
fn preserve_case_pattern(original: &str, replacement: &str) -> String {
    if original.chars().all(|c| c.is_uppercase()) {
        replacement.to_uppercase()
    } else if original.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut chars: Vec<char> = replacement.chars().collect();
        if let Some(first_char) = chars.get_mut(0) {
            *first_char = first_char.to_uppercase().next().unwrap_or(*first_char);
        }
        chars.into_iter().collect()
    } else {
        replacement.to_string()
    }
}

/// Extracts punctuation prefix and suffix from a word
fn extract_punctuation(word: &str) -> (&str, &str) {
    // String slices use byte offsets. Derive both boundaries from char_indices
    // so multibyte punctuation such as `。` and `「」` can never be split.
    let prefix_end = word
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(index, _)| index)
        .unwrap_or(word.len());
    let suffix_start = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(index, c)| index + c.len_utf8())
        .unwrap_or(0);

    let prefix = if prefix_end > 0 {
        &word[..prefix_end]
    } else {
        ""
    };

    let suffix = if suffix_start < word.len() {
        &word[suffix_start..]
    } else {
        ""
    };

    (prefix, suffix)
}

/// Evidence for the language of the text being cleaned.
///
/// This intentionally describes the transcription output, not Dictation's UI
/// language. Unknown output languages fail closed: built-in filler removal is
/// skipped rather than applying a language profile speculatively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputLanguageEvidence {
    UserSelected(String),
    ModelConstrained(String),
    /// The transcription model itself identified the language (audio-based
    /// LID, e.g. Whisper in auto mode).
    ModelDetected(String),
    /// Detected from the transcribed text with high confidence, constrained to
    /// the model's supported languages. Weakest accepted evidence.
    TextDetected(String),
    TranslatedToEnglish,
    Unknown,
}

impl OutputLanguageEvidence {
    fn language(&self) -> Option<&str> {
        match self {
            Self::UserSelected(language)
            | Self::ModelConstrained(language)
            | Self::ModelDetected(language)
            | Self::TextDetected(language) => Some(language),
            Self::TranslatedToEnglish => Some("en"),
            Self::Unknown => None,
        }
    }
}

/// Filler tokens that are not lexical words in any language Dictation's models can
/// output, so removing them cannot corrupt text regardless of the (possibly
/// unknown) output language. Kept deliberately conservative: anything that is a
/// real word somewhere ("um" pt/de, "ha" es, "ah"/"eh" interjections, "mm"
/// millimetres) belongs in the language-gated lists instead.
const UNIVERSAL_FILLER_WORDS: &[&str] = &[
    "uh", "uhm", "umm", "uhh", "uhhh", "ehh", "ehm", "ahm", "hmm", "hm", "mmm", "хм", "ммм",
];

const ENGLISH_FILLER_WORDS: &[&str] = &["um", "ah", "eh", "ha"];

fn filler_patterns(words: &[impl AsRef<str>]) -> Vec<Regex> {
    words
        .iter()
        .filter_map(|word| {
            Regex::new(&format!(r"(?i)\b{}\b[,.]?", regex::escape(word.as_ref()))).ok()
        })
        .collect()
}

#[derive(Default)]
struct CustomFillers {
    words: Vec<String>,
    patterns: Arc<[Regex]>,
}

fn custom_filler_patterns(words: &[String]) -> Arc<[Regex]> {
    static CACHE: Lazy<Mutex<CustomFillers>> = Lazy::new(Mutex::default);
    let mut cached = CACHE.lock().unwrap_or_else(|err| err.into_inner());
    // Overlapping phrases make replacement order significant.
    if cached.words != words {
        *cached = CustomFillers {
            words: words.to_vec(),
            patterns: filler_patterns(words).into(),
        };
    }
    // Release the lock before matching, even if another call changes settings.
    Arc::clone(&cached.patterns)
}

static UNIVERSAL_PATTERNS: Lazy<Vec<Regex>> = Lazy::new(|| filler_patterns(UNIVERSAL_FILLER_WORDS));

/// Filler words that are only safe to remove with evidence for the output
/// language, because the same token is a real word elsewhere (e.g. Portuguese
/// "um" = "a/an", German "um" = "at/around", Spanish "ha" = "has").
fn gated_filler_words_for_language(base_lang: &str) -> &'static [Regex] {
    static EN: Lazy<Vec<Regex>> = Lazy::new(|| filler_patterns(ENGLISH_FILLER_WORDS));
    static DE: Lazy<Vec<Regex>> = Lazy::new(|| filler_patterns(&["äh", "ähm"]));
    static FR: Lazy<Vec<Regex>> = Lazy::new(|| filler_patterns(&["euh"]));

    match base_lang {
        "en" => &EN,
        "de" => &DE,
        "fr" => &FR,
        _ => &[],
    }
}

fn is_english_filler(word: &[u8]) -> bool {
    match word {
        [a, b] => matches!(
            &[a.to_ascii_lowercase(), b.to_ascii_lowercase()],
            b"uh" | b"hm" | b"um" | b"ah" | b"eh" | b"ha"
        ),
        [a, b, c] => matches!(
            &[
                a.to_ascii_lowercase(),
                b.to_ascii_lowercase(),
                c.to_ascii_lowercase()
            ],
            b"uhm" | b"umm" | b"uhh" | b"ehh" | b"ehm" | b"ahm" | b"hmm" | b"mmm"
        ),
        _ => word.eq_ignore_ascii_case(b"uhhh"),
    }
}

// On ASCII input, regex word boundaries delimit runs of letters, digits and
// underscores. Each built-in match consumes at most one following comma or period.
fn remove_ascii_english_fillers(text: &str) -> String {
    let bytes = text.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut output = String::with_capacity(bytes.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_word(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && is_word(bytes[i]) {
            i += 1;
        }
        if is_english_filler(&bytes[start..i]) {
            output.push_str(&text[copied..start]);
            if matches!(bytes.get(i), Some(b',' | b'.')) {
                i += 1;
            }
            copied = i;
        }
    }
    output.push_str(&text[copied..]);
    output
}

/// Removes filler words from transcription output when enabled.
///
/// Built-in removal is two-tiered: [`UNIVERSAL_FILLER_WORDS`] apply regardless
/// of language evidence, while [`gated_filler_words_for_language`] tokens are
/// only removed when the output language is known. A custom list is an
/// explicit user override and replaces both tiers without requiring language
/// evidence. `Some(empty vec)` disables removal, preserving the legacy
/// power-user setting. The master toggle takes precedence over both built-in
/// and custom lists.
///
/// # Arguments
/// * `text` - The raw transcription text to filter
/// * `language` - Evidence for the language of the transcription output
/// * `custom_filler_words` - Optional user-provided filler word list. `Some(vec)` overrides
///   language defaults; `Some(empty vec)` disables filtering; `None` uses language defaults.
/// * `enabled` - Whether filler-word removal is enabled
///
/// # Returns
/// The text with configured filler words removed
pub fn remove_filler_words(
    text: &str,
    language: &OutputLanguageEvidence,
    custom_filler_words: &Option<Vec<String>>,
    enabled: bool,
) -> String {
    if !enabled {
        return text.to_string();
    }

    let custom;
    let (patterns, gated): (&[Regex], &[Regex]) = match custom_filler_words {
        Some(words) => {
            custom = custom_filler_patterns(words);
            (&custom, &[])
        }
        None => {
            let base_lang = language
                .language()
                .and_then(|lang| lang.split(['-', '_']).next())
                .unwrap_or_default();
            if base_lang == "en" && text.is_ascii() {
                return remove_ascii_english_fillers(text);
            }
            (
                &UNIVERSAL_PATTERNS,
                gated_filler_words_for_language(base_lang),
            )
        }
    };

    let mut filtered = text.to_string();
    for pattern in patterns.iter().chain(gated) {
        if let std::borrow::Cow::Owned(updated) = pattern.replace_all(&filtered, "") {
            filtered = updated;
        }
    }

    filtered
}

/// Applies non-filler transcription cleanup.
///
/// Kept separate from [`remove_filler_words`] so disabling filler deletion
/// does not also disable the existing repeated-word and whitespace cleanup.
pub fn normalize_transcription_output(text: &str) -> String {
    if !text.is_ascii() {
        return normalize_unicode(text);
    }

    // Joining tokens with a single space also handles trimming and empty input.
    // split_whitespace includes vertical tabs, unlike split_ascii_whitespace.
    let mut output = String::with_capacity(text.len());
    let mut first = "";
    let mut first_end = 0;
    let mut count = 0usize;
    for word in text.split_whitespace() {
        if word.eq_ignore_ascii_case(first) && word.bytes().all(|b| b.is_ascii_alphabetic()) {
            count += 1;
            if count >= 3 {
                // Keep both spellings until the third occurrence confirms a stutter.
                output.truncate(first_end);
                continue;
            }
        } else {
            first = word;
            count = 1;
        }
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
        if count == 1 {
            first_end = output.len();
        }
    }
    output
}

fn normalize_unicode(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut first = "";
    let mut first_lower = String::new();
    let mut first_end = 0;
    let mut count = 0usize;
    for word in text.split_whitespace() {
        // After a matching alphabetic pair, known spellings need no more allocations.
        if count >= 2 && (word == first || word == first_lower) {
            output.truncate(first_end);
            continue;
        }
        // Whole-word lowercasing handles contextual forms like Greek final sigma.
        // Check alphabeticity after lowercasing since İ expands to i plus a mark.
        let lower = word.to_lowercase();
        if lower == first_lower && (count >= 2 || lower.chars().all(char::is_alphabetic)) {
            count += 1;
            if count >= 3 {
                output.truncate(first_end);
                continue;
            }
        } else {
            first = word;
            first_lower = lower;
            count = 1;
        }
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
        if count == 1 {
            first_end = output.len();
        }
    }
    output
}

/// Characters that already end a sentence (or deliberately end the text), in
/// the scripts Handy's models emit. Text ending in one of these is left alone,
/// so a model-produced `?` or `!` always wins over the appended period.
const SENTENCE_ENDERS: &[char] = &[
    '.', '!', '?', '…', ':', // Latin & shared
    '。', '！', '？', '．', '：', // CJK full-width
    '؟',  // Arabic question mark
    '।', '॥', // Devanagari danda
    '։', // Armenian full stop
    '።', // Ethiopic full stop
];

/// Soft separators a model sometimes leaves at the end of a cut-off utterance;
/// these are replaced by the sentence ender rather than followed by one.
const TRAILING_SEPARATORS: &[char] = &[',', ';', '，', '、', '；', '،'];

/// Closing quotes/brackets that may follow a sentence ender (`"Done."`, `(yes!)`).
const CLOSING_MARKS: &[char] = &['"', '\'', '”', '’', '»', '」', '』', ')', ']', '}', '）'];

/// Ensures `text` ends with sentence-ending punctuation.
///
/// Punctuation already chosen by the transcription model (or LLM
/// post-processing) — `.`, `?`, `!`, `…`, CJK `。？！`, etc. — is preserved; only
/// text with no terminal punctuation gets one. A trailing comma or semicolon
/// is replaced. The appended mark is `。` after CJK text and `.` otherwise.
/// Trailing whitespace is trimmed; empty text is returned unchanged.
pub fn ensure_sentence_ending(text: &str) -> String {
    let trimmed = text.trim_end();
    let core = trimmed.trim_end_matches(CLOSING_MARKS);
    let Some(last) = core.chars().next_back() else {
        return trimmed.to_string();
    };

    if SENTENCE_ENDERS.contains(&last) {
        return trimmed.to_string();
    }

    let (body, preceding) = if TRAILING_SEPARATORS.contains(&last) {
        let body = core[..core.len() - last.len_utf8()].trim_end();
        (body, body.chars().next_back())
    } else {
        (core, Some(last))
    };
    let Some(preceding) = preceding else {
        // Text was only a separator; nothing meaningful to terminate.
        return trimmed.to_string();
    };

    let ender = if is_cjk(preceding) { '。' } else { '.' };
    let closing = &trimmed[core.len()..];
    let mut result = String::with_capacity(body.len() + ender.len_utf8() + closing.len());
    result.push_str(body);
    result.push(ender);
    result.push_str(closing);
    result
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}'   // Hiragana, Katakana
        | '\u{3400}'..='\u{4DBF}' // CJK Extension A
        | '\u{4E00}'..='\u{9FFF}' // CJK Unified Ideographs
        | '\u{F900}'..='\u{FAFF}' // CJK Compatibility Ideographs
        | '\u{FF66}'..='\u{FF9F}' // Half-width Katakana
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise the complete cleanup sequence with an explicitly selected
    /// language. Individual tests below predate the split between filler
    /// removal and non-filler normalization.
    fn filter_transcription_output(
        text: &str,
        language: &str,
        custom_filler_words: &Option<Vec<String>>,
    ) -> String {
        let language = OutputLanguageEvidence::UserSelected(language.to_string());
        let filtered = remove_filler_words(text, &language, custom_filler_words, true);
        normalize_transcription_output(&filtered)
    }

    #[test]
    fn test_apply_custom_words_exact_match() {
        let text = "hello world";
        let custom_words = vec!["Hello".to_string(), "World".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "Hello World");
    }

    #[test]
    fn test_apply_custom_words_fuzzy_match() {
        let text = "helo wrold";
        let custom_words = vec!["hello".to_string(), "world".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_preserve_case_pattern() {
        assert_eq!(preserve_case_pattern("HELLO", "world"), "WORLD");
        assert_eq!(preserve_case_pattern("Hello", "world"), "World");
        assert_eq!(preserve_case_pattern("hello", "WORLD"), "WORLD");
    }

    #[test]
    fn test_extract_punctuation() {
        assert_eq!(extract_punctuation("hello"), ("", ""));
        assert_eq!(extract_punctuation("!hello?"), ("!", "?"));
        assert_eq!(extract_punctuation("...hello..."), ("...", "..."));
    }

    #[test]
    fn test_extract_punctuation_uses_unicode_boundaries() {
        assert_eq!(extract_punctuation("你好。"), ("", "。"));
        assert_eq!(extract_punctuation("「你好」"), ("「", "」"));
        assert_eq!(extract_punctuation("你好！"), ("", "！"));
    }

    #[test]
    fn test_empty_custom_words() {
        let text = "hello world";
        let custom_words = vec![];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn ascii_english_fillers_match_ordered_regexes() {
        let language = OutputLanguageEvidence::UserSelected("en_US".into());
        let patterns = UNIVERSAL_PATTERNS
            .iter()
            .chain(gated_filler_words_for_language("en"));
        let check = |text: &str| {
            let expected = patterns
                .clone()
                .fold(text.to_owned(), |s, re| re.replace_all(&s, "").into_owned());
            assert_eq!(
                remove_filler_words(text, &language, &None, true),
                expected,
                "{text:?}"
            );
        };
        for word in UNIVERSAL_FILLER_WORDS
            .iter()
            .filter(|word| word.is_ascii())
            .chain(ENGLISH_FILLER_WORDS)
        {
            check(&format!(
                "{word},{}..'{word}' _{word} {word}2 x{word} {word}_ {word}!",
                word.to_ascii_uppercase()
            ));
        }
        check("Um,uh.HA...eh? uhhh-uhhhh \tHm\nAhm,.,mmm");
        check("café-um хм ммм uhé um\u{301}");
    }

    #[test]
    fn test_filter_filler_words() {
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "So I was thinking about this");
    }

    #[test]
    fn test_filter_filler_words_case_insensitive() {
        let text = "UHM this is UH a test";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "this is a test");
    }

    #[test]
    fn test_filter_filler_words_with_punctuation() {
        let text = "Well, uhm, I think, uh. that's right";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Well, I think, that's right");
    }

    #[test]
    fn test_filter_cleans_whitespace() {
        let text = "Hello    world   test";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Hello world test");
    }

    #[test]
    fn test_filter_trims() {
        let text = "  Hello world  ";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Hello world");
    }

    #[test]
    fn test_filter_combined() {
        let text = "  Uhm, so I was, uh, thinking about this  ";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "so I was, thinking about this");
    }

    #[test]
    fn test_filter_preserves_valid_text() {
        let text = "This is a completely normal sentence.";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "This is a completely normal sentence.");
    }

    #[test]
    fn normalization_preserves_spelling_and_word_boundaries() {
        for (input, expected) in [
            (" \x0b\x0c\t\r\n", ""),
            ("  No\x0bNO\tgo Go GO go  YES yes", "No NO go YES yes"),
            ("a! A! a! 1 1 1", "a! A! a! 1 1 1"),
            ("K\u{a0}K k É é", "K É é"),
        ] {
            assert_eq!(normalize_transcription_output(input), expected);
        }
    }

    #[test]
    fn unicode_stutters_use_whole_word_lowercase_and_keep_original_spellings() {
        for (input, expected) in [
            ("\u{85}\u{a0}\u{2003}\u{3000}", ""),
            ("É\u{2028}é  中文 中文 中文 É é É é", "É é 中文 É"),
            ("ΟΣ ος ΟΣ οσ οσ", "ΟΣ οσ οσ"),
            ("İ İ İ i\u{307} é! É! é!", "İ İ İ i\u{307} é! É! é!"),
        ] {
            assert_eq!(normalize_transcription_output(input), expected, "{input:?}");
        }
    }

    // Keep the original algorithm as an independent oracle for both paths.
    static MULTI_SPACE_PATTERN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s{2,}").unwrap());

    /// Collapses repeated words (3+ repetitions) to a single instance.
    /// E.g., "wh wh wh wh" -> "wh", "I I I I" -> "I"
    fn collapse_stutters(text: &str) -> String {
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return text.to_string();
        }

        let mut result: Vec<&str> = Vec::new();
        let mut i = 0;

        while i < words.len() {
            let word = words[i];
            let word_lower = word.to_lowercase();

            if word_lower.chars().all(|c| c.is_alphabetic()) {
                // Count consecutive repetitions (case-insensitive)
                let mut count = 1;
                while i + count < words.len() && words[i + count].to_lowercase() == word_lower {
                    count += 1;
                }

                // If 3+ repetitions, collapse to single instance
                if count >= 3 {
                    result.push(word);
                    i += count;
                } else {
                    result.push(word);
                    i += 1;
                }
            } else {
                result.push(word);
                i += 1;
            }
        }

        result.join(" ")
    }

    fn original_normalization(text: &str) -> String {
        let mut normalized = collapse_stutters(text);

        // Clean up multiple spaces to single space
        normalized = MULTI_SPACE_PATTERN
            .replace_all(&normalized, " ")
            .to_string();

        // Trim leading/trailing whitespace
        normalized.trim().to_string()
    }

    #[test]
    fn generated_normalization_matches_original_unicode_and_regex_path() {
        let mut seed = 1199u32;
        let mut next = |limit: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 10) as usize % limit
        };
        let words = [
            "a", "La", "test", "a,", "1", "can't", "", "a\0", "é", "İ", "中文", "A\u{301}",
        ];
        let spaces = ["", " ", "  ", "\t", "\r\n", "\x0b", "\x0c", "\u{2003}"];
        for i in 0..5000 {
            let unicode = i % 5 == 0;
            let mut input = String::new();
            for _ in 0..next(30) {
                let word = words[next(if unicode { words.len() } else { 8 })];
                for _ in 0..next(7) {
                    input.push_str(spaces[next(if unicode { spaces.len() } else { 7 })]);
                    if next(2) == 0 {
                        input.push_str(word);
                    } else {
                        input.push_str(&word.to_ascii_uppercase());
                    }
                }
            }
            assert_eq!(
                normalize_transcription_output(&input),
                original_normalization(&input),
                "{input:?}"
            );
        }
    }

    #[test]
    fn test_filter_stutter_collapse() {
        let text = "w wh wh wh wh wh wh wh wh wh why";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "w wh why");
    }

    #[test]
    fn test_filter_stutter_short_words() {
        let text = "I I I I think so so so so";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "I think so");
    }

    #[test]
    fn test_filter_stutter_longer_words() {
        let text = "Check data doc doc doc doc documentation.";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "Check data doc documentation.");
    }

    #[test]
    fn test_filter_stutter_mixed_case() {
        let text = "No NO no NO no";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "No");
    }

    #[test]
    fn test_filter_stutter_preserves_two_repetitions() {
        let text = "no no is fine";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "no no is fine");
    }

    #[test]
    fn test_filter_english_removes_um() {
        let text = "um I think um this is good";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "I think this is good");
    }

    #[test]
    fn test_filter_portuguese_preserves_um() {
        // "um" means "a/an" in Portuguese
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt", &None);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_spanish_preserves_ha() {
        // "ha" means "has" in Spanish
        let text = "ha sido un buen día";
        let result = filter_transcription_output(text, "es", &None);
        assert_eq!(result, "ha sido un buen día");
    }

    #[test]
    fn test_filter_language_code_with_region() {
        // "pt-BR" should normalize to "pt"
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt-BR", &None);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_custom_filler_words_override() {
        let custom = Some(vec!["okay".to_string(), "right".to_string()]);
        let text = "okay so I think right this works";
        let result = filter_transcription_output(text, "en", &custom);
        assert_eq!(result, "so I think this works");
    }

    #[test]
    fn test_filter_custom_filler_words_empty_disables() {
        let custom = Some(vec![]);
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &custom);
        // No filler words removed since custom list is empty
        assert_eq!(result, "So uhm I was thinking uh about this");
    }

    #[test]
    fn test_filter_unknown_language_still_removes_universal_fillers() {
        let text = "uh I think uhm this works";
        let result = filter_transcription_output(text, "xx", &None);
        assert_eq!(result, "I think this works");
    }

    #[test]
    fn test_filter_unknown_language_does_not_remove_um() {
        let text = "um I think this works";
        let result = filter_transcription_output(text, "xx", &None);
        assert_eq!(result, "um I think this works");
    }

    #[test]
    fn test_filter_unknown_evidence_removes_universal_keeps_gated() {
        let filtered = remove_filler_words(
            "uhh bueno hmm creo que um ha llegado",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&filtered),
            "bueno creo que um ha llegado"
        );

        let cyrillic = remove_filler_words(
            "хм я думаю ммм это работает",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&cyrillic),
            "я думаю это работает"
        );
    }

    #[test]
    fn test_filter_german_gated_fillers_require_evidence() {
        let text = "äh ich glaube ähm das passt";

        let unknown = remove_filler_words(text, &OutputLanguageEvidence::Unknown, &None, true);
        assert_eq!(normalize_transcription_output(&unknown), text);

        let result = filter_transcription_output(text, "de", &None);
        assert_eq!(result, "ich glaube das passt");
    }

    #[test]
    fn test_filter_preserves_millimetre_unit() {
        // "mm" was removed from the filler lists because it eats units.
        let text = "the screw is 5 mm long";
        let result = filter_transcription_output(text, "en", &None);
        assert_eq!(result, "the screw is 5 mm long");
    }

    #[test]
    fn test_filter_detected_evidence_unlocks_gated_fillers() {
        let model = remove_filler_words(
            "um I think this works",
            &OutputLanguageEvidence::ModelDetected("en".to_string()),
            &None,
            true,
        );
        assert_eq!(normalize_transcription_output(&model), "I think this works");

        let text = remove_filler_words(
            "euh je pense que ça marche",
            &OutputLanguageEvidence::TextDetected("fr".to_string()),
            &None,
            true,
        );
        assert_eq!(
            normalize_transcription_output(&text),
            "je pense que ça marche"
        );
    }

    #[test]
    fn test_filter_master_toggle_disables_custom_and_builtin_removal() {
        let text = "um customword I think";
        let language = OutputLanguageEvidence::UserSelected("en".to_string());
        let custom = Some(vec!["customword".to_string()]);

        let result = remove_filler_words(text, &language, &custom, false);

        assert_eq!(result, text);
    }

    #[test]
    fn custom_fillers_follow_edits_and_phrase_order() {
        let filter = |words: &[&str]| {
            let custom = Some(words.iter().map(|word| word.to_string()).collect());
            remove_filler_words(
                "You know, um.",
                &OutputLanguageEvidence::Unknown,
                &custom,
                true,
            )
        };
        assert_eq!(filter(&["you know", "you"]), " um.");
        assert_eq!(filter(&["you", "you know"]), " know, um.");
        assert_eq!(filter(&["um", "you know"]), " ");
        assert_eq!(filter(&[]), "You know, um.");
        assert_eq!(filter(&["you know", "you"]), " um.");
    }

    #[test]
    fn custom_fillers_preserve_unicode_boundaries_across_language_changes() {
        let custom = Some(vec!["хм".to_string(), "a.b".to_string()]);
        let text = "ХМ, хмель A.B. axb um";
        for language in [
            OutputLanguageEvidence::TranslatedToEnglish,
            OutputLanguageEvidence::Unknown,
            OutputLanguageEvidence::UserSelected("de".into()),
        ] {
            assert_eq!(
                remove_filler_words(text, &language, &custom, true),
                " хмель  axb um"
            );
        }
        assert_eq!(
            remove_filler_words(
                text,
                &OutputLanguageEvidence::TranslatedToEnglish,
                &None,
                true
            ),
            " хмель A.B. axb "
        );
    }

    #[test]
    fn test_filter_custom_words_apply_without_language_evidence() {
        let custom = Some(vec!["customword".to_string()]);
        let text = "customword should be removed but um should remain";

        let filtered = remove_filler_words(text, &OutputLanguageEvidence::Unknown, &custom, true);
        let result = normalize_transcription_output(&filtered);

        assert_eq!(result, "should be removed but um should remain");
    }

    #[test]
    fn test_apply_custom_words_ngram_two_words() {
        let text = "il cui nome è Charge B, che permette";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChargeBee,"), "unexpected result: {result}");
        assert!(!result.contains("Charge B"));
    }

    #[test]
    fn test_apply_custom_words_ngram_three_words() {
        let text = "use Chat G P T for this";
        let custom_words = vec!["ChatGPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChatGPT"));
    }

    #[test]
    fn test_apply_custom_words_prefers_longer_ngram() {
        let text = "Open AI GPT model";
        let custom_words = vec!["OpenAI".to_string(), "GPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "OpenAI GPT model");
    }

    #[test]
    fn test_apply_custom_words_ngram_preserves_case() {
        let text = "CHARGE B is great";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("CHARGEBEE"));
    }

    #[test]
    fn test_apply_custom_words_ngram_with_spaces_in_custom() {
        // Custom word with space should also match against split words
        let text = "using Mac Book Pro";
        let custom_words = vec!["MacBook Pro".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "using MacBook Pro");
    }

    #[test]
    fn test_apply_custom_words_trailing_number_not_doubled() {
        // Verify that trailing non-alpha chars (like numbers) aren't double-counted
        // between normalization stripping them and extract_punctuation capturing them
        let text = "use GPT4 for this";
        let custom_words = vec!["GPT-4".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        // Should NOT produce "GPT-44" (double-counting the trailing 4)
        assert!(
            !result.contains("GPT-44"),
            "got double-counted result: {}",
            result
        );
    }

    #[test]
    fn test_apply_custom_words_matches_ampersand_word() {
        let text = "send it to RD for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_matches_spoken_ampersand_word() {
        let text = "send it to R and D for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_preserves_ampersand_word() {
        let text = "send it to R&D for review";
        let custom_words = vec!["R&D".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.18);
        assert_eq!(result, "send it to R&D for review");
    }

    #[test]
    fn test_apply_custom_words_handles_unicode_punctuation() {
        let text = "「Handee。」";
        let custom_words = vec!["Handy".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "「Handy。」");
    }

    #[test]
    fn test_apply_custom_words_skips_cjk_fuzzy_matching() {
        let text = "你好。";
        let custom_words = vec!["你号".to_string()];
        let result = apply_custom_words(text, &custom_words, 1.0);
        assert_eq!(result, text);
    }

    #[test]
    fn test_ensure_sentence_ending_preserves_model_punctuation() {
        for text in [
            "Is it done?",
            "Ship it!",
            "All good.",
            "Wait…",
            "Here is the list:",
            "これは何ですか？",
            "你好。",
            "هل انتهيت؟",
            "He said \"stop!\"",
            "(yes.)",
        ] {
            assert_eq!(ensure_sentence_ending(text), text, "input: {text}");
        }
    }

    #[test]
    fn test_ensure_sentence_ending_appends_period() {
        assert_eq!(ensure_sentence_ending("hello world"), "hello world.");
        assert_eq!(ensure_sentence_ending("hello world  "), "hello world.");
        assert_eq!(ensure_sentence_ending("안녕하세요"), "안녕하세요.");
        assert_eq!(ensure_sentence_ending("see \"notes\""), "see \"notes.\"");
    }

    #[test]
    fn test_ensure_sentence_ending_uses_ideographic_period_for_cjk() {
        assert_eq!(ensure_sentence_ending("今日は晴れ"), "今日は晴れ。");
        assert_eq!(ensure_sentence_ending("你好"), "你好。");
        assert_eq!(ensure_sentence_ending("你好，"), "你好。");
    }

    #[test]
    fn test_ensure_sentence_ending_replaces_trailing_separator() {
        assert_eq!(ensure_sentence_ending("and then,"), "and then.");
        assert_eq!(ensure_sentence_ending("and then ;"), "and then.");
    }

    #[test]
    fn test_ensure_sentence_ending_leaves_empty_text() {
        assert_eq!(ensure_sentence_ending(""), "");
        assert_eq!(ensure_sentence_ending("   "), "");
        assert_eq!(ensure_sentence_ending(","), ",");
    }
}
