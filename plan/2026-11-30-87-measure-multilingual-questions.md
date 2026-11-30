---
status: approved
issue: 87
spec: spec/2026-11-30-87-measure-multilingual-questions.md
coders:
  1: agy # Corpus and evidence preparation
  2: codex # Reproducible baseline and real input wiring
  3: codex # Evidence-gated trigger change
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent review of measurement isolation, held-out gate and existing mode behavior
---

# Measure missed questions in Polish and Norwegian

Measure Questions mode before changing it. Start with Polish on the existing local Parakeet path and use the existing loopback compatible speech route for a Norwegian replay if available. Use public or scripted audio only. Leave #78 provider comparison and any cloud trials under their own gate.

## Steps

1. `tests/fixtures/`, `tools/accuracy/README.md:18,32`, `docs/eval/`

   Freeze UTF-8 fixture labels with separate development and held-out splits, including at least 30 questions and 30 negatives per evaluated locale and English/mixed controls. Include missing punctuation, requests, short replies and similar statements. Commit licensed or original text and aggregate results with provenance. Keep WAVs and run logs in the guest. **Ownership.** Corpus and evidence preparation.

2. `tests/daemon_flow.rs:19,75,119`, `examples/accuracy_replay.rs:7`, `src/daemon/session.rs:2898,2935,2981`

   Count automatic answers for isolated completed turns with a fake loopback chat provider and record recall, false answers, precision and paired median/p95 latency. Replay one public or scripted file via a virtual PipeWire sink with capture enabled to check wiring. The capture-disabled socket fixture has no active speech config, so exercise explicit locale in a private daemon test as well. **Ownership.** Reproducible baseline and real input wiring.

3. `src/daemon/session.rs:339,629,2898`, daemon private tests and the new fixture

   Only if the held-out gate passes, add a deterministic trigger extension for the effective spoken locale captured at start. Require at least 10 percentage points of added recall where baseline misses justify it, at most one added false answer per 30 negatives and no new English control failures. Preserve unknown locale, mode, remote-channel and pacing behavior. Publish a measurement-only result if the gate fails. **Ownership.** Evidence-gated trigger change.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked --test daemon_flow` and the targeted daemon locale/mode regression inside the guest. Report sample counts and paired latency for baseline and candidate, and verify default language and existing Questions, Off, Team and Interviewer paths.

## Rollback

Revert the optional detector change only and retain the fixture and evaluation. No migration or new configuration is required.

## Deviations

- Norwegian audio evaluation remains tracked in #78. The Polish candidate answered four of six added confusable negative controls, so step 3 publishes measurements and keeps the production detector unchanged.
- Guest binaries were compiled against the pinned environment and executed in disposable shell and desktop MicroVMs. The guest’s Nix store was mounted read-only.
- After #109 landed, the benchmark and handoff tests share one asynchronous loopback HTTP fixture. The combined daemon socket and locale checks passed in the desktop MicroVM.
- After #107 landed, the conflict resolution kept both the real daemon recovery fixture and the multilingual benchmark fixture. The combined guest socket suite passed 11 tests, with three opt-in or subprocess fixtures ignored. The locale and meeting-mode unit check passed.
