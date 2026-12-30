import runpy
import tempfile
import unittest
from pathlib import Path

tool = runpy.run_path(str(Path(__file__).with_name("rank-recordings.py")))
rank = tool["rank"]


class RankingTests(unittest.TestCase):
    def test_symmetric_distance_includes_silence_and_all_pairs(self):
        runs = [{"a": "can go", "b": "", "c": "go"},
                {"c": "Go!", "a": "go", "b": "speech"},
                {"a": "go", "b": "", "c": "go"}]
        expected = [{"file": "b", "disagreement": 2/3},
                    {"file": "a", "disagreement": 1/3},
                    {"file": "c", "disagreement": 0}]
        self.assertEqual(rank(runs), expected)
        self.assertEqual(rank(runs[::-1]), expected)

    def test_invalid_inputs_do_not_silently_drop_clips(self):
        for runs in ([], [{}, {}], [{"x": ""}], [{"x": ""}, {"y": ""}]):
            with self.assertRaises(ValueError):
                rank(runs)

    def test_header_and_latency_repetitions(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "replay.jsonl"
            path.write_text('{"type":"batch_header"}\n{"file":"a","text":"first"}\n'
                            '{"file":"a","text":"again"}\n')
            self.assertEqual(tool["read_run"](path), {"a": "first"})
