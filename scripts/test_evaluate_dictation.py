import hashlib
import importlib.util
import itertools
import json
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("evaluate-dictation.py")
SPEC = importlib.util.spec_from_file_location("evaluate_dictation", MODULE_PATH)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)


class EvaluationMetricsTests(unittest.TestCase):
    def test_tokenization_normalizes_case_and_punctuation_but_keeps_identifiers(self):
        self.assertEqual(MODULE.tokenize("Use AbortController, OAuth's URL."), ["use", "abortcontroller", "oauth's", "url"])

    def test_unicode_casefold_and_word_boundaries(self):
        self.assertEqual(
            MODULE.tokenize("Straße_Ω O’Brien's 42 / 你好！"),
            ["strasse", "ω", "o’brien's", "42", "你好"],
        )

    def test_wer_counts_substitution_and_deletion(self):
        counts = MODULE.normalized_wer("alpha beta gamma", "alpha delta")
        self.assertEqual(counts["substitutions"], 1)
        self.assertEqual(counts["deletions"], 1)
        self.assertEqual(counts["insertions"], 0)
        self.assertAlmostEqual(counts["wer"], 2 / 3)

    def test_wer_pure_initial_insertion(self):
        counts = MODULE.normalized_wer("alpha beta", "noise alpha beta")
        self.assertEqual(counts["substitutions"], 0)
        self.assertEqual(counts["deletions"], 0)
        self.assertEqual(counts["insertions"], 1)

    def test_wer_pure_initial_deletion(self):
        counts = MODULE.normalized_wer("noise alpha beta", "alpha beta")
        self.assertEqual(counts["substitutions"], 0)
        self.assertEqual(counts["deletions"], 1)
        self.assertEqual(counts["insertions"], 0)

    def test_wer_mixed_initial_edits(self):
        counts = MODULE.normalized_wer("alpha bravo charlie delta echo", "alpha x delta echo extra")
        self.assertEqual(counts["substitutions"], 1)
        self.assertEqual(counts["deletions"], 1)
        self.assertEqual(counts["insertions"], 1)

    def test_empty_reference_is_defined(self):
        self.assertEqual(MODULE.normalized_wer("", "noise")["wer"], 1.0)
        self.assertEqual(MODULE.normalized_wer("", "")["wer"], 0.0)

    def test_protected_terms_require_token_boundaries(self):
        result = MODULE.protected_term_recall("The user ID was null; PostgreSQL is ready.", ["user ID", "null", "SQL", "PostgreSQL"])
        self.assertEqual(result["found"], 3)
        self.assertEqual(result["missing_terms"], ["SQL"])

    def test_protected_terms_are_literal_and_case_sensitive(self):
        result = MODULE.protected_term_recall("getUserByID DATABASE_URL getuserbyid", ["getUserByID", "DATABASE_URL", "getuserbyid"])
        self.assertEqual(result["found"], 3)
        self.assertEqual(result["recall"], 1.0)
        self.assertEqual(MODULE.protected_term_recall("getuserbyid DATABASE URL", ["getUserByID", "DATABASE_URL"])["found"], 0)

    def test_protected_term_matching_allows_phrase_spacing_but_not_substrings(self):
        result = MODULE.protected_term_recall("Keep the OAuth callback URL.", ["oauth", "URL", "callback URL"])
        self.assertEqual(result["found"], 2)
        self.assertEqual(result["missing_terms"], ["oauth"])

    def test_first_embedded_term_does_not_hide_a_later_literal(self):
        terms = ["SQL", "a+b", "URL", "a b", "SQL", "a_b", "A"]
        text = "PostgreSQL a+b/1 x/URL SQL SQL_foo a\tb ΩURLé a_b"
        result = MODULE.protected_term_recall(text, terms)
        self.assertEqual(result["found_terms"], ["SQL", "URL", "a b", "SQL", "a_b"])
        self.assertEqual(result["missing_terms"], ["a+b", "A"])

    def test_prompt_preserves_first_occurrences_and_explicit_override(self):
        candidate = {"name": "whisper", "model": "fake", "use_vocabulary": True}
        items = [{"protected_terms": ["B", "A", "B"]}, {"protected_terms": ["A", "C"]}]
        self.assertEqual(MODULE._prompt_for(candidate, items), "Technical vocabulary: B, A, C.")
        candidate["initial_prompt"] = "custom"
        self.assertEqual(MODULE._prompt_for(candidate, items), "custom")

    def test_folding_preserves_boundaries_at_size_cutoff(self):
        for length in (4095, 4096, 4097):
            for tail in ("O'Brien_X", "İABC Straße_ΓΣ"):
                text = tail.rjust(length)
                self.assertEqual(MODULE.tokenize(text), [w.casefold() for w in MODULE.WORD_RE.findall(text)])


class BatchScoringTests(unittest.TestCase):
    def test_digest_partial_final_block(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "fixture"
            for size in (0, 1, 65535, 65536, 65537, 2 * 65536 + 37):
                data = (bytes(range(256)) * 513)[:size]
                path.write_bytes(data)
                self.assertEqual(MODULE.sha256_file(path), hashlib.sha256(data).hexdigest())

    def test_trim_before_dispatch_keeps_original_lengths_and_ties(self):
        prefix, tail = "Straße 東京 " * 80, " café stop" * 60
        a, b = list("aaabaab"), list("bbaaaba")
        pairs = [(a, b), (b, a)]
        rows = [dict(reference=prefix + " ".join(x) + tail,
                     raw_transcript=prefix.casefold() + " ".join(y) + tail.upper()) for x, y in pairs]
        expected = [MODULE.normalized_wer(r["reference"], r["raw_transcript"]) for r in rows]
        with patch.object(MODULE, "_SCORER", MODULE_PATH), patch.object(MODULE, "_blood_counts") as native:
            MODULE._batch_wer(rows)
            native.assert_not_called()
            self.assertEqual([r["wer"] for r in rows], expected)
            native.side_effect = ValueError("bad response")
            with patch.object(MODULE, "_MIN_CELLS", 1):
                MODULE._batch_wer(rows)
            native.assert_called_once_with(pairs)
        self.assertEqual([r["wer"] for r in rows], expected)
        self.assertEqual(rows[0]["wer"]["reference_words"], 287)

    def test_terminal_substitution_requires_room_for_the_prefix(self):
        for gap in (1, 2, 63, 64, 65):
            short = ["a", "b", "c"]
            long = ["a"] + ["x"] * gap + ["b", "changed"]
            for x, y in ((short, long), (long, short)):
                self.assertEqual(MODULE._counts(x, y), MODULE._edit_counts(len(x), len(y), gap + 1, 1))
        # The last word occurs only too early. Reserving the final
        # position also leaves no match for the penultimate word.
        self.assertIsNone(MODULE._simple_counts(list("abc"), list("caxb")))
        self.assertEqual(MODULE._simple_counts(list("abc"), list("abcx"))["errors"], 1)

    def test_repeated_terminal_word_must_fit_after_the_entire_prefix(self):
        short = ["first", "middle", "last"]
        for gap in (1, 64, 65, 512):
            long = ["first"] + ["last"] * gap + ["middle", "changed"]
            for ref, hyp in ((short, long), (long, short)):
                self.assertEqual(MODULE._simple_counts(ref, hyp),
                                 MODULE._edit_counts(len(ref), len(hyp), gap + 1, 1))
            long[-1] = "last"
            self.assertEqual(MODULE._simple_counts(short, long)["errors"], gap)

    def test_common_suffix_keeps_lengths_and_tie_order(self):
        suffix = " Straße 東京" * 2000
        reference = "a b" + suffix
        hypothesis = "b a" + suffix.casefold()
        expected = dict(reference_words=4002, hypothesis_words=4002, substitutions=2,
                        deletions=0, insertions=0, errors=2)
        self.assertEqual(MODULE.word_error_counts(reference, hypothesis), expected)
        if MODULE._SCORER.is_file():
            self.assertEqual(MODULE._blood_counts([(MODULE.tokenize(reference), MODULE.tokenize(hypothesis))]),
                             [expected])

    def test_fallback_alignment_edges(self):
        for size in (23, 24, 25, 255, 256, 257):
            words = list(map(str, range(size)))
            for ref, hyp, subs, dels, ins in (
                (words, words[:-1] + ["x"], 1, 0, 0),
                (words, words[1:] + ["x"], 0, 1, 1),
                (words, ["x"] + words[:-1] + ["y"], 1, 0, 1),
                (words, words[:-2] + words[-2:][::-1], 2, 0, 0),
                (words, ["x"] * size, size, 0, 0),
                (words, [words[0]], 0, size - 1, 0),
                (words, ["x"], 1, size - 1, 0),
            ):
                for a, b, d, i in ((ref, hyp, dels, ins), (hyp, ref, ins, dels)):
                    with self.subTest(size=size, first=a[0], last=b[-1]):
                        self.assertEqual(
                            MODULE._counts(a, b),
                            dict(reference_words=len(a), hypothesis_words=len(b),
                                 substitutions=subs, deletions=d, insertions=i, errors=subs + d + i),
                        )

    def test_repeat_scores_require_both_texts_and_do_not_alias(self):
        def clip(key, ref, text):
            return {"input": key, "reference": ref, "raw_transcript": text}

        previous = [clip("a", "a b c", "b c a"), clip("b", "x", "x"),
                    clip("b", "x", "y"), clip("c", "changed", "c")]
        MODULE._batch_wer(previous)
        rows = [clip("c", "c", "c"), clip("b", "x", "x"), clip("a", "a b c", "b c a"),
                clip("d", "i", "İ"), clip("a", "a b c", "a b c d")]
        expected = [MODULE.normalized_wer(r["reference"], r["raw_transcript"]) for r in rows]
        with patch.object(MODULE, "_aligned_counts", wraps=MODULE._aligned_counts) as align:
            MODULE._batch_wer(rows, previous)
            align.assert_not_called()  # Only the unchanged rotation needed alignment.
        self.assertEqual([r["wer"] for r in rows], expected)
        self.assertIsNot(rows[2]["wer"], previous[0]["wer"])

    def test_exact_text_word_count_preserves_token_boundaries(self):
        texts = ["", "___", "A_B/4 don't 77", "İa ζ ΟΣ ß 東京 can't O’Brien", "ẞ_Æ " * 2000]
        rows = [{"reference": s, "raw_transcript": s} for s in texts]
        MODULE._batch_wer(rows)
        self.assertEqual([r["wer"] for r in rows], [MODULE.normalized_wer(s, s) for s in texts])

    def test_simple_edits_skip_both_aligners(self):
        prefix = "Straße 東京 " * 100
        pairs = [("a b", "b a"), ("a b a", "a a"), ("a a", "a b a"),
                 ("a b c", "x b c"), ("a b c", "x b y")]
        rows = [{"reference": prefix + a, "raw_transcript": prefix.casefold() + b}
                for a, b in pairs]
        with patch.object(MODULE, "_SCORER", MODULE_PATH), patch.object(
            MODULE, "_blood_counts"
        ) as helper, patch.object(MODULE, "_alignment") as fallback:
            MODULE._batch_wer(rows)
            helper.assert_not_called()
            fallback.assert_not_called()
        self.assertEqual([(r["wer"]["substitutions"], r["wer"]["deletions"], r["wer"]["insertions"])
                          for r in rows], [(2, 0, 0), (0, 1, 0), (0, 0, 1), (1, 0, 0), (2, 0, 0)])

    def test_small_and_oversized_batches_skip_helper(self):
        rows = [{"reference": "a b c", "raw_transcript": "b c a"}]
        with patch.object(MODULE, "_SCORER", MODULE_PATH), patch.object(MODULE, "_blood_counts") as helper:
            MODULE._batch_wer(rows)
            with patch.object(MODULE, "_MIN_CELLS", 1), patch.object(MODULE, "_MAX_PAYLOAD_WORDS", 7):
                MODULE._batch_wer(rows)
            helper.assert_not_called()
        self.assertEqual(rows[0]["wer"], MODULE.normalized_wer("a b c", "b c a"))

    def test_native_payload_compares_only_across_sides(self):
        pairs = [(["a", "a", "b"], ["b", "x", "y", "a"]), (["x"], ["x"])]
        with patch.object(subprocess, "run") as run:
            run.return_value.stdout = b"3 4 3 0 1 4\n1 1 0 0 0 0\n"
            MODULE._blood_counts(pairs)
        data = run.call_args.kwargs["input"]
        self.assertEqual(data.itemsize, 1)
        self.assertEqual(bytes(data), struct.pack("<13I", 3, 4, 0, 0, 2, 2, 3, 3, 0, 1, 1, 0, 0))

    def test_mixed_batch_keeps_local_scores_out_of_helper(self):
        rows = [{"reference": "a " * 100, "raw_transcript": "b " * 100},
                {"reference": "Straße " * 200, "raw_transcript": "STRASSE " * 200},
                {"reference": "", "raw_transcript": "noise"},
                {"reference": "a b c", "raw_transcript": "b c a"}]
        expected = [MODULE.normalized_wer(r["reference"], r["raw_transcript"]) for r in rows]
        with patch.object(MODULE, "_SCORER", MODULE_PATH), patch.object(
            MODULE, "_blood_counts", return_value=[expected[0].copy(), expected[3].copy()]
        ) as helper:
            MODULE._batch_wer(rows)
            helper.assert_called_once_with([(["a"] * 100, ["b"] * 100), (["a", "b", "c"], ["b", "c", "a"])])
        self.assertEqual([r["wer"] for r in rows], expected)

    def test_helper_failures_discard_entire_batch(self):
        rows = [{"reference": "a b c", "raw_transcript": "b c a"},
                {"reference": "a " * 100, "raw_transcript": "b " * 100}]
        expected = [MODULE.normalized_wer(r["reference"], r["raw_transcript"]) for r in rows]
        # A plausible but wrong first result must also be discarded.
        first = b"3 3 3 0 0 3\n"
        for failure in (FileNotFoundError(), subprocess.TimeoutExpired("score", 30),
                        subprocess.CalledProcessError(1, "score"), first, first + b"invalid",
                        first + b"100 100 0 1 0 1", first + b"100 100 -1 1 1 1",
                        first + b"100 100 2 -1 -1 0", first + b"1 1 0 0 0 0"):
            with self.subTest(failure=failure), patch.object(MODULE, "_SCORER", MODULE_PATH), patch.object(
                subprocess, "run"
            ) as run:
                if isinstance(failure, bytes):
                    run.return_value.stdout = failure
                else:
                    run.side_effect = failure
                MODULE._batch_wer(rows)
                run.assert_called_once()
                self.assertEqual([r.pop("wer") for r in rows], expected)

    @unittest.skipUnless(MODULE._SCORER.is_file(), "build scripts/scorer first")
    def test_native_ties_unicode_empty_and_multibuffer_payload(self):
        words = [" ".join(p) for n in range(6) for p in itertools.product("ab", repeat=n)]
        pairs = list(itertools.product(words, repeat=2))
        pairs.extend([("Straße Σ ς", "STRASSE σ σ"), ("l’été 東京", "L'été 東京"),
                      ("", " ".join(f"id{i}" for i in range(17000)))])
        actual = MODULE._blood_counts([(MODULE.tokenize(a), MODULE.tokenize(b)) for a, b in pairs])
        self.assertEqual(actual, [MODULE.word_error_counts(a, b) for a, b in pairs])

    def test_batch_lookup_accepts_aliases_and_prefers_first_duplicate(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "clip").touch()
            (root / "alias").symlink_to("clip")
            cli = root / "fake-cli"
            cli.write_text("""#!/usr/bin/env python3
import json
from pathlib import Path
for name in ("ignored", "alias", "clip"):
    print(json.dumps({"file": str(Path(__file__).with_name(name)), "text": "changed " * 100}))
""")
            cli.chmod(0o700)
            manifest = root / "manifest.json"
            manifest.write_text(json.dumps({
                "inputs": [{"path": "clip", "reference": "first " * 100}, {"path": "alias", "reference": "second"}],
                "candidates": [{"name": "fake", "model": "fake-cli"}],
            }))
            with patch.object(MODULE, "sha256_file", wraps=MODULE.sha256_file) as digest, patch.object(
                MODULE, "_blood_counts", wraps=MODULE._blood_counts
            ) as helper:
                report = MODULE.evaluate(manifest, cli)
                if MODULE._SCORER.is_file():
                    helper.assert_called_once()
            self.assertEqual(digest.call_count, 2)  # Once for CLI metadata and once as the model.
            self.assertEqual(report["cli"]["sha256"], report["runtime_hashes"]["transcribe_cli_sha256"])
            results = report["candidates"][0]["results"]
            self.assertEqual([r["reference"] for r in results], ["first " * 100] * 2)
            self.assertEqual([r["wer"]["substitutions"] for r in results], [100, 100])

    def test_evaluate_scores_one_candidate_in_cli_order(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cli = root / "fake-cli"
            cli.write_text("""#!/usr/bin/env python3
import json, sys
with open(sys.argv[sys.argv.index("--batch") + 1]) as batch:
    for path in reversed(batch.read().splitlines()):
        print(json.dumps({"file": path, "text": "STRASSE " * 100 if path.endswith("one") else "noise"}))
""")
            cli.chmod(0o700)
            manifest = root / "manifest.json"
            manifest.write_text(json.dumps({
                "inputs": [{"path": "one", "reference": "Straße " * 100, "protected_terms": ["STRASSE"]},
                           {"path": "two", "reference": ""}],
                "candidates": [{"name": "fake", "model": "fake-cli"}],
            }))
            with patch.object(MODULE, "_blood_counts", wraps=MODULE._blood_counts) as helper:
                candidate = MODULE.evaluate(manifest, cli)["candidates"][0]
                helper.assert_not_called()  # A normalized match and an empty reference.
            self.assertEqual([r["wer"]["wer"] for r in candidate["results"]], [1.0, 0.0])
            self.assertEqual(candidate["summary"]["weighted_wer"], 0.01)
            self.assertEqual(candidate["summary"]["protected_term_recall"], 1.0)


if __name__ == "__main__":
    unittest.main()
