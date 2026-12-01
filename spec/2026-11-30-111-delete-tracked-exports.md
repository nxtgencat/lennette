---
status: approved
issue: 111
intent: intent/2026-11-30-111-delete-tracked-exports.md
---

# Show and optionally clean up meeting exports during deletion

## Design

In the Library and Candidate tab, show the last tracked local export and default to database-only deletion. Offer a separate explicit choice to remove verified export files first. For that choice, bind confirmation to the shown export and revalidate it when the daemon reserves that meeting for deletion. Serialize against re-export and same-meeting recording resume. Check the identity and content of each candidate file before unlinking it. Use the recorded notes hash and the screenshot ownership evidence where it is trustworthy. Record equivalent ownership evidence for future document exports. A previous directory or file without trustworthy ownership evidence is reported as remaining. Do not follow symlinks or recursively delete a directory. Keep edited and foreign files.

Return the cleanup result to both deletion dialogs. If cleanup hits a retryable I/O error, keep the database entry and its tracked path so the user can retry. A verified file that is already absent counts as already removed. A user can choose database-only deletion after reviewing what remains. Use the existing export handling in [core/export.rs](../src/core/export.rs), tracking in [db/repos/exports.rs](../src/db/repos/exports.rs), and both successful database deletion paths in [daemon/session.rs](../src/daemon/session.rs).

## Alternatives rejected

Deleting the whole tracked folder could remove user material. Searching disks or sync services for exports would cross ownership boundaries and still miss copies.

## Risks

Only the most recent export path is tracked today. Moved, older, synced or untracked copies may remain. Validate the parent and file paths against symlink substitution and serialize cleanup with re-export. Keep interview export and deletion decisions intentional.

## Verification

In a disposable microVM, delete a synthetic exported candidate and a regular meeting through both UI paths. Check that matching app files are removed only with explicit cleanup and that edited files, foreign files and symlink targets survive. Repeat after a moved folder, legacy missing ownership evidence, and a forced cleanup error. Verify retries retain tracking until they finish and database-only leaves files intact.
