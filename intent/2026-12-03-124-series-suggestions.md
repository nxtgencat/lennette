---
status: approved
issue: 124
author: olafkfreund
---

# Intent: suggest a series for recurring meetings

## Problem

Recurring meetings are never linked, so the features built for them never
run.

- A series can only be chosen by hand, in the composer, before a
  team-mode meeting starts (`shell/Composer.qml`, `session.new`). A
  meeting that starts automatically from call detection has no series,
  and there is no way to add a past meeting to one.
- As a result `series.list` is empty on the owner's machine, although
  the recent weekday standups share a time, a calendar event and the same
  tickets.
- Everything keyed on a series is idle:
  - "last time" (`last_time.get`): the previous meeting's recap and open
    items;
  - item carry-over: open items from earlier meetings feed the team
    prompt (`items::open_for_series`), and continued items link back to
    them;
  - #122's consolidation treats earlier open items as fixed context.

The signals that would link these meetings already exist, but nothing
uses them:
- **Calendar recurrence.** `gog` events carry `recurringEventId`, which
  is the same for every occurrence of a recurring invite. The daemon
  reads the event (#123 stores its attendees) but drops this id.
- **Title.** A calendar-named meeting keeps the event title, and
  occurrences of a recurring invite share it.
- **Time and people.** The same weekday time slot, and since #123 the
  same attendees.

## Proposed outcome

- When a meeting looks like an occurrence of something recurring, the
  user is offered a series with one click: join an existing one, or
  create one with a suggested name.
- Once a series exists, later occurrences join it without the user doing
  anything (or with a one-click confirm, per the open questions), so
  "last time" and carry-over start working.
- Past meetings that clearly belong to the series can be added, so the
  first "last time" has something to show.
- The user can always decline, and leave or change a meeting's series.

## Affected users and systems

- Daemon: the calendar reader (keep the recurrence id), meeting start
  (assign a series), and the series commands.
- Database: `meetings.series_id` exists; a recurrence key may need a
  place on the meeting or the series.
- Shell: where the suggestion appears (overlay, notes-ready, Library), and
  showing a meeting's series.
- MCP / `ctl --agent`: `series.list` and `last_time.get` become non-empty.
  Agents stay read-only.

## Constraints

- **Never mix meetings silently.** A wrong series feeds another
  meeting's open items and recap into the prompts. Grouping must be
  explicit or based on a strong signal, and always reversible.
- **Interviews are never grouped.** Interview, interviewer and
  candidate-linked meetings stay out of series, which matches today's
  rule that an interview never extracts team items.
- **Private.** No titles, attendee names or event ids in logs. Event ids
  are not written to `calendar.json`.
- **Public repo.** Tests, fixtures and docs use invented names only.
- **Works without a calendar.** If `gog` is missing, suggestions fall
  back to title and time, or are simply absent.
- **Team mode today.** Item carry-over runs only for team meetings.
  Whether other modes get series is an open question, not an assumption.

## Open questions

Decided by the owner on 2026-12-03 (the recommended options):

1. **Auto-join after accepting:** once the user accepts a series for a
   recurring calendar event, later occurrences join it automatically,
   shown in the UI and reversible.
2. **Signal:** calendar recurrence only (`recurringEventId`) for now.
   Title and time slot are not used, because a wrong match feeds another
   meeting's items into the prompts.
3. **Backfill:** when a series is created, offer to add the earlier
   meetings with the same recurrence id.
4. **Where:** on the meeting in the Library and at the "notes ready"
   moment, not at meeting start.
5. **Modes:** team meetings only. Interviews are never grouped.
