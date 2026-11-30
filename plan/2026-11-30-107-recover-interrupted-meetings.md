---
status: approved
issue: 107
spec: spec/2026-11-30-107-recover-interrupted-meetings.md
coders:
  1: codex # Startup consistency and upgrade behavior
  2: agy # Library and protocol presentation
  3: codex # Crash and privacy regression coverage
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent review of startup ownership, restart idempotence and interview privacy
---

# Recover interrupted meetings from the saved transcript

Reconcile interrupted captures and interrupted recap attempts after acquiring the instance lock. Preserve the last good recap, show status, and let the user request generation from saved lines without re-sending anything on startup. Land after #109 and #110.

## Steps

1. `src/main.rs:13`, `src/daemon/mod.rs:38`, `src/daemon/session.rs:1339`, `src/db/repos/meetings.rs:17,172,223`, `src/db/schema/schema.sql:73`, `src/db/mod.rs:64`, `src/cli.rs:64`

   Add idempotent transactional startup reconciliation outside shared Database::open. Separate open capture from pending recap status and preserve the old successful recap and its index. Use max committed line end for recovered duration when available without inventing a stop timestamp. Keep additive metadata compatible with existing completed rows. Hold exclusive database-scoped daemon ownership through the daemon lifetime. The existing runtime-directory lock and SQLite's short open lock alone do not protect a database shared across runtime directories. **Ownership.** Startup consistency and upgrade behavior.

2. `src/daemon/session.rs:5256,6262,7103`, `shell/Library.qml:135,159,654`

   Expose interrupted states without hiding existing text. Show explicit generation from saved lines, and an empty state/delete for empty interrupted captures. Reuse provider and local-only restrictions. Keep new capture independent of recovery. **Ownership.** Library and protocol presentation.

3. `tests/daemon_flow.rs:75,119,132`, `shell/tests/smoke-real.sh:14`

   Use a fixture subprocess with the existing capture-disabled injection hook and a loopback provider. Signal readiness after line commit or recap request and send SIGKILL inside the guest. Restart through normal daemon startup. Assert no provider call before explicit retry, idempotence, empty-history handling, new capture, local-only visibility and normal graceful stop as a control. Make the fixture process take the production ownership locks. Run the normal binary for restart. Verify a second runtime using the same data directory cannot reconcile the active daemon's rows, and recover a pending recap left by bounded quit. **Ownership.** Crash and privacy regression coverage.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked --test daemon_flow` and the guest shell suite. Capture traces must show committed lines recovered after abrupt termination and no provider traffic before a user retry.

## Rollback

Back up the database and keep additive recovery fields. Verify old binaries can open it and avoid retrying a restored pending or failed recap until #110 is present. Preserve transcript and index rows when reverting.

## Deviations

- The interrupted recap regression kills the live daemon after its loopback provider receives the request and observes the durable pending state before the kill. The shell check uses the Library notes harness.
- Guest test binaries were compiled against the pinned environment and executed in disposable MicroVMs. The guest Nix store was mounted read-only.
- The existing database upgrade adds the recovery flag to both fresh and legacy databases after the series and mode columns, so both schemas have the same shape.
