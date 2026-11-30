---
status: approved
issue: 87
intent: intent/2026-11-30-87-measure-multilingual-questions.md
---

# Measure missed questions in Polish and Norwegian

## Design

Measure Questions mode before changing [daemon/session.rs](../src/daemon/session.rs). Assemble a small fixed, labeled evaluation for Polish and Norwegian, starting with Polish, which the default Parakeet route already supports. Include English and mixed-language controls. Use separate development and held-out sets. For each evaluated language, aim for at least 30 real or naturally scripted questions and 30 non-questions in the held-out set, including polite requests, similar-looking statements, missing punctuation and short replies. Capture emitted automatic answers and record recall, false answers and latency. Label what should trigger Questions mode before running the detector.

Only ship a narrow deterministic locale-aware extension if held-out recall improves by at least 10 percentage points where baseline misses justify it, with at most one additional false answer per 30 non-questions and no new English control failures. Prefer the recording's effective spoken locale where explicitly available. With no reliable locale keep the existing default. Keep remote completed-turn gating, pacing and other meeting modes unchanged. Report results even if no detector change qualifies. Treat Norwegian speech-engine benchmarking as separate #78 work.

## Alternatives rejected

Adding many opener lists without recordings would optimize an unmeasured proxy. Calling a model for each turn would add latency and potentially send more meeting content to a provider.

## Risks

Small samples are directional. Distinguish a transcription failure from a trigger failure by testing both labeled text and a separate public or scripted speech replay. Do not treat response language as proof of spoken language.

## Verification

In a disposable microVM, inject labeled completed turns and use a fake loopback chat provider so the exact automatic-answer count is observable. Run one public or scripted speech replay through virtual PipeWire, with the existing compatible local route for Norwegian where available. Check Questions, Off, Team and Interviewer behavior, both audio channels, existing English examples and latency. Keep the existing pacing and compare median and p95 turn-end to answer-start latency with the same fake provider. Keep personal calls and cloud trials outside the evaluation.
