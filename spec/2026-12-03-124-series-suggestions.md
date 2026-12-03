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
and `g.series`. That one change brings in "last time", carry-over into
the team prompt, and #122's fixed context.

The state already reports `series`, so the overlay shows it. Nothing else
joins automatically.

### 3. Suggestion on the notes

**`series.suggest {meeting}`**, a new read-only command, returns:
- `null` unless the meeting is eligible, has a `recurrence` and no
  series; otherwise:
- `existing`: `{id, name}` of the series with that recurrence, if one
  exists. This happens when the series was made after this meeting.
- `name`: a suggested name. It is the meeting title (the calendar
  title, because only calendar meetings have a recurrence), made unique
  against existing series by appending " 2", " 3" and so on.
- `earlier`: the earlier eligible meetings without a series that belong
  to the same recurring event, in the last 90 days. Only a count goes to
  the shell.

**How `earlier` is found:**
- Meetings recorded after this change carry `meetings.recurrence`, and
  match on it directly.
- Older meetings have no recurrence. For them, one
  `gog --readonly --no-input calendar events --all --json --results-only`
  call covers the 90 days. A meeting matches when an event with the same
  `recurringEventId` starts within 10 minutes of the meeting's
  `started_at`.
  - A matched meeting also gets its `recurrence` stored.
  - The result is cached for the rest of the daemon's run, so the lookup
    runs once.
- Without `gog`, only the stored recurrences count.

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
transaction:
1. It creates the series with `recurrence` set, or uses the given
   existing one. A name clash returns the usual "That name is taken" error.
2. It sets `series_id` on the meeting **and on its `meeting_items`**.
   Carry-over reads `meeting_items.series_id` through `open_for_series`.
3. With `backfill`, it does the same for the earlier meetings found
   by `series.suggest`.

It returns `{series, added}`.

**`meetings.set_series {meeting, series: id | null}`** moves one finished
eligible meeting into another series, or out of any series, updating its
items as above.

**Shell:** a meeting that has a series shows "Series: ‹name›" in the same
notes header, with **Leave** (which sets the series to null).

### 5. Guards

- `series.accept` and `meetings.set_series` refuse:
  - a meeting that is not eligible;
  - the meeting being recorded now (its series is fixed when it starts).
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
- **Live check, on the owner's real data, read-only first:**
  - `series.suggest` on the latest standup should name it and count the
    earlier standups (counts only reported);
  - then accept, and confirm that `last_time.get` for the series returns
    the previous standup and its open items.
- **Checks:**
  - `cargo test`;
  - `cargo clippy --all-targets -- -D warnings`;
  - `cargo fmt --check`;
  - `nix build`;
  - the headless shell suite.
