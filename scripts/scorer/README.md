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
with only insertions or only deletions. If a subsequence is impossible,
Python tries reserving the final position for a substitution. When the
preceding words still fit in order, the gap plus one substitution is
exact, even for large gaps or repeated final words. Within an evaluation, an unchanged
reference and transcript for the same input reuse the previous candidate’s
WER counts, without retaining token lists between candidates.

Before dispatch, Python removes shared word prefixes and suffixes and
restores both full lengths before normalization. At a shared prefix
boundary the initial row and column cost only insertions or deletions.
The remaining cells retain the same choices on ties. Matching suffixes
take the preferred diagonal during traceback. Small prefixes that would
cross a native search threshold at 128 or 512 words stay in the batch.

Remaining pairs with at least 10,000 total word comparisons (sum of the
remaining reference length times hypothesis length) amortize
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
tries a 32-edit band if the length difference permits. When the greedy
bound exceeds its budget, the helper looks for four matching words after
a skipped block. This applies to unequal lengths from 32 words per side
and equal lengths from 512 words per side. It charges
the skipped words, all later mismatches and the unmatched remainder.
That concrete edit script bounds the search even when repeated words
suggest a misleading match. The helper returns
directly when the alignment attains the length difference or proves a
single substitution. Otherwise dynamic programming selects the exact
edits. At 128 words or more on both sides, even a dense comparison
can use the longer length as a bound by substituting every paired word
and inserting or deleting the remainder. Run
`python3 -m unittest scripts/test_blood_scorer.py` after building to compare
native counts against Python.

The Python fallback bounds its search with the cost of replacing mismatched
words in place and adjusting the length. When more than four positions
disagree it also tries the greedy alignment. For a bound above 32 on
at least 128 words per side it also tries skipping a phrase, counting all
mismatches and unmatched words as in the native helper. Long rows store
distances and substitution counts in fixed-width arrays.

Both implementations can narrow the search further after each row.
Moving one step down a diagonal adds a word to each side. The edit
distance cannot decrease and the remaining length difference stays
constant. An edge whose cost plus the remaining length difference strictly
exceeds the bound can never contribute to an optimal alignment. Keeping
ties preserves the full edit breakdown. Python skips this extra check
when the bound is below 16.

In nine paired synthetic runs against `8fa3ecc` on Linux with Blood
0.0.24, scoring 40 clips of 128 words with three final words replaced
took a median 3.44 → 1.70 ms including tokenization and helper startup
when used. Peak traced Python allocations fell from 679 to 37 KB.
Inserting 100 words into a 4,000-word clip and changing its last word
took 19.08 → 3.55 ms. Dense random replacements on the same clip length
took 18.74 → 18.68 ms. These measure offline scoring only.
