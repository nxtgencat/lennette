---
status: draft
issue: 124
spec: spec/2026-12-03-124-series-suggestions.md
coders:
  1: codex   # another provider: additive migration, partial unique index and the item-moving repo function; exact SQL
  3: codex   # another provider: suggest/accept/set_series with the gog backfill match and one transaction; small tricky logic
tiers:
  1: "heavy — schema migration on the user's encrypted database"
  2: "standard — one new calendar field and auto-join at meeting start, with daemon tests"
  3: "heavy — moves meetings and their items between series in one transaction; a wrong move mixes meetings"
  4: "standard — one QML row in Library plus fake-daemon scenarios, checked by the headless shell suite"
  5: "light — manager-run live check and a counts-only note, no code"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - codex-diff # diff reviewer: Claude implements steps 2 and 4; Codex reviews the full diff fresh, given only plan, diff and contract
files:
  - plan/2026-12-03-124-series-suggestions.md
  - src/db/schema/schema.sql
  - src/db/mod.rs
  - src/db/repos/meetings.rs
  - src/db/repos/items.rs
  - src/daemon/calendar.rs
  - src/daemon/session.rs
  - src/daemon/protocol.rs
  - tests/fixtures/gog-events.json
  - shell/Library.qml
  - shell/tests/fake-daemon.py
  - shell/tests/smoke.sh
  - shell/tests/ci.sh
  - shell/tests/harness-library.qml
dependencies: []
---

# Plan: Suggest a series for recurring meetings

This summary carries every approved spec decision, so the steps can be
followed without opening the intent or spec.

## Approved decisions

- **Signal:** the calendar's `recurringEventId` only. Title and time slot
  are not used.
- **Eligible meeting:**
  - `meetings.mode = 'team_meeting'` (the `MeetingMode::TeamMeeting`
    string);
  - no linked candidate (`candidates.meeting_id`);
  - not the meeting being recorded (`g.meeting_id` while
    `g.recording.is_some()`).
- **Storage:**
  - `calendar::Event.recurring_id` lives in memory only; it is never
    written to `calendar.json` or logged.
  - `meetings.recurrence TEXT` and `series.recurrence TEXT` are additive
    columns.
  - `CREATE UNIQUE INDEX IF NOT EXISTS idx_series_recurrence ON series(recurrence) WHERE recurrence IS NOT NULL`.
- **Auto-join at start.** When all of these hold, the meeting starts in
  the series:
  - the meeting is eligible;
  - no series was chosen in the composer (`g.series` is `None`);
  - the current event has a `recurring_id`;
  - a series with that recurrence exists.

  Nothing else joins automatically.
- **`series.suggest {meeting}`** (new). The spec returned only the
  suggestion; this plan adds `series` so the shell can show the
  meeting's current series from the same call. It returns:
  - `{"series": {id, name} | null, "suggestion": null | {existing, name, earlier}}`;
  - `suggestion` is null unless the meeting is eligible, has a
    `recurrence` and has no series;
  - `existing` is the series with that recurrence, or null;
  - `name` is the meeting title, made unique against `series.name` with
    " 2", " 3" and so on;
  - `earlier` is the count of earlier eligible meetings without a series
    from the same recurring event, in the last 90 days.
- **Backfill matching:**
  - Meetings whose `recurrence` is stored match it directly.
  - Older meetings (recurrence NULL) are matched with one call,
    `gog --readonly --no-input calendar events --all --json --results-only --from <90 days ago> --to <now>`:
    a meeting matches an event with the same `recurringEventId` that
    starts within ±10 minutes of the meeting's `started_at`. The match
    stores the meeting's `recurrence`.
  - The lookup is cached per recurrence id for the daemon's run, so it
    runs once.
  - Without `gog`, only stored recurrences count.
- **`series.accept {meeting, name?, series?, backfill: bool}`** runs in
  one transaction:
  1. create the series with `recurrence` set, or use the given existing
     series;
  2. set `series_id` on the meeting **and its `meeting_items`**;
  3. with `backfill`, do the same for the `earlier` meetings.

  It returns `{series, added}`. A name clash gives the existing "taken"
  error.
- **`meetings.set_series {meeting, series: id | null}`** moves one
  finished eligible meeting (and its items) into another series, or out
  of any series.
- **Guards:**
  - `series.accept` and `meetings.set_series` refuse ineligible meetings
    and the meeting being recorded.
  - All three new commands are refused for `ctl --agent` and MCP.
- **Shell:** in `shell/Library.qml`'s notes header, under the title:
  - **With a suggestion:** a row "Recurring meeting." with:
    - **Make series "‹name›"**, or **Join "‹name›"** when one exists;
    - an "Also add N earlier meetings" checkbox, ticked, shown when
      N > 0;
    - **Not now**, which only hides the row until the view is reopened.
  - **With a series:** "Series: ‹name›" with **Leave**.
  - There is no desktop notification; that belongs to #127.
- **Privacy:**
  - No titles, names or event ids in logs.
  - Tests and fixtures use invented names and ids only. This is a public
    repo.

## Steps

1. **Storage and repo functions.** `src/db/schema/schema.sql` (series
   table at line 255), `src/db/mod.rs` (additive-columns loop at about
   line 143), `src/db/repos/meetings.rs` and `src/db/repos/items.rs`
   (series functions at lines 72–105).
   - Add `meetings.recurrence` and `series.recurrence` through the
     additive loop. Do not add them to `CREATE TABLE`: #123 learned that
     `tests/old_data.rs` compares the schemas of new and migrated
     databases.
   - Create the partial unique index after the loop.
   - `meetings::set_recurrence(c, meeting, Option<&str>)` and
     `meetings::recurrence(c, meeting) -> Option<String>`.
   - `meetings::eligible_for_series(c, meeting) -> bool`: mode is
     `team_meeting` and no linked candidate, using
     `NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id = m.id)`.
   - `items::series_create_for(c, name, recurrence: Option<&str>) -> Result<String>`.
     Keep `series_create` as a wrapper.
   - `items::series_by_recurrence(c, rec) -> Option<SeriesRecord>`.
   - `items::assign_series(c, meeting, series: Option<&str>) -> Result<()>`
     updates `meetings.series_id` and `meeting_items.series_id` for that
     meeting. The caller supplies the transaction.
   - `meetings::earlier_in_recurrence(c, rec, before_started_at, since) -> Vec<String>`
     returns eligible meetings with that recurrence and no series.
   - Tests:
     - round trips;
     - the unique index refuses a second series with the same
       recurrence;
     - `assign_series` moves the items and clears them on `None`;
     - `eligible_for_series` is false for an interview, an interviewer,
       a general meeting and a candidate-linked meeting;
     - an unlinked candidate (`meeting_id` NULL) does not make every
       meeting ineligible;
     - an old database gains both columns and the index.
   - Verify: `devenv shell -- cargo test --lib db::` and
     `devenv shell -- cargo test --test old_data`.
   - Heavy: record a red run.

2. **Recurrence at start and auto-join.** `src/daemon/calendar.rs`
   (`Event` and `pick` at line 95) and `src/daemon/session.rs` (meeting
   start at about lines 4205–4240, where #123 takes `current` and the
   attendees).
   - `Event.recurring_id: String` comes from `e["recurringEventId"]`.
   - `carry` (#123) needs no change: the id comes from the list call.
   - At start:
     - take `recurring_id` from `current`;
     - when the meeting would be eligible (the mode setting is
       `TeamMeeting` and `g.candidate` is `None`), `g.series` is `None`
       and `series_by_recurrence` finds a series, pass its id to
       `meetings::start` and set `g.series`;
     - after `meetings::start` succeeds, call `meetings::set_recurrence`
       when the id is non-empty, logging a `warn!` without the id on
       error.
   - Add an event with `recurringEventId` to
     `tests/fixtures/gog-events.json`.
   - Tests:
     - `pick` keeps the id;
     - a daemon test: with a series holding recurrence "rec-1", starting
       a team meeting on a current event with "rec-1" joins it, and
       `last_time.get` sees it;
     - there is no join when the composer chose a series, for a general
       mode meeting, or when no series matches;
     - the meeting's `recurrence` is stored.
   - Update the `Event` literals in existing tests.
   - Verify: `devenv shell -- cargo test --lib calendar` and
     `devenv shell -- cargo test --lib session::`.

3. **Commands.** `src/daemon/protocol.rs`, `src/daemon/session.rs`
   (dispatch near `"series.create"` at line 7424, the agent allowlist at
   about 7187, the MCP narrowing at about 7204) and
   `src/daemon/calendar.rs`.
   - `calendar::fetch_range(program, from_ms, to_ms) -> Option<String>`
     mirrors `fetch`, with the same flags and timeout and silent failure.
   - `calendar::recurring_starts(json, rec) -> Vec<i64>`: the start times
     (ms) of events with that `recurringEventId`.
   - `series.suggest`:
     - parse `{meeting}`;
     - read eligibility, series, recurrence, title and `started_at`;
     - for `earlier`, combine the stored matches
       (`earlier_in_recurrence`) with older meetings whose recurrence is
       NULL, that are eligible and without a series, and whose
       `started_at` is within 90 days. For those:
       - one `fetch_range` call, done **outside** `inner.lock()` and
         cached in `Inner` as a map from recurrence id to start times;
       - match within ±10 minutes and store the recurrence on each match;
     - return the shape in Approved decisions.
   - `series.accept`:
     - refuse when not eligible or when it is the recording meeting;
     - in one `unchecked_transaction`, create or reuse the series (the
       name defaults to the suggestion, made unique), then
       `assign_series` for the meeting and, with `backfill`, for each
       earlier match recomputed inside the transaction from stored
       recurrences. The suggest call has already stored those
       recurrences.
     - emit the existing series refresh (`series.list` changes) and
       return `{series, added}`.
   - `meetings.set_series`: the same guards; `series` must exist when
     not null.
   - Add all three to the non-agent set. They must be refused for agent
     and MCP origins; check both lists and add a test.
   - Tests use invented titles and a fixture JSON for `fetch_range`. Make
     the program name injectable as `calendar::fetch` already is, or
     test `recurring_starts` plus a matcher function separately. They
     cover:
     - the suggestion: none, make, join, name made unique, the earlier
       count from stored recurrences and from the fixture (±10 minutes
       and the 90-day bound);
     - accept: with and without backfill, the items moved, the name
       clash, and the three refusals;
     - set_series: Leave, and a move between series;
     - agent and MCP refusal.
   - Verify: `devenv shell -- cargo test --lib session::` and
     `devenv shell -- cargo test`.
   - Traps:
     - Never `.await` while holding `inner.lock()`.
     - Never log titles or ids.
     - Heavy: record a red run.

4. **Shell.** `shell/Library.qml` (notes header, about lines 715–735)
   and the fake daemon and tests.
   - When the selected session is a meeting, call `series.suggest` on
     selection, and again after accept or Leave.
   - Render the two rows, using `IconButton` and the existing checkbox
     component (grep `CheckBox`/`Toggle` in `shell/`).
   - Every control gets an `objectName`: `seriesSuggest`, `seriesMake`,
     `seriesBackfill`, `seriesNotNow`, `seriesRow`, `seriesLeave`.
   - Accept calls `series.accept` with `backfill` from the checkbox, then
     refreshes `series.list` (`client.refreshSeries` exists) and the row.
   - Fake daemon: implement the three commands with an in-memory series,
     and add a scenario flag (`--series-suggest`) with one suggestion,
     `earlier: 2`.
   - `smoke.sh`: check that the row shows, Make accepts and flips to
     "Series: …", Leave flips back, and Not now hides it.
   - `ci.sh`: add the scenario.
   - Verify:
     ```bash
     nix develop .#shell -c shell/tests/lint.sh
     nix develop .#shell -c shell/tests/smoke.sh
     nix develop .#shell -c shell/tests/ci.sh
     ```
     The suite runs headless only.
   - Traps:
     - Use `headless.sh`; never start quickshell directly.
     - No `/tmp/nm.*` wildcards (memory: shell probes).

5. **Live check.** Manager only; no code.
   - On the owner's database, after `nix build` and a local daemon run of
     the branch, call `series.suggest` on the latest standup through
     `nixarchy-meetingai ctl` (not `--agent`). Record only whether there
     is a suggestion and the `earlier` count.
   - Accept only with the owner's go-ahead in the conversation. Then
     confirm that `last_time.get` for the new series returns the previous
     standup and a count of open items.
   - Record the counts in Evidence; there is no eval doc.

## Post-merge

1. Rebuild Home Manager (the owner) and accept the standup series from
   the notes view.

## Tests

```bash
devenv shell -- cargo test
devenv shell -- cargo clippy --all-targets -- -D warnings
devenv shell -- cargo fmt --check
nix build
nix develop .#shell -c shell/tests/lint.sh
nix develop .#shell -c shell/tests/smoke.sh
nix develop .#shell -c shell/tests/ci.sh
```

## Rollback

- Revert the PR.
- The new columns and index stay, unused, which is harmless.
- Series created and meetings or items moved stay as they are. The
  existing composer series flow keeps working with them.

## Deviations

None yet.

## Evidence

## Review triage
