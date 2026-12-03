---
status: approved
issue: 125
intent: intent/2026-12-03-125-real-meetings-only.md
---

# Spec: keep only real meetings

## Design

Three changes and one measurement. A session that does not look like a
meeting is offered for discard, never deleted silently. A near-empty
session gets no AI title. The voice assistant question is answered by
measuring first.

### 1. Remember whether a meeting had a call or calendar event

- A new additive column `meetings.signal INTEGER`:
  - `1` means a call app or a calendar event was present at some point
    during the recording;
  - `0` means neither was;
  - NULL means unknown, which is every meeting recorded before this
    change. Unknown is treated as "present", so old meetings are never
    offered for discard.
- The `Recording` struct (`src/daemon/session.rs:4088`) gains a sticky
  `signal: bool`. It is set:
  - at start, when `owns_call` holds or the current calendar event is on
    (`:4086`, `:4211`);
  - during recording, in `on_call_reading` (`:1919`) when the reading is
    `call == "call"`, and in `calendar_refresh` when an event is current.
- `finish_recording` (`:4542`) writes the flag with the duration. A
  resumed meeting ORs the new flag into the stored one, so it can only
  become 1.

### 2. Offer to discard

- **The rule.** A meeting is discardable when all of these hold:
  - `signal = 0`;
  - fewer than 10 spoken lines **or** under 120 seconds;
  - it is not an interview (no linked candidate, mode not interviewer);
  - it is not being recorded.

  The same function serves the stop event and the notes view.
- **At stop,** `finish_recording` emits `meeting.discardable {meeting}`
  when the rule holds. The event carries no title or text.
- **Shell notification.** In `shell/Service.qml`, through the existing
  `offer()` pattern (`:125`): "‹title› looks like it wasn't a meeting."
  with **Discard** and **Keep**. The title is the session name, already
  shown in the bar. Ignoring the notification or choosing Keep keeps the
  session.
- **Discard reuses the existing delete paths.**
  1. The shell sends `session.delete.preview`.
  2. With no tracked exports, it sends `session.delete {id}`.
  3. With exports, it opens the overlay at that meeting's notes, where
     the Library's existing delete confirmation handles the exports
     (`deleteSession`, `shell/Library.qml:194`).

  Interviews never reach this path, because the rule excludes them.
- **The notes view.** `notes.get` gains `discardable: bool`, computed by
  the same rule. When it is true, the Library notes header shows "Not a
  meeting?" with **Discard**, which runs the Library's existing
  `deleteSession`. This covers a notification that was missed.

### 3. No AI title for near-empty sessions

The title gate in `write_meeting_artifacts` (`:4950`) also requires at
least 3 spoken lines, counted with one `COUNT(*)` query. Below that, the
session keeps its "Session · HH:MM" name, and the provider is not called.

### 4. Line order: already done for the AI

Research showed that the notes and items prompts already see each slice
in time order: `spoken()` sorts by `start_time` (`src/ai/recap.rs:706`).
The out-of-order lines seen in the analysis came from `transcript.get`.
That command pages by rowid, and its callers use the last row's `line`
as the next cursor, so re-sorting it would break paging. No code change:
the `transcript.get` reference in the agent skill documents that rows
come in arrival order, and that `t0` orders them in time. The intent's
"sort lines by t0" outcome is therefore met.

### 5. Voice assistant: measure, then decide

- System audio is `parec` on the default sink's monitor
  (`src/audio/capture/system_audio.rs:64`). A sink monitor carries every
  stream on that sink, so `parec` cannot leave one app out.
- This task runs a **read-only measurement** on p620: `pw-dump` while the
  assistant speaks, recording its node name, application name and the
  sink it plays to. The counts and names of the assistant's app go into
  `docs/eval/2026-12-voice-assistant-capture.md`. The app is the user's
  own software, not meeting content.
- The fix is chosen in a follow-up issue, from the measurement. Options:
  - route the assistant to its own sink;
  - record per-node with `pw-record` and leave the assistant's node out;
  - drop "them" lines while the assistant reports that it is speaking.

  No capture code changes in this task.

## Alternatives rejected

- **Delete short sessions automatically.** The owner chose an offer;
  never delete without an action.
- **Treat unknown (old) meetings as having no signal.** That would offer
  the whole history for discard at once.
- **Re-sort `transcript.get`.** It would break the rowid paging contract
  that agents and the shell rely on.
- **Change capture now.** There is no reliable way to exclude one app
  from a monitor without knowing how the assistant plays audio, so
  measure first.
- **A language heuristic for private audio.** That belongs to #87 and
  #78.

## Risks

- **A real but short meeting with no call app and no calendar event**
  (for example an in-person chat) is offered for discard. It is only an
  offer, and Keep is the default.
- **Call detection.** A call app that meeting-mode doesn't recognise
  gives `signal = 0`. The same offer applies, and the user keeps the
  meeting.
- **Discard with exports** needs the Library confirmation, one extra step
  for the rare session that was exported.
- **Privacy.** The event carries only the meeting id. The notification
  shows the session title. The `pw-dump` check reads local audio graph
  metadata only, and records no audio.

## Verification

- **Unit and daemon tests,** with invented text:
  - the signal flag: set at start, set during recording by a call
    reading or a calendar refresh, ORed on resume;
  - the discard rule: each condition, interviews excluded, and NULL as
    present;
  - `meeting.discardable` is emitted only when the rule holds;
  - `notes.get` returns `discardable`;
  - no title request below 3 spoken lines, and a request at 3 or more.
- **Shell:** a fake-daemon scenario sends `meeting.discardable`. The test
  checks the notification command, and that Discard sends
  `session.delete.preview` and then `session.delete`; Keep sends nothing.
  The Library shows Discard when `discardable` is true.
- **Checks:**
  - `cargo test`;
  - `cargo clippy --all-targets -- -D warnings`;
  - `cargo fmt --check`;
  - `nix build`;
  - shell lint and smoke.
- **Measurement:** the `pw-dump` note in `docs/eval/`, with a follow-up
  issue opened.
