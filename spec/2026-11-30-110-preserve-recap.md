---
status: approved
issue: 110
intent: intent/2026-11-30-110-preserve-recap.md
---

# Keep the last successful recap when regeneration fails

## Design

Keep the last successful content and its input timestamp in [db/repos/meetings.rs](../src/db/repos/meetings.rs). Use the existing status and error fields for the latest attempt. Capture the attempt's input cutoff separately before refreshing chunks. Refreshed chunks can still persist independently of the consolidated recap. Publish the new content, its cutoff, and its full-text search entry in one transaction on success. Leave the previous content, cutoff and index intact on failure. When a previous success exists, keep serving it through [daemon/session.rs](../src/daemon/session.rs) in Library, restore, Last time and export while a retry is pending or has failed.

Expose latest-attempt status and a scrubbed failure reason in the notes reply and refresh the selected Library meeting when the attempt starts or ends. Offer retry on failure even when no prior recap exists. Include failures that occur while refreshing chunks or choosing a provider. Existing exports continue to update through their current explicit export paths. Keep older rows readable. If an older row has no trustworthy successful input timestamp, do not treat a new attempt's timestamp as coverage.

## Alternatives rejected

Keeping only the text would hide freshness problems. Retaining every attempt would require unnecessary history and UI.

## Risks

The freshness check compares against when inputs were read. Edits during generation must remain marked stale. Updating the search index outside the content transaction can show a result different from the Library. #107 uses this attempt state for restart recovery.

## Verification

In a disposable microVM, generate a recap, edit a line, then stall and fail the retry through a loopback provider. Verify that Library, search, restore and manual export agree on the old version, its stale marker and the visible failure state. Retry successfully and verify body, cutoff and index change together. Also cover first attempt failure, failed chunk refresh, and an older database.
