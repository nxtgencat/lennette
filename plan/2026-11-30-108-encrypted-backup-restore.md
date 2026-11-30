---
status: approved
issue: 108
spec: spec/2026-11-30-108-encrypted-backup-restore.md
coders:
  1: codex # One documentation edit owned by the manager
reviewers:
  - agy # Plan review with the read-only reviewer profile
  - claude # Independent review of archive/restore failure handling and key permissions
---

# Document and verify encrypted meeting history backup and restore

Document an encrypted backup of meeting history, attachments and matching database key. Use a cleanly stopped daemon, abort when a nonempty WAL remains, and verify against a fresh guest profile before an in-place restore. Leave provider vault and plaintext exports outside this history backup.

## Steps

1. `README.md:1386`, with source paths from `src/daemon/session.rs:172`, `src/db/encryption.rs:97`, `nix/hm-module.nix:453`

   Document the actual XDG data path and stopped-service workflow, checking for a live daemon and nonempty WAL, and stream a private archive directly into independent recipient-based encryption. Publish ciphertext only after the full pipeline succeeds. Restore exactly the two expected regular members into a new private staging profile, validate the database open with its key, and preserve the old profile before replacement. Include wrong/incomplete archive and permissions handling. Use existing tools without app code or scheduling. Require successful decryption and validated extraction before publishing. Replace only the history database and matching key during in-place restore. Preserve the existing vault in that directory and isolate old WAL/SHM with the old database. **Ownership.** One documentation edit owned by the manager.

## Tests

Use an isolated Nixarchy MicroVM for every test and debug run. Create a fresh guest with `nixarchy vm create meetingai-ISSUE --template shell`. Stage only a standalone checkout of the task branch and its intended uncommitted changes in its share. A linked worktree's `.git` pointer refers to the host, so use a standalone clone with the changes applied. Boot with `nixarchy vm run --detach meetingai-ISSUE`, connect with `nixarchy vm console meetingai-ISSUE`, then copy the checkout from `/mnt/host` to guest-local storage. Use `nixarchy-desktop` if the guest needs PipeWire or desktop interaction. Run the stated commands from the checkout inside the guest. Use short fresh XDG paths, no host profile or credentials, loopback fake providers and synthetic or public inputs only. Collect guest logs and test results, then stop and remove only the session's disposable guest. If a host is shared, check and announce on the agent bus before resource-heavy or disruptive work.

In one guest profile create synthetic searchable notes, transcript and a binary attachment. Follow the README commands, restore into a second fresh profile with a distinct data directory and runtime socket, and compare search and attachment contents. Verify wrong encryption identity, mismatched database key, leftover WAL and nonempty destination stop with original files intact. Verify that the in-place procedure preserves the existing vault, that rollback recovers the prior pair after an interrupted replacement, and that no plaintext archive or extra key copies remain.

## Rollback

Revert the README change if needed. If in-place replacement is interrupted between the two files, keep the daemon stopped and restore the matching prior database/key pair and its sidecars. Leave other profile files alone. Retain the ciphertext backup until its replacement is verified.
