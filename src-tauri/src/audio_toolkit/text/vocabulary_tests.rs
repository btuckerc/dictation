use super::*;
use natural::phonetics::soundex;
use strsim::levenshtein;

fn check_pair(candidate: &str, key: &str) {
    let distance = levenshtein(candidate, key);
    assert_eq!(
        Candidate::new(candidate).unwrap().distance(key),
        distance,
        "{candidate} vs {key}"
    );
    let phonetic = [candidate, key]
        .iter()
        .all(|word| word.bytes().all(|b| b.is_ascii_alphabetic()))
        && soundex(candidate, key);
    assert_eq!(
        soundex_code(candidate).is_some_and(|code| Some(code) == soundex_code(key)),
        phonetic,
        "{candidate} vs {key}"
    );

    // Reference score without any early exits or lower-bound pruning.
    let longest = candidate.len().max(key.len()) as f64;
    let allowed = candidate.len().abs_diff(key.len()) as f64 <= (0.25 * longest).max(2.0);
    let score = distance as f64 / longest * if phonetic { 0.3 } else { 1.0 };
    let words = [key.to_string()];
    let keys = VocabularyIndex::new(&words);
    for threshold in [0.0, 0.18, score, score.next_up(), 1.1] {
        assert_eq!(
            find_best_match(candidate, &words, &keys, threshold),
            (allowed && score < threshold).then_some((&words[0], score)),
            "{candidate} vs {key} at {threshold}"
        );
    }
}

#[test]
fn matches_reference_for_generated_pairs() {
    let mut seed = 81u32;
    let mut generate = |len: usize, alphabet: u8| -> String {
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 24) as u8 % alphabet;
                if n < 26 {
                    (b'a' + n) as char
                } else {
                    (b'0' + (n - 26)) as char
                }
            })
            .collect()
    };
    for i in 0..10_000 {
        let alphabet = [26, 36, 3][i % 3];
        let candidate = generate(1 + i % 50, alphabet);
        let key = generate(1 + (i * 7 / 19) % 66, alphabet);
        check_pair(&candidate, &key);
    }
}

#[test]
fn candidate_limit_does_not_limit_dictionary_keys() {
    for invalid in ["", "café", "東京", &"a".repeat(51), &"a".repeat(65)] {
        let words = [invalid.to_string()];
        let keys = VocabularyIndex::new(&words);
        assert_eq!(find_best_match(invalid, &words, &keys, 1.0), None);
    }
    for len in [1, 2, 31, 32, 49, 50] {
        for other in [1, 37, 38, 50, 63, 64, 65, 66, 67, 128] {
            check_pair(&"a".repeat(len), &"a".repeat(other));
            check_pair(&"a".repeat(len), &"b".repeat(other));
        }
    }
}

#[test]
fn soundex_runs_padding_and_digit_exclusions_match_natural() {
    for a in [
        "a", "ab", "abb", "abwb", "abhb", "abab", "bb", "b", "abcl", "abclr", "abclr1", "abclr2",
    ] {
        for b in ["a", "ab", "abab", "b", "bb", "abcl", "abclr1"] {
            check_pair(a, b);
        }
    }
}

#[test]
fn ties_keep_dictionary_order_and_exact_matches_require_positive_threshold() {
    let words = ["Cat".to_string(), "Cut".to_string(), "C-AT".to_string()];
    assert_eq!(apply_custom_words("cot", &words, 0.18), "Cat");
    assert_eq!(apply_custom_words("cat", &words, 0.0), "cat");
    assert_eq!(apply_custom_words("cat", &words, f64::MIN_POSITIVE), "Cat");
}

#[test]
fn vocabulary_tracks_in_place_edits_and_reordering() {
    let mut words = ["蓝色", "AT&T", "AtAndT"].map(String::from);
    let text = "「at and t」 蓝色";
    assert_eq!(apply_custom_words(text, &words, 0.01), "「AT&T」 蓝色");
    words.swap(1, 2);
    assert_eq!(apply_custom_words(text, &words, 0.01), "「AtAndT」 蓝色");
    words[1] = "different".into();
    assert_eq!(apply_custom_words(text, &words, 0.01), "「AT&T」 蓝色");
    assert_eq!(apply_custom_words(text, &[], 0.01), text);
    assert_eq!(apply_custom_words(text, &words, 0.0), text);
}

#[test]
fn concurrent_dictionaries_keep_their_own_indices() {
    std::thread::scope(|scope| {
        for (words, expected) in [(vec!["blue", "Cat"], "Cat"), (vec!["Cut"], "Cut")] {
            scope.spawn(move || {
                let words = words.into_iter().map(String::from).collect::<Vec<_>>();
                for _ in 0..100 {
                    assert_eq!(apply_custom_words("cot", &words, 0.18), expected);
                }
            });
        }
    });
}

#[test]
fn length_buckets_match_original_filter_in_key_order() {
    let mut words: Vec<_> = (1..=100).rev().map(|n| "a".repeat(n)).collect();
    words.extend(["AT&T", "東京", "A-T-T"].map(String::from));
    let index = VocabularyIndex::new(&words);
    for n in 1..=Candidate::MAX_LEN {
        let expected: Vec<_> = index
            .keys
            .iter()
            .enumerate()
            .filter_map(|(slot, key)| {
                let len = key.key.len();
                (n.abs_diff(len) as f64 <= (0.25 * n.max(len) as f64).max(2.0)).then_some(slot)
            })
            .collect();
        assert_eq!(index.by_len[n], expected, "candidate length {n}");
    }
}

#[test]
fn overlapping_fragments_preserve_unicode_and_stop_at_punctuation() {
    let words = ["ChargeBee", "Key"].map(String::from);
    assert_eq!(
        apply_custom_words("İ 「charge bee」 Key。 charge, bee", &words, 0.01),
        "İ 「ChargeBee」 Key。 charge, bee"
    );
}
