---
status: approved
issue: 110
spec: spec/2026-11-30-110-preserve-recap.md
coders:
  1: codex # Transactional storage and compatibility
  2: codex # Consistent readers and UI error handling
  3: codex # Failure and freshness regression coverage
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent atomicity, stale-state and legacy-reader review of Rust and QML diff
---

# Keep the last successful recap when regeneration fails

Keep the last successful consolidated recap and its input cutoff across pending and failed attempts. Commit a replacement and its search row atomically. Refresh all readers and present the attempt separately. Prepare storage independently of #109, then rebase shared finalizer changes on the current #109 integration. #107 depends on the attempt contract.

## Steps

1. `src/db/repos/meetings.rs:17,33,45,272`, `src/ai/recap.rs:549,653`, `src/db/schema/schema.sql:130`, `src/db/mod.rs:64`

   Use existing status and error for attempts. Carry the candidate cutoff in the running job before refreshing chunks and persist it only with a successful recap. Commit body, cutoff and full-text search together. On failure retain success and report real storage errors. Preserve independently persisted refreshed chunks. For legacy rows with doubtful coverage, show available text as stale. Normalize legacy pending rows with content and ready rows without a successful cutoff to unknown coverage once. A legacy failed row with an empty body may retain its last recap in the full-text index. Recover a single unambiguous saved body and mark coverage unknown. Keep other index/body mismatches from advertising unavailable notes. Test migration and reopen. **Ownership.** Transactional storage and compatibility.

2. `src/daemon/session.rs:4477,4558,5058,5172,6262,7103`, `shell/Library.qml:159,654`

   Reuse one last-success selection rule for notes, export, Last time and restore. Publish durable attempt updates using the meeting ID. Surface scrubbed errors from no provider, failed chunk refresh and failed final generation. Offer Retry with or without prior content. Preserve explicit export behavior. Keep the existing MCP notes text response compatible. **Ownership.** Consistent readers and UI error handling.

3. `tests/recap_rolling.rs:98,194,229,258`, `src/db/repos/meetings.rs:952`, `shell/tests/fake-daemon.py:970`, `shell/tests/smoke.sh:793`

   Verify success and then an edit before or during a stalled retry. Force refresh and generation errors separately, keep the old search result and export consistent, then replace them on a successful retry. Add a first failure and a legacy row case. **Ownership.** Failure and freshness regression coverage.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked --test recap_rolling`, `nix develop -c cargo test --locked recap`, and the guest shell suite. Confirm staged failure never clears the old body, timestamp, or full-text result and that an edit made during a request still marks its result stale.

## Rollback

Retain the database and use a pre-upgrade encrypted backup if necessary. Older binaries may hide or erase preserved bodies on another retry, so avoid regeneration on the old binary until the existing recap has been verified.

## Verification environment

The stock shell guest mounts the Nix store read-only. The manager built
the test executables with `cargo test --no-run` and executed the recap,
old-data, daemon-flow and handoff tests in that disposable MicroVM. The
shared finalizer was reconciled with #109 before the integration rerun.
