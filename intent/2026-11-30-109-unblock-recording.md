---
status: approved
issue: 109
author: olafkfreund
---

# Start the next recording while the previous recap is processing

## Problem

A slow title, recap, or export for a finished meeting can delay capture for a new one. The shell can lose the automatic handoff after two minutes.

## Proposed outcome

A new meeting starts once the previous transcript is durably saved, even when that recap is still waiting. The user can see the previous meeting's processing status. A failed save is visible.

## Affected users and systems

Daemon capture and post-meeting work, Quickshell controls and call handoff. The current detector is sufficient for this work.

## Constraints

Old work stays attached to its meeting and respects its privacy policy, manual titles and deletion. Define what happens when the user resumes the same meeting while it is still processing. Check back-to-back calls in a disposable microVM with a stalled loopback provider and synthetic input.

## Open questions

Recommend keeping same-meeting resume temporarily unavailable while its prior recap is being written. Should this be allowed immediately?

## Research

Zoom finalizes a summary after the meeting ends. This supports making recap completion a separate stage in the user experience. [Zoom Meeting Summary](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0058013)
