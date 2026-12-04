---
status: approved
issue: 127
intent: intent/2026-12-03-127-desktop-polish.md
---

# Spec: desktop polish

Scope, as decided: copy, the notes-ready notification, idle inhibit,
layer rules and export frontmatter. Compact mode is #138 and launcher
search is #139.

## Design

### 1. Copy

- **Mechanism:** Quickshell 0.3.2's writable `Quickshell.clipboardText`
  (checked in the installed qmltypes: `setClipboardText`). No `wl-copy`
  dependency.
- **Where:**
  - **Answer** (`shell/NowCard.qml:99`): a small **Copy** button under
    the answer, shown once it has text. It copies the answer's Markdown
    source.
  - **Transcript line** (`shell/Transcript.qml:246`): **Copy** joins the
    existing line actions (Correct, Bookmark, Ask) and copies the line's
    text.
  - **Notes** (`shell/Library.qml`, notes header): **Copy notes** copies
    the notes Markdown as shown.
- **Feedback:** after a copy, the button reads "Copied" for 1.5 s.
- **Privacy:** nothing is copied without a click.

### 2. "Notes ready" notification

- **Daemon:** `notes.updated` (`src/daemon/session.rs:661`) gains
  `final: true` when the job was the end-of-meeting `Finalize` notes job,
  and no `final` for Regenerate or chunk updates. The payload stays ids
  and status only.
- **Shell:** `shell/Service.qml` reacts to `notes.updated` with `final`
  and status `ready`.
  - It shows "Notes ready: ‹meeting title›" through the existing `offer()`
    pattern, with **Open** and **Copy summary**.
  - **Open** brings up the overlay at that meeting's notes. A new
    `Overlay.showMeeting(id)` selects the meeting in the Library.
  - **Copy summary** fetches `notes.get` and copies the recap.
- **Local-only interviews** get the notification **without** Copy
  summary. Failed notes get no notification; the Library already shows
  the failure.
- **Title:** the shell knows it from `session.list`, or from a new
  `title` field on the event if the shell lacks it.

### 3. Idle inhibit while recording

- A Quickshell `IdleInhibitor` (`Quickshell.Wayland`, present in 0.3.2,
  with `enabled` and `window`) is bound to the bar widget's window, with
  `enabled: client.recording`. The bar is always mapped, so the inhibitor
  holds for the whole recording.
- If the bar is hidden, the plan falls back to the overlay window or a
  1×1 transparent layer surface.
- It is always on while recording, per the owner's decision; there is no
  option.

### 4. Layer rules

- The generated `~/.config/hypr/meetingai-binds.lua`
  (`nix/hm-module.nix:427`) already loads in the user's Hyprland session.
  It gains `hl.layer_rule` calls for namespace `nixarchy-meetingai`, in
  the same Lua API Omarchy uses (`default/hypr/apps/omarchy-shell.lua`).
- **New HM options, off by default** so today's look is unchanged:
  - `layerRules.noAnimation` (`no_anim = true, animation = "none"`, like
    Omarchy's own panels);
  - `layerRules.blur`.
- **Screen-share hiding is dropped.** The running Hyprland (0.57) binary
  holds no screen-share rule name, so the owner's decision applies.

### 5. Export frontmatter

`src/core/export.rs` (`Export` struct at line 46, and frontmatter
rendering) gains three fields:
- `attendees:` the meeting's stored attendees (#123) as Obsidian links
  (`"[[Kiran Rao]]"`). Omitted for interviews, which keep their existing
  `candidate` field and stay private.
- `series:` `"[[‹series name›]]"` when the meeting is in a series (#124
  data, via `items::meeting_series` and `series_get`).
- `tags:` `meetingai`, the mode (`team-meeting`, `general` and so on),
  and a series slug when there is a series.

Values go through the existing `q` quoting. `export_meeting` fills them
(`session.rs:4818`), and the export tests are updated.

## Alternatives rejected

- **`wl-copy` through `execDetached`.** It needs a new runtime dependency
  and a process per copy, when Quickshell has a clipboard API.
- **Notifying on every notes update.** The owner chose only after a
  meeting ends.
- **`systemd-inhibit` from the daemon.** Idle on Wayland is the
  compositor's inhibit protocol, which Quickshell implements; a systemd
  inhibitor would not stop hypridle's screen blanking reliably.
- **Layer rules on by default.** The owner chose to keep today's look by
  default.
- **Free-form tags from a setting.** The owner chose mode plus series.

## Risks

- **The clipboard is owned by the shell process.** A copy is lost if
  quickshell restarts before pasting; that is acceptable.
- **The notification appears after every meeting.** One per meeting;
  Not now dismisses it.
- **Idle inhibit requires the bar to be visible.** There is a fallback.
- **Exports change shape.** New frontmatter keys could matter to anyone
  parsing exports. They are additive, so existing keys are unchanged.
- **Privacy:** notifications carry the title only. Attendees are already
  stored locally, and exports are local files the user chose to write.

## Verification

- **Daemon tests:**
  - `notes.updated` carries `final` only for Finalize;
  - export frontmatter with and without attendees and series, interviews
    without attendees, and the tags.
- **Shell (fake daemon):**
  - copy buttons set the clipboard (checked through
    `Quickshell.clipboardText` in the harness) and show "Copied";
  - a final `notes.updated` with `ready` builds the notification command
    with Open and Copy summary;
  - a local-only interview gets no Copy;
  - Open selects the meeting;
  - `IdleInhibitor.enabled` follows recording.
- **Nix:** the HM module evaluates with the layer-rule options on and
  off, and the generated Lua holds the rules only when on.
- **Checks:**
  - `cargo test`;
  - clippy;
  - fmt;
  - `nix build`;
  - shell lint and smoke.
