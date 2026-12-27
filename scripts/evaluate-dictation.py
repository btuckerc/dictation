#!/usr/bin/env python3
"""Evaluate named transcribe.cpp models against a JSON audio/reference manifest.

The harness intentionally has no third-party dependencies.  It runs one batch
per candidate so each candidate can have its own model and optional backend.
"""

from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import re
import string
import subprocess
import sys
import tempfile
import time
from array import array
from pathlib import Path
from typing import Any, Iterable


WORD_RE = re.compile(r"[^\W_]+(?:['’][^\W_]+)*", re.UNICODE)
IDENTIFIER_CHARS = string.ascii_letters + string.digits + "_/"


def tokenize(text: str) -> list[str]:
    """Return case-folded word tokens while retaining identifier spelling."""
    # ASCII folding cannot change word boundaries. Bound the temporary
    # string for long transcripts and tokenize before folding Unicode.
    if len(text) <= 4096 and text.isascii():
        return WORD_RE.findall(text.lower())
    words = WORD_RE.findall(text)
    for index, word in enumerate(words):
        words[index] = word.casefold()
    return words


def word_error_counts(reference: str, hypothesis: str) -> dict[str, int]:
    """Compute Levenshtein substitutions, deletions, and insertions by word."""
    return _counts(tokenize(reference), tokenize(hypothesis))


def _counts(ref: list[str], hyp: list[str]) -> dict[str, int]:
    return _simple_counts(ref, hyp) or _aligned_counts(ref, hyp)


def _simple_counts(ref: list[str], hyp: list[str]) -> dict[str, int] | None:
    """Resolve only alignments with a proven distance and edit breakdown."""
    m, n = len(ref), len(hyp)
    if not m or not n:
        return _edit_counts(m, n, m + n, 0)
    if m == n:
        if ref == hyp:
            return _edit_counts(m, n, 0, 0)
        # At most two mismatches make the diagonal optimal at every
        # prefix. A competing path leaving it needs at least two edits,
        # and the diagonal wins ties, including adjacent transpositions.
        mismatches = 0
        for a, b in zip(ref, hyp):
            if a != b:
                mismatches += 1
                if mismatches > 2:
                    return None
        return _edit_counts(m, n, mismatches, mismatches)

    # A subsequence attains the length lower bound with only indels.
    # Consuming the iterator keeps repeated words in their original order.
    shorter, longer = (ref, hyp) if m < n else (hyp, ref)
    gap = len(longer) - len(shorter)
    # The last word can only match in the last gap+1 positions.
    # Skip the forward scan when a short window rules this out.
    last_differs = shorter[-1] != longer[-1]
    if not (gap <= 64 and last_differs and shorter[-1] not in longer[-gap - 1:-1]):
        remaining = iter(longer)
        for word in shorter:
            if word not in remaining:
                break
        else:
            return _edit_counts(m, n, gap, 0)

    # A failed subsequence check proves at least gap+1 edits, even
    # when repeated words made the last word look feasible. Reserve
    # the last position for a substitution and fit the rest backwards.
    # At gap+1 edits there is no room for an extra pair of indels.
    if last_differs:
        words, remaining = reversed(shorter), reversed(longer)
        next(words)
        next(remaining)
        for word in words:
            if word not in remaining:
                return None
        return _edit_counts(m, n, gap + 1, 1)
    return None


def _common_edges(ref: list[str], hyp: list[str]) -> tuple[int, int]:
    # A shared prefix of length p initializes row p and column p
    # exactly like an empty prefix. Each boundary costs only the
    # length difference with zero substitutions. The remaining cells
    # therefore have identical parents and tie choices. Every matching
    # suffix word takes the preferred diagonal during traceback.
    limit = min(len(ref), len(hyp))
    start = 0
    while start < limit and ref[start] == hyp[start]:
        start += 1
    tail = 0
    while tail < limit - start and ref[-1 - tail] == hyp[-1 - tail]:
        tail += 1
    return start, tail


def _aligned_counts(ref: list[str], hyp: list[str]) -> dict[str, int]:
    """Score a pair that _simple_counts could not resolve."""
    m, n = len(ref), len(hyp)
    start, tail = _common_edges(ref, hyp)
    end_ref, end_hyp = m - start - tail, n - start - tail
    if end_hyp == 1 or end_ref == 1:
        # A match anywhere in the remaining span would have made
        # this a subsequence, already handled by _simple_counts.
        return _edit_counts(m, n, max(end_ref, end_hyp), 1)
    # Direct callers own their lists. Only copy a middle that removes
    # at least as many prefix entries as the copies would retain.
    if start and end_ref + end_hyp <= 2 * start:
        ref, hyp = ref[start:m - tail], hyp[start:n - tail]
    else:
        end_ref, end_hyp = m - tail, n - tail
    distance, substitutions = _alignment(ref, hyp, end_ref, end_hyp)
    return _edit_counts(m, n, distance, substitutions)


def _edit_counts(m: int, n: int, distance: int, substitutions: int) -> dict[str, int]:
    # Deletions plus insertions account for the remaining errors, and
    # deletions minus insertions equal the original length difference.
    indels = distance - substitutions
    deletions = (indels + m - n) // 2
    insertions = indels - deletions
    return {
        "reference_words": m,
        "hypothesis_words": n,
        "substitutions": substitutions,
        "deletions": deletions,
        "insertions": insertions,
        "errors": distance,
    }


def _edit_bound(ref: list[str], hyp: list[str], m: int, n: int, limit: int) -> int:
    """Try skipping isolated inserted or deleted words in a valid alignment."""
    i = j = cost = 0
    while i < m and j < n:
        if ref[i] != hyp[j]:
            cost += 1
            if cost >= limit:
                return limit
            if i + 1 < m and ref[i + 1] == hyp[j]:
                i += 1
            elif j + 1 < n and ref[i] == hyp[j + 1]:
                j += 1
        i += 1
        j += 1
    return min(limit, cost + (m - i) + (n - j))


def _phrase_bound(ref: list[str], hyp: list[str], m: int, n: int, limit: int) -> int:
    """Try one skipped phrase followed by a diagonal alignment."""
    i = 0
    shorter = min(m, n)
    while i < shorter and ref[i] == hyp[i]:
        i += 1
    if i + 4 > shorter:
        return limit
    # A shared four-word anchor is a hint only. Charge every skipped
    # word, mismatch and trailing word, even if the anchor was misleading.
    ref_anchor, hyp_anchor = ref[i:i + 4], hyp[i:i + 4]
    for gap in range(2, min(limit, shorter // 2 + 1)):
        if i + gap + 4 <= m and ref[i + gap] == hyp[i] and ref[i + gap:i + gap + 4] == hyp_anchor:
            j = i
            i += gap
            break
        if i + gap + 4 <= n and hyp[i + gap] == ref[i] and hyp[i + gap:i + gap + 4] == ref_anchor:
            j = i + gap
            break
    else:
        return limit
    cost = gap + abs((m - i) - (n - j))
    while cost < limit and i < m and j < n:
        if ref[i] != hyp[j]:
            cost += 1
        i += 1
        j += 1
    return min(cost, limit)


def _alignment(ref: list[str], hyp: list[str], end_ref: int, end_hyp: int) -> tuple[int, int]:
    """Return distance and substitutions for the untrimmed portions."""
    # Substituting at mismatches and appending or deleting the remainder
    # is one valid alignment. Every optimal path must reach its current
    # word offset and then the final offset within that many edits.
    below, upper = end_ref, end_hyp
    limit = end_ref + end_hyp
    if end_ref >= 24 and end_hyp >= 24:
        mismatches = sum(ref[i] != hyp[i] for i in range(min(end_ref, end_hyp)))
        limit = abs(end_ref - end_hyp) + mismatches
        # A shift can make most positions disagree after a single edit.
        # Skip the second scan when the initial band is already narrow.
        if mismatches > 4:
            limit = _edit_bound(ref, hyp, end_ref, end_hyp, limit)
            if min(end_ref, end_hyp) >= 128 and limit > 32:
                limit = _phrase_bound(ref, hyp, end_ref, end_hyp, limit)
        below = (limit + end_ref - end_hyp) // 2
        upper = (limit + end_hyp - end_ref) // 2

    unreachable = end_ref + end_hyp + 1
    if end_hyp >= 256:
        # Large rows would otherwise keep two Python integers per cell.
        distances = array("Q", [unreachable]) * (end_hyp + 1)
        subs = array("Q", [0]) * (end_hyp + 1)
        for j in range(upper + 1):
            distances[j] = j
    else:
        distances = list(range(upper + 1))
        if upper < end_hyp:
            distances.extend([unreachable] * (end_hyp - upper))
        subs = [0] * (end_hyp + 1)
    columns = range(1, end_hyp + 1)
    banded = below < end_ref or upper < end_hyp
    first, last = 0, upper
    trim = banded and limit >= 16
    for i in range(end_ref):
        word = ref[i]
        if banded:
            last = min(end_hyp, last + 1)
            columns = range(first + 1, last + 1)
            diagonal, diag_subs = distances[first], subs[first]
            left = i + 1 if i < below else unreachable
            distances[0] = left
        else:
            diagonal, diag_subs = i, 0
            left = i + 1
        left_subs = 0
        for j in columns:
            above = distances[j]
            # A match always takes the diagonal. On a mismatch all
            # parents add one error. Ties prefer diagonal, then deletion.
            if word == hyp[j - 1]:
                best, count = diagonal, diag_subs
            elif diagonal <= above and diagonal <= left:
                best, count = diagonal + 1, diag_subs + 1
            elif above <= left:
                best, count = above + 1, subs[j]
            else:
                best, count = left + 1, left_subs
            diagonal, diag_subs = above, subs[j]
            left = distances[j] = best
            left_subs = subs[j] = count

        if banded:
            if i >= below:
                first += 1
            if trim:
                # Prefix distance never decreases along a diagonal.
                # The length difference still to pay is constant there.
                # Keep every edge that can tie the known edit script.
                delta = end_hyp - end_ref + i + 1
                while distances[first] + delta - first > limit:
                    first += 1
                while distances[last] + last - delta > limit:
                    distances[last] = unreachable
                    last -= 1

    return distances[-1], subs[-1]


def normalized_wer(reference: str, hypothesis: str) -> dict[str, Any]:
    return _normalize(word_error_counts(reference, hypothesis))


def _normalize(counts: dict[str, Any]) -> dict[str, Any]:
    denominator = counts["reference_words"]
    counts["wer"] = counts["errors"] / denominator if denominator else (0.0 if not counts["hypothesis_words"] else 1.0)
    return counts


_SCORER = Path(__file__).resolve().parent / "scorer" / ".local" / "blood-score"
_MIN_CELLS = 10_000
_MAX_PAYLOAD_WORDS = 4_000_000  # 16 MB including length headers


def _blood_counts(pairs: list[tuple[list[str], list[str]]]) -> list[dict[str, int]]:
    payload = array("I")
    if payload.itemsize != 4:
        raise ValueError("scorer requires 32-bit word IDs")
    for ref, hyp in pairs:
        payload.append(len(ref))
        payload.append(len(hyp))
        # The scorer only compares across sides. A reference word's first
        # position is its ID. All unseen words can share an out-of-range ID.
        vocab: dict[str, int] = {}
        payload.extend(map(vocab.setdefault, ref, range(len(ref))))
        payload.extend(map(vocab.get, hyp, itertools.repeat(len(ref))))
    if sys.byteorder != "little":
        payload.byteswap()
    result = subprocess.run(
        [str(_SCORER)], input=memoryview(payload).cast("B"), capture_output=True, check=True, timeout=30,
    )
    lines = result.stdout.splitlines()
    if len(lines) != len(pairs):
        raise ValueError("incomplete scorer batch")
    rows = []
    for line, (ref, hyp) in zip(lines, pairs):
        m, n, subs, dels, ins, errors = map(int, line.split())
        if (m != len(ref) or n != len(hyp) or min(subs, dels, ins) < 0
                or m - dels != n - ins or subs > m - dels
                or errors != subs + dels + ins or errors > max(m, n)):
            raise ValueError("invalid scorer counts")
        rows.append(_edit_counts(m, n, errors, subs))
    return rows


def _batch_wer(rows: list[dict[str, Any]], previous: list[dict[str, Any]] | None = None) -> None:
    """Handle trivial rows locally and score the remaining pairs as one batch."""
    # The previous report already owns the text and counts. Reuse only
    # exact inputs, even if the CLI returned files in a different order.
    prior = {row["input"]: row for row in previous} if previous else None
    pending = []
    pairs = []
    for row in rows:
        reference = row["reference"]
        transcript = row["raw_transcript"]
        if prior is not None:
            old = prior.get(row["input"])
            if old is not None and old["reference"] == reference and old["raw_transcript"] == transcript:
                row["wer"] = old["wer"].copy()
                continue
        if reference == transcript:
            # tokenize folds Unicode after splitting, and ASCII folding
            # preserves word boundaries. Only the count is needed here.
            size = len(WORD_RE.findall(reference))
            row["wer"] = _normalize(_edit_counts(size, size, 0, 0))
            continue
        ref = tokenize(reference)
        hyp = tokenize(transcript)
        simple = _simple_counts(ref, hyp)
        if simple is not None:
            row["wer"] = _normalize(simple)
        else:
            # These token lists belong to this batch. Drop equal edges
            # before sizing the batch and building the native payload.
            start, tail = _common_edges(ref, hyp)
            if tail:
                del ref[-tail:], hyp[-tail:]
            if start:
                # Keep small prefixes that would move a near-boundary
                # pair out of a wider native search budget and force a
                # full matrix. The helper already trims matching tails.
                shorter = min(len(ref), len(hyp))
                if start * 2 < shorter and (shorter - start < 512 <= shorter
                                             or shorter - start < 128 <= shorter):
                    start = 0
                else:
                    del ref[:start], hyp[:start]
            pending.append((row, start + tail))
            pairs.append((ref, hyp))
    del prior  # Release the lookup before allocating the native payload.
    if not pairs:
        return
    counts = None
    if (sum(len(a) * len(b) for a, b in pairs) >= _MIN_CELLS
            and sum(2 + len(a) + len(b) for a, b in pairs) <= _MAX_PAYLOAD_WORDS):
        try:
            if _SCORER.is_file():
                counts = _blood_counts(pairs)
        except (OSError, subprocess.SubprocessError, ValueError, OverflowError):
            pass  # Optional accelerator unavailable or incompatible.
    if counts is None:
        counts = [_aligned_counts(a, b) for a, b in pairs]
    for (row, skipped), score in zip(pending, counts):
        score["reference_words"] += skipped
        score["hypothesis_words"] += skipped
        row["wer"] = _normalize(score)


def protected_term_recall(transcript: str, protected_terms: Iterable[str]) -> dict[str, Any]:
    """Match literal, case-sensitive terms without identifier substrings."""
    terms = [str(term) for term in protected_terms if str(term)]
    found: list[str] = []
    missing: list[str] = []
    for term in terms:
        # A rejected first occurrence can still be followed by a valid one.
        # Leave that case and flexible phrase spacing to the regex.
        if " " not in term:
            start = transcript.find(term)
            if start < 0:
                missing.append(term)
                continue
            end = start + len(term)
            if ((not start or transcript[start - 1] not in IDENTIFIER_CHARS)
                    and (end == len(transcript) or transcript[end] not in IDENTIFIER_CHARS)):
                found.append(term)
                continue
        literal = re.escape(term).replace("\\ ", r"\s+")
        pattern = rf"(?<![{IDENTIFIER_CHARS}]){literal}(?![{IDENTIFIER_CHARS}])"
        present = re.search(pattern, transcript) is not None
        (found if present else missing).append(term)
    return {
        "total": len(terms),
        "found": len(found),
        "recall": len(found) / len(terms) if terms else None,
        "found_terms": found,
        "missing_terms": missing,
    }


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    buffer = bytearray(64 * 1024)
    view = memoryview(buffer)
    with path.open("rb", buffering=0) as handle:
        while size := handle.readinto(buffer):
            digest.update(view[:size])
    return digest.hexdigest()


def _load_manifest(path: Path) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(data, list):
        inputs, candidates = data, []
    else:
        inputs, candidates = data.get("inputs", data.get("audio", [])), data.get("candidates", [])
    if not inputs or not candidates:
        raise ValueError("manifest must contain non-empty 'inputs' and 'candidates'")
    base = path.parent
    for item in inputs:
        if "path" not in item or "reference" not in item:
            raise ValueError("each input needs path and reference")
        item["path"] = str((base / item["path"]).resolve()) if not Path(item["path"]).is_absolute() else str(Path(item["path"]).resolve())
        item.setdefault("protected_terms", [])
    for candidate in candidates:
        if not candidate.get("name") or not (candidate.get("model") or candidate.get("model_path")):
            raise ValueError("each candidate needs name and model")
        model_path = candidate.get("model") or candidate["model_path"]
        candidate["model"] = str((base / model_path).resolve()) if not Path(model_path).is_absolute() else str(Path(model_path).resolve())
    return inputs, candidates


def _is_whisper(candidate: dict[str, Any]) -> bool:
    family = str(candidate.get("family", "")).casefold()
    return family == "whisper" or "whisper" in Path(candidate["model"]).stem.casefold() or "whisper" in str(candidate["name"]).casefold()


def _prompt_for(candidate: dict[str, Any], inputs: list[dict[str, Any]]) -> str | None:
    if not candidate.get("use_vocabulary", False) or not _is_whisper(candidate):
        return None
    if candidate.get("initial_prompt"):
        return candidate["initial_prompt"]
    terms = dict.fromkeys(term for item in inputs for term in item.get("protected_terms", []))
    return "Technical vocabulary: " + ", ".join(terms) + "." if terms else None


def evaluate(manifest_path: Path, cli: Path, backend: str | None = None, threads: int | None = None) -> dict[str, Any]:
    inputs, candidates = _load_manifest(manifest_path)
    if not cli.is_file():
        raise FileNotFoundError(f"transcribe CLI not found: {cli}")
    # Manifest paths are canonical already. Keep the first entry for
    # duplicates to match manifest order.
    by_path = {}
    for item in inputs:
        by_path.setdefault(item["path"], item)
    cli_hash = sha256_file(cli)
    output: dict[str, Any] = {
        "schema_version": 1,
        "manifest": str(manifest_path.resolve()),
        "cli": {"path": str(cli.resolve()), "sha256": cli_hash},
        "runtime_hashes": {"transcribe_cli_sha256": cli_hash},
        "candidates": [],
    }
    for candidate in candidates:
        model = Path(candidate["model"])
        if not model.is_file():
            raise FileNotFoundError(f"model not found for {candidate['name']}: {model}")
        batch = tempfile.NamedTemporaryFile(mode="w", suffix=".txt", encoding="utf-8", delete=False)
        try:
            batch.write("\n".join(item["path"] for item in inputs) + "\n")
            batch.close()
            command = [str(cli), "--model", str(model), "--batch", batch.name, "--batch-jsonl"]
            if backend:
                command += ["--backend", backend]
            if threads:
                command += ["--threads", str(threads)]
            prompt = _prompt_for(candidate, inputs)
            if prompt:
                command += ["--initial-prompt", prompt]
            started = time.perf_counter()
            stderr_log = tempfile.NamedTemporaryFile(mode="w+", suffix=".stderr", encoding="utf-8", delete=False)
            stderr_log.close()
            stderr_handle = open(stderr_log.name, "w", encoding="utf-8")
            process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=stderr_handle, text=True)
            rows: list[dict[str, Any]] = []
            header: dict[str, Any] | None = None
            assert process.stdout is not None
            previous = started
            cold_start_wall_ms: float | None = None
            for line in process.stdout:
                now = time.perf_counter()
                try:
                    row = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if row.get("type") == "batch_header":
                    header = row
                    cold_start_wall_ms = (now - started) * 1000
                    previous = now
                    continue
                if "file" not in row:
                    continue
                path = row["file"]
                item = by_path.get(path)
                if item is None:
                    item = by_path.get(str(Path(path).resolve()))
                if item is None:
                    continue
                if cold_start_wall_ms is None:
                    cold_start_wall_ms = (now - started) * 1000
                transcript = str(row.get("text", row.get("raw_text", "")))
                engine = {key: row[key] for key in ("mel_ms", "encode_ms", "decode_ms") if key in row}
                engine["total_ms"] = sum(value for key, value in engine.items() if key != "total_ms" and isinstance(value, (int, float)))
                result = {
                    "input": item["path"],
                    "reference": item["reference"],
                    "protected_terms": item.get("protected_terms", []),
                    "raw_transcript": transcript,
                    "wall_ms": (now - previous) * 1000,
                    "engine_ms": engine,
                    "protected_term_recall": protected_term_recall(transcript, item.get("protected_terms", [])),
                }
                rows.append(result)
                previous = now
            process.stdout.close()
            returncode = process.wait()
            total_wall_ms = (time.perf_counter() - started) * 1000
            stderr_handle.close()
            stderr = Path(stderr_log.name).read_text(encoding="utf-8", errors="replace")
            Path(stderr_log.name).unlink(missing_ok=True)
            if returncode:
                raise RuntimeError(f"{candidate['name']} failed with exit code {returncode}: {stderr[-2000:]}")
            if len(rows) != len(inputs):
                raise RuntimeError(f"{candidate['name']} returned {len(rows)} results for {len(inputs)} inputs")
            previous = output["candidates"][-1]["results"] if output["candidates"] else None
            _batch_wer(rows, previous)
            total_reference_words = sum(row["wer"]["reference_words"] for row in rows)
            total_errors = sum(row["wer"]["errors"] for row in rows)
            total_terms = sum(row["protected_term_recall"]["total"] for row in rows)
            total_found_terms = sum(row["protected_term_recall"]["found"] for row in rows)
            output["candidates"].append({
                "name": candidate["name"],
                "model": str(model),
                "model_sha256": sha256_file(model),
                "backend": backend,
                "initial_prompt": prompt,
                "command": command,
                "header": header,
                "cold_start_wall_ms": cold_start_wall_ms,
                "engine_load_ms": header.get("load_ms") if header else None,
                "total_wall_ms": total_wall_ms,
                "summary": {
                    "weighted_wer": total_errors / total_reference_words if total_reference_words else None,
                    "protected_term_recall": total_found_terms / total_terms if total_terms else None,
                    "reference_words": total_reference_words,
                    "protected_terms": total_terms,
                },
                "results": rows,
            })
        finally:
            Path(batch.name).unlink(missing_ok=True)
    return output


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--cli", required=True, type=Path, help="transcribe.cpp transcribe-cli executable")
    parser.add_argument("--output", type=Path, help="write JSON here (stdout by default)")
    parser.add_argument("--backend")
    parser.add_argument("--threads", type=int)
    args = parser.parse_args(argv)
    try:
        result = evaluate(args.manifest, args.cli, args.backend, args.threads)
    except (OSError, ValueError, RuntimeError) as error:
        print(f"evaluate-dictation: {error}", file=sys.stderr)
        return 2
    rendered = json.dumps(result, indent=2) + "\n"
    if args.output:
        args.output.write_text(rendered, encoding="utf-8")
    else:
        sys.stdout.write(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
