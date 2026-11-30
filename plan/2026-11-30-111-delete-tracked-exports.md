---
status: approved
issue: 111
spec: spec/2026-11-30-111-delete-tracked-exports.md
coders:
  1: codex # File ownership and data-loss safety
  2: codex # Safe asynchronous deletion and protocol compatibility
  3: agy # Mechanical UI and shell fixture edits
  4: codex # Destructive-operation regression coverage
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent review of filesystem boundaries, stale confirmation and UI failure reporting
---

# Show and optionally clean up meeting exports during deletion

Database-only is the default. An explicit cleanup choice is bound to the displayed export and removes only verified unmodified files for that meeting. Reconcile the same-ID guards with #109 before integration. Stop on file I/O errors with the database and tracking still present and report any files that remain.

## Steps

1. `src/db/repos/exports.rs:7,26`, `src/core/export.rs:300,325,424,516`, `src/db/schema/schema.sql:124`, `src/db/mod.rs:64`

   Use last tracked path, notes hash and trustworthy screenshot ownership. Record equivalent ownership for future documents. Check regular files and hashes without following symlinks or switching to a moved or replaced path. Treat verified absence as complete, report unknown/edited files, and never recursively remove a directory. Bind future notes ownership to its exact emitted filename. Verify screenshot ownership against the same meeting's stored images or persisted ownership, and retain ambiguous legacy matches. Pin the verified directory for no-follow, directory-relative checks and unlinking. **Ownership.** File ownership and data-loss safety.

2. `src/daemon/protocol.rs:68`, `src/daemon/session.rs:3774,4353,4422,5298,6185,7124`

   Keep existing database-only request semantics. Add preview/confirmation with the chosen export version and a same-meeting reservation that survives asynchronous cleanup. Recheck before filesystem work and serialize against export and same-ID start/delete. Do file I/O outside the session lock. On partial failure preserve tracking for retry and show what remains. Reuse #109's guard for pending writer jobs, keep preview data out of agent-visible APIs, and report partial exports without published ownership as retained. **Ownership.** Safe asynchronous deletion and protocol compatibility.

3. `shell/Library.qml:519`, `shell/CandidateTab.qml:49`, `shell/tests/smoke.sh:793`

   Show explicit choices with the tracked path, keep edited or legacy data visible in the outcome, and wait for the daemon reply before dismissing or refreshing. Warn about manually moved, earlier and synced copies. **Ownership.** Mechanical UI and shell fixture edits.

4. `src/core/export.rs:744,850,965,1068`, `src/daemon/session.rs:11406,14302,14459,14610`, `tests/daemon_flow.rs:462`

   Verify normal meeting and synthetic candidate deletion, legacy ownership, edits, unrelated files, changed or replaced root between preview and cleanup, stale preview, symlinks, recording/export races and deterministic failure followed by retry. **Ownership.** Destructive-operation regression coverage.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked export`, `nix develop -c cargo test --locked --test daemon_flow`, and the guest shell suite. The test must prove that errors preserve the candidate/meeting and that both UI entry points show cleanup results.

## Rollback

Revert code without undoing additive ownership metadata. Removed plaintext files can be recovered only from a separate backup. Preserve legacy tracked folders and never broaden deletion during rollback.

## Deviations

- The migration adds the export metadata through the existing database column-upgrade loop for both existing and fresh profiles.
- The draft branch passed targeted Rust tests in a disposable guest. A focused shell MicroVM check covers both UI entry points. The deletion reservation checks both rolling and final notes jobs from #109. The follow-up restores the unedited notes filename and resolves configured export roots with symlinked ancestors while tracking the resolved path. Independent review of the release behavior remains open.
- Cleanup moves an entry into a private directory and verifies it there. If the public name is already occupied when a staged entry needs restoring, both files are kept and the error reports the staged location.
- A failed re-export retains the previous published ownership for the same directory. A new file written before ownership is published remains unverified and may be retained on retry.
- An interrupted write or cleanup can leave a private staging directory. In the guest, unfiltered rsync copied the staged file and an exclusion for `.meetingai-cleanup-*` skipped it. The daemon treats a copied inode as unverified.
- A subsequent export, confirmed cleanup, or screenshot deletion restores a staged file only when its identity and digest match published ownership and its original name is free. The daemon performs no staging sweep at startup. An edited file, a conflicting name, or a sync copy is retained.
- The integrated branch uses main’s dedicated export lock during cleanup and preserves the meeting-scoped notes guard. A real daemon interrupted immediately after staging recovered its transcript after restart. Both re-export and fresh cleanup confirmation passed in the guest.
- Step 1 keeps ordinary exports available on mounts that lack no-overwrite moves. New files use exclusive creation there, so an interrupted first write may leave an unverified partial file. An unchanged notes file is refreshed with the existing plain-rename behavior after checking its identity and hash. That check cannot make concurrent external writes atomic on these mounts. A mount that lacks no-overwrite moves keeps its existing export directory name and retains old attachments. Steps 2 and 4 block optional file cleanup on those mounts at preview and confirmation. Database-only deletion stays available. A disposable rclone FUSE guest verified normal export, refresh, preservation of edited notes and database-only deletion. The ext4 crash recovery and confirmed file cleanup scenario still passed.
