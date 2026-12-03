---
status: approved
issue: 124
spec: spec/2026-12-03-124-series-suggestions.md
coders:
  1: codex   # another provider: additive migration, partial unique index and the item-moving repo function; exact SQL
  3: codex   # another provider: suggest/accept/set_series with the unambiguous calendar match, write-time rechecks and busy guards; small tricky logic
tiers:
  1: "heavy — schema migration on the user's encrypted database"
  2: "standard — one calendar field, an ambiguity check and auto-join at meeting start, with daemon tests"
  3: "heavy — moves meetings and their items between series in one transaction, races with note generation; a wrong move mixes meetings"
  4: "standard — one QML row in Library plus fake-daemon scenarios, checked by the headless shell suite"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - codex-diff # diff reviewer: Claude implements steps 2 and 4; a fresh Codex review gets only the plan, the diff and the contract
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

- **Signal:** the calendar's `recurringEventId` only.
- **Eligible meeting:**
  - `meetings.mode = 'team_meeting'`;
  - no linked candidate, tested with
    `NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id = m.id)`.
- **Storage:**
  - `calendar::Event.recurring_id` lives in memory only.
  - `meetings.recurrence TEXT` and `series.recurrence TEXT` are additive
    columns.
  - `CREATE UNIQUE INDEX IF NOT EXISTS idx_series_recurrence ON series(recurrence) WHERE recurrence IS NOT NULL`.
  - Never in `calendar.json` or logs.
- **At start:**
  - The recurrence is stored only when the picked event is the only
    linked event current at that moment. With another overlapping linked
    event of a different id, no recurrence is stored and nothing
    auto-joins.
  - Auto-join happens only when all of these hold:
    - the meeting is eligible;
    - no series was chosen in the composer;
    - there is a recurrence;
    - a series with that recurrence exists.
- **The composer choice survives a detected call start.** The `new: true`
  reset keeps the pending session's series, as it keeps the candidate.
- **`series.suggest {meeting}`** (read-only, writes nothing):
  - returns `{"series": {id,name}|null, "suggestion": null|{existing, name, earlier}}`;
  - the suggestion needs an eligible meeting with no series and a
    recurrence, stored or inferred;
  - `name` is the meeting title, made unique against `series.name` with
    " 2", " 3" and so on;
  - `earlier` is the count of eligible earlier meetings without a series,
    within 90 days, with the same recurrence (stored or inferred).
- **Inference:**
  - One `gog --readonly --no-input calendar events --all --all-pages --json --results-only --from <now-90d> --to <now>`
    call, cached for the daemon's run and shared across requests.
  - A meeting matches recurrence R only when **exactly one** event of
    the lookup (any id) starts within ±10 minutes of its `started_at`,
    and that event's `recurringEventId` is R.
- **`series.accept {meeting, name?, series?, backfill}`:** one
  transaction that rechecks at write time:
  - the meeting is eligible, has no series and is not busy;
  - its recurrence is non-empty (stored, or inferred and then stamped);
  - a given `series` has that same recurrence;
  - the series is created or reused (a name clash gives the "taken"
    error);
  - it then assigns `meetings.series_id` and `meeting_items.series_id`;
  - with backfill, it does the same for each rechecked earlier match,
    skipping busy ones;
  - it returns `{series, added}`.
- **`meetings.set_series {meeting, series|null}`:** the same guards, and a
  non-null series must exist.
- **Guards:**
  - No move while `g.recording.is_some()` (recording or resume).
  - **Busy** means the meeting is `g.finishing_meeting`, or its recap
    status is pending.
  - After a move, when the moved meeting is the session's stopped meeting
    (`g.meeting_id` or `g.resume_meeting`), reload `g.series` and emit
    state.
  - The three new commands are absent from the agent and MCP allowlists,
    and tested for both.
- **Shell:** in the `shell/Library.qml` notes header:
  - **With a suggestion:** "Recurring meeting." with **Make series
    "‹name›"** or **Join "‹name›"**, an "Also add N earlier meetings"
    checkbox (ticked, shown when N > 0), and **Not now**, which hides the
    row until the view is reopened.
  - **With a series:** "Series: ‹name›" with **Leave**.
  - A delayed reply never acts on another selection.
- **#122:** its fixed context is per meeting and unaffected. Carry-over
  reaches prompts through `open_for_series`.
- **Privacy:** no titles, names or event ids in logs. Invented names and
  ids in tests (public repo).

## Steps

1. **Storage and repo functions.**
   Files: `src/db/schema/schema.sql`, `src/db/mod.rs` (additive loop,
   about line 143; partial index after it), `src/db/repos/meetings.rs`,
   `src/db/repos/items.rs` (series functions, lines 72–105).
   Deps: none.
   - Add the two columns through the loop only, never in `CREATE TABLE`.
     `tests/old_data.rs` compares fresh and migrated schemas.
   - `meetings::set_recurrence(c, meeting, &str)` and
     `meetings::recurrence(c, meeting) -> Option<String>`.
   - `meetings::eligible_for_series(c, meeting) -> bool`.
   - `meetings::series_candidates(c, since) -> Vec<(id, started_at, recurrence: Option<String>)>`
     lists eligible meetings without a series, started since that time.
   - `items::series_create_for(c, name, Option<&str>)`, with
     `series_create` kept as a wrapper;
     `items::series_by_recurrence(c, rec)`;
     `items::series_recurrence(c, series) -> Option<String>`.
   - `items::assign_series(c, meeting, Option<&str>)` updates
     `meetings.series_id` and `meeting_items.series_id` for that meeting.
     The caller holds the transaction. Existing `origin_item` links are
     untouched.
   - Tests:
     - round trips;
     - the unique index refuses a second series with the same
       recurrence;
     - `assign_series` moves and clears the items, keeping `origin_item`;
     - eligibility is false for interview, interviewer, general and
       candidate-linked meetings;
     - an unlinked candidate doesn't hide other meetings;
     - an old database gains both columns and the index.
   - Verify: `devenv shell -- cargo test --lib db::` and
     `devenv shell -- cargo test --test old_data`.
   - Heavy: record a red run.

2. **Recurrence at start, auto-join, composer choice.**
   Files: `src/daemon/calendar.rs` (`Event`, and `pick` at line 95),
   `src/daemon/session.rs` (the `new` reset at about line 4181, where
   `keep` holds the candidate, consent, local_only and language; meeting
   start at about 4205–4240).
   Deps: 1.
   - `Event.recurring_id` comes from `recurringEventId`.
   - Ambiguity:
     - add `pub ambiguous: bool` to `Event`;
     - `pick` sets it when another linked event with a different `id`
       overlaps the picked event's time;
     - at start, an ambiguous event gives no recurrence and no auto-join.
       The title and attendees keep today's behaviour.
   - Add `g.series` to the `keep` tuple of the `new` reset, restored as
     the candidate is restored.
   - Add `g.series_chosen: bool`:
     - true when `session.new` set a series;
     - false on any other reset.

     Auto-join requires `!g.series_chosen && g.series.is_none()`.
   - At start, for an eligible, non-ambiguous current event with a
     `recurring_id`:
     - if `series_by_recurrence` finds a series, pass it to
       `meetings::start` and set `g.series`;
     - after start succeeds, `set_recurrence`, with a `warn!` without the
       id on error.
   - Fixture: two events with `recurringEventId` in
     `tests/fixtures/gog-events.json`, one overlapping another linked
     event.
   - Tests:
     - `pick` keeps the id and flags ambiguity;
     - a daemon test: a series with recurrence "rec-1" plus a team
       meeting on a current "rec-1" event joins it;
     - no join and no stored recurrence for an ambiguous event;
     - no join when the composer chose another series, both directly and
       across a `new: true` call start;
     - no join for a general meeting or a candidate-linked team meeting;
     - recurrence stored for a non-ambiguous event.
   - Update the `Event` literals in existing tests.
   - Verify: `devenv shell -- cargo test --lib calendar` and
     `devenv shell -- cargo test --lib session::`.

3. **Commands.**
   Files: `src/daemon/protocol.rs`, `src/daemon/session.rs` (dispatch
   near `"series.create"` at line 7424; allowlists at about 7187 and
   7204), `src/daemon/calendar.rs`.
   Deps: 1, 2.
   - `calendar::fetch_range(program, from_ms, to_ms) -> Option<String>`
     with `--all --all-pages`, a timeout of 30 s, silent failure.
   - `calendar::starts(json) -> Vec<(i64, String)>`: each event's start
     ms and its `recurringEventId` (empty for one-off events).
   - `calendar::infer(starts, started_at_ms) -> Option<String>`: the
     recurrence when exactly one start is within ±10 minutes and it has a
     non-empty id; otherwise `None`.
   - Cache in `Inner`: `Option<Arc<Vec<(i64, String)>>>`.
     - It is filled by the first request that needs it.
     - The fetch runs outside `inner.lock()`, serialised by a
       `tokio::sync::Mutex` like `calendar_gate`, so concurrent requests
       share one call.
   - `series.suggest` (read-only):
     - read the meeting row, its series and its eligibility;
     - read the stored recurrence, or infer it (only when `gog` and
       candidates need it);
     - compute `earlier` from `series_candidates(now-90d)` with stored or
       inferred recurrence equal to R and `started_at` before the
       meeting's.
   - `series.accept`:
     - refuse when `g.recording.is_some()`;
     - fetch or reuse the cache before locking;
     - then, under the lock, in one `unchecked_transaction`, recheck
       everything in Approved decisions (eligible, no series, not busy,
       R non-empty, a given series' recurrence equal to R);
     - stamp inferred recurrences;
     - create or reuse the series;
     - `assign_series` for the meeting and the rechecked backfill
       candidates (busy ones skipped);
     - commit;
     - reload `g.series` if a moved meeting is the session's stopped
       meeting, then `emit_state`.
   - `meetings.set_series`: the same refusal, busy check, existence check
     and reload.
   - The shell refreshes `series.list` itself (`Client.refreshSeries`).
     The daemon sends no extra event.
   - Tests, with invented ids and a fake `gog` executable (a script in a
     temp dir that checks its arguments include `--all-pages` and prints
     a fixture):
     - `infer`:
       - one match;
       - no match beyond 10 minutes;
       - **two competing events in both orders give `None`**;
       - a one-off event alone gives `None`;
     - suggest: none, make, join, name made unique, earlier counts
       (stored and inferred, the 90-day bound);
     - suggest writes nothing (the database is unchanged);
     - accept:
       - with and without backfill, moving the meeting's items;
       - a name clash;
       - a stale or repeated accept;
       - a series with another recurrence is refused;
       - an ineligible meeting is refused;
       - refused during a recording;
       - a busy target is refused and a busy backfill candidate skipped,
         using `g.finishing_meeting` or a pending recap;
     - a move followed by `session.restore` and resume shows the new
       series in `state.get` and the database;
     - set_series: Leave, and a move between series;
     - agent and MCP refusal for all three commands.
   - Verify: `devenv shell -- cargo test --lib session::` and
     `devenv shell -- cargo test`.
   - Traps:
     - No `.await` under `inner.lock()`.
     - No titles or ids in logs.
     - Heavy: record a red run.

4. **Shell.**
   Files: `shell/Library.qml` (notes header, about lines 715–735; the
   delayed-reply guard pattern at about line 178), the fake daemon,
   `smoke.sh`, `ci.sh`, `harness-library.qml`.
   Deps: 3 (the command contract).
   - On selecting a meeting, call `series.suggest`. Guard the reply with
     the selected id and a request counter, as the notes view does.
   - Render the rows with `IconButton` and `Check`. The objectNames are
     `seriesSuggest`, `seriesMake`, `seriesBackfill`, `seriesNotNow`,
     `seriesRow` and `seriesLeave`.
   - Accept sends `series.accept` with `backfill` from the checkbox and
     `series` when joining. After accept or Leave, re-query and call
     `client.refreshSeries()`.
   - Fake daemon: an in-memory series and the three commands, recording
     each payload. Add a scenario flag `--series-suggest` with a make
     suggestion (`earlier: 2`) and a join suggestion on another meeting.
   - `smoke.sh` checks:
     - the row and the earlier count show;
     - Make sends `backfill: true`, and unticking sends `false`;
     - Join sends the existing id;
     - the row flips to "Series: …", and Leave flips it back;
     - Not now hides the row, and it is back after reopening;
     - a delayed reply for A after B is selected does nothing on B.
   - `ci.sh`: add the scenario.
   - Verify:
     ```bash
     nix develop .#shell -c shell/tests/lint.sh
     nix develop .#shell -c shell/tests/smoke.sh
     nix develop .#shell -c shell/tests/ci.sh
     ```
   - Traps: use `headless.sh` only, and no `/tmp/nm.*` wildcards.

## Post-merge

1. The owner rebuilds Home Manager.
2. Live check, counts only:
   - open the latest standup's notes; the suggestion appears with the
     earlier standups counted through the calendar inference;
   - accept;
   - the next standup joins at start, and during it "last time" shows
     the previous standup and its open items.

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
- The columns and index stay, unused, which is harmless.
- Series created and meetings or items moved stay as they are, and work
  with the existing composer flow.

## Deviations

- Step 2: there is no `g.series_chosen` flag. `g.series` is set only by `session.new` (the composer) or by restore, and a restore makes the `new: true` reset clear it. So `g.series.is_none()` already means nothing was chosen. Auto-join checks that alone.
- Step 2: a recurrence is stored only for a meeting that is eligible at start (team mode, no candidate). Other meetings never need one.
- Step 2: `Event` derives `Default`, so test literals use `..Default::default()`.
- Step 3 (manager fix in review): `calendar::starts` counts only events with a call link, the same filter `pick` uses. On the owner's calendar, every standup has two recurring events at 10:00 (one without a link), so "exactly one event" over all events would never match. With linked events only, each standup has exactly one. Test `inference_counts_only_linked_events`.
- Step 3 (manager fix in review): a failed `gog` range lookup is not cached, so the next request retries instead of disabling inference until a restart.
- Step 3: `added` counts the target meeting plus backfilled ones. Inference honours `calendar_enabled`. The gog program is a daemon field (`gog_program`) so tests can use a fake executable.
- Step 4: the checks are in a new `shell/tests/harness-series.qml`, not added to `harness-library.qml`, which is already long and phase-timed. `ci.sh` is unchanged because it already runs `smoke.sh`, which now includes the series section. The Library also shows an error line (`seriesError`) when an accept or Leave is refused.
- Review fix (codex-diff r1 F1): a meeting started on an ambiguous event stores recurrence "" (checked, ambiguous). `recurrence_for` infers only meetings with NULL (never checked), so backfill can never pull such a meeting in.
- Review fix (codex-diff r1 F4/F5/F6): ambiguity at start counts every linked event on now, titled or not; the live calendar lookup also passes `--all-pages`; the recurrence is stamped only when `calendar_enabled`; and `calendar::starts` returns `None` for output that is not an event list, which is then not cached.
- **Awaiting the owner (codex-diff r1 F3):** inference counts only linked events (step 3 deviation above). The approved spec counts every event in the window. On the owner's calendar the strict rule matches no standup.

## Evidence

- 1 red: `devenv shell -- cargo test --lib db::` (partial unique index removed) → FAILED: series_recurrence_is_optional_and_unique, additive_columns_are_added_to_an_old_database
- 1: `devenv shell -- cargo test --lib db::` → 76 passed; `cargo test --test old_data` → 5 passed
- 1: `devenv shell -- cargo clippy --all-targets -- -D warnings` → clean; `cargo fmt --check` → clean
- 2 red: `devenv shell -- cargo test --lib a_recurring_event_joins` (kept series not restored on a `new: true` call start) → FAILED: the detected call joined the accepted series instead of the composer's
- 2: `devenv shell -- cargo test --lib calendar` → 12 passed; `cargo test --lib session::` → 229 passed
- 2: `devenv shell -- cargo clippy --all-targets -- -D warnings` → clean; `cargo fmt --check` → clean
- 3 red: `devenv shell -- cargo test --lib series_commands` (series recurrence check disabled) → FAILED: series_commands_accept_rechecks_and_moves_items
- 3: `devenv shell -- cargo test` → lib 622 passed, all integration targets passed (one earlier run hit the known intermittent `cli::tests::database_daemon_lock_is_exclusive_until_released`; the rerun passed)
- 3: `devenv shell -- cargo clippy --all-targets -- -D warnings` → clean; `cargo fmt --check` → clean
- 4: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0
- 4: `nix develop .#shell -c bash shell/tests/smoke.sh` → "series: make, earlier, Not now, reopen, Leave, backfill payloads, join and late reply ok", "smoke ok"
- review fix: `devenv shell -- cargo test --lib series_commands` (rolling busy check removed) → FAILED: series_commands_accept_rechecks_and_moves_items
- review fix: `devenv shell -- cargo test` → lib 624 passed, all integration targets passed; clippy and fmt clean
- all: `nix build --no-link` (at 9d6bdad) → exit 0

## Review triage

- codex r1: 9 findings
- codex r1 F1 [blocker] An ambiguous calendar match can stamp the wrong recurrence (two calls at the same time) => fixed (spec and plan: exactly-one-event rule for inference and an ambiguity flag at start; tests for competing events in both orders)
- codex r1 F2 [blocker] A move during note generation leaves new items in the old series => fixed (busy guard: refuse a busy target, skip busy backfill; paused-provider test)
- codex r1 F3 [blocker] Accept trusts a stale suggestion or an unrelated series id => fixed (write-time rechecks: eligible, no series, non-empty recurrence, a given series' recurrence must match; stale, repeated and wrong-series tests)
- codex r1 F4 A detected call start drops the composer's series => fixed (the reset keeps the pending series; `series_chosen` blocks auto-join; test)
- codex r1 F5 Leave or a move versus resume can disagree on the active series => fixed (no moves while recording or resume is in progress; `g.series` reloaded after a move of the session's stopped meeting; test)
- codex r1 F6 The 90-day lookup omits later pages (gog returns 10 by default) => fixed (`--all-pages`; fake-gog argument check; one shared cache)
- codex r1 F7 The suggest reply shape changed the approved contract => fixed (spec amended to the `{series, suggestion}` shape, for re-approval)
- codex r1 F8 The live check cannot work as written (old meetings have no recurrence; owner database writes) => fixed (the selected meeting's recurrence is inferred too; suggest writes nothing; the live check moves to post-merge and is driven by the owner)
- codex r1 F9 Shell checks miss Join, the payloads, reopening and stale replies; start-path tests are missing => fixed (step 4 checks and step 2 start-path tests added)
- codex-diff r1: 7 findings
- codex-diff r1 F1 A meeting ambiguous at start (NULL recurrence) can later be inferred and backfilled into a series => fixed (recurrence "" marks "checked, ambiguous"; inference skips it; daemon tests)
- codex-diff r1 F2 A rolling notes job can still write items after stop, and the busy check missed it => fixed (busy includes `g.rolling`; test plus red run)
- codex-diff r1 F3 Inference counts only linked events, while the approved spec counts every event => rejected: kept, pending the owner's decision (on the owner's calendar each standup has an unlinked recurring twin at the same time; the strict rule never matches)
- codex-diff r1 F4 pick ignores untitled linked events when checking overlap, and the live lookup lacks --all-pages => fixed (ambiguity over all linked events on now; --all-pages on the live lookup; test)
- codex-diff r1 F5 Disabling the calendar still allows a stamp and auto-join from the cached event => fixed (start checks calendar_enabled)
- codex-diff r1 F6 Malformed gog output is cached as an empty list => fixed (`starts` returns None for a non-list; not cached; test)
- codex-diff r1 F7 A Make that finishes after the selection changed skips the composer's series refresh => fixed (refreshSeries on success, before the selection guard)
