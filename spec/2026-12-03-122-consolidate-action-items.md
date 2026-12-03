---
status: approved
issue: 122
intent: intent/2026-12-03-122-consolidate-action-items.md
---

# Spec: Consolidate action items at meeting end

## Answers to the intent's open questions (proposed; approve or change)

1. **Hide or remove.**
   - **Exact duplicates are removed.** This is what `reconcile` already
     does today (`src/ai/recap.rs:190`), and the kept item absorbs their
     owner, due date and link.
   - **Minor and unowned actions are kept, but hidden** in a collapsed
     "Mentioned (n)" group. Nothing the model judges unimportant disappears.
2. **Cap.** About 10 actions is guidance in the prompt, not a hard cut. The
   code never drops an item because of a count.
3. **Old meetings.** New meetings only. Regenerate keeps its existing rule
   that it never merges items (`src/daemon/session.rs:4910`, test at
   ~12369). A "Tidy items" action for old meetings can be a follow-up.
4. **Modes.** Team mode only, because items are extracted only for team
   meetings (`team_items`, `src/daemon/session.rs`).

## How it works today

**During the meeting.** Each five-minute chunk asks the model for notes plus
a JSON list of items (`SLICE_PROMPT_TEAM`, `parse_team_chunk`). Items are
stored as `draft = 1` in `meeting_items` (`src/db/schema/schema.sql:262`).

**At meeting end.** `notes()` (`src/ai/recap.rs:844`) calls `reconcile`,
which:
- merges two items only when they are the same kind with ≥ 0.8 token
  similarity (`DUPLICATE_SIMILARITY`);
- then runs `finalize`, which sets `draft = 0`.

Real paraphrases ("Close Dev 2 tickets" vs "Dev 2 and Dev 3 tickets should be
closed") fall far below 0.8, so almost nothing merges. That is why 66–80
items survive.

## Design

### 1. A model consolidation pass before `reconcile`, meeting end only

**Where it runs.** In `notes()`, when `team && reconcile_items` (meeting end,
not Regenerate), call a new `consolidate_items` before `reconcile`. It
uses the same `NotesProvider` and `ask()` as the notes, so local-only
meetings use the local provider and nothing new leaves the machine.

**What it may touch: candidates.** Items of this meeting that are all of:
- `draft = 1`;
- `status = 'open'`;
- `origin_item IS NULL`, so it is not linked to an earlier series task.

Every other item is passed to the model as fixed context and is never
changed.

**What it sends.** One prompt containing:
- the meeting date;
- the candidate items as `id | kind | owner | due | text`, inside a tagged
  untrusted-data block using the existing `plain()` helper;
- the fixed items, for context.

**What the model must return.** JSON only:
`[{"keep": id, "merge": [ids], "minor": bool, "due_date": "YYYY-MM-DD"|null}]`.
- `merge`: same-meaning items folded into `keep`. A decision may absorb
  an action that only restates it.
- `minor`: true for trivia, and for actions with no spoken owner that are
  not a clear team commitment.
- `due_date`: only when the item's own due phrase resolves against the
  meeting date.

The prompt asks for about 10 non-minor actions at most, and for no
invented owners or dates.

**Applying the reply.** Done in Rust, in one transaction, checked group by
group (revised after the plan review).

**When a group is skipped.** The whole group is skipped and the other
groups still apply when any of these holds:
- an id was not sent to the model as a candidate;
- an id is no longer a candidate when the write transaction runs. The user
  may have edited it while the model was answering;
- an id is used twice;
- the merge direction is not allowed. Only same kind, or an action folded
  into a decision, is allowed;
- the merge joins two different non-empty owners, or two different
  non-empty due phrases. Ownership is never discarded.

**What a group that passes does:**
- **Merge:** reuse the union logic already in `reconcile`, extracted into a
  shared `merge_into(keep, gone)`. The earliest `source_line` wins,
  status/owner/due/origin are unioned, then the merged-away item is deleted.
- **Minor:** only actions without a spoken owner can be minor. The flag
  is ignored on decisions, questions and owned actions, so a named
  person's task is never hidden (amended after the 2026-12-03 eval).
- **Due date:** only when the item already has a spoken due phrase.
  `due` becomes `"YYYY-MM-DD (original phrase)"`. It sorts as a date and
  keeps the spoken words. The model never rewrites item text.

**Failure is a no-op for the whole pass.** If the provider errors or the
reply does not parse, items stay as they were. A warning is logged and the
notes still generate. Then `reconcile` and `finalize` run as today.

**Protection boundary.**
- The protections above apply to this new pass.
- The existing `reconcile` keeps its current behaviour, including merging
  an edited near-identical duplicate (test at `src/ai/recap.rs:1105`);
  changing that is out of scope.
- When `reconcile` merges two items, the result is minor only if both
  were minor, so it can never hide a real action.

### 2. User edits are protected

`items::update` (`src/db/repos/items.rs`) also sets `draft = 0`. An item the
user edited or ticked during the meeting is therefore no longer a
candidate. The Items panel already shows drafts in italic
(`shell/ItemsPanel.qml:159`), so an edited item turning upright is the
correct signal that it is confirmed.

### 3. Storage

New column `meeting_items.minor INTEGER NOT NULL DEFAULT 0`:
- added in `src/db/mod.rs` with the existing column-exists check and
  `ALTER TABLE` pattern, inside the same `BEGIN IMMEDIATE`;
- also added to `schema.sql` and `COLUMNS`;
- `ItemRecord` gains `minor: bool`.

It is additive, so old binaries ignore it.

### 4. Where `minor` shows up

- **Items panel** (`shell/ItemsPanel.qml`) and the Library notes side
  panel's Items list (`shell/Library.qml`): minor items go in a collapsed
  "Mentioned (n)" row under Actions.
- **Export** (`src/core/export.rs`): minor actions go under a
  "Mentioned" sub-list.
- **`items.list`, MCP and `ctl --agent`:** the field appears automatically
  through serde.
- **Series carry-over:** `open_for_series` excludes minor items, so trivia
  is not offered as an "Earlier task?" in the next meeting.

### 5. Measurement tool

`examples/items_eval.rs` takes:
- an `items.list` JSON dump, produced read-only with `ctl --agent`;
- the meeting date;
- a provider.

It runs only the prompt and the apply logic, on an in-memory database, and
prints counts before and after.

## Alternatives rejected

- **Lower `DUPLICATE_SIMILARITY`.** Paraphrases are below any threshold
  that does not also merge distinct tickets ("Dev 2" vs "Dev 3").
- **Let the model rewrite the whole list.** It could drop or reword real
  commitments silently. Ids plus flags keep every change auditable and
  bounded.
- **Do it in the chunk prompt.** Each chunk sees only its own slice, so
  cross-chunk duplicates are the core problem.
- **Mark minor items with `status = 'dropped'`.** That would mix model
  judgement with user decisions and remove them from export.
- **A separate `due_date` column.** The `"date (phrase)"` form sorts
  correctly with no schema change for dates.

## Risks

- **The model folds two genuinely different tasks.** Mitigations: only
  draft, open, unlinked items are candidates; merged items keep the union
  of owners and dues; the eval checks that no owned action disappears
  without its owner surviving on the kept item.
- **The model marks a real task minor.** It stays visible under
  "Mentioned", so nothing is lost.
- **Meeting end gets slower.** One extra model call of about 4–8k input
  tokens, in the notes job that already runs in the background.
- **Migration.** One additive column, using the existing race-safe
  pattern, with a test that opens an old database.
- **Hosts.** This is user-level software on p620 (where you work), with no
  system rebuild. Per the memory rule, verification sends no artificial
  load to p620.

## Verification

- **Unit tests** in `src/ai/recap.rs`:
  - reply parsing (valid, unknown ids, fixed ids, garbage, prose around JSON);
  - merge union and earliest source line;
  - `due_date` formatting;
  - user-edited and linked items are untouched;
  - a provider failure leaves items unchanged;
  - Regenerate still never merges (existing test stays green).
- **Database test:** migration adds `minor` to an old database;
  `items::update` clears `draft`; `open_for_series` skips minor items.
- **Eval:** `items_eval` on the four standups (`4c8c888f`, `0ee5644e`,
  `51f331ba`, `c523082b`). Targets:
  - ≤ 20 non-minor actions each (amended from 15 after the 2026-12-03 eval: each standup has 13–15 owned actions);
  - every action that had an owner before maps to a surviving non-minor
    action with that same owner. This is checked per original item, through
    the merge mapping.
  - The result is recorded in `docs/eval/`.

  This is a reconstruction. The stored items are already finalized, so the
  eval treats every open, unlinked item as a candidate, as if the user had
  edited nothing, and reports how many were eligible.
- **Shell:** a headless check through `headless.sh` that the Items panel
  renders the "Mentioned (n)" row; QML lint as the repo already does.
- `cargo test`, `cargo clippy`, `nix build` green.
