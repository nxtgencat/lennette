# Transcript accuracy evaluation

Scripts live in git; **audio never does** (`tools/accuracy/*.wav` and `tools/accuracy/data/` are ignored, and evaluation sets live in `~/.cache/meetingai-eval/`).
Never send the recordings to a cloud engine unless you chose that engine for the run.

## Record the real set (owner only, with everyone's consent)

Tell everyone on the call it is being recorded for evaluation. Start a normal recording in the app
(not a local-only interview: the tap is refused there), then:

    tools/accuracy/record.sh tools/accuracy/data/set1.wav 120

This calls `nixarchy-meetingai ctl record.tap`, which copies exactly what the transcriber receives
(left = mic, right = system, after mute) into a 0600 WAV. Ctrl-C stops early. Include double talk and
silence; use speakers, not headphones, to measure echo bleed. Write the reference next to it, see
`ref.example.txt` (`me:` / `them:` lines, `[silence mm:ss-mm:ss]` spans).

## Score

With an OpenAI-compatible speech server running (`--url` is its base URL and `--model`, its model name, is required; for whisper.cpp's `whisper-server` start it with `--inference-path /v1/audio/transcriptions`):

    python3 -I tools/accuracy/score.py tools/accuracy/data/set1.wav tools/accuracy/data/set1.txt --url http://127.0.0.1:8178 --model large-v3-turbo

With local Parakeet (`--engine parakeet` or `--parakeet`), use the model directory in `NIXARCHY_MEETINGAI_PARAKEET_DIR` (the same setting as the daemon), or override it for this run:

    python3 -I tools/accuracy/score.py tools/accuracy/data/set1.wav tools/accuracy/data/set1.txt --engine parakeet --model-dir /path/to/parakeet-model

Choose exactly one of `--engine parakeet`, `--parakeet`, `--url URL`, or `--fake TEXT`.
`examples/accuracy_replay.rs` paces stereo audio at 1× wall-clock through `LiveTranscriber::connect_config_with` (or `transcription::transcribe` when `--dictation` is given) and reports `VmHWM` peak RSS after loading Parakeet and the speaker model.
`score.py` prints word error rate (WER, sequence edit distance with NPSC normalisation), code-switch WER, bleed lines, missing owner words (these include misheard words and lines judged as bleed, so they are not all dropped audio), remote words on the mic channel, invented lines per hour on silence/non-speech, phantom phrases anywhere in a line, short words kept, dictation status, median and p95 chunk inference time, and peak RSS (`VmHWM`).

## Without audio (CI, tests)

    python3 -I tools/accuracy/synthetic.py tools/accuracy/data
    python3 -I tools/accuracy/score.py tools/accuracy/data/echo.wav tools/accuracy/ref.example.txt --fake "hello there"

`--fake TEXT` returns TEXT for every chunk instead of calling an engine.

## Multilingual Questions evaluation (#87)

Frozen UTF-8 text labels for Questions-mode measurement live in `tests/fixtures/multilingual-questions.json` (`dev` and `held_out` splits for `pl`, `en`, and `mixed` controls, original scripted utterances only).
Keep any replayed WAVs and run logs in the disposable guest (`~/.cache/meetingai-eval/` or guest-local paths) — never commit audio or personal call text. Record aggregate counts, recall, false answers, precision, and paired latency with provenance in `docs/eval/2026-11-30-multilingual-questions.md`.

## Norwegian evaluation sets (#70)

All raw datasets and generated sets stay in `~/.cache/meetingai-eval/no/` (override the root with `MEETINGAI_EVAL_CACHE`).

### Licences and sizes

- **NPSC (`NbAiLab/NPSC`, Norwegian Parliamentary Speech Corpus)** — National Library of Norway (`NbAiLab`), licensed under **CC0 1.0** (`https://huggingface.co/datasets/NbAiLab/NPSC`). Test split, published per sitting as `data/test/<date>.json` (JSONL) + `<date>_16K_mp3.tar.gz`. Three sittings (~70 MB) give several hours of speech; `no_mix.py` keeps the `nb-NO` sentences and selects a fixed-seed ~2 h subset.
- **FLEURS `nb_no` (`google/fleurs`)** — Google, licensed under **CC BY 4.0** (`https://huggingface.co/datasets/google/fleurs`). Norwegian Bokmål `test` split (`test.tar.gz` + `test.tsv`): ~233 MB archive. Note: FLEURS WAVs are 32-bit float; `no_mix.py` converts them with `ffmpeg -c:a pcm_s16le`.
- **MUSAN (`noise/` subset, OpenSLR 17)** — David Snyder, Guoguo Chen and Daniel Povey, licensed under **CC BY 4.0** (`https://www.openslr.org/17/`). Only the `noise/` subset is extracted: ~1.0 GB (`musan.tar.gz` full archive is ~11 GB; extract `musan/noise` only).

### Download commands

```bash
mkdir -p ~/.cache/meetingai-eval/no/{npsc,clips,musan}

# 1. NPSC test sittings (CC0): one JSONL + one 16 kHz MP3 archive per sitting, ~70 MB for three
for d in 20170207 20171122 20180530; do
    for f in "$d.json" "${d}_16K_mp3.tar.gz"; do
        curl -fL --retry 3 -o ~/.cache/meetingai-eval/no/npsc/$f \
            "https://huggingface.co/datasets/NbAiLab/NPSC/resolve/main/data/test/$f"
    done
done

# 2. FLEURS nb_no test split (CC BY 4.0, ~233 MB)
curl -fL --retry 3 -o ~/.cache/meetingai-eval/no/clips/test.tar.gz \
    "https://huggingface.co/datasets/google/fleurs/resolve/main/data/nb_no/audio/test.tar.gz"
curl -fL --retry 3 -o ~/.cache/meetingai-eval/no/clips/test.tsv \
    "https://huggingface.co/datasets/google/fleurs/resolve/main/data/nb_no/test.tsv"
tar -xzf ~/.cache/meetingai-eval/no/clips/test.tar.gz -C ~/.cache/meetingai-eval/no/clips

# 3. MUSAN noise/ subset only (CC BY 4.0, ~1.0 GB extracted)
curl -fL --retry 3 "https://www.openslr.org/resources/17/musan.tar.gz" \
    | tar -xz -C ~/.cache/meetingai-eval/no --strip-components=1 musan/noise
```

### Build and score the Norwegian sets

Build the full evaluation suite (2 h NPSC by seed, FLEURS `nb_no`, silence, room tone, 0.2–1.5 s non-speech bursts, remote-only, double talk with delayed bleed, short words, 1–3 s and 40–60 s dictations, code-switching, and optional `--owner-dir`):

```bash
nix shell --impure --expr 'with import <nixpkgs> {}; python3.withPackages (p: [ p.pyarrow ])' \
    -c python3 -I tools/accuracy/no_mix.py --seed 70
```

For a fast smoke slice (1 file per condition):

```bash
python3 -I tools/accuracy/no_mix.py --slice 1
```

Score a single call or the entire suite directory:

```bash
# Single call (saves raw JSONL replay log showing 3 s bleed-hold release times)
python3 -I tools/accuracy/score.py \
    ~/.cache/meetingai-eval/no/slice/fleurs/call_001.wav \
    ~/.cache/meetingai-eval/no/slice/fleurs/call_001.txt \
    --engine parakeet \
    --replay-log ~/.cache/meetingai-eval/no/slice/replay-parakeet.jsonl

# Dictation clip (mono 16 kHz PCM via transcription::transcribe)
python3 -I tools/accuracy/score.py \
    ~/.cache/meetingai-eval/no/slice/dictation_short/dict_short_001.wav \
    ~/.cache/meetingai-eval/no/slice/dictation_short/dict_short_001.txt \
    --engine parakeet \
    --dictation

# Entire suite directory
python3 -I tools/accuracy/score.py ~/.cache/meetingai-eval/no/sets \
    --engine parakeet
```

## Alkove Focus comparison (owner recordings only)

Use a throwaway Python 3.13 venv in the scratchpad. These hashes pin the Linux x86-64 wheels; the Alkove 0.3.2 package pins and checks its model files. No API key is needed.

    python3.13 -m venv ~/meetingai-eval/alkove-venv
    cat > ~/meetingai-eval/alkove-requirements.txt <<'EOF'
    alkove==0.3.2 --hash=sha256:8eeda691d6b030064f80b2440c7c1adb6a0b1849d84c79455c195039a7cdcdb9
    numpy==2.2.6 --hash=sha256:1bc23a79bfabc5d056d106f9befb8d50c31ced2fbc70eedb8155aec74a45798f
    EOF
    ~/meetingai-eval/alkove-venv/bin/pip install --require-hashes --only-binary=:all: -r ~/meetingai-eval/alkove-requirements.txt
    ~/meetingai-eval/alkove-venv/bin/python -I tools/accuracy/alkove_filter.py IN.wav SAMPLE.wav OUT.wav

`IN.wav` is stereo 16 kHz 16-bit PCM (mic left, system right); `SAMPLE.wav` is mono owner-only audio in the same format. The output is stereo with the system channel unchanged and prints `{"rtf": ...}`. Output must not already exist.

## Without the owner: LibriSpeech calls

    python3 -I tools/accuracy/libri_mix.py WAVDIR ENROLLDIR OUTDIR

Builds stereo test calls with speaker bleed and double talk from LibriSpeech test-clean, with references and an owner sample each (see the script). `cargo run --release --example echo_gate_file IN.wav OUT.wav` runs a call through the daemon's echo gate. The October results are in `reports/2026-10-voice-filters.md`.

## Short real utterances (#83)

`short_replies.py` builds two sets of real short AMI utterances (at most 3 words and 1.5 s), split by meeting with a fixed seed: `tune` and `held` (use `held` once), at most 400 each. Output goes to `~/.cache/meetingai-eval/en83/short/{tune,held}/` as `set.wav` (16 kHz stereo, utterances on channel 1, 3 s of silence after each) and `set.json` (each utterance's window and reference). It reads the Hugging Face AMI parquet files in `~/.cache/meetingai-eval/ami-hf-ihm/raw/`:

    nix-shell -p 'python3.withPackages(p:[p.pyarrow])' --run 'python3 -I tools/accuracy/short_replies.py'

Score an `accuracy_replay` run (`--no-filter` or `--filter-lines` output) without a reference file. Each channel-1 line goes to the one utterance it overlaps most; an utterance is kept if that line has a word. With `--check`, the utterances the first run kept and the second lost are listed:

    python3 -I tools/accuracy/short_replies.py --count BASE.jsonl --set short/tune/set.json [--check CHECKED.jsonl]
