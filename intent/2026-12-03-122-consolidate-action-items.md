---
status: approved
issue: 122
author: olafkfreund
---

# Consolidate action items at meeting end

## Problem

Team meetings produce far more items than anyone will read. Items are
extracted every five minutes (`maybe_chunk_items` in `src/ai/recap.rs`)
and nothing merges them when the meeting ends. In the four 30-minute
standups between 2026-11-25 and 2026-12-01:

- each produced 66–80 items; meeting `4c8c888f` alone has 42 actions,
  21 decisions and 17 questions;
- only about a quarter of the actions have an owner, and few have a due date;
- the same point appears in several chunks, and as both a decision and an action;
- trivia is extracted as work ("Message him (person unidentified)");
- due dates are free text ("tomorrow", "after this call", "by the end of
  the UK time"), so they cannot be sorted and go stale.

The result is a list the user skims past, which hides the few items that matter.

## Proposed outcome

After a meeting ends, the Items list holds what was actually agreed:

- duplicates across chunks are merged into one item, keeping the earliest
  source line;
- an action that only restates a decision is folded into that decision;
- a short list of real actions, with owners where the transcript names
  them. Unowned or minor actions are still kept, but shown apart as
  "mentioned" rather than as work;
- due dates are a calendar date where the phrase can be resolved against
  the meeting date, with the original words kept beside it.

The live five-minute extraction during the meeting is unchanged.

## Affected users and systems

- Users of team-mode meetings, which is where the volume appears.
- Item extraction and the end-of-meeting notes pass (`src/ai/recap.rs`).
- Item storage (`src/db/repos/items.rs`).
- Consumers of items: the Items panel and Library (`shell/ItemsPanel.qml`,
  `shell/Library.qml`), export, the MCP and `ctl --agent items.list`, and
  series carry-over.

## Constraints

- **Never lose user work.** An item the user edited, ticked or linked to a
  series is not merged away or changed.
- **No data loss on failure.** If consolidation fails or the provider is
  unavailable, the unconsolidated items stay as they are.
- **Same provider path.** Use the provider and the local-only rules that
  the notes pass already uses; no new network destinations.
- **Measurable.** Check the result against the recorded standups in the
  local database, read-only.
- **Verification.** Any check that drives the shell runs through
  `headless.sh`, not by starting Quickshell directly.

## Open questions

1. **Hide or remove.** Should merged or folded items be removed, or kept
   hidden behind a "show all" toggle so nothing ever disappears?
2. **Cap.** Is "about 10 actions" a hard cap, or only guidance to the model?
3. **Old meetings.** Should past meetings get a "Tidy items" action, or
   should this apply only to meetings recorded from now on?
4. **Other modes.** Is this team mode only, or every mode that extracts items?
