---
status: approved
issue: 109
spec: spec/2026-11-30-109-unblock-recording.md
coders:
  1: codex # Independent lifecycles, privacy and cancellation
  2: agy # Shell state and acknowledgement wiring
  3: codex # Concurrency and regression coverage
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent lifecycle, consent and cross-meeting isolation review of combined Rust and QML diff
---

# Start the next recording while the previous recap is processing

A new meeting may capture as soon as its predecessor has committed its transcript and released the audio slot. Background recap, title, items and export are owned by the closed meeting, with a capture-only finishing state and a meeting-scoped Library status. #110 may be prepared alongside this task, then rebase its shared finalizer edits on #109. #107 and #112 integrate afterward.

## Steps

1. `src/daemon/session.rs:339,1476,1852,3151,3774,4123,4320,4558,4684,5067,5298,6185,7103`, `src/ai/recap.rs:236,415,549,653`

   Separate audio drain and durable end write from artifact work. Register a meeting-ID job before making capture ready. Surface end-write errors and permit a fresh ID. Keep same-ID resume and delete blocked until the job finishes, serialize writes and exports, and keep quit bounded. Settle only the old recording's relabels and scope its events to its ID. Resolve language, candidate and manual title ownership from the finished meeting. Recheck privacy before provider calls, use the stricter known policy, and fail closed when unknown. Check meeting ownership before changing live continuation state. Recheck privacy at each provider boundary, including rolling chunks, consolidation and retries. A stricter policy must block later cloud requests. **Ownership.** Independent lifecycles, privacy and cancellation.

2. `shell/Service.qml:31,67,114,137`, `shell/Header.qml:35,66`, `shell/BarWidget.qml:33,60`, `shell/CandidateTab.qml:25`, `shell/Library.qml:159`

   Show capture drain separately from notes processing. Retry a still-current start deferred during ordinary drain exactly once, and drop deferred offers on call end. Preserve Keep and consent. If the ordinary overlay action would resume a busy meeting, make the fresh-meeting action available. **Ownership.** Shell state and acknowledgement wiring.

3. `tests/daemon_flow.rs:19,119,763`, `src/daemon/session.rs:12892`, `shell/tests/call-state.sh:149`

   Use a response gate so the test observes B recording while A is still blocked, without waiting two minutes. Verify fresh and same-ID requests, error recovery, relabel/event isolation, local-only A and ordinary B, and named titles. Add shell cases for ordinary manual drain and stale automatic start. Hold an A continuation and ensure B can still show its first valid earlier-item callout. Tighten A's privacy while its first request is held and prove no later A request goes to a cloud provider. **Ownership.** Concurrency and regression coverage.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

`nix develop -c cargo test --locked --test daemon_flow`, `nix develop -c cargo test --locked handoff`, and `nix develop .#shell -c bash shell/tests/call-state.sh`. The fixture must observe B commit a distinct line before A is released. Run the existing real-daemon smoke in the guest shell check for the changed protocol.

## Rollback

Revert the paired daemon and shell changes together from a cleanly stopped guest. Preserve the history database and committed transcripts. Prior binaries again wait for artifacts before capture.

## Verification environment

The stock shell guest's Nix store was read-only. The manager built the test
executables with `cargo test --no-run` and ran them in the disposable MicroVM.
The daemon-flow tests, targeted handoff tests, headless call-state suite and
real-daemon shell smoke passed in the guest.
