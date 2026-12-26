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

    def test_alignment_ties(self):
        prefix = ["shared"] * 128
        a = prefix + list("aaabaab")
        b = prefix + list("bbaaaba")
        # Reversing the pair changes the preferred breakdown at distance four.
        # The swap also ties two substitutions with a deletion and insertion.
        self.assert_parity([(a, b), (b, a), (prefix + list("ab"), prefix + list("ba"))])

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
