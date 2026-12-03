---
status: draft
issue: 127
spec: spec/2026-12-03-127-desktop-polish.md
coders:
  2: claude    # independent: Rust-only export frontmatter (export.rs plus export_meeting), disjoint from the QML and Nix steps; a worker runs it while the manager does steps 3–6
tiers:
  1: "standard — the event flag that decides whether a local-only interview's summary can be copied; privacy invariant with a daemon test"
  2: "standard — new frontmatter fields and quoting, export.rs plus export_meeting, with render and export tests"
  3: "standard — one copy helper and three button sites in QML, checked by a headless harness"
  4: "standard — two-action notification, overlay payload and Library selection by id, with a fake-daemon scenario"
  5: "light — one IdleInhibitor in BarWidget.qml, checked by the harness"
  6: "light — two opt-in HM options and their Lua lines, a flake check and the regenerated README options"
reviewers:
  - codex      # plan reviewer (manager is Claude): read-only second-opinion on this draft
  - codex-diff # diff reviewer: Claude (manager and worker) implements every step; a fresh Codex review gets only the plan, the diff and the contract
files:
  - plan/2026-12-03-127-desktop-polish.md
  - src/daemon/session.rs
  - src/core/export.rs
  - shell/Client.qml
  - shell/NowCard.qml
  - shell/Transcript.qml
  - shell/Library.qml
  - shell/Service.qml
  - shell/Overlay.qml
  - shell/BarWidget.qml
  - shell/tests/fake-daemon.py
  - shell/tests/smoke.sh
  - shell/tests/harness-desktop.qml   # new: copy, notes-ready and idle-inhibit checks
  - nix/hm-module.nix
  - flake.nix
  - README.md
dependencies: []
---

# Plan: desktop polish

This summary carries every approved spec decision, so the steps can be
followed without opening the intent or spec.

## Approved decisions

- **Scope:** copy, the notes-ready notification, idle inhibit, layer rules
  and export frontmatter. Compact mode is #138, launcher search is #139.
  Screen-share hiding is dropped: Hyprland 0.57 has no such rule.
- **Copy:**
  - through Quickshell 0.3.2's writable `Quickshell.clipboardText`
    (checked in the installed `quickshell-core.qmltypes`: `write:
    "setClipboardText"`). No `wl-copy`.
  - Sites: the answer (Markdown source), each transcript line (its text),
    and the Library notes (the notes Markdown as shown).
  - After a copy the button reads "Copied" for 1.5 s. Nothing is copied
    without a click.
- **Notes ready:**
  - `notes.updated` gains `final: true` only for the `Finalize` job, not
    for Regenerate or rolling updates.
  - The shell notifies "Notes ready: ‹title›" only for a final event with
    status `ready`, with **Open** and **Copy summary**. Failed notes get
    no notification.
  - **Open** brings up the overlay at that meeting's notes through a new
    `Overlay.showMeeting(id)`.
  - **Copy summary** fetches `notes.get` and copies its text.
  - A local-only interview gets the notification without Copy summary.
  - The title comes from `session.list` (the spec's first option); the
    event gets no title.
- **Idle inhibit:** a Quickshell `IdleInhibitor` on the bar widget's
  window, `enabled` while recording. Always on, no option. Fallback if the
  bar has no window: the overlay window.
- **Layer rules:** `hl.layer_rule` lines for namespace
  `nixarchy-meetingai` in the generated `meetingai-binds.lua`, behind two
  HM options that default to off: `layerRules.noAnimation`
  (`no_anim = true, animation = "none"`, as Omarchy's own panels) and
  `layerRules.blur` (`blur = true`).
- **Export frontmatter:** three additive keys, quoted with the existing
  `q`:
  - `attendees:` the stored attendees as `"[[Name]]"`, omitted for
    interviews (a linked candidate or mode `interviewer`), which keep the
    `candidate` field;
  - `series:` `"[[‹series name›]]"` when the meeting is in a series;
  - `tags:` `meetingai`, the mode with `_` as `-`, and a series slug when
    there is a series.
- **Privacy:** notifications carry the title only; the event carries ids,
  status and flags, never text.

## Spec gaps settled here

These need the owner's eye at plan approval:

1. **How the shell knows a meeting is a local-only interview.** The shell
   has no such field: `session.list` and `notes.get` carry none, and
   `local_only` is per candidate. The final event therefore also carries
   `local: bool`, taken from the job's own privacy record
   (`NotesArtifact.local`, the value that already decides the notes
   provider). Unknown counts as local, so Copy summary is left out. It is a
   flag, not content. The spec said "ids and status only".
2. **Two actions in one notification.** `offer()` (`shell/Service.qml:125`)
   takes one action plus "Not now". The notifier gains a list of action
   ids, so Open and Copy summary can both be offered. Existing offers keep
   their single action.

## Steps

1. **`notes.updated` final and local flags.**
   Files: `src/daemon/session.rs`: `NotesJob` (line 621), its `Drop`
   (lines 648–668, the emit at 662–666), and the `NotesArtifact` record
   (line 616) that holds `local`.
   Deps: none.
   - In `Drop`, take the artifact from `g.artifacts.remove(&self.meeting)`
     before emitting. For `NotesJobKind::Finalize`, emit
     `{"meeting", "status", "final": true, "local": artifact.local.unwrap_or(true)}`.
     Regenerate keeps today's payload, with no `final` and no `local`.
   - Tests, with invented text:
     - a finished meeting emits one `notes.updated` with `final: true`
       and `local: false`;
     - Regenerate emits it without `final`;
     - a local-only interview's final event has `local: true`.

     Use `d.subscribe()`, as the tests at about line 8219 do.
   - Verify: `devenv shell -- cargo test --lib session::`.
   - Traps:
     - The `Drop` runs under `inner.lock()`, so don't call anything there
       that locks again.
     - The flaky `cli::tests::database_daemon_lock_is_exclusive_until_released`
       is known and unrelated; rerun it once.

2. **Export frontmatter.**
   Files: `src/core/export.rs`: `Export` (line 46), `render_with_files`
   (line 184; the frontmatter at 185–200), and the test `fixture`
   (line 1778) and `render_fixture` (line 2277).
   `src/daemon/session.rs`: `export_meeting` (line 4791; the `Export`
   literal at 4894).
   Deps: 1 (both edit `session.rs`; start after step 1 is committed).
   - Add `attendees: Vec<String>`, `series: Option<String>` (the name)
     and `tags: Vec<String>` to `Export`.
   - Render them after `mode:` as YAML block lists:
     ```
     attendees:
       - "[[Name]]"
     series: "[[Name]]"
     tags:
       - meetingai
     ```
     Each value goes through `q`, and a key is left out when its value is
     empty.
   - `export_meeting` fills them inside the snapshot transaction:
     - `meetings::attendees(c, &id)`, left empty when `candidate.is_some()`
       or `mode == "interviewer"`;
     - `items::meeting_series(c, &id)` then `items::series_get` for the
       name;
     - tags: `["meetingai", mode.replace('_', "-"), slug(series)]`, where
       the slug is the name lowercased, with each run of other characters
       turned into `-` and trimmed. An empty slug is dropped.
   - Tests, with invented names (for example "Kiran Rao" and
     "Platform Sync"):
     - render with and without attendees and series;
     - a name with a quote or `]` stays valid YAML (through `q`);
     - the tags and the slug;
     - an interview fixture has no `attendees` but keeps `candidate`.
     - An `export_meeting` test checks that the attendees and series
       stored for a team meeting appear in `notes.md`. Use
       `exported_pair` near line 15897 as the model.
   - Verify:
     ```bash
     devenv shell -- cargo test --lib export
     devenv shell -- cargo test --lib session::
     ```
   - Traps:
     - The existing `render_fixture` asserts exact prefixes; keep the
       order `title … mode`, then the new keys, then `candidate`.
     - No real names in fixtures.

3. **Copy.**
   Files: `shell/Client.qml`; `shell/NowCard.qml` (the answer `UiText`
   at about line 99, inside `nowFlick`); `shell/Transcript.qml` (the
   `acts` row at about lines 246–251); `shell/Library.qml` (the
   `notesTitle` column at about line 752).
   Deps: none.
   - `Client.copy(text)` sets `Quickshell.clipboardText = text`, so there
     is one place to read it back in tests.
   - **NowCard:** `IconButton { objectName: "copyAnswer" }` under the
     answer, visible when `now.body !== ""` and not answering. It copies
     `daemon.stripCites(now.body, …)`, the Markdown without the cite
     markers and without `themedLinks`.
   - **Transcript:** `IconButton { objectName: "copyLine"; text: "Copy" }`
     in `acts`, before Correct. It copies `row.body` and closes the row
     actions as the others do.
   - **Library:** `IconButton { objectName: "copyNotes"; text: "Copy notes" }`
     in the notes header, visible when `notesPhase === "ready"`. It copies
     `root.notes`.
   - **Feedback:** each button swaps its text to "Copied" for 1500 ms,
     using a `Timer` in the button's scope. No shared state.
   - New `shell/tests/harness-desktop.qml`, loaded by `smoke.sh`. For each
     button, click it, check `Quickshell.clipboardText` (or a spy on
     `Client.copy` if the headless compositor gives no clipboard) and the
     "Copied" text, then check that it reverts.
   - Verify:
     ```bash
     nix develop .#shell -c bash shell/tests/lint.sh
     nix develop .#shell -c bash shell/tests/smoke.sh
     ```
   - Traps:
     - Use `headless.sh` only; never start quickshell directly; no
       `/tmp/nm.*` wildcards.
     - Use Quickshell 0.3.2 APIs only.

4. **Notes-ready notification and Open.**
   Files: `shell/Client.qml` (the event switch at line 401, and signals at
   about line 52); `shell/Service.qml` (the `notifier` at lines 60–73,
   `act` at 110, `offer` at 125); `shell/Overlay.qml` (`open(payloadJson)`
   at line 120, `showLibrary` at 129); `shell/Library.qml` (`select` at
   line 154, `load` at 406); `shell/tests/fake-daemon.py`;
   `shell/tests/smoke.sh`; `harness-desktop.qml`.
   Deps: 1 (event contract), 3 (`Client.copy`).
   - **Client:** a new `signal notesReady(var meeting, bool local)`,
     emitted when `notes.updated` has `final === true` and
     `status === "ready"`. It is emitted besides the existing
     `notesUpdated`.
   - **Service:**
     - `onNotesReady`: `session.list`, find the title by id (fall back to
       "your meeting"), then notify "Notes ready: ‹title›".
     - Actions: `open=Open`, plus `copy=Copy summary` only when
       `!local`.
     - The notifier gets an `actions` list. Its stdout handler calls
       `root.act` when the printed id is in the list. The single-action
       callers are unchanged.
     - `act("open", …)`: `root.shell.summon("nixarchy.meetingai",
       JSON.stringify({ meeting: id }))`.
     - `act("copy", …)`: `notes.get {meeting}`, then `client.copy(text)`
       when ok.
   - **Overlay:** `open(payloadJson)` parses the payload (a bad payload is
     ignored). With `meeting`, it calls the new
     `showMeeting(id) { showLibrary("restore"); lib.selectById(id); }`.
   - **Library:** `selectById(id)` selects the row in `root.sessions`.
     When the row is missing, it remembers the id, and `load()`'s reply
     selects it once.
   - **Fake daemon:**
     - `--notes-ready` casts `notes.updated` with `final: true`,
       `status: "ready"`, `local: false`;
     - `--notes-ready-local` casts the same with `local: true`;
     - a non-final cast and a `failed` cast as negatives.

     A fake `notify-send` on `PATH` (as the existing offer checks do)
     records the argv.
   - `smoke.sh` checks:
     - the notification command has Open and Copy summary and the title;
     - the local case has no Copy;
     - non-final and failed casts send nothing;
     - Open selects the meeting in the Library;
     - Copy puts the notes text on the clipboard.
   - Verify: lint and smoke, as in step 3.
   - Traps:
     - Check whether `summon` passes its payload to `Overlay.open`
       (Service already calls `summon(…, "{}")`). If it does not, use
       `toggle` and then `showMeeting` through the overlay hook, and
       record it under Deviations.
     - Interviews never get a Copy action.

5. **Idle inhibit.**
   File: `shell/BarWidget.qml` (imports at lines 4–8).
   Deps: none.
   - `import Quickshell.Wayland`;
     `IdleInhibitor { objectName: "idleInhibit"; window: root.QsWindow.window; enabled: client.recording }`.
   - If `QsWindow.window` is null in the bar, which is plugin-hosted, fall
     back to the overlay's `PanelWindow` in `Overlay.qml` (namespace at
     line 281), and record it under Deviations.
   - `harness-desktop.qml` checks that `enabled` follows the fake daemon's
     recording state.
   - Verify: lint and smoke.

6. **Layer rules.**
   Files: `nix/hm-module.nix` (options near `keybindings` at line 334;
   the Lua file at lines 427–433); `flake.nix` (checks at about lines
   148–390); `README.md` (between the `nix-options` markers).
   Deps: none.
   - Two options, `layerRules.noAnimation` and `layerRules.blur`, each a
     `lib.mkEnableOption` that defaults to false.
   - When either is on, add after the binds:
     `hl.layer_rule({ match = { namespace = "^nixarchy-meetingai$" }, no_anim = true, animation = "none" })`
     and/or
     `hl.layer_rule({ match = { namespace = "^nixarchy-meetingai$" }, blur = true })`.
     Use the same form as Omarchy's `default/hypr/apps/omarchy-shell.lua`.
   - `flake.nix`: a check `hm-layer-rules` asserting that `minimal`'s
     `hypr/meetingai-binds.lua` has no `layer_rule`, and that an
     evaluation with both options on has both rules.
   - Regenerate the README options:
     `nix build .#docs`, then paste between the markers. The
     `docs-match` check enforces this.
   - Verify:
     ```bash
     nix build .#checks.x86_64-linux.hm-layer-rules
     nix build .#checks.x86_64-linux.docs-match
     ```

## Parallel work with #125 and #126

- #125 and #126 also edit `shell/Service.qml` (offers and IPC),
  `src/daemon/session.rs` and `nix/hm-module.nix` (new keybindings).
- The merge order is 125 → 126 → 127. Before each step that touches a
  shared file, rebase on `main` if an earlier PR has merged.
- Resolve conflicts by keeping both sides. The notifier change in step 4
  must keep #125's discard offer working.

## Post-merge

1. The owner rebuilds Home Manager. Optionally they set
   `layerRules.noAnimation` and `layerRules.blur`.
2. Live checks:
   - copy an answer and paste it;
   - finish a short meeting and see "Notes ready" with Open working;
   - the screen does not blank during a recording longer than the idle
     timeout;
   - an export shows `attendees`, `series` and `tags`.

## Tests

```bash
devenv shell -- cargo test
devenv shell -- cargo clippy --all-targets -- -D warnings
devenv shell -- cargo fmt --check
nix build --no-link
nix build .#checks.x86_64-linux.hm-layer-rules .#checks.x86_64-linux.docs-match
nix develop .#shell -c bash shell/tests/lint.sh
nix develop .#shell -c bash shell/tests/smoke.sh
```

## Rollback

- Revert the PR.
- The new frontmatter keys disappear from later exports. Earlier exports
  keep them, which is harmless.
- The layer-rule options are removed. A user who set them gets an
  evaluation error until they remove those lines.

## Deviations

None yet.

## Evidence

## Review triage
