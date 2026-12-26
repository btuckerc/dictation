# Optional offline WER scorer

From the repository root, run `scripts/scorer/build.sh` with Blood 0.0.23
(installed under `~/.local/opt/blood-0.0.23` or on PATH) and `strip`.
The size-optimized local build uses `--opt z --lto full`. Run
`python3 -m unittest scripts/test_evaluate_dictation.py` to check parity.
Remove `scripts/scorer/.local/blood-score` to disable it. No app build is involved.

The evaluator scores each candidate after transcription, so WER computation
is excluded from transcription wall times. Python retains Unicode tokenization,
case folding and normalization. Batches with at least 10,000 total word
comparisons (sum of reference length times hypothesis length) amortize
process startup in synthetic trials. Smaller batches, payloads over 16 MB,
missing helpers, timeouts (30 s), process errors and invalid responses use
the Python scorer for the entire candidate.

The private stdin protocol repeats two little-endian u32 word counts followed
by the reference and hypothesis u32 IDs. IDs are local to each pair. Each
stdout line returns both lengths, substitutions, deletions, insertions and
total errors in that order. Equal costs prefer diagonal, deletion, insertion.

The scorer skips cells where reaching the current word offset and then
the final offset would require more edits than the search limit. It first
tries 32 edits for similar lengths of at least 128 words. For pairs with
at least 512 words left on both sides, a greedy alignment can supply a
larger upper bound up to half the shorter length. This alignment only
limits the search. Dynamic programming still selects the exact edit counts
and falls back to the full matrix when needed. Run
`python3 -m unittest scripts/test_blood_scorer.py` after building to compare
native counts against Python.

The Python fallback also bounds its search. It uses the cost of replacing
mismatched words in place and then adjusting the length. For long rows
it stores distances and substitution counts in fixed-width arrays.
