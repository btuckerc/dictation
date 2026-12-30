"""Compare the optional native scorer directly with the Python WER oracle."""

import runpy
import unittest
from pathlib import Path


evaluator = runpy.run_path(str(Path(__file__).with_name("evaluate-dictation.py")))


@unittest.skipUnless(evaluator["_SCORER"].is_file(), "build scripts/scorer first")
class BloodScorerTests(unittest.TestCase):
    def assert_parity(self, pairs):
        results = evaluator["_blood_counts"](pairs)
        for (ref, hyp), result in zip(pairs, results, strict=True):
            with self.subTest(m=len(ref), n=len(hyp), tail=hyp[-7:]):
                self.assertEqual(result, evaluator["_counts"](ref, hyp))

    def test_first_column_survives_leading_deletions_and_a_final_change(self):
        words = list(map(str, range(512)))
        pairs = []
        for gap in (1, 2, 15, 31, 32, 33, 64):
            shifted = words[gap:-1] + ["changed"]
            pairs.extend([(words, shifted), (shifted, words)])
        for (ref, hyp), score in zip(pairs, evaluator["_blood_counts"](pairs), strict=True):
            gap = abs(len(ref) - len(hyp))
            self.assertEqual(score, evaluator["_edit_counts"](len(ref), len(hyp), gap + 1, 1))

    def test_certified_bounds_and_near_misses(self):
        words = list(map(str, range(256)))
        added = words[:20] + ["extra"] + words[20:] + ["extra"]
        # A substitution on top of insertions exceeds the length bound.
        changed = added.copy()
        changed[50] = "other"
        pairs = [(words, words[:-1] + ["x"]), (words, words[:-2] + ["x", "y"]),
                 (words, added), (added, words), (words, changed), (changed, words)]
        self.assert_parity(pairs)

    def test_alignment_ties(self):
        prefix = ["shared"] * 128
        a = prefix + list("aaabaab")
        b = prefix + list("bbaaaba")
        # Reversing the pair changes the preferred breakdown at distance four.
        # The swap also ties two substitutions with a deletion and insertion.
        self.assert_parity([(a, b), (b, a), (prefix + list("ab"), prefix + list("ba"))])

    def test_short_band_and_misleading_greedy_alignment(self):
        pairs = []
        for n in (15, 16, 17, 47, 64, 127, 128, 511, 512):
            ref = list(map(str, range(n)))
            for k in (1, n // 4, n // 4 + 1):
                pairs.append((ref, ref[:-k] + ["changed"] * k))
            shifted = ["x", "y"] + ref[:-1] + ["tail"]
            pairs.extend([(ref, shifted), (shifted, ref)])
        self.assert_parity(pairs)

    def test_length_boundaries_after_suffix_trim(self):
        pairs = []
        suffix = ["same"] * 40
        for size in (127, 128, 129):
            words = list(map(str, range(size)))
            for gap in (31, 32, 33):
                short = words + suffix
                long = words + ["extra"] * gap + suffix
                pairs.extend([(short, long), (long, short)])
        self.assert_parity(pairs)

    def test_distance_boundaries_and_dense_fallback(self):
        words = list(map(str, range(160)))
        pairs = [(words, words[:-k] + ["different"] * k) for k in (31, 32, 33, 160)]
        # A leading gap followed by a final substitution hits 32 or 33
        # only at the last cell. Exercise both edges of the band.
        for gap in (31, 32):
            shifted = ["extra"] * gap + words[:-1] + ["different"]
            pairs.extend([(words, shifted), (shifted, words)])
        pairs.extend([(words, words), ([], words), (words, []), ([], [])])
        self.assert_parity(pairs)

    def test_short_dictation_with_inserted_phrase(self):
        pairs = []
        for size in (31, 32, 33, 64, 96, 127, 128):
            words = list(map(str, range(size)))
            for gap in (2, 4, size // 4, size // 4 + 1):
                longer = words[:3] + ["extra"] * gap + words[3:-1] + ["changed"]
                pairs.extend([(words, longer), (longer, words)])
        self.assert_parity(pairs)

    def test_shifted_blocks_and_false_anchors(self):
        words = list(map(str, range(520)))
        added = words[:20] + ["added"] * 65 + words[20:-1] + ["end"]
        moved = ["new"] * 36 + words[:-36]
        # A matching four-word sequence need not be the best alignment.
        false_start = ["new", "new"] + words[:4] + ["new"] * 44 + words[:-50]
        self.assert_parity([(x, y) for changed in (added, moved, false_start)
                            for x, y in ((words, changed), (changed, words))])

    def test_displacement_limits_and_wider_retry(self):
        words = list(map(str, range(512)))
        # A displacement of 16 followed by a return to zero costs 32.
        shifted = ["extra"] * 16 + words[:-16]
        pairs = [(words, shifted), (shifted, words)]
        for gap in (33, 255, 256, 257):
            tail = words[:-gap] + ["different"] * gap
            longer = words + ["extra"] * gap
            pairs.extend([(words, tail), (words, longer), (longer, words)])
        # Repeated insertions exercise the lookahead in both directions.
        edits = [value for i, word in enumerate(words)
                 for value in ([word, "extra"] if i % 10 == 1 else [word])]
        pairs.extend([(words, edits), (edits, words)])
        self.assert_parity(pairs)
