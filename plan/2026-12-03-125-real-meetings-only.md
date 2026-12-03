---
status: approved
issue: 125
spec: spec/2026-12-03-125-real-meetings-only.md
coders:
  5: claude    # independent: the shell works against the fake daemon with the event, field and command names fixed below, so it runs while the manager does steps 1-4 (Sonnet worker)
tiers:
  1: "heavy — additive migration on the user's encrypted database"
  2: "standard — a sticky flag set in four daemon paths and reconciled at finish, with daemon tests"
  3: "heavy — a daemon-guarded one-click delete; a wrong rule or a race deletes a real meeting"
  4: "light — one extra condition on the title gate, one test, one file"
  5: "standard — new notification and Library row; the daemon owns the delete invariant, checked by the headless suite"
  6: "light — one documentation sentence in the agent skill"
  7: "light — read-only measurement and a doc note, no code; needs the owner"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - codex-diff # diff reviewer: Claude implements every step; a fresh Codex review gets only the plan, the diff and the contract
files:
  - plan/2026-12-03-125-real-meetings-only.md
  - src/db/mod.rs
  - src/db/repos/meetings.rs
  - src/daemon/mod.rs
  - src/daemon/session.rs
  - src/daemon/protocol.rs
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
    SQL tests it as `signal IS 0`, never `signal = 0`, so NULL can never
    read as "no signal".
- **Sticky flag.** `Recording` gains `signal: bool`, set at start when
  `owns_call` holds (the existing `for_call`) or a calendar event is
  current, during recording on a `call == "call"` reading and when a
  calendar event becomes current. A resumed meeting can only go from 0 to
  1, never back, and a NULL meeting stays NULL unless a signal arrives.
- **Discard rule** (one function, used by the event, `notes.get` and the
  discard command). A meeting is discardable when all of these hold:
  - `signal IS 0`;
  - fewer than 10 lines **or** under 120 seconds;
  - not an interview: no linked candidate, and mode not `interviewer`;
  - **pending the owner's confirmation:** mode not `interview` either
    (the user being interviewed). Recommended: exclude it, as an
    interview is a real meeting even without a call app. The plan
    implements the exclusion; if the owner declines, it is one line in
    the SQL and one test;
  - not being recorded, and no deletion guard holds (step 3).
- **Event.** `meeting.discardable {meeting}`: the id only, no title and
  no text.
- **Notification** (`shell/Service.qml`, the existing `offer()`):
  "‹title› looks like it wasn't a meeting." with **Discard** and
  **Keep**. Ignoring it or Keep keeps the session.
- **Discard reuses the delete paths**, behind a daemon guard (planning
  decision below): no tracked export → the meeting is deleted; a tracked
  export → the overlay opens at that meeting's notes, where the Library's
  existing confirmation (`deleteSession`) handles the export.
- **Notes view.** `notes.get` gains `discardable: bool`; the Library
  notes header then shows "Not a meeting?" with **Discard**.
- **Title.** No AI title below 3 spoken lines; the session keeps
  "Session · HH:MM" and the provider is not called.
- **Line order.** No code change. `spoken()` already sorts by
  `start_time` (`src/ai/recap.rs:706`); `transcript.get` keeps rowid
  paging. The agent skill documents that rows come in arrival order and
  `t0` orders them in time.
- **Voice assistant.** Read-only `pw-dump` measurement into
  `docs/eval/2026-12-voice-assistant-capture.md`, plus a follow-up issue
  that picks one of three fixes:
  1. route the assistant to its own sink, so the captured monitor never
     carries it;
  2. record per node with `pw-record` and leave the assistant's node out;
  3. drop "them" lines while the assistant reports that it is speaking.

  No capture code changes in this task.

## Planning decisions (from reading the code and the review)

- **`session.discard {id}`, a new daemon command** (codex r1 F1). The
  shell never chains preview and delete for a discard. The daemon checks,
  in one critical section under the same locks as `session_delete`
  (`src/daemon/session.rs:5934`: `inner` plus `exporting.try_lock`):
  - `check_meeting_delete` (`:5959`): not recording, not finishing, no
    Finalize/Regenerate job (`g.artifacts`), no rolling job
    (`g.rolling`), not already deleting, not the meeting a recording is
    reopening;
  - the meeting is not in `g.unsaved_signal` (below);
  - `meetings::discardable` (which includes: no candidate);
  - `exports::tracked` is `None`.

  If all hold, `delete_session_rows`. A tracked export gives the error
  `needs_confirmation: This meeting has an exported file.`; any other
  failed condition gives `not_discardable: …`. It never routes to
  candidate deletion. It is not on the agent allowlist
  (`src/daemon/session.rs:7432`) and MCP never sends it, so agents and
  MCP are refused. Ordinary manual deletion (`session.delete`,
  `session.delete.preview`) is unchanged.
- **One guard function, `discard_allowed(g, id) -> bool`**: the first
  three bullets above. The offer, `notes.get`'s `discardable` and
  `session.discard` all use it, so the offer only appears when a discard
  would succeed at that moment (codex r1 F4).
- **When the event is sent.** Not at the moment of stop: right after stop
  the Finalize job holds `g.artifacts[meeting]`, and deletion is refused
  with "notes are still processing". The event is emitted from
  `NotesJob::drop` (`:648`) for a `Finalize` job, right after
  `g.artifacts.remove`, only if `discard_allowed` holds. If a rolling job
  is still running then, no notification is sent; the Library row covers
  it. This is the end of the stop flow.
- **When the flag is written** (codex r1 F3). At start (a new meeting
  `0` or `1`; a resumed one only `1`), whenever it turns true during
  recording, and again in `finish_recording` (`:4618`, before
  `meetings::finish`) when it is true, so a failed early write is
  retried. If the final write fails, the meeting id goes into
  `g.unsaved_signal: HashSet<String>` (in memory) and `discard_allowed`
  is false for it, so no offer is made and `session.discard` refuses.
- **A calendar event that starts mid-recording** (codex r1 F2). The
  periodic refresh (`src/daemon/mod.rs:86`) calls
  `calendar_refresh(true)`, which returns while recording; the shell's
  refresh only runs on call changes. So:
  - a new `calendar_signal_tick()` runs in the same 5-minute loop. While
    recording, with `calendar_enabled` and the flag still false, it
    fetches with the existing `calendar::fetch(&self.gog_program, now)`
    and `pick`, and if an event is current calls `mark_signal`. It never
    replaces `g.calendar` (the title and attendees stay as at start). A
    fetch failure does nothing;
  - `finish_recording` also sets the flag when the held `g.calendar`
    event overlaps the recording span (`start < now && end > since_ms`);
  - `calendar_refresh` itself, when it does run during recording (the
    `calendar.refresh` command at `:7626` passes `false`), calls
    `mark_signal` for a current event.
- **Start uses `for_call`** (spec: `owns_call`), not the call string.
  A call already on but not owned is caught by the next `on_call_reading`
  and by `adopt_call`.
- **Title of the notification** (codex r1 F5). The daemon state has no
  session title, and `session.list` returns only the newest 40 meetings.
  Service uses the title from `session.list` when the meeting is in it,
  and otherwise "This session looks like it wasn't a meeting." No
  meeting content is added to any event.
- **Open at a meeting by id** (codex r1 F5). `Overlay.open(payloadJson)`
  (`shell/Overlay.qml:120`) ignores its payload today. It learns
  `{"meeting": id}` and a new `showMeeting(id)`: the Library opens at
  its meetings tab and selects the meeting by id, whether or not it is in
  the loaded list (`Library.select({id, kind: "meeting"})`; the header
  title falls back to "this meeting"). #127 plans the same
  `Overlay.showMeeting(id)`; it reuses this one after the rebase.
- **Line count.** The title gate uses `MeetingRecord.line_count` from the
  `meetings::get` call that `write_meeting_artifacts` already makes.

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
     `UPDATE meetings SET signal=?2 WHERE id=?1`, for a new meeting.
   - `meetings::raise_signal(c, id) -> Result<()>`:
     `UPDATE meetings SET signal=1 WHERE id=?1`.
   - `meetings::discardable(c, id) -> bool`, one `EXISTS` query:
     `signal IS 0 AND ended_at IS NOT NULL AND (line count < 10 OR duration_seconds < 120) AND mode NOT IN ('interviewer','interview') AND NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id = m.id)`.
     Constants `DISCARD_LINES = 10`, `DISCARD_SECONDS = 120`.
   - Tests (invented text): each condition alone flips the result;
     NULL is not discardable; `interviewer`, `interview` and a linked
     candidate are excluded; an unfinished meeting is not discardable; an
     old database gains the column (`tests/old_data.rs` still passes).
   - Verify: `devenv shell -- cargo test --lib db::` and
     `devenv shell -- cargo test --test old_data`.
   - Heavy: record a red run (the NULL test with `signal = 0` inside
     `coalesce(…, 0)`, or with `coalesce(signal, 0) = 0`).
   Traps: mode strings are `team_meeting`, `interviewer`, `general`,
   `interview`.

2. **Track the signal while recording.**
   Files: `src/daemon/session.rs`: `Recording` (`:339`), `Inner`
   (`unsaved_signal`), the start block (`Recording` built at `:4133`;
   meeting created or reopened at `:4250`–`:4310`), `on_call_reading`
   (`:1964`), `calendar_refresh` (`:1691`), `finish_recording`
   (`:4618`), a new `calendar_signal_tick`; `src/daemon/mod.rs` (the
   5-minute loop at `:84`).
   Deps: 1.
   - `Recording.signal: bool`, initialised at `:4133` to
     `for_call || (g.settings.calendar_enabled && g.calendar.as_ref().is_some_and(|e| e.current(since_ms)))`.
   - After the meeting id is known: `set_signal` for a new meeting,
     `raise_signal` for a reopened one when the flag is true.
   - `mark_signal(&self, g: &mut Inner)`: if recording and the flag is
     false, set it and `raise_signal(g.meeting_id)` (a `warn!` without the
     id on error). Called in `on_call_reading` after `g.call = reading`
     when `g.call.call == "call"`; in `calendar_refresh` when the new
     event is current; and by `calendar_signal_tick`.
   - `calendar_signal_tick(self: &Arc<Self>)`: as in the planning
     decision; the loop in `src/daemon/mod.rs` calls it after
     `calendar_refresh(true)`.
   - `finish_recording`: before `meetings::finish`, set the flag if the
     held event overlapped `[since_ms, now]`; if the flag is true,
     `raise_signal`; on error insert the id into `g.unsaved_signal`
     (removed when the meeting is deleted).
   - Tests:
     - start with an owned call → 1; with a current calendar event → 1;
       with neither → 0;
     - a call reading during recording → 1;
     - `calendar_signal_tick` with a fake `gog_program` whose event
       becomes current mid-recording → 1 (the real entry point, not
       `calendar_refresh(false)`); a fetch failure leaves 0 and does not
       change `g.calendar`;
     - a held event starting after `since_ms` and before stop → 1 at
       finish;
     - resume of a 0 meeting with no signal stays 0; resume with a call
       → 1; a stored 1 resumed without a signal stays 1; an old NULL
       meeting resumed without a signal stays NULL;
     - a failed `raise_signal` during recording (a test hook makes the
       write fail) followed by stop: the final write stores 1; if the
       final write fails too, the id is in `unsaved_signal`.
   - Verify: `devenv shell -- cargo test --lib session::`.
   Traps: use `{"new": true}` on a second `record.start` in tests (notes
   still processing otherwise).

3. **Offer: the guard, the event, `notes.get` and `session.discard`.**
   Files: `src/daemon/session.rs`: `NotesJob::drop` (`:648`),
   `notes_get` (`:7084`, reply at `:7142`), `check_meeting_delete`
   (`:5959`), `session_delete` (`:5934`, as the model), the dispatch near
   `"session.delete"` (`:7757`); `src/daemon/protocol.rs` (reuse
   `IdArg`).
   Deps: 1, 2.
   - `discard_allowed(g, id)` as in the planning decisions.
   - In `drop`, for `NotesJobKind::Finalize` only, after
     `g.artifacts.remove`: if `discard_allowed`, emit
     `meeting.discardable {"meeting": id}`.
   - `notes.get` adds `"discardable": discard_allowed(..)`.
   - `session.discard {id}`: one critical section under `inner` and
     `exporting.try_lock`, as in the planning decisions; errors
     `needs_confirmation: …` and `not_discardable: …`.
   - Tests:
     - the event after a short, signal-less meeting's Finalize; none for
       a meeting with a signal, a long one, an interviewer or interview
       one, an old NULL one, after Regenerate, or while a rolling job for
       it is still registered;
     - `notes.get` false while a Regenerate or rolling job runs, while a
       recording is reopening it, and true otherwise;
     - `session.discard` deletes a discardable meeting; refuses with
       `needs_confirmation` when a tracked export appeared after the
       offer (the meeting and the export row are kept); refuses with
       `not_discardable` when the meeting gained a signal or a candidate
       after the offer, and while a job runs; refuses an id in
       `unsaved_signal`; is refused for `origin: agent`;
     - `session.delete` keeps its behaviour.
   - Verify: `devenv shell -- cargo test --lib session::`.
   - Heavy: red run with the export check removed from
     `session.discard` → the "export appeared after the offer" test
     fails (the meeting is deleted).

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
   Deps: none (the event, field, command and error names are fixed in
   this plan).
   - Client: `signal meetingDiscardable(var meeting)` and
     `case "meeting.discardable"`.
   - Service:
     - on the signal, `session.list`; the title from the matching row,
       or the fallback text; then
       `offer(text, "discard", "Discard", 0, meeting)`; for `discard` the
       second button is `no=Keep` instead of `no=Not now`;
     - `act("discard")`: `session.discard {id}`. An error starting
       `needs_confirmation:` summons the overlay with `{"meeting": id}`;
       `not_discardable:` does nothing more (the meeting is kept); any
       other error shows as a plain notification.
   - Overlay: `open(payloadJson)` parses `meeting` and calls
     `showMeeting(id)`.
   - Library: `notesDiscardable` from the `notes.get` reply; the notes
     header shows "Not a meeting?" and **Discard** when true. Discard
     sends `session.discard`; on `needs_confirmation` it runs the existing
     `deleteSession` (with the selected row, or `{id, kind: "meeting",
     title: "this meeting"}`).
   - Fake daemon: a mode that emits `meeting.discardable`; answers
     `session.list` with and without the meeting; `notes.get` with
     `discardable`; and `session.discard` with ok, `needs_confirmation`
     or `not_discardable`.
   - Harness checks:
     - the notify log has `-A discard=Discard` and `-A no=Keep`, with the
       title, and with the fallback text when the meeting is not in
       `session.list`;
     - Discard sends only `session.discard` (never `session.delete`);
     - `needs_confirmation` opens the overlay with that meeting selected,
       also when it is absent from `session.list`;
     - `not_discardable` sends nothing more; Keep sends nothing;
     - the Library shows Discard only when `discardable` is true, and
       its `needs_confirmation` path opens the existing confirmation.
   - Verify: `nix develop .#shell -c bash shell/tests/lint.sh` and
     `nix develop .#shell -c bash shell/tests/smoke.sh`.
   Traps: headless only (smoke.sh runs `headless.sh`); never start
   quickshell directly; no `/tmp/nm.*` wildcards; invented titles only.

6. **Agent skill note.**
   Files: `skills/meetingai/SKILL.md` (the `transcript.get` lines at
   `:28`–`:34`).
   Deps: none.
   - One sentence: rows come in arrival order; the cursor is the last
     row's `line`; sort by `t0` for time order.
   - Verify: `grep -n 'arrival order' skills/meetingai/SKILL.md` shows
     the sentence, naming `line` as the cursor and `t0` for time order.

7. **Voice assistant measurement (manager, needs the owner).**
   Files: `docs/eval/2026-12-voice-assistant-capture.md`.
   Deps: none.
   - The effective capture sink first: `SystemAudio::start`
     (`src/audio/capture/system_audio.rs:165`) uses the configured
     `output_device` when set, otherwise the default sink
     (`pactl get-default-sink`) with a fallback to the best monitor
     (`:186`). Record the setting's value, the default sink, and the
     monitor `parec` actually opened (from `pw-dump` or the daemon log).
   - The owner makes the assistant speak; the manager runs `pw-dump`
     meanwhile and records, for the assistant's stream only: node name,
     `application.name`, media class, the sink it plays to, whether that
     is the captured sink, and how many streams the assistant opens.
     Read-only; no audio is recorded.
   - The note says which of the three follow-up options (in the approved
     decisions) the measurement supports. Open the follow-up issue and
     link it in the note.
   - Verify: the note exists, names no meeting content, and links the
     issue.
   Traps: no real names or quotes; no artificial load on p620.

## Post-merge

1. The owner rebuilds Home Manager.
2. Live check: record a 30-second session with no call and no calendar
   event; after its notes finish, the notification offers Discard; Keep
   leaves it; the Library shows "Not a meeting?" on it; Discard removes
   it.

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

- Step 3: the event test covers a signal, interviewer and interview mode, Regenerate and a held rolling job through the daemon. The long-meeting and old-NULL cases are covered by the rule test in step 1 (`discardable_rule`), since a 120-second recording is impractical in a unit test and NULL meetings never reach Finalize without being resumed (covered in step 2).
- Step 5: the summon payload id is a string (`{"meeting":"99"}`), matching the daemon's string ids.
- Step 5: the Library's Discard does not wait for non-empty notes; a short discardable session usually has none.
- Step 5: a successful Library discard clears the selection and reloads the list instead of calling `deleteSession`; `needs_confirmation` still goes through `deleteSession`.
- Diff review r1 F2: the in-memory `unsaved_signal` set is gone. The final signal is stored in the same `UPDATE` as the end of the meeting (`meetings::finish_with_signal`), so if that write fails the meeting stays unfinished on disk (`ended_at` NULL) and the rule never offers it, even after a restart. The test makes the write fail with a SQLite trigger instead of a test hook.
- Diff review r1 F3: `calendar_signal_tick` remembers the meeting that was recording when the lookup began and applies the result to that meeting only: `mark_signal` while it still records, or a raise-only `raise_signal` by id once it has stopped. While the lookup is in flight the meeting id is in `signal_ticks`, which makes `discard_allowed` false, so the Finalize offer is skipped (the Library row still covers it once the lookup settles).
- Diff review r1 F4: a calendar event counts only while it is actually on (`on_at`: `start <= now < end`) at start, in `calendar_refresh` and in the tick, never `Event::current`'s ten-minute lookahead. An upcoming event the tick sees is kept in `Recording.upcoming` and counts at finish if it overlapped the recording.
- Diff review r1 F1: `session.discard` takes `exports: "keep"` (rows go, export files stay) or `exports: "delete"` with the preview token (through `delete_with_export`, which rechecks the discard rule before any file is removed and again before the rows go). The Library's export dialog sends these instead of `session.delete`.
- Diff review r1 F5: a late discard reply only refreshes or reports when that meeting is still selected.
- Diff review r2 (replaces the r1 F2–F4 patches): one invariant, **`signal = 0` is written only by a settled finish**; everything else leaves the row NULL (unknown, never discardable) or 1.
  - Start and resume: the stored value is kept in memory as the pre-value (`Recording.pre`; a new meeting counts as 0), and `meetings::reopen` makes the row NULL again unless it is 1, in the same statement. A new meeting's row is NULL from creation.
  - 1 is written the moment a call or an overlapping calendar event is seen.
  - Finish, in the same `UPDATE` as `ended_at` (`finish_with_signal`): 1 if anything was seen (including a held event that overlapped) or the pre-value was 1; 0 only if the pre-value was 0 and no calendar lookup for the meeting is pending; otherwise NULL. A failed finish leaves NULL and no `ended_at`, and a NULL pre-value stays NULL on every later resume.
  - Calendar lookups (the 5-minute tick and the shell's `calendar.refresh`) are tagged with the meeting recording when they began (`Inner.lookups`). One that settles applies only to that meeting: 1 when any returned linked event (`calendar::spans`, not the display pick) overlaps that recording's interval through its finish or now. The last one to settle writes the 0 the finish deferred (`meetings::settle_signal_zero`, only while the row is NULL and the meeting ended) and sends `meeting.discardable` if a discard would succeed. A failed write or a daemon exit leaves NULL.
  - Removed: `signal_ticks` and `Recording.upcoming`; `discard_rule` is the stored rule alone.
  - `calendar_refresh` no longer writes `calendar.json` under `cfg(test)`, so tests never touch the user's runtime directory.
- Diff review r3: the daemon keeps every linked event's span from the latest successful calendar fetch (`Inner.calendar_spans`: idle refresh, `calendar.refresh` or tick), not only the displayed pick. At start an event on at that moment counts, and at finish one that overlapped the recording counts, so an event that starts after a lookup returned, or one hidden behind the next event in the display pick, is not missed. The spans are cleared when the calendar is disabled.
- Diff review r3: at start, any present `call == "call"` reading counts for the signal, even without a usable `since`; ownership (`for_call`), which drives the automatic stop, keeps its stricter check.
- Steps 2 and 3 (and the review fixes) also edit `src/daemon/calendar.rs` (`calendar::spans`), which the approved `files:` list does not name.

## Evidence

- 1: `devenv shell -- cargo test --lib discardable_rule` → ok (signal IS 0; NULL, each bound, unfinished, interviewer, interview and a linked candidate)
- 1: `devenv shell -- cargo test --test old_data` → ok, 5 passed (the column comes from the additive loop)
- 1: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 625 lib tests passed; clippy `-D warnings` and `cargo fmt --check` clean
- 1 red: `devenv shell -- cargo test --lib discardable_rule` with `coalesce(m.signal,0)=0` → FAILED, `assertion failed: !discardable(c, &id).unwrap()` (a NULL meeting read as no signal)
- 2: `devenv shell -- cargo test --lib signal` → ok, 4 passed (start with a call, a calendar event or neither; a call reading while recording; the tick through a fake `gog`; resume rises only, NULL stays NULL; a failed write retried at finish or put in `unsaved_signal`)
- 2: `devenv shell -- cargo test --lib a_held_event_that_overlapped_counts_at_finish` → ok
- 2: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 630 lib tests passed; clippy `-D warnings` and `cargo fmt --check` clean
- 3: `devenv shell -- cargo test --lib discard` → ok, 7 passed (the event after Finalize only; none with a signal, for interviewer or interview mode, after Regenerate, or with a rolling job held; `notes.get` `discardable` false during Regenerate, rolling and a reopening recording; `session.discard` deletes, `needs_confirmation` keeps an exported meeting and its export row, `not_discardable` after a signal, a candidate, a running job or an unsaved signal; refused for `agent` and `mcp`; `session.delete` unchanged)
- 3: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 633 lib tests passed; clippy `-D warnings` and `cargo fmt --check` clean
- 3 red: `devenv shell -- cargo test --lib session_discard_rechecks` with the export check removed from `session_discard` → FAILED, `called Result::unwrap_err() on an Ok value: Object {}` (the exported meeting was deleted)
- 4: `devenv shell -- cargo test --lib a_near_empty_session_gets_no_ai_title` → ok (2 lines: no title request, "Session · 17:11" kept; 3 lines: one request)
- 4: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 634 lib tests passed, no failures in any binary; clippy `-D warnings` and `cargo fmt --check` clean
- 6: `grep -n 'arrival order' skills/meetingai/SKILL.md` → line 31: rows in arrival order, the last row's `line` as the cursor, sort by `t0` for time order
- 5: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0
- 5: `nix develop .#shell -c bash shell/tests/smoke.sh` → "discard: offer, Keep, daemon refusal, confirmation path and notes header passed", "smoke ok"
- 5: shell/tests/harness-discard.qml
- 6: `nix build --no-link` → exit 0
- review r1 fixes: `devenv shell -- cargo test --lib -- discard signal overlap upcoming` → ok, 16 passed; `devenv shell -- cargo test --lib a_slow_calendar_tick_settles_on_its_own_meeting` → ok
- review r1 fixes: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 637 lib tests passed, no failures in any binary; clippy `-D warnings` and `cargo fmt --check` clean
- review r1 fixes: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0; `nix develop .#shell -c bash shell/tests/smoke.sh` → `discard: offer, Keep, daemon refusal, confirmation path and notes header passed`, `smoke ok` (the harness now confirms the export dialog and checks `session.discard … exports=keep`)
- review r1 F1 red: `devenv shell -- cargo test --lib a_confirmed_discard_keeps` with the discard checks in `delete_with_export` disabled → FAILED, `unwrap_err() on an Ok value: … "deleted": Bool(true)` (a meeting with a newly linked candidate and its export were deleted)
- review r1 F2 red: `devenv shell -- cargo test --lib a_failed_signal_write_never` with the old separate signal write and finish → FAILED, `assertion failed: row.ended_at.is_none()` (the meeting ended with `signal=0` on disk)
- review r2 fixes: `devenv shell -- cargo test --lib -- signal discard lookup event_` → ok, 23 passed (failed finish → restart → resume → stop stays NULL and refused; a pending tick or `calendar.refresh` settles on its own meeting across a stop and a new start; a failed write after a pending lookup leaves NULL; an event starting during the lookup counts; an event ending soon counts while the next one is shown; a deferred 0 is written and offered once the lookup finds nothing)
- review r2 fixes: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 641 lib tests passed, no failures in any binary; clippy `-D warnings` and `cargo fmt --check` clean; `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0; `nix develop .#shell -c bash shell/tests/smoke.sh` → `discard: … passed`, `smoke ok`
- review r2 F1 red: `devenv shell -- cargo test --lib a_failed_signal_write_never` with the pre-value always 0 → FAILED, `left: Some(0)` (a resume after a failed finish wrote 0)
- review r2 F2 red: `devenv shell -- cargo test --lib a_failed_write_after_a_pending_lookup` with pending lookups ignored at finish → FAILED, `left: Some(0)`
- review r2 F3 red: `devenv shell -- cargo test --lib an_event_that_starts_during_the_lookup` with overlap only while still recording and on at the lookup's start → FAILED, `left: Some(0)`
- review r2 F4 red: `devenv shell -- cargo test --lib a_shell_calendar_refresh_is_tagged` with `calendar.refresh` untagged → FAILED, `Elapsed(())` (no lookup pending for the meeting)
- review r2 F5 red: `devenv shell -- cargo test --lib an_event_ending_soon_counts` with the display pick instead of every span → FAILED, `left: None`
- 7: docs/eval/2026-12-voice-assistant-capture.md
- 7: `pw-dump` sampled 60 s while the assistant spoke → one `Stream/Output/Audio` node (`Nixi`, `WebKitWebProcess`) linked to the default sink, which is the captured sink (`output_device` unset)
- 7: follow-up issue #141 opened
- review r3 fixes: `devenv shell -- cargo test --lib -- signal discard lookup event_ call_reading_without` → ok, 26 passed (an event starting after the lookup returned counts at finish; an idle refresh whose display pick is the next event still counts the one on now; a call reading without `since` counts while `for_call` stays false)
- review r3 fixes: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → ok, 644 lib tests passed, no failures in any binary; clippy `-D warnings` and `cargo fmt --check` clean; `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0; `nix develop .#shell -c bash shell/tests/smoke.sh` → exit 0, `smoke ok`
- review r3 F1 red: `devenv shell -- cargo test --lib an_event_that_starts_after_the_lookup` without keeping the tick's spans → FAILED, `left: Some(0)`
- review r3 F2 red: `devenv shell -- cargo test --lib an_idle_refresh_keeps` without keeping the refresh's spans → FAILED, `left: None` (no signal at start)
- review r3 F3 red: `devenv shell -- cargo test --lib a_call_reading_without_a_start` without the call reading at start → FAILED, `left: None`
- review fixes: `nix build --no-link` after cfb5c6e → exit 0

## Review triage

- codex r1: 6 findings
- codex r1 F1 [blocker] A stale Discard chains notes.get, preview and delete, so an export or candidate that appears in between is deleted without confirmation => fixed (plan: `session.discard` rechecks the rule, exports and guards in one critical section; step 3 race tests and red run)
- codex r1 F2 A calendar event starting mid-recording is never observed (the periodic refresh skips recordings); start must use owns_call => fixed (plan: `calendar_signal_tick` in the 5-minute loop, an overlap check at finish, `for_call` at start; tests through the real entry point)
- codex r1 F3 A failed signal write leaves a real meeting at 0 => fixed (plan: the flag is written again at finish; a failed final write puts the id in `unsaved_signal`, which blocks the offer and the discard)
- codex r1 F4 The offer and notes.get ignore rolling, regenerate and reopening guards => fixed (plan: `discard_allowed` reuses `check_meeting_delete` for the event, `notes.get` and `session.discard`; tests for overlapping jobs and a reopening recording)
- codex r1 F5 Title lookup and selection fail for meetings outside session.list's newest 40 => fixed (plan: title fallback text, selection by id with `showMeeting(id)`; harness case with the meeting absent from the list)
- codex r1 F6 The measurement may name the wrong capture sink; the follow-up options must be in the plan => fixed (plan: step 7 records the configured, default and opened sink and the stream count; the three options are listed in the approved decisions)
- codex-diff r1: 5 findings
- codex-diff r1 F1 [blocker] Confirming the export dialog after needs_confirmation sent plain session.delete, which could delete a newly linked candidate's data or a meeting that gained a signal => fixed (0e4939e)
- codex-diff r1 F2 [blocker] A failed final signal write left signal=0 with ended_at set, protected only in memory until a restart => fixed (0e4939e)
- codex-diff r1 F3 The calendar tick marked whichever recording existed when its fetch returned => fixed (0e4939e)
- codex-diff r1 F4 Event::current's ten-minute lookahead counted an upcoming event as a signal => fixed (0e4939e)
- codex-diff r1 F5 A late discard refusal re-fetched notes for a meeting no longer selected, stalling the selected one => fixed (0e4939e)
- codex-diff r2: 5 findings
- codex-diff r2 F1 [blocker] After a failed finish the row kept signal=0, so a later resume and stop with no signal made a real meeting discardable => fixed (7cab0f5)
- codex-diff r2 F2 [blocker] A finish wrote 0 while a calendar lookup was pending; a failed later raise, or a daemon exit, left the meeting discardable on disk => fixed (7cab0f5)
- codex-diff r2 F3 An event starting while the lookup ran, after which the meeting stopped, was missed => fixed (7cab0f5)
- codex-diff r2 F4 The shell-triggered calendar.refresh applied its result to whichever recording existed when it returned => fixed (7cab0f5)
- codex-diff r2 F5 The display pick hid an event in progress when the next one was shown => fixed (7cab0f5)
- codex-diff r3: 5 findings
- codex-diff r3 F1 [blocker] A tick dropped an event that started after its lookup returned, so a finish could write 0 => fixed (cfb5c6e)
- codex-diff r3 F2 An idle refresh kept only the display pick, losing the event on now when the next one was shown => fixed (cfb5c6e)
- codex-diff r3 F3 A present call reading without callSince was not counted at start => fixed (cfb5c6e)
- codex-diff r3 F4 Resuming the same meeting changes the interval of an outstanding lookup => rejected: both outcomes err toward not discardable (1 or NULL), which the settle-then-zero invariant accepts
- codex-diff r3 F5 The plan's files list omits src/daemon/calendar.rs => fixed (cfb5c6e)
