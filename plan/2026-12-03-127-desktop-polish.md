---
status: approved
issue: 127
spec: spec/2026-12-03-127-desktop-polish.md
coders:
  2: claude    # independent and heavy: Rust-only export frontmatter (export.rs plus export_meeting), disjoint from the QML and Nix steps; a worker runs it while the manager does steps 3–6
tiers:
  1: "heavy — the event flags and the notes.summary command decide whether a local-only interview's notes reach the clipboard; red run required"
  2: "heavy — decides whether attendee names of an interview reach an export file; red run required"
  3: "standard — one copy helper and three button sites in QML, checked by a headless harness"
  4: "heavy — the notification path that copies meeting notes to the clipboard, with privacy rechecked at click time; red run required"
  5: "standard — an IdleInhibitor on its own mapped 1×1 surface while recording, checked by the harness"
  6: "standard — two independent opt-in HM options and their Lua lines, a new flake check covering four combinations, and the regenerated README options"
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
  - src/daemon/protocol.rs
  - shell/Service.qml
  - shell/Overlay.qml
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
  - **Copy summary** is offered only when the event says `local === false`
    (a missing flag means no Copy). The click sends a new
    `notes.summary {meeting}` command. The daemon rechecks the meeting's
    privacy at that moment and refuses a local-only meeting. Agents and
    MCP cannot call it.
  - A local-only interview gets the notification without Copy summary.
  - The title comes from `session.list` when the meeting is among its 40
    newest, otherwise the text "Notes ready" alone. The event gets no
    title.
- **Idle inhibit:** a Quickshell `IdleInhibitor`, `enabled` while
  recording. Always on, no option. It is bound to a mapped surface (see
  gap 3).
- **Layer rules:** `hl.layer_rule` lines for namespace
  `nixarchy-meetingai` in the generated `meetingai-binds.lua`, behind two
  HM options that default to off: `layerRules.noAnimation`
  (`no_anim = true, animation = "none"`, as Omarchy's own panels) and
  `layerRules.blur` (`blur = true`).
- **Export frontmatter:** three additive keys, quoted with the existing
  `q`:
  - `attendees:` the stored attendees as `"[[Name]]"`, omitted for
    interviews, using the predicate the repository already uses for
    privacy (`src/db/repos/meetings.rs:422`): mode `interview` or
    `interviewer`, or a linked candidate. Interviews keep the `candidate`
    field;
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
3. **Which surface the inhibitor uses.** An inhibitor only works on a
   mapped surface. The bar can be hidden or absent, and the overlay is
   mapped only while open. Rather than detecting whether the bar is
   visible, the inhibitor always uses the spec's named fallback: a 1×1
   transparent layer surface owned by `Service.qml`, mapped only while
   recording, with an empty input region. It works the same whether the
   bar is shown, hidden or missing. The smaller alternative, the bar
   window only, fails when the bar is hidden.
4. **Opening a meeting by id.** #125's plan adds the same
   `Overlay.open({"meeting": id})` payload and `Overlay.showMeeting(id)`.
   They select by id, whether or not the meeting is in the loaded list.
   Whichever lands first defines them, and the other reuses them after
   the rebase.

## Steps

1. **`notes.updated` final and local flags, and `notes.summary`.**
   Files: `src/daemon/session.rs`: `NotesJob` (line 621), its `Drop`
   (lines 648–668, the emit at 662–666), the `NotesArtifact` record
   (line 616) that holds `local`, `meeting_privacy` (line 2113), the
   dispatch near `"notes.get"` (line 7967) and the agent and MCP gates
   (lines 7427–7500). `src/daemon/protocol.rs` (`MeetingArg`).
   Deps: none.
   - In `Drop`, take the artifact from `g.artifacts.remove(&self.meeting)`
     before emitting. For `NotesJobKind::Finalize`, emit
     `{"meeting", "status", "final": true, "local": artifact.local.unwrap_or(true)}`.
     Regenerate keeps today's payload, with no `final` and no `local`.
   - `notes.summary {meeting}` returns `{text}`, the same text as
     `notes.get`. It refuses, with `local_only: …`, when `meeting_privacy`
     now says local-only or cannot decide (`None`). It is not added to the
     agent or MCP allowlists, so both refuse it.
   - Tests, with invented text:
     - a finished meeting emits one `notes.updated` with `final: true`
       and `local: false`;
     - Regenerate emits it without `final`;
     - a local-only interview's final event has `local: true`;
     - `notes.summary` returns the text for an ordinary meeting;
     - it refuses after `candidate.local_only {on: true}` is set once the
       meeting has stopped;
     - it refuses for an agent and for MCP.

     Use `d.subscribe()`, as the tests at about line 8219 do.
   - Red run: the `notes.summary` refusal test, with the privacy recheck
     removed, must fail.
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
     - `meetings::attendees(c, &id)`, left empty when
       `matches!(mode, "interview" | "interviewer") || candidate.is_some()`.
       This is the predicate of `meetings::recent_corrections`
       (`meetings.rs:422`).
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
     - End to end, through `export_meeting` with stored attendees, read
       `notes.md` for four cases (use `exported_pair` near line 15897 as
       the model):
       - a team meeting in a series shows `attendees`, `series` and
         `tags`;
       - `interview` mode with no candidate has no attendee name;
       - `interviewer` mode has none;
       - a `general` meeting with a linked candidate has none.
   - Red run: the `interview` mode case, with only the candidate check,
     must fail.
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
     answer, visible as soon as `now.body !== ""`, while streaming too.
     It copies `daemon.stripCites(now.body, …)`, the Markdown without the
     cite markers and without `themedLinks`.
   - **Transcript:** `IconButton { objectName: "copyLine"; text: "Copy" }`
     in `acts`, before Correct. It copies `row.body`. A shortened row
     (`row.shortened`, whose body is a preview plus a notice) instead
     fetches `transcript.get {around: lineId, limit: 1}` and copies that
     line's saved `text`. Copy does not close the row actions, so
     "Copied" stays visible. They close after the 1.5 s feedback.
   - **Library:** `IconButton { objectName: "copyNotes"; text: "Copy notes" }`
     in the notes header, visible when `notesPhase === "ready"`. It copies
     `root.notes`.
   - **Feedback:** each button swaps its text to "Copied" for 1500 ms,
     using a `Timer` in the button's scope. No shared state.
   - New `shell/tests/harness-desktop.qml`, loaded by `smoke.sh`. For each
     button, click it, check `Quickshell.clipboardText` (or a spy on
     `Client.copy` if the headless compositor gives no clipboard), check
     that the "Copied" text is visible, then check that it reverts.
     Further cases:
     - a shortened line copies the full saved text from the fake
       `transcript.get`;
     - a streaming answer with text shows Copy.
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
   Deps: 1 (event and `notes.summary` contract), 3 (`Client.copy`).
   - **Client:** a new `signal notesReady(var meeting, var local)`,
     emitted when `notes.updated` has `final === true` and
     `status === "ready"`. It is emitted besides the existing
     `notesUpdated`. `local` is passed as received, which may be
     undefined.
   - **Service:**
     - `onNotesReady`: `session.list`, find the title by id, then notify
       "Notes ready: ‹title›". A meeting outside the newest 40 gets
       "Notes ready" alone.
     - Actions: `open=Open`, plus `copy=Copy summary` only when
       `local === false`.
     - The notifier gets an `actions` list. Its stdout handler calls
       `root.act` when the printed id is in the list. The single-action
       callers are unchanged.
     - `act("open", …)`: `root.shell.summon("nixarchy.meetingai",
       JSON.stringify({ meeting: id }))`.
     - `act("copy", …)`: `notes.summary {meeting}`, then
       `client.copy(text)` only when ok. On a refusal the clipboard is
       untouched and a plain notification says the notes stay private.
   - **Overlay:** `open(payloadJson)` parses the payload (a bad payload is
     ignored). With `meeting`, it calls
     `showMeeting(id) { showLibrary("restore"); lib.selectById(id); }`,
     shared with #125 (gap 4).
   - **Library:** `selectById(id)` selects by id without needing the
     list. It calls `select(row)` with the row from `root.sessions` when
     present, else `select({id, kind: "meeting", title: ""})`. The header
     title falls back to "this meeting". It works the same when the
     Library is already open on `restore`. `select` already fetches the
     notes by id.
   - **Fake daemon:**
     - `--notes-ready` casts `notes.updated` with `final: true`,
       `status: "ready"`, `local: false`;
     - `--notes-ready-local` casts the same with `local: true`;
     - a non-final cast and a `failed` cast as negatives.

     - `notes.summary`, with a switch that makes it refuse;
     - a meeting absent from `session.list`.
   - **The `notify-send` stub** (`shell/tests/smoke.sh:8–11`) is
     rewritten:
     - it writes each argument on its own NUL-separated record, so
       argument boundaries survive;
     - it prints an action id chosen through an environment file (empty
       means dismissed), so the notifier's routing is exercised.
   - `smoke.sh` checks, with distinct invented title and recap fixtures:
     - the exact argv: `-A open=Open -A copy=Copy summary -A no=Not now`,
       and the body is exactly "Notes ready: ‹title›", with the recap text
       nowhere in it;
     - a `local: true` event and a missing `local` give no Copy;
     - non-final and failed casts send nothing;
     - an out-of-list meeting gives the bare "Notes ready";
     - choosing Open selects the meeting, both when it is outside the 40
       and when the Library is already open;
     - choosing Copy puts the recap on the clipboard;
     - Copy with `notes.summary` refusing (local-only switched on after
       the notification) leaves the earlier clipboard value;
     - dismissing does nothing;
     - the existing `take` offer still routes to `start`.
   - Red run: Copy with the refusing `notes.summary`, with the `r.ok`
     check removed, must fail.
   - Verify: lint and smoke, as in step 3.
   - Traps:
     - Check whether `summon` passes its payload to `Overlay.open`
       (Service already calls `summon(…, "{}")`). If it does not, use
       `toggle` and then `showMeeting` through the overlay hook, and
       record it under Deviations.
     - Interviews never get a Copy action.

5. **Idle inhibit.**
   File: `shell/Service.qml` (imports at lines 1–4).
   Deps: 3 (`harness-desktop.qml`).
   - `import Quickshell.Wayland`. A `PanelWindow` with `objectName:
     "inhibitSurface"`, configured as follows:
     - 1×1, transparent;
     - `visible: client.recording`;
     - `WlrLayershell.layer: WlrLayer.Background`;
     - `WlrLayershell.namespace: "nixarchy-meetingai-inhibit"`, so
       step 6's rules never match it;
     - `exclusionMode: ExclusionMode.Ignore`;
     - `mask: Region {}`, so it takes no input.

     Add `IdleInhibitor { objectName: "idleInhibit"; window: inhibitSurface; enabled: client.recording }`.
   - `harness-desktop.qml` checks, with the bar and the overlay both
     hidden:
     - while recording, the surface is visible (mapped) and the inhibitor
       is enabled on it;
     - after stop, both are off.
   - Verify: lint and smoke.
   - Trap: no BarWidget change. The bar may be absent.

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
   - `flake.nix`: a check `hm-layer-rules` that evaluates four
     combinations and asserts the rules in `hypr/meetingai-binds.lua`:
     - both off: no `layer_rule`;
     - only `noAnimation`: the `no_anim` rule and no `blur`;
     - only `blur`: the `blur` rule and no `no_anim`;
     - both on: both rules.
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
  must keep #125's discard offer (with its `no=Keep` button) working.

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

- Step 1: `src/daemon/protocol.rs` is unchanged. `notes.summary` reuses the existing `MeetingArg`.
- Step 1: the final, regenerate and local-only event tests drive `register_notes` and drop the job directly (`notes_updated_after`), instead of recording a whole meeting. That is the same `Drop` path the Finalize and Regenerate jobs take.
- Step 3: the fake daemon gains a `--desktop` mode (one plain line, one shortened line and an answer that keeps streaming) plus `test.*` commands the harness sends: `test.cast`, `test.refuse_summary`, `test.action` and `test.recording`. The real clipboard works under `headless.sh`, so the harness reads `Quickshell.clipboardText` directly and needs no spy.
- Step 2: the tag slug lives in a `tags()` helper in `src/core/export.rs` (unit-tested there) rather than inline in `export_meeting`; an empty series name is left out.
- Step 4: Omarchy's `shell.summon` (omarchy 4.5.0-rc1 `shell.qml:1188`) queues the payload for the panel's `open()`, so Open uses `summon` with `{"meeting": id}` as planned. The harness's shell stub does the same.
- Step 4: the existing `take` → `start` mapping can't be observed without a live call, so the harness checks single-action routing through the `keep` offer, which reaches `record.keep gen=42`. The `take` → `start` mapping code is unchanged.
- Step 4: the notify-send stub also keeps writing `notify.log` line by line, for the existing `-A take=` check.
- Step 5: `Service` exposes the surface and the inhibitor as read-only aliases (`inhibitSurface`, `idleInhibitor`), so the harness can check them; they are `PanelWindow` and `IdleInhibitor` objects, not visual children.

## Evidence

- 1: `devenv shell -- cargo test --lib notes_` → 18 passed, including `notes_updated_marks_only_the_final_job_and_its_privacy` and `notes_summary_rechecks_privacy_and_refuses_agents`
- 1: `devenv shell -- cargo test --no-fail-fast` → all suites ok (lib 626 passed). Under host load 60+, three timing tests in `ai::catalog::models` and `ai::chat::cli` failed once and passed on rerun; this step does not touch them.
- 1: `devenv shell -- cargo clippy --all-targets -- -D warnings` → clean; `cargo fmt --check` → clean
- 3: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0
- 3: `nix develop .#shell -c bash shell/tests/smoke.sh` → "desktop: copy answer, line, shortened line and notes ok", "smoke ok"
- 3: shell/tests/harness-desktop.qml
- 4: `nix develop .#shell -c bash shell/tests/smoke.sh` → "desktop: … notes-ready dismiss, Copy, refused Copy, local flags, Open and keep routing ok", "smoke ok"
- 4: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0
- 4 red: `nix develop .#shell -c bash shell/tests/smoke.sh` with the `r.ok` check removed from the Copy action → FAIL (desktop): refusedClip: want 'Kept value', got "local_only: this meeting's notes stay on this machine."
- 5: `nix develop .#shell -c bash shell/tests/smoke.sh` → "… idle inhibit while recording ok", "smoke ok" (overlay closed, no bar: the surface is mapped and the inhibitor enabled on it only while recording)
- 5: `nix develop .#shell -c bash shell/tests/lint.sh` → exit 0
- 6: `nix build --no-link .#checks.x86_64-linux.hm-layer-rules` → exit 0 (both off: no rule; each option on alone: only its rule; both on: both)
- 6: `nix build --no-link .#checks.x86_64-linux.docs-match` → exit 0 (README options regenerated from `nix build .#docs`)
- 6: `nix build --no-link .#default` → exit 0
- 1: `devenv shell -- cargo test --no-fail-fast -- --test-threads=4` → all suites ok (lib 630 passed) after `notes.summary` holds one guard for the privacy decision and the read; `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` → clean
- 3: `nix develop .#shell -c bash shell/tests/smoke.sh` → "smoke ok", with `notesReverted` (Copied → Copy notes after 1.5 s) checked; `shell/tests/lint.sh` → exit 0
- 1 red: `devenv shell -- cargo test --lib notes_summary_rechecks` with the privacy recheck disabled (`if false && …`) → FAILED, panicked at the local-only refusal assertion
- 2: `devenv shell -- cargo test --lib -- export` → 45 passed, including `export_frontmatter_lists_attendees_series_and_tags` and `interview_exports_name_no_attendee`
- 2: worker run 334204f1 reported clippy and `cargo fmt --check` clean and a full `cargo test` pass (630 lib) after known-flaky reruns
- 2 red: `devenv shell -- cargo test --lib -- interview_exports_name_no_attendee` with the exclusion reduced to `candidate.is_some()` → FAILED, panicked at src/daemon/session.rs:16071 (interview export listed attendees)

## Review triage

- codex r1: 7 findings
- codex r1 F1 [blocker] Step 2 leaks attendees for an `interview`-mode meeting without a candidate => fixed (plan: the `meetings.rs:422` predicate, end-to-end `export_meeting` tests per case, red run)
- codex r1 F2 [blocker] Copy summary trusts finalize-time privacy and can copy after a switch to local-only => fixed (plan: Copy only when `local === false`; `notes.summary` rechecks privacy at click time, refused for agents and MCP; missing-flag and switch tests keep the clipboard)
- codex r1 F3 The inhibitor can be enabled with no mapped surface when the bar and overlay are hidden => fixed (plan: always a 1×1 transparent surface mapped while recording; step 5 depends on 3; test with both hidden)
- codex r1 F4 Open fails for meetings outside session.list's 40 or when the Library is already open => fixed (plan: `selectById` selects by id without the list, shared `Overlay.showMeeting(id)` with #125; tests for both cases)
- codex r1 F5 Copy feedback hidden, shortened lines copied as preview, answer Copy waits for streaming => fixed (plan: row actions stay open for the feedback; shortened rows fetch the saved line through `transcript.get around`; answer Copy shows once it has text)
- codex r1 F6 The notify-send stub flattens argv and returns no action, so routing and title-only content are untested => fixed (plan: NUL-separated argv, chosen action returned; exact text with distinct title and recap fixtures; Open, Copy, dismissal and take→start)
- codex r1 F7 Tiers understate the privacy steps and step 6 => fixed (plan: steps 1, 2 and 4 heavy with red runs; step 6 standard with four option combinations)
- codex-diff r1: 3 findings
- codex-diff r1 F1 [blocker] The overlay's Copy buttons (notes, answer, lines) can copy a local-only interview => rejected: the approved spec (§1, Privacy) makes overlay copy a deliberate click on text already shown locally; local-only governs what is sent to providers and the unsolicited notification action, which is gated; the owner is asked at PR time
- codex-diff r1 F2 `notes.summary` released the lock between the privacy decision and reading the text => fixed (src/daemon/session.rs)
- codex-diff r1 F3 The harness never checked that "Copied" reverts to "Copy notes" => fixed (shell/tests/harness-desktop.qml)
