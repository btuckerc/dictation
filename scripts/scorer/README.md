# Optional offline WER scorer

From the repository root, run `scripts/scorer/build.sh` with Blood 0.0.24
(installed under `~/.local/opt/blood-0.0.24` or on PATH) and `strip`.
The size-optimized local build uses `--opt z --lto full`. Run
`python3 -m unittest scripts/test_evaluate_dictation.py` to check parity.
Remove `scripts/scorer/.local/blood-score` to disable it. No app build is involved.

The evaluator scores each candidate after transcription, so WER computation
is excluded from transcription wall times. Python retains Unicode tokenization,
case folding and normalization. Python scores exact matches, empty sides,
equal-length pairs with at most two mismatches and subsequences locally.
At most two mismatches make the diagonal optimal at every prefix, with
ties favoring substitutions. A subsequence reaches the length difference
with only insertions or only deletions. Within an evaluation, an unchanged
reference and transcript for the same input reuse the previous candidate’s
WER counts, without retaining token lists between candidates.

Remaining pairs with at least 10,000 total word
comparisons (sum of reference length times hypothesis length) amortize
process startup in synthetic trials. Smaller batches, payloads over 16 MB,
missing helpers, timeouts (30 s), process errors and invalid responses use
the Python scorer for all remaining pairs.

The private stdin protocol repeats two little-endian u32 word counts followed
by the reference and hypothesis u32 IDs. Each reference word uses its first
position as its ID. Unseen hypothesis words share an ID equal to the reference
length. Only cross-side equality matters. No transcript text crosses the pipe.
The byte format works with earlier scorers. Each
stdout line returns both lengths, substitutions, deletions, insertions and
total errors in that order. Equal costs prefer diagonal, deletion, insertion.

The scorer skips cells where reaching the current word offset and then
the final offset would require more edits than the search limit. With at
least 16 words left on each side after trimming equal suffixes, the scorer
tries to bound that limit using a valid alignment that skips isolated
insertions and deletions. Its budget is a quarter of the shorter length
below 128 words, 32 edits up to 511 words, then half the shorter length.
On longer pairs, a greedy alignment can miss a cheap shift. When the bound
exceeds 32 edits and both sides have at least 128 words, the scorer still
tries a 32-edit band if the length difference permits. The helper returns
directly when the alignment attains the length difference or proves a
single substitution. Otherwise dynamic programming selects the exact
edits, using the full matrix if necessary. Run
`python3 -m unittest scripts/test_blood_scorer.py` after building to compare
native counts against Python.

The Python fallback bounds its search with the cost of replacing mismatched
words in place and adjusting the length. When more than four positions
disagree it also tries the greedy alignment and uses the tighter bound.
Long rows store distances and substitution counts in fixed-width arrays.
