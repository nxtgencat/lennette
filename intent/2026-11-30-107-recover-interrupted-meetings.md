---
status: approved
issue: 107
author: olafkfreund
---

# Recover interrupted meetings from the saved transcript

## Problem

If the daemon stops unexpectedly, committed transcript lines can survive while the meeting has no end time or its recap remains marked pending.

## Proposed outcome

The Library identifies interrupted sessions and offers to generate notes from what was saved. The user can start a new recording after restart, and any last successful recap remains visible.

## Affected users and systems

Daemon startup, encrypted meeting history, and the Library. Coordinate recap state with #110 and shutdown ownership with #109.

## Constraints

Reuse committed transcript data. Recovery must not automatically resend meeting content or promise audio recovery. Exercise abrupt daemon termination and restart in a disposable microVM with synthetic data.

## Open questions

None. The proposed recovery starts generation only when the user asks.

## Research

Granola has documented retrying generation when captured notes survived an outage. [Granola incident history](https://status.granola.ai/history)
