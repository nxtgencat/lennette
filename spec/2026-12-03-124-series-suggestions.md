---
status: approved
issue: 124
intent: intent/2026-12-03-124-series-suggestions.md
---

# Spec: suggest a series for recurring meetings

## Design

The calendar's recurrence id is the only grouping signal. The user
accepts a series once, on a meeting's notes. Later occurrences then join
it at start. Only team-mode meetings that are not interviews take part.

**Eligible meeting:** `meetings.mode = 'team_meeting'`, no linked candidate, and
not the meeting being recorded now. This is the same rule as the one that
lets a meeting extract team items today (`chunk_pending` in
`src/ai/recap.rs`).

### 1. Keep the recurrence id

- `calendar::Event` gains `recurring_id: String`, filled by `pick` from
  `recurringEventId` and empty for one-off events. It is kept in memory
  only: `calendar.json` and the logs never see it.
- New column `meetings.recurrence TEXT`, added through the
  additive-columns loop. It is set at meeting start, beside the #123
  attendees, from the current event's `recurring_id`.
- **Abstain when ambiguous.** At start, the recurrence is stored (and
  auto-join considered) only when the picked event is the only linked
  event current at that moment. If another linked event with a different
  id overlaps, the meeting gets no recurrence. Two calls at 10:00 can
  then never stamp each other's id.
- New column `series.recurrence TEXT`, added the same way. A partial
  unique index (`WHERE recurrence IS NOT NULL`) allows at most one series
  per recurring event.

### 2. Auto-join at start

At meeting start (`src/daemon/session.rs`, where #123 takes the
attendees), all of these must hold:
- the meeting is eligible;
- the user chose no series in the composer;
- the current event has a `recurring_id`;
- a series with that `recurrence` exists.

Then the meeting starts in that series: `meetings.start(..., series_id)`
and `g.series`. That one change brings in "last time" and carry-over of the series' open
items into the team prompt. #122's fixed context is per meeting and is
unchanged.

The state already reports `series`, so the overlay shows it. Nothing else
joins automatically.

### 3. Suggestion on the notes

**`series.suggest {meeting}`**, a new read-only command, returns
`{"series": {id, name} | null, "suggestion": null | {existing, name, earlier}}`.
- `series` is the meeting's current series, which the shell needs for
  "Series: ‹name›" and Leave.
- `suggestion` is null unless the meeting is eligible, has a recurrence
  (stored, or inferred as below) and has no series. Otherwise it holds:
  - `existing`: `{id, name}` of the series with that recurrence, if one
    exists. This happens when the series was made after this meeting.
  - `name`: a suggested name. It is the meeting title (the calendar
    title, because only calendar meetings have a recurrence), made
    unique against existing series by appending " 2", " 3" and so on.
  - `earlier`: the earlier eligible meetings without a series that belong
    to the same recurring event, in the last 90 days. Only a count goes
    to the shell.

`series.suggest` writes nothing.

**Inferring a recurrence for older meetings.** Meetings recorded before
this change, including the selected one, have no stored recurrence. They
are matched with one calendar lookup.
- The call is `gog --readonly --no-input calendar events --all --all-pages --json --results-only`
  over the last 90 days. `--all-pages` matters: `gog` returns 10 events
  by default.
- The result (event start times and recurrence ids) is cached for the
  daemon's run and shared across requests, so the lookup runs once.
- A meeting matches recurrence R only when **exactly one** event with a
  call link (Meet, Teams or Zoom, the same events the daemon picks at
  meeting start) starts within 10 minutes of the meeting's `started_at`,
  and that event's `recurringEventId` is R. Two linked events in the
  window mean no match.
  - The owner approved this on 2026-12-03. Their calendar has a link-less
    recurring twin beside every standup, so counting all events would
    never match.
- Inferred recurrences are stored only by `series.accept`, inside its
  transaction, never by `series.suggest`.
- Without `gog`, only stored recurrences count, so older meetings get no
  suggestion.

**Shell (`shell/Library.qml`, notes header under the title):** when
`series.suggest` returns a suggestion, one row shows:
- "Recurring meeting." plus one of:
  - **Make series "‹name›"** (when there is no existing series);
  - **Join "‹name›"** (when one exists);
- a checkbox "Also add N earlier meetings", shown only when N > 0 and
  ticked by default;
- **Not now**, which hides the row for this meeting until the view is
  reopened. Nothing is stored.

This is the "notes ready" moment: after a meeting, its notes open in this
view. A desktop notification belongs to #127.

### 4. Accept, leave, change

**`series.accept {meeting, name?, series?, backfill: bool}`** runs in one
transaction and rechecks everything at write time:
1. **The meeting:**
   - it is still eligible and still has no series;
   - its recurrence is stored or freshly inferred, and is non-empty;
   - a given `series` must carry that same recurrence. Otherwise the
     request is refused, so a stale or crafted accept cannot move
     meetings into an unrelated series.
2. **The series:** created with `recurrence` set, or the existing one
   reused. A name clash returns the usual "That name is taken" error.
3. **Stamping:** sets the meeting's recurrence if it was inferred, and
   sets `series_id` on the meeting **and on its `meeting_items`**.
   Carry-over reads `meeting_items.series_id` through `open_for_series`.
4. **With `backfill`:** does the same for each earlier meeting, each
   rechecked as eligible, without a series, matched and not busy.

It returns `{series, added}`.

**`meetings.set_series {meeting, series: id | null}`** moves one finished
eligible meeting into another series, or out of any series, updating its
items as above.

**Shell:** a meeting that has a series shows "Series: ‹name›" in the same
notes header, with **Leave** (which sets the series to null).

### 5. Guards

- `series.accept` and `meetings.set_series` refuse:
  - a meeting that is not eligible;
  - any move while a recording or resume is in progress. A meeting's
    series is fixed while it records.
- **Busy meetings.** A meeting whose notes are still being generated
  (the meeting being finished, or a recap pending) is busy:
  - as the target of `series.accept` or `meetings.set_series`, the
    request is refused;
  - as a backfill candidate, it is skipped.

  Note generation reads the series before calling the provider and
  writes items with it afterwards, so a move in between would leave new
  items in the old series.
- **After a move.** If the moved meeting is the session's stopped
  meeting (the one Play would resume), the daemon reloads `g.series` and
  emits state, so the overlay and a later resume agree with the database.
- **The composer choice survives a call start.** Today the reset that
  starts a detected call keeps the pending candidate and language but
  drops a series chosen in the composer. It will keep that series for the
  pending session, as it keeps the candidate, and auto-join applies only
  when no series was chosen.
- `series.suggest`, `series.accept` and `meetings.set_series` are not
  allowed for `ctl --agent` or MCP. Agents stay read-only, and these
  commands change data or call `gog`.
- Hidden meetings (the existing `is_hidden` filter for agents) are
  unaffected; this is a shell-only flow.

## Alternatives rejected

- **Title plus time slot as a signal.** The owner rejected it: a wrong
  match feeds another meeting's open items and recap into prompts.
- **Ask at meeting start.** The owner rejected it: the user is busy, and
  the notes view is the natural moment.
- **Auto-create a series without asking.** It breaks "never mix meetings
  silently". One accept per recurring event is the cost.
- **Store the recurrence only on the series.** Old meetings would then
  need the calendar every time. Keeping it on the meeting makes later
  suggestions local.
- **Backfill through one `gog` call per old meeting.** One ranged call
  covers 90 days.

## Risks

- **Recurring invites that are not really the same meeting.** One
  recurring invite can host different discussions. The user decides at
  accept, and Leave undoes it per meeting.
- **An edited recurring series.** Google keeps `recurringEventId` for
  edited occurrences. A series split into a new recurring event gets a
  new id. The user then joins the new id once, or keeps it separate.
- **Moving items between series** changes what "last time" and
  carry-over show for later meetings. That is intended. Continued items
  keep their `origin_item` links.
- **Privacy.**
  - Event ids are stored only in the encrypted database.
  - The `gog` backfill call is read-only and logs nothing.
  - Titles and names never reach logs.
- **Hosts.** p620 only (the owner's desktop). No migration risk beyond
  two additive columns and one partial index.

## Verification

- **Unit and daemon tests,** with invented names and fixture ids:
  - `pick` keeps `recurringEventId`;
  - auto-join:
    - happens only when a series with that recurrence exists;
    - doesn't happen with a composer choice;
    - doesn't happen for an interview or a non-team meeting;
  - `series.suggest` returns:
    - `null`, `existing`, the name made unique, and `earlier` from stored
      recurrences;
    - and from a fixture `gog` calendar, the ±10-minute match and the
      90-day bound;
  - `series.accept`:
    - with and without backfill, moving the meeting's items;
    - the name clash;
    - refusals for an interview, a non-team meeting and the recording
      meeting;
  - `meetings.set_series`: Leave, and moving between series updates the
    items;
  - the agent and MCP refusal.
- **Shell:**
  - fake-daemon scenarios for the suggestion row (make, join, earlier
    count, Not now) and the series row (Leave);
  - `shell/tests/smoke.sh` and `ci.sh`.
- **Concurrency and staleness tests:**
  - two competing events in the window, in both lookup orders, give no
    match;
  - a stale or repeated accept, and an accept naming a series with
    another recurrence;
  - an accept or set_series on a busy meeting, with a paused provider;
  - a move followed by resume;
  - a composer series kept across a detected call start.
- **Shell:** Join with the existing id, the earlier count, ticked and
  unticked backfill payloads, reopening after Not now, and a delayed
  reply for meeting A after B is selected.
- **Live check, after merge and the owner's Home Manager rebuild:** open
  the latest standup's notes.
  - The suggestion should appear, with the earlier standups counted,
    through the calendar inference.
  - After accepting, the next standup should join at start. During it,
    "last time" should show the previous standup and its open items
    (`last_time.get` uses the current meeting as its cutoff).
  - Only counts are reported.
- **Checks:**
  - `cargo test`;
  - `cargo clippy --all-targets -- -D warnings`;
  - `cargo fmt --check`;
  - `nix build`;
  - the headless shell suite.
