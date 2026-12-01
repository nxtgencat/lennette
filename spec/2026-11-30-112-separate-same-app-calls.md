---
status: approved
issue: 112
intent: intent/2026-11-30-112-separate-same-app-calls.md
---

# Separate consecutive meetings in the same calling app

## Design

Extend the detector contract read by [daemon/callstate.rs](../src/daemon/callstate.rs) with an optional bounded opaque meeting identity. Confirm with nixarchy-meeting-mode which signal can prove identity. If no trustworthy identity exists for a call, omit it. Retain the previous trusted ID across a temporary absent or ambiguous reading. If both IDs are known and distinct, use the existing #109 handoff to separate the calls, including within the same app. If known IDs match, preserve the active meeting through a short reconnect or replacement window. With missing identity keep the current window-class behavior. Apply this only to call-owned recording and preserve Keep and manual interview consent.

The [locked detector](https://github.com/olafkfreund/nixarchy-meeting-mode/blob/05c4f32f8f2965a1021ab90f987a2ada33ee57a8/Service.qml#L224-L237) writes legacy fields that MeetingAI's current parser treats as absent. [Upstream schema 2](https://github.com/olafkfreund/nixarchy-meeting-mode/blob/126670bc3bce0aba7910beca6c0a595d40cf834d/Service.qml#L388-L407) supplies window state but no stable meeting identity. Validate a newer detector pin as an integration prerequisite on a separate change. Any stable identity producer requires its own linked nixarchy-meeting-mode change. The consumer must handle absence safely and accept schema 2 with or without the new field. Keep tokens in runtime state only and out of logs, persisted meeting history and agent responses.

## Alternatives rejected

Window address changes during some live calls. Window class cannot distinguish calls in the same app. Matching titles or nearby calendar events alone can merge unrelated calls or split a continuing one.

## Risks

Producer restarts, weak signals, ambiguous browser tabs and stale notifications can spuriously split or merge calls. Existing auto-screenshot target validation remains based on the actual window.

## Verification

In a disposable microVM, exercise the exact locked legacy payload, schema 2 without identity, and new fixtures for same ID with a new window, same ID returning during grace, two IDs in the same app, a temporarily missing identity, and a class change on the old format. Verify exactly one new record for a confirmed new call and none on transient changes. Cover auto-record, manual offer, Keep, interview consent and screenshots with synthetic call state.
