---
status: approved
issue: 110
author: olafkfreund
---

# Keep the last successful recap when regeneration fails

## Problem

A failed regeneration clears the previous recap. Starting a retry also replaces the input timestamp, so preserving just the text can make an old recap look current.

## Proposed outcome

The last successful recap stays readable, searchable, and usable for restore and export while a retry runs or fails. The Library shows the retry outcome. Only a successful replacement updates the recap and its input timestamp.

## Affected users and systems

Recap storage and generation, Library, search, restore and export.

## Constraints

Keep transcript freshness checks accurate. Verify success, edit, failure and eventual success with a loopback provider in a disposable microVM.

## Open questions

None.

## Research

Granola prompts regeneration when the source notes change. A retry should preserve the recap the user already has. [Granola regeneration behavior](https://www.granola.ai/updates/whats-new-2026-01-08)
