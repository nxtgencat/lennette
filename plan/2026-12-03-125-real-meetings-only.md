---
status: draft
issue: 125
spec: spec/2026-12-03-125-real-meetings-only.md
coders:
  5: claude    # independent: the shell works against the fake daemon with the event and field names fixed below, so it runs while the manager does steps 1-4 (Sonnet worker)
tiers:
  1: "heavy — additive migration on the user's encrypted database"
  2: "standard — a sticky flag set in three daemon paths, with daemon tests"
  3: "heavy — the rule gates a one-click delete; a wrong rule offers a real meeting for deletion"
  4: "light — one extra condition on the title gate, one test, one file"
  5: "standard — new notification and Library row that send delete commands, checked by the headless suite"
  6: "light — one documentation line in the agent skill"
  7: "light — read-only measurement and a doc note, no code; needs the owner"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - codex-diff # diff reviewer: Claude implements every step; a fresh Codex review gets only the plan, the diff and the contract
files:
  - plan/2026-12-03-125-real-meetings-only.md
  - src/db/mod.rs
  - src/db/repos/meetings.rs
  - src/daemon/session.rs
  - shell/Client.qml
  - shell/Service.qml
  - shell/Overlay.qml
  - shell/Library.qml
  - shell/tests/fake-daemon.py
  - shell/tests/smoke.sh
  - shell/tests/harness-discard.qml
  - skills/meetingai/SKILL.md
  - docs/eval/2026-12-voice-assistant-capture.md
dependencies: []
---

# Plan: keep only real meetings

This summary carries every approved spec decision, so the steps can be
followed without opening the intent or spec.

## Approved decisions

- **Signal column.** `meetings.signal INTEGER`, additive:
  - `1`: a call app or a calendar event was present at some point while
    recording;
  - `0`: neither was;
  - `NULL`: unknown (every meeting recorded before this change). Unknown
    counts as present, so old meetings are never offered for discard.
- **Sticky flag.** `Recording` gains `signal: bool`, set at start, in
  `on_call_reading` on a `call == "call"` reading, and in
  `calendar_refresh` when an event is current. A resumed meeting can only
  go from 0 to 1, never back, and a NULL meeting stays NULL unless a
  signal arrives.
- **Discard rule** (one function, used by the event and by `notes.get`).
  A meeting is discardable when all of these hold:
  - `signal = 0`;
  - fewer than 10 lines **or** under 120 seconds;
  - not an interview: no linked candidate, and mode not `interviewer`;
  - not being recorded.
- **Event.** `meeting.discardable {meeting}`: the id only, no title and
  no text.
- **Notification** (`shell/Service.qml`, the existing `offer()`):
  "‹title› looks like it wasn't a meeting." with **Discard** and
  **Keep**. Ignoring it or Keep keeps the session.
- **Discard reuses the delete paths.** `session.delete.preview`; no
  tracked export → `session.delete {id}`; a tracked export → open the
  overlay at that meeting's notes, where the Library's existing
  confirmation (`deleteSession`) handles the export.
- **Notes view.** `notes.get` gains `discardable: bool`; the Library
  notes header then shows "Not a meeting?" with **Discard** (the existing
  `deleteSession`).
- **Title.** No AI title below 3 spoken lines; the session keeps
  "Session · HH:MM" and the provider is not called.
- **Line order.** No code change. `spoken()` already sorts by
  `start_time` (`src/ai/recap.rs:706`); `transcript.get` keeps rowid
  paging. The agent skill documents that rows come in arrival order and
  `t0` orders them in time.
- **Voice assistant.** Read-only `pw-dump` measurement into
  `docs/eval/2026-12-voice-assistant-capture.md`, plus a follow-up
  issue. No capture code changes.

## Planning decisions (from reading the code)

- **When the event is sent.** Not at the moment of stop: right after
  stop the Finalize notes job holds `g.artifacts[meeting]`, and
  `check_meeting_delete` (`src/daemon/session.rs:5959`) refuses a delete
  with "The meeting's notes are still processing". A Discard clicked in
  the first seconds would fail. The event is emitted from
  `NotesJob::drop` (`:648`) for a `Finalize` job, right after
  `g.artifacts.remove`, when the delete would succeed. This is still the
  end-of-meeting flow; the spec's "at stop" is met as "when the stop has
  finished saving".
- **When the flag is written.** At start (for a new meeting `0` or `1`,
  for a resumed one only `1`) and again whenever it turns true during
  recording, not only in `finish_recording`. A crash mid-meeting then
  keeps the signal. `finish_recording` needs no change.
- **Title of the notification.** The daemon state has no session title
  (the spec's "already shown in the bar" is not true). Service looks the
  title up with `session.list`, which already returns meeting titles.
- **Recheck before deleting.** A notification can be acted on late (the
  meeting may have been resumed and grown). Discard first asks
  `notes.get` and deletes only if `discardable` is still true.
- **Open at a meeting.** `Overlay.open(payloadJson)` (`shell/Overlay.qml:120`)
  ignores its payload today. It learns `{"meeting": id}` and a new
  `showMeeting(id)` selects that meeting in the Library. #127 plans the
  same `Overlay.showMeeting(id)`; it reuses this one after the rebase.
- **Line count.** The title gate uses `MeetingRecord.line_count` from the
  `meetings::get` call that `write_meeting_artifacts` already makes (a
  `COUNT(*)` subquery), so no extra query.

## Parallel work

#126 and #127 also change `src/daemon/session.rs` and
`shell/Service.qml` (#127 edits the same `NotesJob::drop` block to add
`final: true`, and `Overlay.qml`). Merge order is 125 → 126 → 127; each
later branch rebases on `main` after the earlier merge and resolves
conflicts there.

## Steps

1. **Storage and the rule.**
   Files: `src/db/mod.rs` (the additive loop, lines 143–169),
   `src/db/repos/meetings.rs`.
   Deps: none.
   - Add `("meetings", "signal", "INTEGER")` to the loop. Never in
     `CREATE TABLE`: `tests/old_data.rs` compares fresh and migrated
     schemas.
   - `meetings::set_signal(c, id, on: bool)`:
     `UPDATE meetings SET signal=?2 WHERE id=?1` for a new meeting.
   - `meetings::raise_signal(c, id)`:
     `UPDATE meetings SET signal=1 WHERE id=?1`.
   - `meetings::discardable(c, id) -> bool`, one query:
     `signal = 0 AND ended_at IS NOT NULL AND (line count < 10 OR duration_seconds < 120) AND mode <> 'interviewer' AND NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id = m.id)`.
     NULL signal gives false. Constants `DISCARD_LINES = 10`,
     `DISCARD_SECONDS = 120`.
   - Tests (invented text): each condition alone flips the result;
     NULL is not discardable; interviewer mode and a linked candidate are
     excluded; an unfinished meeting is not discardable; an old database
     gains the column (`tests/old_data.rs` still passes).
   - Verify: `devenv shell -- cargo test --lib db::` and
     `devenv shell -- cargo test --test old_data`.
   - Heavy: record a red run (for example, the NULL test with
     `coalesce(signal,0)`).
   Traps: mode strings are `team_meeting`, `interviewer`, `general`,
   `interview`; the spec excludes only `interviewer` plus a candidate.

2. **Track the signal while recording.**
   Files: `src/daemon/session.rs`: `Recording` (`:339`), the start block
   (`Recording` built at `:4133`; meeting created or reopened at
   `:4250`–`:4310`), `on_call_reading` (`:1964`), `calendar_refresh`
   (`:1691`, the `g.calendar = event` at the end).
   Deps: 1.
   - `Recording.signal: bool`, initialised at `:4133` to
     `g.call.call == "call" || (g.settings.calendar_enabled && g.calendar.as_ref().is_some_and(|e| e.current(now)))`.
   - After the meeting id is known: `set_signal` for a new meeting,
     `raise_signal` for a reopened one when the flag is true.
   - A helper `mark_signal(&self, g: &mut Inner)`: if recording and the
     flag is false, set it and `raise_signal(g.meeting_id)` (a `warn!`
     without the id on error). Called in `on_call_reading` after
     `g.call = reading` when `g.call.call == "call"`, and in
     `calendar_refresh` when the new event is current.
   - Tests: start with a call present → 1; start with a current calendar
     event → 1; start with neither → 0; a call reading during recording →
     1; a calendar refresh during recording → 1; resume of a 0 meeting
     with no signal stays 0; resume with a call → 1; an old NULL meeting
     resumed without a signal stays NULL.
   - Verify: `devenv shell -- cargo test --lib session::`.
   Traps: use `{"new": true}` on a second `record.start` in tests (notes
   still processing otherwise); `calendar_refresh` with `idle_only`
   returns early while recording, which is fine.

3. **Offer: the event and `notes.get`.**
   Files: `src/daemon/session.rs`: `NotesJob::drop` (`:648`),
   `notes_get` (`:7084`, reply at `:7142`).
   Deps: 1, 2.
   - In `drop`, for `NotesJobKind::Finalize` only, after
     `g.artifacts.remove`: if `g.meeting_id` is not this meeting and
     `meetings::discardable` holds, emit
     `meeting.discardable {"meeting": id}`.
   - `notes.get` adds
     `"discardable": meetings::discardable(..) && g.meeting_id != meeting`.
   - Tests: the event after a short, signal-less meeting's Finalize; none
     for a meeting with a call, a long one, an interviewer one, an old
     NULL one, or after Regenerate; `notes.get` true and false; the
     event's payload has only `meeting`; a `session.delete` right after
     the event succeeds.
   - Verify: `devenv shell -- cargo test --lib session::`.
   - Heavy: record a red run (for example, the event emitted for a
     Regenerate job).

4. **No AI title for near-empty sessions.**
   Files: `src/daemon/session.rs`, `write_meeting_artifacts` (`:4960`;
   the tuple reads `meetings::get` at `:4986`; the gate at `:5028`).
   Deps: none.
   - Keep `row.line_count` alongside the title and add
     `&& lines >= MIN_TITLE_LINES` (3) to the gate.
   - Tests: a fake provider counts title requests: 2 lines → no request
     and the "Session · HH:MM" title stays; 3 lines → one request.
   - Verify: `devenv shell -- cargo test --lib session::`.

5. **Shell.**
   Files: `shell/Client.qml` (signals at `:52`, `onEvent` at `:328`),
   `shell/Service.qml` (`offer` at `:125`, `act` at `:110`),
   `shell/Overlay.qml` (`open` at `:120`), `shell/Library.qml`
   (`select` at `:154`, `deleteSession` at `:230`, notes header near
   `:758`), `shell/tests/fake-daemon.py`, `shell/tests/smoke.sh`, new
   `shell/tests/harness-discard.qml`.
   Deps: none (the event and field names are fixed in this plan).
   - Client: `signal meetingDiscardable(var meeting)` and
     `case "meeting.discardable"`.
   - Service:
     - on the signal, `session.list`, find the meeting's title, then
       `offer(title + " looks like it wasn't a meeting.", "discard", "Discard", 0, meeting)`;
       for `discard` the second button is `no=Keep` instead of
       `no=Not now`.
     - `act("discard")`: `notes.get {meeting}`; stop unless
       `discardable` is true; `session.delete.preview`; with no `path`,
       `session.delete {id}`; with a path, summon the overlay with
       `{"meeting": id}`. Errors show as a plain notification.
   - Overlay: `open(payloadJson)` parses `meeting` and calls
     `showMeeting(id)`, which opens the Library at its meetings tab and
     selects that meeting once the list has loaded.
   - Library: `notesDiscardable` from the `notes.get` reply; the notes
     header shows "Not a meeting?" and **Discard** (calls
     `deleteSession(selectedSession)`) when true.
   - Fake daemon: a mode that emits `meeting.discardable` and answers
     `notes.get` with `discardable` (true, or false for the recheck
     case), `session.list` with a title, and `session.delete.preview`
     with and without a `path`.
   - Harness checks: the notify log has `-A discard=Discard` and
     `-A no=Keep` with the title; Discard sends `notes.get`, then
     `session.delete.preview`, then `session.delete`; with a path it
     opens the overlay at the meeting instead and sends no delete; a
     stale offer (`discardable` false) sends no delete; Keep sends
     nothing; the Library shows Discard only when `discardable` is true.
   - Verify: `nix develop .#shell -c bash shell/tests/lint.sh` and
     `nix develop .#shell -c bash shell/tests/smoke.sh`.
   Traps: headless only (`shell/tests/headless.sh` through smoke.sh);
   never start quickshell directly; no `/tmp/nm.*` wildcards; invented
   titles only.

6. **Agent skill note.**
   Files: `skills/meetingai/SKILL.md` (the `transcript.get` lines at
   `:29`–`:34`).
   Deps: none.
   - One sentence: rows come in arrival order (the cursor is the last
     row's `line`); sort by `t0` for time order.
   - Verify: `git diff --check`.

7. **Voice assistant measurement (manager, needs the owner).**
   Files: `docs/eval/2026-12-voice-assistant-capture.md`.
   Deps: none.
   - The owner makes the assistant speak; the manager runs `pw-dump`
     meanwhile and records, for the assistant's stream only: node name,
     `application.name`, media class and the sink it plays to, and
     whether it is the default sink (whose monitor `parec` records,
     `src/audio/capture/system_audio.rs:64`). Read-only; no audio is
     recorded.
   - The note lists the three fix options from the spec and which one
     the measurement supports. Open a follow-up issue for the fix.
   - Verify: the note exists and names no meeting content; the issue is
     linked in the note.
   Traps: no real names or quotes; no artificial load on p620.

## Post-merge

1. The owner rebuilds Home Manager.
2. Live check: record a 30-second session with no call and no calendar
   event; after it stops, the notification offers Discard; Keep leaves
   it; the Library shows "Not a meeting?" on it; Discard removes it.

## Tests

```bash
devenv shell -- cargo test
devenv shell -- cargo clippy --all-targets -- -D warnings
devenv shell -- cargo fmt --check
nix build --no-link
nix develop .#shell -c bash shell/tests/lint.sh
nix develop .#shell -c bash shell/tests/smoke.sh
```

If sherpa fails with a permission error:
`find target \( -name 'libsherpa*.so*' -o -name 'libonnxruntime*.so*' \) -exec chmod u+w {} +`.
`cli::tests::database_daemon_lock_is_exclusive_until_released` is a
known intermittent failure; rerun once.

## Rollback

- Revert the PR.
- The `signal` column stays, unused, which is harmless.
- Discarded sessions are deleted; that is the user's own action.

## Deviations

None yet.

## Evidence

## Review triage
