---
status: approved
issue: 87
author: olafkfreund
---

# Measure missed questions in Polish and Norwegian

## Problem

Automatic answers use punctuation and English openings. The existing study counted no Polish examples, so it cannot quantify the actual failure rate.

## Proposed outcome

A labeled conversational sample measures missed questions and false automatic answers. If the evidence supports a change, a language-aware extension improves recall while preserving English and current mode behavior.

## Affected users and systems

Remote completed turns in Questions mode and the existing evaluation tooling. Norwegian speech provider evaluation remains #78.

## Constraints

Use scripted or public audio and local fixtures in disposable microVMs. Measure latency and false answers. Keep configured spoken language distinct from answer language. No cloud trial or new engine is part of this draft.

## Open questions

Recommend choosing the first language for evaluation based on actual workload, with Polish and Norwegian as candidates.

## Research

Otter fixes the selected transcription language for the current recording, even if the default changes mid-call. [Otter transcription language](https://help.otter.ai/hc/en-us/articles/26660468516631-Transcribe-conversations-in-different-languages-with-Otter)
