import itertools
import runpy
import unittest
from pathlib import Path


counts = runpy.run_path(str(Path(__file__).with_name("evaluate-dictation.py")))["_counts"]


def reference_counts(ref: list[str], hyp: list[str]) -> dict[str, int]:
    """Trace back through the full distance matrix, including matching suffixes."""
    m, n = len(ref), len(hyp)
    costs = [list(range(n + 1))]
    for i, source in enumerate(ref, 1):
        costs.append([i])
        for j, target in enumerate(hyp, 1):
            costs[i].append(min(
                costs[i - 1][j - 1] + (source != target),
                costs[i - 1][j] + 1,
                costs[i][j - 1] + 1,
            ))

    i, j = m, n
    substitutions = deletions = insertions = 0
    while i or j:
        if i and j and costs[i][j] == costs[i - 1][j - 1] + (ref[i - 1] != hyp[j - 1]):
            substitutions += ref[i - 1] != hyp[j - 1]
            i -= 1
            j -= 1
        elif i and costs[i][j] == costs[i - 1][j] + 1:
            deletions += 1
            i -= 1
        else:
            insertions += 1
            j -= 1

    return {
        "reference_words": m,
        "hypothesis_words": n,
        "substitutions": substitutions,
        "deletions": deletions,
        "insertions": insertions,
        "errors": costs[m][n],
    }


class PythonScoringTests(unittest.TestCase):
    def test_shrinking_band_keeps_ties_and_rejects_false_phrase_matches(self):
        for size in (127, 128, 257):
            ref = list(map(str, range(size)))
            for hyp in (["x"] * 19 + ref[:-2] + ["a", "b"],
                        ["x"] * 17 + ref[:-17],
                        ["x", "x"] + ref[:4] + ["y"] * 16 + ref[:-22],
                        ref[:10] + ["z"] * 35 + ref[10:-3] + ["w", "w", "w"]):
                for a, b in ((ref, hyp), (hyp, ref)):
                    self.assertEqual(counts(a, b), reference_counts(a, b))

    def test_greedy_bound_preserves_tie_order_after_shifts(self):
        for n in (24, 25, 128, 257):
            ref = list("abca" * n)[:n]
            for hyp in (ref[1:] + ["z"], ["x"] + ref[:-1] + ["z"], ref[2:] + ["z", "z"]):
                for a, b in ((ref, hyp), (hyp, ref)):
                    self.assertEqual(counts(a, b), reference_counts(a, b))

    def test_exhaustive_short_alignments_preserve_tie_order(self):
        sequences = [list(p) for size in range(6) for p in itertools.product("ab", repeat=size)]
        for ref, hyp in itertools.product(sequences, repeat=2):
            with self.subTest(ref=ref, hyp=hyp):
                self.assertEqual(counts(ref, hyp), reference_counts(ref, hyp))
