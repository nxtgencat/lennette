---
status: approved
issue: 112
spec: spec/2026-11-30-112-separate-same-app-calls.md
coders:
  1: codex # Integration prerequisites and producer evidence
  2: codex # Identity precedence, privacy and compatibility
  3: agy # Shell handoff behavior and fixture updates
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent review of old/new detector compatibility and stale offer behavior
---

# Separate consecutive meetings in the same calling app

Add optional opaque meeting identity without changing screenshot window targeting. Integrate after #109. The locked legacy detector payload is currently treated as absent. Upstream schema 2 supplies window state but no reliable meeting ID. Validate a newer detector pin via a separate tracked change, and coordinate a separate producer change only after confirming a trustworthy signal.

## Steps

1. `flake.lock` and linked `nixarchy-meeting-mode/Service.qml`

   Track a separate schema-2 pin validation and a linked detector change for a trustworthy identity if one exists. Check the exact locked legacy and current upstream payloads. Defer real same-app splitting for sources without a supported stable signal, and use synthetic IDs for consumer tests. **Ownership.** Integration prerequisites and producer evidence.

2. `src/daemon/callstate.rs:3,43,111`, `src/daemon/session.rs:339,1619,1774,1811,12892`

   Parse a bounded optional opaque token only from the live trusted detector and keep the previous known token across ambiguous reads. Use #109 for distinct known IDs, retain same trusted ID through a short reconnect, and fall back to current class behavior with missing identity. Respect call-owned recording and Keep. Keep the token out of logs, storage and agent responses. **Ownership.** Identity precedence, privacy and compatibility.

3. `shell/Service.qml:31,81,114,152`, `shell/BarWidget.qml:33`, `shell/tests/call-state.sh:149`

   Use the daemon handoff generation to invalidate stale offers and deduplicate distinct same-app starts even if callSince has not changed. Keep interview consent manual and test stale notification actions. Screenshots still validate window identity independently. **Ownership.** Shell handoff behavior and fixture updates.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked callstate`, `nix develop -c cargo test --locked handoff`, and `nix develop .#shell -c bash shell/tests/call-state.sh`. Guest cases cover exact legacy payload, schema 2 fallback, same ID with a replaced window or reconnect, changed ID in same app, absent identity, Keep, screenshot state and interview consent. Treat the consumer branch as readiness until the pin and a real producer are verified. Before claiming real same-app support, check a guest producer restart during one call and an actual same-app rollover. Keep the remembered ID when trustworthy, or treat identity as unknown after restart.

## Rollback

Revert the consumer without removing the old window-class fallback. A newer detector without the optional field remains usable. Treat detector pin rollback separately because the original pin lacks a recognized call payload.
