---
status: approved
issue: 108
author: olafkfreund
---

# Document and verify encrypted meeting history backup and restore

## Problem

Markdown export does not preserve the application archive. The database uses WAL and depends on a separate key, so copying one file while the daemon is running is insufficient.

## Proposed outcome

The owner can follow a documented backup and restore procedure and recover searchable notes, transcript, and attachments into a fresh guest profile. The backup remains encrypted.

## Affected users and systems

Encrypted meeting database and its key, user documentation and microVM verification.

## Constraints

Use synthetic data. Protect a bundle holding both database and key with independent encryption. The first pass should be a verified stopped-daemon procedure using existing tools.

## Open questions

Recommend excluding the provider credential vault and plaintext export folders from the first pass. Are either required in the backup?

## Research

Meetily also treats local capture, storage and summarization as desktop-owned. This makes recoverable local history a practical part of the product. [Meetily architecture](https://github.com/Zackriya-Solutions/meetily/blob/main/docs/architecture.md)
