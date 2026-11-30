---
status: approved
issue: 109
intent: intent/2026-11-30-109-unblock-recording.md
---

# Start the next recording while the previous recap is processing

## Design

Split transcript completion from post-meeting processing in [daemon/session.rs](../src/daemon/session.rs). Keep the capture slot busy while stopping audio, draining final speech events, settling relabels for that recording, and committing its end time. Register the background job before releasing the capture slot and publishing handoff readiness. If a still-current call arrives during an ordinary manual-stop drain, retry its deferred automatic start exactly once when capture becomes ready. Report a save failure and leave the transcript recoverable. Its failure must not prevent a fresh meeting from starting.

Run title, recap, item finalization and export as tracked background work keyed by meeting ID. Keep the existing serialization of artifact writers initially. Resolve the original meeting's language, candidate and naming state independently of the current session and keep the stricter privacy policy if it changes. An unknown privacy state must stop provider transmission. Scope old events to their meeting. Global recording controls reflect capture only. The Library can show that a finished meeting is still processing. Temporarily refuse same-meeting resume and deletion while its job can still write. Keep shutdown bounded and leave incomplete work recoverable as specified in #107.

## Alternatives rejected

Extending the handoff timeout would still lose the start of a call. Detaching the current finalizer unchanged would let it read or publish to the next session. Running multiple artifact writers immediately would add write conflicts without helping capture.

## Risks

Quickshell's Header, BarWidget and Service consume the daemon's finishing and handoff state. Preserve stop countdown, Keep, interview consent, capture device switching, and the rule that a live session's items never come from another meeting. #110 can be designed independently. Integrate both recording and recap branches before #107.

## Verification

In a disposable microVM, run synthetic call A with a loopback provider whose response stays blocked. After A's transcript closes, trigger B through the normal handoff and verify B starts and persists lines before releasing A. Also send B during an ordinary manual-stop drain without a cross-class handoff and verify it starts once if it is still current. Check one meeting ID per transcript, a named and a local-only A, no late A events shown in B, same-meeting resume refusal, and a failed end write that still permits B. Cover daemon and shell entry points.
