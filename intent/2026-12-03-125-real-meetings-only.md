---
status: draft
issue: 125
author: olafkfreund
---

# Intent: keep only real meetings

## Problem

History fills with sessions that are not meetings, and real meetings
carry noise:

- **Empty and near-empty sessions stay forever.** A session started by
  accident or by call detection ("Session · 17:11", 3 lines) is kept like
  any meeting.
  - At the end (`finish_recording`, `src/daemon/session.rs:4542`) nothing
    asks whether it was a meeting.
  - The daemon knows at start whether a call app or a calendar event was
    present (`g.call`, `g.calendar`, `named`), but it does not keep that
    per meeting, and nothing reads it at stop.
- **Near-empty sessions still cost an AI call.** The title request
  (`write_meeting_artifacts`, `:4950`) runs for any non-empty transcript,
  so a 3-line session sends its text to the provider for a title.
  `meetings::untitled` already has a 2-line floor but no caller.
- **Private audio is recorded as a meeting.** Family conversation in
  another language, or anything else near the mic or on the speakers, is
  transcribed and kept when no meeting was happening.
- **The voice assistant is transcribed as "them".**
  - System audio is the default sink's monitor (`parec`,
    `src/audio/capture/system_audio.rs`), so anything played on the
    speakers becomes "them".
  - The user's voice assistant is a separate app; this daemon has no
    text-to-speech of its own.
  - Its spoken replies therefore appear as another participant, and feed
    the notes and items.
- **Lines reach the AI out of time order.**
  - Display and search already order by start time (`meetings::lines`).
    The notes chunks read rows in arrival order (`lines_after`, by
    rowid).
  - Mic and system lines finalise at different moments, so a slice can
    put a reply before its question; one meeting had 21 of 99 lines out
    of order.
  - The rowid order must stay for the chunk cursors (`last_line`), so the
    fix has to be in memory, not in storage.

## Proposed outcome

- **Offer to discard.** When a session ends with no call app and no
  calendar event, and it is short (few lines or minutes), the user is
  offered a one-click discard. Without an answer it is kept, so nothing
  is lost silently.
- **No AI title for near-empty sessions.** Below a minimum, a session
  keeps its "Session · HH:MM" name with no provider call.
- **Notes and items see lines in time order,** while the chunk cursors
  keep working.
- **The voice assistant stays out of "them".** Its playback is kept out
  of the transcript, or marked so that it never feeds notes and items.

## Affected users and systems

- Daemon: the meeting end path, titling, the notes chunker, a per-meeting
  record of call and calendar presence, and capture or line filtering for
  the assistant's audio.
- Shell: the discard offer (a `notify-send` action through the existing
  `offer()` in `shell/Service.qml`, or the Library).
- Possibly the voice assistant app or its PipeWire stream name: how its
  playback can be told apart from call audio.

## Constraints

- **Never delete without the user's action.**
  - A discard is offered, never automatic.
  - It goes through the existing delete paths (`session.delete`), so
    exports and interview rules are honoured. Interviews are deleted only
    through the candidate flow.
- **Interviews are never offered for discard** by this heuristic. An
  interview is set up deliberately.
- **The assistant filter must not drop real call audio.** If the
  assistant's playback cannot be told apart reliably, mark it instead of
  dropping it, and measure first.
- **Line order:** storage order and chunk cursors are untouched.
- **Public repo:** fixtures and tests use invented text.

## Open questions

1. **What counts as short?** I suggest fewer than 10 spoken lines or
   under 2 minutes, with no call app and no calendar event during the
   session.
2. **Where to offer discard.**
   - a desktop notification at stop ("Not a meeting? Discard / Keep");
   - a mark in the Library;
   - or both?

   I recommend the notification, plus a "Discard" button on that
   meeting's notes. Ignoring the notification keeps the session.
3. **Private audio.** Fold it into the same discard offer (no call, no
   calendar, short)? Or also add a "private" heuristic, such as a
   language different from the meeting language? I recommend only the
   discard offer for now. Language detection belongs to #87 and #78.
4. **The voice assistant.** Which approach should be investigated first?
   - exclude its PipeWire stream from the monitor we record, by app name;
   - or drop "them" lines that arrive while the assistant is speaking
     (its own state file or event);
   - or a user-configured list of app names to ignore?

   I recommend measuring first. It's possible that the assistant's audio
   reaches the default sink under a stable app name, in which case
   excluding it is the clean fix. This needs a short read-only check on
   p620 (`pw-dump`) while the assistant speaks.
5. **Title floor.** Is 3 spoken lines the minimum for an AI title? It
   matches `meetings::untitled`'s existing 2-line floor plus one.
