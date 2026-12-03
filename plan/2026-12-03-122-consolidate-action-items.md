---
status: draft
issue: 122
spec: spec/2026-12-03-122-consolidate-action-items.md
coders:
  1: codex   # additive migration and repo changes: small but exact SQL and record plumbing
  2: coder   # behaviour-preserving extraction of the merge in reconcile: ordinary Rust
  3: codex   # consolidation prompt, strict reply validation, transactional apply: small tricky logic
  4: coder   # export field and "Mentioned" sub-list: mechanical
  5: coder   # QML "Mentioned (n)" group and fixture: ordinary UI work
  6: coder   # eval example and report: ordinary Rust plus a manager-run measurement
tiers:
  1: "heavy — schema migration on the user's encrypted database"
  2: "light — one-file refactor, existing reconcile tests cover it"
  3: "standard — new local logic that deletes merged items, guarded by new regression tests"
  4: "light — two files, about 30 lines, existing export tests"
  5: "standard — two QML files plus a fixture, checked by the headless shell suite"
  6: "standard — new example binary; the result is a measurement, not production code"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - agy-diff   # diff reviewer: a provider that implemented no step
files:
  - plan/2026-12-03-122-consolidate-action-items.md
  - src/db/schema/schema.sql
  - src/db/mod.rs
  - src/db/repos/items.rs
  - src/ai/recap.rs
  - src/core/export.rs
  - src/daemon/session.rs       # export Item mapping at ~4778 only
  - shell/ItemsPanel.qml
  - shell/Library.qml
  - shell/tests/fake-daemon.py
  - examples/items_eval.rs
  - Cargo.toml                  # only if the example needs an [[example]] entry
  - docs/eval/2026-12-items-consolidation.md
dependencies: []
---

# Plan: Consolidate action items at meeting end

This summary carries every approved spec decision, so the steps can be
followed without opening the intent or spec.

## Approved decisions

- **Scope.**
  - Team meetings only; items are extracted only there (`team_items` in `src/daemon/session.rs`).
  - Meeting end only. Regenerate still never merges items: the comment at
    `src/daemon/session.rs:4910` and its test near line 12369 stay true.
  - New meetings only; there is no action for old meetings.
- **The new pass.**
  - Name: `consolidate_items`.
  - Where: `notes()` in `src/ai/recap.rs:844`, inside the
    `if team { if reconcile_items { … } }` block. It runs before
    `reconcile(db.connection(), &owned)` (~line 889).
  - Provider: the same `NotesProvider` and `ask()` (`src/ai/recap.rs:252`),
    so local-only meetings stay local.
  - The model call runs outside the `db(...)` closure. Read the candidates
    first, call the model, then apply in a second `db(...)` call.
- **Candidates:** items of the meeting with `draft = 1`,
  `status = 'open'` and `origin_item IS NULL`.
  - Every other item of the meeting is sent as fixed context and never changed.
- **Prompt content:**
  - the meeting date;
  - candidates as `id | kind | owner | due | text`, run through `plain()`
    (`src/ai/recap.rs:131`), inside a tagged untrusted-data block;
  - the fixed items in a second block.
- **Prompt instructions:**
  - merge items that mean the same thing; a decision may absorb an action
    that only restates it;
  - mark trivia, and actions with no spoken owner that are not a clear team
    commitment, as `minor`;
  - aim for about 10 non-minor actions;
  - never invent owners or dates;
  - set `due_date` only when the item's own due phrase resolves against the meeting date.
- **Reply format:** JSON only,
  `[{"keep": id, "merge": [ids], "minor": bool, "due_date": "YYYY-MM-DD"|null}]`.
  - Parse it like `parse_team_chunk`: take the last fenced or bare JSON list.
- **Applying the reply:** one transaction.
  - Ignore any `keep` or `merge` id that is not a candidate, and any id
    already used in this reply.
  - Merge each `merge` id into `keep` with the shared `merge_into` from
    step 2 (union of status, owner, due and origin; earliest `source_line`
    wins), then delete it.
  - Set `minor = 1` when asked.
  - When `due_date` parses as `YYYY-MM-DD`, set
    `due = "YYYY-MM-DD (<original due>)"`, or just the date when `due` was
    empty. The model never changes `text`.
- **Failure is a no-op.** A provider error, an unparseable reply or a
  database error inside the transaction rolls back: log
  `tracing::warn!` and carry on. Notes, `reconcile` and `finalize` then run
  exactly as today.
- **User edits are protected.** `items::update` also sets `draft = 0`, so
  edited or ticked items are never candidates.
- **Storage.** `meeting_items.minor INTEGER NOT NULL DEFAULT 0`, additive,
  added via the existing additive-columns loop in `src/db/mod.rs` (~line 141).
  - `ItemRecord.minor: bool` reaches `items.list`, MCP and `ctl --agent` through serde.
  - `open_for_series` skips minor items.
- **Display.**
  - Items panel and Library: minor actions sit in a collapsed "Mentioned (n)" row under Actions.
  - Export: minor actions are listed under a "Mentioned" sub-list below Action items.

## Steps

1. **Storage** (`src/db/schema/schema.sql:262-277`, `src/db/mod.rs` ~141-160,
   `src/db/repos/items.rs`).
   - Add `minor INTEGER NOT NULL DEFAULT 0` to `meeting_items` in `schema.sql`.
   - Add `("meeting_items", "minor", "INTEGER NOT NULL DEFAULT 0")` to the
     additive-columns loop in `src/db/mod.rs`.
   - In `items.rs`: append `minor` to `COLUMNS` (line 67), to `ItemRecord`
     (line 17) and to `item_row` (line 126). Check every query that uses
     `COLUMNS` plus extra columns (`t0`, `origin_text`, `line`), and keep
     the index order in `item_row` matching the SELECT order.
   - Add `pub fn set_minor(connection, id, minor: bool)`.
   - In `update()` (~line 240), add `draft = 0` to the SET list.
   - In `open_for_series` (line 216), add `AND minor = 0`.
   - Tests:
     - opening an old database adds `minor`, using the `PRAGMA user_version`
       style tests in `src/db/mod.rs` ~380/439;
     - `update` clears `draft`;
     - `open_for_series` skips minor items.
   - Verify: `cargo test -p nixarchy-meetingai db::` → all pass.
   - Traps:
     - the migration must sit inside the existing `BEGIN IMMEDIATE` block;
     - `secure_delete` is on; do not add a new transaction around the loop;
     - check every `ItemRecord { .. }` literal in tests and `session.rs`
       (grep `ItemRecord {`) for the new field.

2. **Refactor** (`src/ai/recap.rs:190-234`).
   - Move the union merge inside `reconcile` into
     `fn merge_into(connection, keep: &ItemRecord, gone: &ItemRecord) -> db::Result<ItemRecord>`.
     It updates `keep` and deletes `gone`.
   - Add the earliest-`source_line` rule. Today `keep` keeps its own; take
     `min` of the two when both are set, and pass `source_line` through
     `ItemPatch` if it has the field. If it does not, add the field to
     `ItemPatch` and `update()`.
   - `reconcile` calls `merge_into`; its "earlier item survives unless only
     the later continues a task" rule is unchanged.
   - Verify: `cargo test -p nixarchy-meetingai recap::` → the existing
     `reconcile_*` tests (~1106-1233) pass unchanged.
   - Traps: do not change `DUPLICATE_SIMILARITY` or the survivor rule.

3. **Consolidation** (`src/ai/recap.rs`).
   - Add `const CONSOLIDATE_PROMPT`.
   - Add `fn consolidate_prompts(meeting_date, candidates, fixed) -> (String, String)`.
   - Add `fn parse_consolidation(text) -> Vec<Group>`, where `Group` is a
     serde struct `{keep, merge, minor, due_date}` with defaults.
   - Add `fn apply_consolidation(connection, meeting, groups) -> db::Result<()>`
     in one transaction (`unchecked_transaction` is acceptable on a shared
     `&Connection`).
   - Add `async fn consolidate_items(path, id, provider) -> Result<(), String>`.
   - Call it from `notes()` when `team && reconcile_items`, before the
     `db(...)` closure that runs `reconcile`. On `Err`, log
     `tracing::warn!(%error, "kept the items unconsolidated")` and continue.
   - Meeting date comes from `meetings::get(...).started_at` (first 10 chars).
   - Unit tests:
     - parse: valid; prose around JSON; garbage → empty;
     - unknown, fixed or reused ids are ignored;
     - a merge unions owner and due and keeps the earliest `source_line`;
     - `due_date` formatting, both with and without an original phrase;
     - a user-edited (`draft = 0`) or linked (`origin_item`) item is untouched;
     - a database error rolls back with nothing half-applied;
     - a provider failure leaves the items byte-identical.
   - Verify: `cargo test -p nixarchy-meetingai recap::` and
     `cargo test -p nixarchy-meetingai session::` → pass. The
     Regenerate-never-merges test (~12340-12376) stays green.
   - Traps:
     - never hold the `db(...)` closure across the model call;
     - interview and local-only rules come from the provider already chosen
       for the job; do not pick a provider here;
     - item text is untrusted, so use `plain()`/`untag()` as the chunk prompt does.

4. **Export** (`src/core/export.rs:15-23`, ~196-215, tests ~1775;
   `src/daemon/session.rs` ~4778).
   - Add `minor: bool` to `export::Item` and map it in `session.rs`.
   - In the Action items section, list non-minor items first. Then, when
     any are minor, add `\n**Mentioned**\n\n` and list them.
   - Decisions and questions are unchanged.
   - Update the test fixtures and add one test with a minor action.
   - Verify: `cargo test -p nixarchy-meetingai export::` → pass.
   - Traps: dropped items stay excluded; keep the frontmatter digest tests green.

5. **UI** (`shell/ItemsPanel.qml` ~109-135, `shell/Library.qml` ~855-865,
   `shell/tests/fake-daemon.py` team fixture ~403).
   - **ItemsPanel:** filter `!i.minor` in `grp.rows`. Under the action
     group, add a "Mentioned (n)" toggle row: `UiText` plus a `MouseArea`
     with focus and Enter/Space handling, and an `Accessible` name. It
     expands a Repeater over the minor actions, using the same row delegate
     (factor it into a `Component` if it is duplicated).
   - **Library:** order non-minor first. Show minor rows with
     `opacity: root.theme.dim` and the suffix " · mentioned".
   - **Fixture:** add one minor action to `ITEMS` in the team scenario.
   - Verify: `bash shell/tests/lint.sh`, then
     `SCENARIO=team SCALE=100 bash shell/tests/live-shots.sh "$out"` inside
     `nix develop .#shell`. The crop shows "Mentioned (1)" collapsed.
   - Traps:
     - never start Quickshell directly; use the `shell/tests` scripts,
       which run headless;
     - no `/tmp/nm.*` wildcards;
     - theme colours only (`Commons.Color.popups.*`);
     - honour `reduceMotion` if the expansion animates.

6. **Eval** (`examples/items_eval.rs`, `docs/eval/2026-12-items-consolidation.md`).
   - The example reads an `items.list` JSON file and `--date YYYY-MM-DD`.
   - It loads the provider config the same way `examples/accuracy_replay.rs`
     or the daemon does; read those before writing anything new.
   - It inserts the items into an in-memory `Database`, runs
     `consolidate_items`'s prompt, parse and apply, and prints before/after
     counts per kind: owned, minor, and the owned actions whose owner no
     longer appears on any non-minor action.
   - The manager runs it on `4c8c888f`, `0ee5644e`, `51f331ba` and
     `c523082b`. Dumps go to the scratchpad only, never the repo, and are
     made with `nixarchy-meetingai ctl --agent items.list`.
   - Write the counts, without item text, to the eval doc.
   - Verify:
     - ≤ 15 non-minor actions per standup;
     - zero owned actions lose their owner;
     - if either target fails, stop and report before merging.
   - Traps:
     - meeting content must never be committed;
     - one provider call per meeting, run sequentially; no load loops on p620.

## Post-merge

1. Rebuild the user's Home Manager generation on p620 with the owner's normal flow.
2. Record the next real standup and check its Items: at most about 15
   actions, and a "Mentioned" group present.

## Tests

- `cargo test` → all pass.
- `cargo clippy --all-targets -- -D warnings` → clean.
- `bash shell/tests/ci.sh` inside `nix develop .#shell` → "shell suite ok".
- `nix build` → succeeds.

## Rollback

- Revert the merge commit.
- The `minor` column stays and is harmless: old code ignores it.
- Merged items that were deleted cannot be restored; this was accepted in
  the spec, the same as `reconcile` today.

## Deviations

None yet.

## Evidence

## Review triage
