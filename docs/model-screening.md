# Local English dictation screening, 30 December 2026

Keep **Fast** for everyday dictation. Choose **Responsive** when the wait after releasing the shortcut matters most. Try **Balanced** for technical English if you can wait for the whole recording to decode. Keep **Accurate** for vocabulary-heavy work. All four use the existing local engine and model downloader. Only the two original choices appear during setup. No existing selection is migrated.

## M4 Mac mini results

Lower values are better. Each error column uses total word edits divided by total reference words. The latency column uses the median of three serial passes over six retained WAVs (15–46 seconds each). Each model received a separate warmup. No private text was used as a correctness label.

| Model                                    | Mode   | Median after input | Read speech, 1,193 words | Technical, 170 words |
| ---------------------------------------- | ------ | -----------------: | -----------------------: | -------------------: |
| Fast · Parakeet Unified                  | Stream |              95 ms |                    2.60% |               10.59% |
| Responsive · Nemotron English            | Stream |              38 ms |                    4.19% |               11.76% |
| Balanced · Parakeet TDT v2               | Batch  |             452 ms |                    2.18% |                6.47% |
| Accurate · Whisper Turbo with vocabulary | Batch  |           1,716 ms |                    3.52% |                1.76% |
| Nemotron 3.5, en-US                      | Stream |              42 ms |                    4.69% |               10.00% |
| Parakeet Unified                         | Batch  |             459 ms |                    1.84% |                9.41% |
| Telegram TinyASR                         | Batch  |             584 ms |                    6.37% |               11.18% |
| Parakeet Unified, newer engine           | Batch  |             419 ms |                    1.93% |               10.59% |
| Parakeet TDT v2, newer engine            | Batch  |             427 ms |                    2.18% |                6.47% |
| Parakeet TDT v3, newer engine            | Batch  |             453 ms |                    2.85% |                8.82% |
| Parakeet Ultra, newer engine             | Batch  |             473 ms |                    2.60% |                7.06% |
| Cohere Transcribe 2 Nano, newer engine   | Batch  |             366 ms |                    3.27% |                5.88% |
| Cohere Transcribe 2, newer engine        | Batch  |           1,080 ms |                    2.60% |                2.35% |

**How to read the timings.** Fast streams even when the live overlay is hidden. Streaming time covers finalization and fetching the text once all frames have been processed. Total compute across the clip was a median 2,722 ms for Fast and 1,180 ms for Responsive. Batch timing covers the entire file request between flushed results, including file I/O. The two modes do different amounts of work while the user is speaking. Replay excludes microphone pacing, queue backlog at release, app VAD, custom word correction, optional cleanup and paste. The desktop was shared. Small timing differences need another run on the target hardware.

**What the errors mean.** Against Fast, Balanced made fewer errors on 7 read clips, more on 6 and the same on 53. Its advantage of 5 edits is uncertain. A paired bootstrap over 33 speakers gave a 95% interval of −1.46 to +0.57 percentage points for the WER difference (10,000 resamples, seed 30). On synthetic prompts Balanced won 5, lost 1 and tied 7. Responsive lost 10 read clips and won 2. One digital silence probe produced text with Whisper and Nano. Keep VAD enabled. Repeated clips only measure latency. The small synthetic set favors Whisper because the standard glossary contains some expected terms. Word scoring overlooks punctuation, casing, and the relative cost of a lost negation.

**Packaged app check.** All four presets loaded on Metal and transcribed the original technical WAV through the signed app's headless batch command. With the default dictionary, all four produced AbortController, PostgreSQL, idempotent and OAuth correctly. That reduces the apparent gap on this clip. It does not verify live microphone capture or paste delivery.

**Model decision.** [NVIDIA Nemotron English](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b) offers the clearest speed gain. [TDT v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) improves both observed error columns over streaming Fast without changing the runtime. [Telegram TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) is attractive for its small download, but this full-context test gives no reason to add another runtime. Its live mode remains unmeasured. [Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) improved on TDT v3 in this sample. [Cohere 2](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) is a promising alternative to Whisper. Revisit it with independently corrected technical speech before taking a runtime upgrade and a 2.35 GB download. [Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) is smaller but generated text on silence.

## Reproduction

- Apple M4, 16 GB, macOS 26.7. Release builds. GGUF Q8_0 models from handy-computer. The shipped version is transcribe.cpp 0.2.3. The newer engine is [0.6.0](https://github.com/handy-computer/transcribe.cpp/releases/tag/v0.6.0). The four presets use the catalog checksums. Newer-engine GGUF revisions for Ultra, Nano and Cohere 2 start with `a1539be1`, `e964315c` and `c5ee570b` respectively.
- Public speech comes from [LibriSpeech test-other](https://www.openslr.org/12/), [Parquet copy](https://huggingface.co/datasets/openslr/librispeech_asr/tree/main/other/test). Take the first two utterances per speaker by lexicographic ID before decoding. Audio is 16 kHz mono PCM16. These are read audiobooks and may be familiar to ASR models.
- Use the [technical prompts](../evaluation/technical.txt) with macOS Samantha. Cycle through 185, 225 and 255 words per minute for the first 12. The last line reuses the [original 175 wpm clip](benchmark-baseline.md). Run the repository evaluator's normalized word scoring separately on each set.
- For streaming use [the replay example](../src-tauri/examples/replay_stream.rs) with default session threads, English, 480 samples per frame, one shared session and a fresh stream per recording. [Nemotron 3.5](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b) required `en-US`. For batch use `transcribe-cli --backend metal --threads 6 -l en --timestamps none --batch files.txt --batch-jsonl -m MODEL`. Whisper alone received the app's default words joined with comma and space. No network cleanup. Discard the first JFK warmup in each run.
- [TinyASR runtime](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84) used its bundled en-ru-uk and Silero files, English, four CPU threads, beam four, full-context Transcription with no bias or paragraph model. Push the whole PCM clip, finish, then collect the words. Its internal VAD is part of the timing.

## Acceptance before wider distribution

On a MacBook, check repeated short and long prompts in ChatGPT, T3 and Angl with Reliable Paste enabled. Verify exactly one insertion, no submission, and preservation of an existing rich clipboard. Verify a newer copy survives and switching focus aborts a pending paste. Compare against TextEdit. Check microphone and Accessibility grants after a signing identity change. Recheck latency with ordinary background load and score a consented, manually corrected set before changing defaults.
