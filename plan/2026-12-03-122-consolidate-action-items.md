---
status: approved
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
  3: "heavy — deletes merged items and races with user edits (concurrency), guarded by new regression tests"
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
  - src/daemon/session.rs       # export Item mapping at ~4778 and the meeting-end vs Regenerate test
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
  - Parse with a new `parse_consolidation(text) -> Result<Vec<Group>, String>`.
  - It accepts a fenced block (tagged or bare) or a plain unfenced
    `[...]`. `parse_team_chunk` does not handle the unfenced case.
  - A parse failure is an `Err`, kept distinct from a valid `[]`.
- **Applying the reply:** one transaction, checked group by group.
  - Inside the transaction, re-read the candidates. A group applies only
    if every id in it was **sent** to the model **and** is still a
    candidate.
  - Skip the whole group, and keep applying the others, when:
    - an id is unknown, fixed, no longer eligible or used twice;
    - the merge direction is not same-kind, or action into decision;
    - the merge would join two different non-empty owners or two different
      non-empty due phrases (compared trimmed and case-insensitively).
  - Merge each `merge` id into `keep` with the shared `merge_into` from
    step 2 (union of status, owner, due and origin; earliest `source_line`
    wins; `minor` only if both are minor), then delete it.
  - Set `minor = 1` only on actions without a non-empty owner; ignore it on owned actions, decisions and questions (amended after the eval).
  - Set `due = "YYYY-MM-DD (<original due>)"` only when the item has a
    non-empty spoken `due` and `due_date` parses as `YYYY-MM-DD`. The model
    never changes `text`.
- **Failure is a no-op for the pass.** A provider error, an unparseable
  reply or a database error rolls the transaction back. Log
  `tracing::warn!` and carry on. Notes, `reconcile` and `finalize` then run
  as today.
- **Protection boundary.**
  - These rules govern the new pass.
  - Existing `reconcile` behaviour stays, including merging an edited
    near-duplicate (`src/ai/recap.rs:1105`).
  - When `reconcile` merges, it uses the same `merge_into`, so the result
    is minor only if both items were minor.
- **User edits are protected.** `items::update` also sets `draft = 0`, so
  edited or ticked items are never candidates.
- **Storage.** `meeting_items.minor INTEGER NOT NULL DEFAULT 0`, additive,
  added via the existing additive-columns loop in `src/db/mod.rs` (~line 141).
  - `ItemRecord.minor: bool` reaches `items.list`, MCP and `ctl --agent` through serde.
  - `open_for_series` skips minor items.
- **Display.**
  - Items panel and Library: minor actions sit in a collapsed "Mentioned (n)"
    row under Actions, in both views.
  - The Actions group stays visible when all of its actions are minor.
  - Export: minor actions are listed under a "Mentioned" sub-list below Action items.

## Amendment 2026-12-03 (owner-approved)

The first eval hid owned actions, and the targets conflicted: about 14
owned actions per standup against a cap of 15. The owner chose:
- an owned action is never minor, enforced in `apply_consolidation`;
- the target becomes ≤ 20 non-minor actions with zero owner loss.

This adds work to step 3: the rule, plus a regression test.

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
   - Add the earliest-`source_line` rule. Take the `min` of the two when
     both are set. `ItemPatch` (`src/db/repos/items.rs:53`) has no
     `source_line`, so add it there and to `update()`.
   - Add the `minor` rule: the merged item is minor only if both were.
     Add `minor` to `ItemPatch` as well.
   - `reconcile` calls `merge_into`; its "earlier item survives unless only
     the later continues a task" rule is unchanged.
   - Verify: `cargo test -p nixarchy-meetingai recap::`. The existing
     `reconcile_*` tests (~1105-1233) pass unchanged, and two new tests pass:
     - `reconcile` keeps the earliest `source_line` when the later item
       survives;
     - a minor and a non-minor duplicate merge into a non-minor item.
   - Traps: do not change `DUPLICATE_SIMILARITY` or the survivor rule.

3. **Consolidation** (`src/ai/recap.rs`).
   - Add `const ITEMS_PROMPT`.
   - Add `pub fn item_consolidation_prompts(meeting_date, candidates, fixed) -> (String, String)`.
     Do not reuse the name `consolidate_prompts`; it already builds the
     notes prompt at line 389.
   - Add `pub fn parse_consolidation(text) -> Result<Vec<Group>, String>`,
     where `Group` is a serde struct `{keep, merge, minor, due_date}` with
     defaults.
   - Add `pub fn apply_consolidation(connection, meeting, sent: &[String], groups) -> db::Result<Applied>`.
     - It runs in one transaction; `unchecked_transaction` is acceptable on
       a shared `&Connection`.
     - It re-reads the candidates inside the transaction and applies the
       per-group rules from the decisions above.
     - `Applied` returns the merge mapping (`gone -> keep`) and the
       skipped groups, so the eval can trace every original item.
   - Add `async fn consolidate_items(path, id, provider) -> Result<(), String>`.
     It snapshots the candidates, sends them, then calls
     `apply_consolidation` with the ids it sent.
   - The three helpers are `pub` so the example in step 6 can call them.
   - Call it from `notes()` when `team && reconcile_items`, before the
     `db(...)` closure that runs `reconcile`. On `Err`, log
     `tracing::warn!(%error, "kept the items unconsolidated")` and continue.
   - Meeting date comes from `meetings::get(...).started_at` (first 10 chars).
   - Unit tests, all on synthetic replies using real candidate ids:
     - **Parsing:** a fenced block; a plain unfenced array; prose around the
       JSON; garbage returns `Err`, not `Ok([])`.
     - **Skipped groups:** a mixed reply where one group has an unknown id,
       a fixed id or a reused id. That group is skipped and the valid groups
       apply.
     - **Edited while the model answers:** an item edited (`items::update`)
       between snapshot and apply makes its group skip.
     - **Merge direction:** a decision into a question is skipped; an action
       into a decision applies.
     - **Conflicting values:** different owners skip the group; different
       due phrases skip it too.
     - **Merge result:** owner and due are unioned and the earliest
       `source_line` is kept.
     - **Dates:** a date is applied only with a spoken due phrase; with
       none, `due` is unchanged.
     - **Minor:** set on unowned actions only; ignored on owned actions, decisions and questions.
     - **Fixed items:** edited (`draft = 0`) and linked (`origin_item`)
       items are untouched.
     - **Failures:** a database error rolls back with nothing half-applied;
       a provider failure leaves the items byte-identical.
   - Daemon test in `src/daemon/session.rs` `command_tests`:
     - Extend `provider_server` (~8407) to serve N requests and count them,
       or add a sibling helper.
     - Set up a team meeting with a transcript and a saved chunk.
     - Meeting end sends exactly one item-consolidation request, which can
       be recognised by `ITEMS_PROMPT` in the request body. Regenerate
       sends zero.
     - The existing `regenerate_without_transcript_keeps_title_and_duplicate_items`
       (~12336) is not enough, because it never reaches the call site.
   - Verify: `cargo test -p nixarchy-meetingai recap::` and
     `cargo test -p nixarchy-meetingai session::` → pass.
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
   - **ItemsPanel:**
     - Add `minorRows` (minor actions) beside `grp.rows` (non-minor), and
       make the group visible when `rows.length + minorRows.length > 0`,
       so it still shows when every action is minor.
     - Under the action group, add a "Mentioned (n)" toggle row: `UiText`
       plus a `MouseArea`, with focus, Enter/Space handling and an
       `Accessible` name.
     - The toggle expands a Repeater over `minorRows` that uses the same row
       delegate; factor it into a `Component` if it is duplicated.
     - Decisions and questions are never minor, so their groups are unchanged.
   - **Library:**
     - Show non-minor items as today.
     - Add the same collapsed "Mentioned (n)" toggle with its Repeater of
       minor actions. This follows the approved spec; it is not always-visible
       dimmed rows.
   - **Fixtures** (`shell/tests/fake-daemon.py`):
     - add one minor action to `ITEMS` in the team scenario;
     - add a variant where every action is minor;
     - add one minor action to the Library's items data.
   - Verify:
     - Inside `nix develop .#shell`, run `bash shell/tests/lint.sh`, then
       `SCENARIO=team SCALE=100 bash shell/tests/live-shots.sh "$out"`.
     - The Items crop shows "Mentioned (1)" collapsed.
     - Add a step to the team scenario that activates the toggle with the
       keyboard and checks that the minor row appears, using the same
       mechanism `keys.sh` uses.
     - Check the all-minor variant and the Library view the same way.
   - Traps:
     - never start Quickshell directly; use the `shell/tests` scripts,
       which run headless;
     - no `/tmp/nm.*` wildcards;
     - theme colours only (`Commons.Color.popups.*`);
     - honour `reduceMotion` if the expansion animates.

6. **Eval** (`examples/items_eval.rs`, `docs/eval/2026-12-items-consolidation.md`).
   - No provider code goes in the example. It has two modes, so the
     manager drives the model:
     - `--prompt <items.json> --date YYYY-MM-DD` prints the prompt.
     - `--apply <items.json> --date … --reply <file>` applies the reply and
       prints the report.
   - **Reconstruction.**
     - Insert the dumped items into an in-memory `Database`, keeping their
       ids, kinds, owners, dues, `origin_item` and `source_line`.
     - Set `draft = 1` on every open item without `origin_item`. Stored
       items are already finalized, so this assumes the user edited none.
     - Print the eligible count, and label the output "reconstruction".
   - **Report** (uses `Applied`'s mapping):
     - counts per kind before and after: total, owned, minor;
     - skipped groups;
     - for every original owned action, its survivor (itself or its
       merge target) and whether that survivor is a non-minor action with
       the same owner.
   - **Manager run, for each of `4c8c888f`, `0ee5644e`, `51f331ba` and `c523082b`:**
     ```bash
     nixarchy-meetingai ctl --agent items.list "$(jq -nc --arg m <id> '{meeting:$m}')" | jq .data > "$scratch/<id>.json"
     ```
     Then run `--prompt`, pipe the prompt to the user's notes provider CLI
     (`claude -p`, subscription login), and run `--apply` on the reply.
     Dumps and replies stay in the scratchpad, never in the repo.
   - Write only counts and pass/fail, with no item text, to the eval doc.
   - Verify:
     - ≤ 20 non-minor actions per standup (amended from 15 after the eval);
     - zero owned actions whose survivor is not a non-minor action with the
       same owner;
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

- Step 5: the toggle checks needed the test harness too, so step 5 also changed `shell/tests/ci.sh` (new `team-minor` scenario), `shell/tests/live-shots.sh`, `shell/tests/smoke.sh`, `shell/tests/harness-live.qml` and `shell/tests/harness-lines.qml`, which are not in `files:`. These are test-only changes. The harness has no key injector, so the keyboard check focuses the toggle and calls the same `clicked()` that Enter/Space call.
- Step 5: the agent-mcp run ended `failed: denied_actions` after its work was done (the denied call was not recorded in the event log). Per the handoff rules the lead reviewed the diff and reran the checks before committing.

## Evidence

- 1: `devenv shell -- cargo test --lib db::` → test result: ok. 71 passed; 0 failed
- 1: `devenv shell -- cargo test --lib recap::` → test result: ok. 9 passed; 0 failed (reconcile_merges_similar_actions_and_finalizes green)
- 1: `devenv shell -- cargo clippy --all-targets -- -D warnings` → Finished, no warnings
- 1 red: `devenv shell -- cargo test --lib existing_meeting_item_gains_minor` with the migration loop entry removed → FAILED: no such column: minor

- 2: `devenv shell -- cargo test --lib recap::` → test result: ok. 11 passed; 0 failed (2 new merge tests)
- 2: `devenv shell -- cargo test --lib session::` → test result: ok. 226 passed; 0 failed
- 2: `devenv shell -- cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` → clean
- 3: `devenv shell -- cargo test --lib recap::` → test result: ok. 15 passed; 0 failed
- 3: `devenv shell -- cargo test --lib session::` → test result: ok. 227 passed; 0 failed (consolidation_runs_once_at_meeting_end_and_never_on_regenerate)
- 3: `devenv shell -- cargo test --lib db::` → test result: ok. 71 passed; 0 failed
- 3: `devenv shell -- cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` → clean
- 3 red: `devenv shell -- cargo test --lib consolidation_runs_once_at_meeting_end` with the notes() call disabled → FAILED: left: 0, right: 1
- 4: `devenv shell -- cargo test --lib export::` → test result: ok. 28 passed; 0 failed (minor_actions_follow_a_mentioned_line)
- 4: `devenv shell -- cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` → clean
- 5: `nix develop .#shell -c bash shell/tests/lint.sh` → lint ok
- 5: `nix develop .#shell -c bash shell/tests/smoke.sh` → smoke ok (Library minorCollapsed, minorFocused, minorShown)
- 5: `SCENARIO=team SCALE=100 bash shell/tests/live-shots.sh` → minor: Mentioned (1) is focusable, named, collapsed, and its minor action shows once pressed
- 5: `SCENARIO=team-minor SCALE=100 bash shell/tests/live-shots.sh` → minor: Mentioned (3) is focusable, named, collapsed, and its minor action shows once pressed
- 3: amendment `devenv shell -- cargo test --lib consolidation` → test result: ok. 6 passed; 0 failed (consolidation_never_hides_an_owned_action)
- 3 red: amendment rule reverted (`let minor = group.minor;`) then `cargo test --lib consolidation_never_hides` → FAILED: panicked at src/ai/recap.rs:1465
- 6: examples/items_eval.rs
- 6: docs/eval/2026-12-items-consolidation.md
- 6: `items_eval --apply` on the 4 standups → non_minor_actions=19/17/19/19 (<=20: PASS) owner_loss=0 (0: PASS); first run under the original targets failed (owner_loss=5 twice), see the eval doc
- all: `devenv shell -- cargo test` → test result: ok. 587 passed; 0 failed (lib), all other suites ok
- all: `devenv shell -- cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` → clean
- all: `nix build --no-link .#default` → exit 0

## Review triage

- codex r1: 8 findings
- codex r1 F1 [blocker] Conflicting owners are lost on merge, and the eval checks owners globally, not per item => fixed (conflict-skip rule plus per-item survivor mapping in steps 3 and 6; spec amended)
- codex r1 F2 [blocker] The historical dumps are already finalized, so the replay rule, the meeting argument, the provider input and helper visibility are all undefined => fixed (step 6 reconstruction, `pub` helpers, manager-driven prompt/reply)
- codex r1 F3 [blocker] A user can edit an item while the model is answering; the invalid-id rule conflicted with the spec => fixed (sent-and-still-eligible check inside the transaction, per-group skip; spec amended)
- codex r1 F4 [blocker] `reconcile` can undo the protections, and `minor` has no merge rule => fixed (protection boundary defined in the spec; `merge_into` makes the result minor only if both were)
- codex r1 F5 Library rows contradicted the spec, and an all-minor Actions group would disappear => fixed (step 5: collapsed group in both views, visibility rule, actions only)
- codex r1 F6 Model-chosen merge directions and dates were not enforced => fixed (direction rule, date only with a spoken phrase, synthetic-reply tests)
- codex r1 F7 The helper name clashed with `consolidate_prompts`, and the parser could not read an unfenced array => fixed (`item_consolidation_prompts`, own parser returning `Err`)
- codex r1 F8 The cited Regenerate test never reaches the new call site => fixed (daemon test counting provider requests at meeting end vs Regenerate)
- agy-diff r1: 2 findings
- agy-diff r1 F1 The eval doc names real attendees, against step 6's no-meeting-content rule => fixed (names replaced; a fixture name in a recap.rs test replaced too; public issue #123 body scrubbed)
- agy-diff r1 F2 reconcile_keeps_the_earliest_source_line passes without the min rule => fixed (values swapped; fails with min removed, passes with it)
