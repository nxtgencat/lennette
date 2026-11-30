---
status: approved
issue: 111
author: olafkfreund
---

# Show and optionally clean up meeting exports during deletion

## Problem

Deleting an exported meeting or interview removes database records while plain files remain on disk. The tracked folder reference is removed with the database row.

## Proposed outcome

Deletion tells the user which tracked export exists and offers explicit cleanup. App-owned unmodified files can be removed, edited or unrelated files survive, and the user sees what remains. Retryable cleanup failures retain tracking.

## Affected users and systems

Meeting and candidate deletion, Library and candidate controls, and local Markdown, screenshot and document exports.

## Constraints

Existing records track the last folder and limited ownership evidence. Preserve legacy files whose ownership cannot be established and avoid recursive directory deletion. In a disposable microVM use synthetic interview data, moved folders, modified files, symlinks and cleanup failures.

## Open questions

Recommend defaulting to database-only deletion with a visible export warning and requiring explicit selection of cleanup. Approve that choice?

## Research

Otter distinguishes deletion from permanent removal, and Teams documents separate retention and recovery for stored files. [Otter conversation deletion](https://help.otter.ai/hc/en-us/articles/360047733414-Delete-a-conversation) · [Teams recording expiration](https://learn.microsoft.com/microsoftteams/manage-teams-recording-expiration-policy)
