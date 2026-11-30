---
status: approved
issue: 112
author: olafkfreund
---

# Separate consecutive meetings in the same calling app

## Problem

The current handoff compares window classes, so two consecutive meetings in the same app can share one record. A window address or title can change inside one meeting.

## Proposed outcome

When a detector provides trustworthy identity, two distinct meetings in one app receive separate records. A brief reconnect or a window replacement keeps the same recording. Older detectors continue to work.

## Affected users and systems

MeetingAI call state and shell, and potentially the separate nixarchy-meeting-mode repository. Depends on #109 for prompt capture handoff.

## Constraints

No raw meeting URLs or identifiers in logs. Preserve manual Keep and interview consent. Check old and new detector fixtures in a disposable microVM.

## Open questions

Approve coordinating an optional identity field with nixarchy-meeting-mode if its existing state cannot supply one?

## Research

Otter exposes calendar-event-based recording choices. MeetingAI can use a trustworthy event or call identifier where available. [Otter auto-join settings](https://help.otter.ai/hc/en-us/articles/26010355877911-Choose-which-meetings-Otter-Notetaker-records)
