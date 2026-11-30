---
status: approved
issue: 108
intent: intent/2026-11-30-108-encrypted-backup-restore.md
---

# Document and verify encrypted meeting history backup and restore

## Design

Document a stopped-daemon encrypted backup and restore in the existing README. First let the daemon finish and stop. Preserve the SQLCipher history and its matching key together inside an independently encrypted backup, after a clean stop and a check that no nonempty WAL remains. If the WAL is nonempty, safely reopen and stop the source or abort. Stream directly into the encrypted archive without leaving an unencrypted archive containing the raw key. Explain how to check that the snapshot can be opened before relying on it. Restore into a clean profile first, keep file permissions private, and restart the daemon only after the restored history is in place. Reference the real data paths in [daemon/session.rs](../src/daemon/session.rs) and the key handling in [db/encryption.rs](../src/db/encryption.rs).

Cover the history database and its attachments. Provider credentials and plain export directories remain outside this backup. Explain how to preserve the previous profile before an in-place restore. Use existing encryption and archive tools without adding an app command or scheduler.

## Alternatives rejected

Markdown export omits application history and metadata. Copying a running SQLite database as a single file can miss WAL changes. A new backup daemon is outside this scope.

## Risks

The raw database key and the database together grant access to the archive. Avoid plaintext key copies and report wrong-key and incomplete restore failures without replacing the prior profile.

## Verification

Inside a disposable microVM, create synthetic history with notes, attachments and search entries. Stop the service, follow the documented backup steps, then restore into a second clean guest profile using the documented steps. Verify matching entries, search results, permissions and denial with the wrong backup key. Exercise an incomplete archive and an existing destination before publishing the instructions.
