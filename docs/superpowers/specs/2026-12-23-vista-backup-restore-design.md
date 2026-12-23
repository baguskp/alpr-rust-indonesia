# VISTA Backup & Restore Design

**Status:** Approved design, pending implementation plan
**Date:** 2026-12-23

## Goal

Provide a portable backup and restore workflow for a VISTA installation. The workflow must support both a small configuration package and a complete migration package, while preserving encrypted camera credentials, model files, branding, history, and evidence as appropriate.

The package format is shared by the web UI and host CLI. The web backend must not receive Docker socket or broad host filesystem access; it may receive one explicitly configured read-only `.env` mount for package export. Configuration restore is available in the UI; full restore, including Docker volumes and applying the host `.env`, is performed by the host CLI.

## Scope

### In scope

- Configuration-only ZIP export and restore.
- Full ZIP export and host-side restore.
- Shared versioned package format with manifest and SHA-256 checksums.
- UI controls under Settings → Backup & Restore.
- Admin-only API endpoints for export, validation, configuration restore, status, and download.
- Host CLI commands for export, validation, and restore.
- Automatic pre-restore safety backup.
- SQLite integrity and post-restore health verification.
- Explicit handling of `.env`, encryption keys, custom models, branding, history, snapshots, and crop evidence.

### Out of scope

- Cloud storage or scheduled remote backup upload.
- Automatic restore from an untrusted remote source.
- Incremental/deduplicated backups.
- Re-encrypting secrets with a new key during restore.
- Automatic migration between unsupported application versions.

## Design options considered

### Backend-only archive

The backend creates and restores every archive through API calls. This is convenient for the UI but cannot safely replace Docker volumes or the host `.env` without giving the application host-level privileges. Large full packages would also have poor reliability through the web path.

### CLI-only archive

The CLI can safely stop Compose and replace volumes, but it is inconvenient for routine configuration backups and does not provide an operator-friendly validation/preview workflow.

### Hybrid shared format (selected)

The backend owns package creation, validation, download, and configuration restore. The host CLI uses the same package format and owns full restore, volume replacement, and `.env` application. This keeps the web application least-privileged while supporting both operator workflows; the only host file exposed to the backend is the explicit read-only `.env` mount required for export.

## Package format

Each archive has a root directory named `vista-backup-v1/`:

```text
vista-backup-v1/
├── manifest.json
├── .env
├── checksums.sha256
├── config/
│   └── config.json
├── data/
│   ├── keys/
│   ├── models/
│   └── branding/
└── snapshots/                 # full packages only
```

### Manifest

`manifest.json` contains:

- `format_version`;
- package type: `configuration` or `full`;
- application version and schema/migration version;
- creation timestamp in UTC;
- source instance identifier, if available;
- included sections;
- file count and byte count;
- archive-level and per-file SHA-256 values;
- whether `.env` is present;
- compatibility requirements.

The manifest is descriptive and must not contain plaintext passwords or decrypted camera credentials.

### Configuration package

The configuration package contains logical configuration records rather than the full production database. It includes:

- cameras, ROI, exclusion zones, FPS, engine selection, batch/display settings, and encrypted RTSP credentials;
- users, password hashes, and password-change flags;
- custom actions and action routing/configuration;
- allowlist entries;
- settings and tuning overrides;
- camera groups and encrypted display keys;
- anomaly categories;
- correction memory;
- custom OCR/detector model files;
- branding files;
- Ed25519 and AES encryption keys;
- the host `.env` contents;
- no `plate_reads`, group display event history, character annotation records, or snapshot/evidence files.

Restore uses the target installation's already-migrated schema and applies the configuration records in a transaction, preserving referential integrity and remapping IDs where required.

### Full package

The full package contains all configuration package contents plus:

- a consistent SQLite database image containing all application records;
- the complete `/app/snapshots` tree, including original crops, rectified crops, enhanced crops, and full-frame evidence;
- file checksums for all evidence files.

The bundled models that are part of the application image are represented by hashes in the manifest. Custom models in the data volume are copied into the package.

### `.env` handling

The package includes the source host `.env` as requested. The UI export requires an explicitly configured read-only host env file path mounted into the backend, such as `/app/host.env`; if it is unavailable, export must fail clearly rather than silently create an incomplete migration package. The CLI reads the host `.env` directly and applies it only during host-side restore.

The archive must be treated as a secret because it can contain deployment tokens, webhook secrets, encryption keys, password hashes, and encrypted camera credentials.

## Backend API

All endpoints are admin-only and use existing authentication middleware.

- `POST /api/backup/export`
  - accepts `type=configuration|full`;
  - creates a consistent staged archive;
  - returns an export job or downloadable archive metadata.
- `POST /api/backup/validate`
  - accepts an uploaded ZIP;
  - validates format, manifest, checksums, size limits, and safe paths;
  - returns a non-sensitive package summary.
- `POST /api/backup/restore/configuration`
  - accepts a validated configuration package and explicit confirmation;
  - creates a pre-restore safety backup;
  - applies configuration in one transaction;
  - reloads or restarts components that require it.
- `GET /api/backup/status`
  - returns active job, last result, available safety backups, and integrity status.
- `GET /api/backup/download/{id}`
  - streams a staged archive to an authenticated admin.

The API must not expose archive contents, `.env` values, keys, password hashes, or decrypted credentials in status or validation responses.

## UI

Add a `Backup & Restore` section under Settings with:

- Download Configuration;
- Download Full;
- package size and creation progress/status;
- ZIP upload;
- manifest preview showing type, creation time, version, included sections, file count, and size;
- configuration restore action with a confirmation field requiring exactly `RESTORE`;
- a clear message that full restore must be executed using the host CLI;
- safety-backup and last-restore status.

The UI must warn that packages contain secrets and should not be uploaded to untrusted locations.

## Host CLI

Add a host-side CLI/script using the repository's existing Docker Compose conventions:

```bash
vista-backup export --type configuration
vista-backup export --type full
vista-backup validate ./vista-backup-....zip
vista-backup restore ./vista-backup-....zip
```

The CLI must:

1. validate the archive before changing anything;
2. create a timestamped pre-restore package;
3. stop backend and frontend as needed before replacing volumes;
4. restore `backend_data`, and `backend_snapshots` for full packages;
5. apply `.env` only after preserving the current file as part of the safety backup;
6. start the stack using the repository's required recreate/restart sequence;
7. wait for `/api/health` and `/api/ready`;
8. run SQLite `PRAGMA integrity_check`;
9. report a concise success/failure summary;
10. retain enough information to roll back to the pre-restore package if startup or integrity verification fails.

Configuration packages restored by CLI use the same logical import path as the UI. Full packages replace the database and snapshot volume as a unit.

## Restore safety and failure handling

- Reject ZIP entries with absolute paths, `..` components, symlinks, unexpected root paths, or duplicate names.
- Enforce configured archive and extracted-size limits before extraction.
- Verify every declared checksum before applying data.
- Never overwrite the active database or snapshot tree directly from an unvalidated upload.
- Keep staged files outside the active data paths until validation succeeds.
- Create a safety backup before every restore, including a configuration restore.
- Do not activate cameras or actions twice during a restore.
- Keep notification/gate actions disabled while restore is in progress and reload their final configured state only after verification.
- If a configuration transaction fails, roll it back and leave the running instance unchanged.
- If a full restore fails after restart, stop the stack, restore the safety package, and report the rollback result.
- Never log `.env` contents, encryption key bytes, password hashes, or decrypted RTSP credentials.

## Testing

### Rust/backend tests

- manifest serialization/deserialization;
- deterministic checksum generation and verification;
- ZIP path traversal and symlink rejection;
- configuration export excludes history/evidence tables;
- full export includes database and snapshots;
- configuration import preserves relationships and rolls back on failure;
- missing `.env` mount causes an explicit export error;
- archive size/file count limits;
- integrity-check and safety-backup behavior.

### Frontend tests

- backup section renders admin controls;
- configuration/full export actions use the correct type;
- validation summary renders without secrets;
- restore confirmation requires exactly `RESTORE`;
- full restore UI explains the CLI requirement;
- error and progress states are accessible and responsive.

### Integration tests

- export a configuration package and restore it into a clean migrated database;
- verify cameras, groups, actions, allowlist, users, branding, models, and keys;
- verify no history or evidence appears after configuration-only restore;
- export and restore a full package, then compare database integrity and evidence checksums;
- simulate failed restore and verify automatic rollback;
- start the stack after restore and verify health/readiness endpoints.

## Acceptance criteria

- An operator can download either package type from Settings.
- A configuration package can be restored from Settings without copying history/evidence.
- A full package can be restored using one documented CLI command and includes `.env`, database, keys, models, branding, history, and evidence.
- Every restore creates a recoverable safety backup first.
- Invalid or incomplete packages cannot modify the installation.
- Restored camera credentials remain decryptable because the encryption key is preserved.
- The restored stack passes SQLite integrity and API health checks.
- No secrets are exposed in UI summaries, API responses, or logs.
