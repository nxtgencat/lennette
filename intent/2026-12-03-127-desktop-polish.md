---
status: draft
issue: 127
author: olafkfreund
---

# Intent: desktop polish

## Problem

MeetingAI works inside its overlay, but it does not yet behave like a
desktop app on Omarchy:

- **Nothing can be copied.** Answers (`shell/NowCard.qml`,
  `shell/Transcript.qml`), notes (Library) and transcript lines render as
  display text: not selectable, and no copy button. There is no clipboard
  code in `shell/`. Pasting an answer into chat or an email means
  retyping it.
- **Nobody is told when notes are ready.** The daemon emits
  `notes.updated` with a status when a meeting's notes are saved
  (`src/daemon/session.rs`). The shell already sends `notify-send` offers
  with actions (`offer()` in `shell/Service.qml`), but nothing announces
  finished notes. The #124 series suggestion and #122's tidied items are
  only seen if the user opens the Library.
- **The screen can lock mid-meeting.** Nothing inhibits idle while
  recording. A long listen-only call can blank or lock the screen.
- **No compositor hints.**
  - The overlay's layer (namespace `nixarchy-meetingai`) gets no Hyprland
    layer rules: no blur, no animation choice.
  - There is no option to keep the overlay out of a screen share, which
    matters when the user shares their screen in the very meeting being
    transcribed.
- **Only the full overlay.** It defaults to about 900×760 with a 520×420
  minimum. There is no compact view that shows just the current answer
  beside a call window.
- **Meetings are not searchable from the launcher.** `meetings.search`
  exists (`query`, `limit`; returns id, title and started_at), but only
  the Library uses it. `omarchy-menu` is installed; Walker is not.
- **Exports are thin for Obsidian.** The frontmatter (`src/core/export.rs`)
  has title, date, times, duration, mode and ids, but no attendees (stored
  since #123), no series name (#124), and no tags. So exported notes don't
  link up in a vault.

## Proposed outcome

- **Copy:** one click copies an answer, the notes or a line.
- **Notes ready:** a desktop notification says when a meeting's notes are
  done, with **Open** (the notes in the Library) and **Copy summary**.
- **No idle while recording:** the screen does not idle or lock while
  recording.
- **Layer rules:** the overlay ships sensible Hyprland layer rules, plus
  an opt-in to hide it from screen sharing, where the compositor supports
  that.
- **Compact mode:** shows only the live answer.
- **Launcher search:** meetings can be found from the Omarchy menu and
  opened in the Library.
- **Richer exports:** attendees, series and tags in the frontmatter, as
  Obsidian links.

## Affected users and systems

- Shell: `NowCard.qml`, `Transcript.qml`, `Library.qml`, `Service.qml`,
  `Overlay.qml`.
- Daemon: export frontmatter, and any extra data the notification needs.
- Nix: `nix/hm-module.nix` for the layer-rule fragment, the opt-in
  options, and the menu entry.
- External tools:
  - `wl-copy` (wl-clipboard);
  - `notify-send`;
  - Hyprland: layer rules, and whether a no-screenshare rule exists for
    layers. **Unverified:** this has to be checked against the installed
    Hyprland version.
  - `omarchy-menu`.

## Constraints

- **Privacy.** Copying and notifications put meeting text on the
  clipboard or the screen only when the user acts or opts in.
  - A notification shows the meeting title and nothing else, unless the
    user chooses Copy.
  - Local-only interviews never get a "Copy summary" action, and never
    appear in launcher search. `meetings.search` already hides them.
- **Opt-in for compositor changes.** The screen-share rule and any layer
  rule that changes how the overlay looks are Home Manager options.
  Defaults keep today's behaviour, apart from idle inhibit while
  recording.
- **Headless tests.** Shell changes are tested with the fake daemon and
  `headless.sh`. Nothing touches the real desktop in CI.
- **Public repo.** Fixtures use invented names.

## Open questions

1. **Scope.** This issue bundles seven features. Do all of them here, or
   split them?

   My recommendation:
   - keep copy, the notes-ready notification, idle inhibit, the
     layer-rule fragment (including the screen-share opt-in) and the
     export frontmatter in #127;
   - move compact mode and launcher search to their own issues, because
     each is a larger design.
2. **Notes-ready timing.** Notify on every finished recap, including a
   Regenerate, or only the first one after a meeting ends? I recommend
   only after a meeting ends.
3. **Idle inhibit.** Always while recording, or behind an option? I
   recommend always: losing the screen mid-call is never wanted.
4. **Tags.** Where do tags come from?
   - the meeting mode (`team-meeting`, `interview`);
   - the series name;
   - or a user setting in the exporter.

   I recommend mode plus series, with no new setting.
5. **Screen-share hiding.** If the installed Hyprland has no
   no-screenshare rule for layer surfaces, drop that item, or document a
   workaround?
