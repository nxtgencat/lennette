---
status: approved
issue: 107
intent: intent/2026-11-30-107-recover-interrupted-meetings.md
---

# Recover interrupted meetings from the saved transcript

## Design

After the daemon obtains its instance lock and opens the database, reconcile leftover recording and recap state. An open meeting with saved lines from a prior daemon instance becomes visibly interrupted. Use the last committed line for a recoverable transcript duration and avoid inventing an exact wall-clock stop time. Distinguish an already closed meeting whose recap attempt was interrupted. Preserve its last successful recap and mark the attempt interrupted using #110's model.

Show the state in the Library and offer generation from saved text only on a user action, using the existing provider, local-only and interview rules. For an empty interrupted session, show that nothing was saved and retain the normal delete action. Closing or recovering an interrupted entry never blocks a fresh recording. Put recovery near database startup in [daemon/session.rs](../src/daemon/session.rs) and use [db/repos/meetings.rs](../src/db/repos/meetings.rs) for persisted state. Implement after #109 and #110.

## Alternatives rejected

Automatically resuming capture might record a different call. Automatically retrying an interrupted provider request could resend private text without an explicit decision.

## Risks

The startup reconciliation must be idempotent and must not touch records from a live instance. Old incomplete rows can lack lines, duration or coverage metadata. Preserve manual notes and local-only visibility rules.

## Verification

In a disposable microVM, use SIGKILL once during a synthetic recording and once during a stalled recap. Restart and verify the saved lines and last good recap survive, correct statuses appear, and no provider request occurs until a retry. Repeat restart, cover an empty recording, and verify that a fresh call records immediately and that local-only history remains hidden from agents.
