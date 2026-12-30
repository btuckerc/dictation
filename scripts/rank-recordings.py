#!/usr/bin/env python3
"""Rank unlabelled clips by disagreement between local ASR runs, without printing text."""

import argparse
import itertools
import json
import runpy
import statistics
from pathlib import Path

score_batch = runpy.run_path(str(Path(__file__).with_name("evaluate-dictation.py")))["_batch_wer"]


def read_run(path: Path) -> dict[str, str]:
    """Read streaming replay or transcribe-cli JSONL. Repeats count only once."""
    texts = {}
    with path.open(encoding="utf-8") as lines:
        for line in lines:
            row = json.loads(line)
            if row.get("type") == "batch_header":
                continue
            if not isinstance(row.get("text"), str) or not row.get("file"):
                raise ValueError("expected file and text on each result")
            texts.setdefault(row["file"], row["text"])
    return texts


def rank(runs: list[dict[str, str]]) -> list[dict]:
    if len(runs) < 2 or not runs[0] or any(run.keys() != runs[0].keys() for run in runs):
        raise ValueError("provide at least two runs with the same nonempty clip set")
    pairs = []
    for clip in runs[0]:
        for left, right in itertools.combinations(runs, 2):
            pairs.append({"input": clip, "reference": left[clip], "raw_transcript": right[clip]})
    score_batch(pairs)
    results = []
    for clip, group in itertools.groupby(pairs, key=lambda pair: pair["input"]):
        distances = []
        for pair in group:
            counts = pair["wer"]
            # Neither side is ground truth. The longer side bounds edit distance.
            length = max(counts["reference_words"], counts["hypothesis_words"])
            distances.append(counts["errors"] / length if length else 0.0)
        results.append({"file": clip, "disagreement": statistics.mean(distances)})
    return sorted(results, key=lambda row: row["disagreement"], reverse=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+", help="one JSONL file per candidate")
    args = parser.parse_args()
    try:
        print(json.dumps(rank([read_run(p) for p in args.runs]), indent=2))
    except (OSError, ValueError) as error:
        parser.error(str(error))
