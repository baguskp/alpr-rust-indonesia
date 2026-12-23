# VISTA Backup & Restore Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add portable configuration and full-instance ZIP backup/restore with safe UI configuration restore and host CLI full restore.

**Architecture:** The Rust backend creates and validates one versioned ZIP format, exports configuration records plus data-volume files, and restores configuration through a guarded admin endpoint. The UI downloads packages and restores configuration; the host Python CLI uses the same package format to validate and replace Docker volumes and `.env` for full migration. No Docker socket is exposed to the backend.

**Tech Stack:** Rust/Axum, SQLx/SQLite, `zip` 3.0.0, SHA-256 via existing `sha2`, React/TypeScript, Python standard library, Docker Compose.

**Spec:** `docs/superpowers/specs/2026-12-23-vista-backup-restore-design.md`

## Global Constraints

- Package root is `vista-backup-v1/` and every archive contains `manifest.json` and `checksums.sha256`.
- Package types are exactly `configuration` and `full`.
- Configuration packages contain configuration records and data-volume assets but no `plate_reads`, display-event history, annotations, or evidence files.
- Full packages contain a consistent SQLite database and the complete snapshot/evidence tree.
- `.env` is included in exported packages and is never shown in API responses, UI previews, or logs.
- The backend may mount only one explicit read-only host env file; it must not receive Docker socket or broad host filesystem access.
- Configuration restore is admin-only, requires confirmation text exactly `RESTORE`, creates a safety backup first, and restarts the backend after replacing keys/models/configuration.
- Full restore is host-CLI-only and replaces Docker volumes plus `.env` only after a safety backup.
- Reject absolute paths, `..`, symlinks, duplicate archive entries, unexpected roots, checksum mismatches, and archive/extraction limits.
- Never overwrite active data from an unvalidated archive and never log secrets, keys, hashes, or decrypted credentials.
- Preserve `plate_crop_original` and all evidence files; backup/restore must not mutate evidence contents.
- Preserve unrelated worktree changes; each commit below stages only its listed files.

---

## File Map

### Backend package and import/export code

- Create: `backend/src/backup/mod.rs` — public backup service, job state, package paths, safety-backup orchestration.
- Create: `backend/src/backup/package.rs` — ZIP format, manifest, checksums, safe-member validation, archive reader/writer.
- Create: `backend/src/backup/config.rs` — typed configuration snapshot records and transactional import/export.
- Create: `backend/src/backup/package_tests.rs` only if module-local tests become too large; otherwise keep focused unit tests beside code.
- Modify: `backend/src/main.rs` — register `mod backup`, initialize backup manager, and run pending/runtime setup if needed.
- Modify: `backend/src/state.rs` — add `Arc<BackupManager>` and configuration needed by handlers.
- Modify: `backend/Cargo.toml` and `backend/Cargo.lock` — add direct `zip = "3.0.0"` dependency.

### Backend HTTP surface

- Create: `backend/src/handlers/backup.rs` — admin handlers for export, validation, configuration restore, status, and download.
- Modify: `backend/src/handlers/mod.rs` — register and re-export backup handlers.
- Modify: `backend/src/router.rs` — add admin routes and a dedicated upload body limit.
- Modify: `docker-compose.yml` — mount the host `.env` read-only at `/app/host.env` and pass `HOST_ENV_PATH`.
- Modify: `.env.example` — document `HOST_ENV_PATH` and backup limits without adding secrets.

### Frontend

- Create: `frontend/lib/backup.ts` — typed API calls, download helper, manifest/status types, and safe display formatting.
- Create: `frontend/lib/backup-utils.ts` — pure validation/display helpers.
- Create: `frontend/lib/backup-utils.test.ts` — tests for confirmation, filename, and secret-free summary formatting.
- Create: `frontend/src/components/settings/BackupRestoreSettings.tsx` — Settings UI.
- Modify: `frontend/src/components/Settings.tsx` — add Backup & Restore section.

### Host CLI and documentation

- Create: `tools/vista_backup.py` — cross-platform Python CLI using only the standard library and Docker Compose commands.
- Create: `tools/test_vista_backup.py` — CLI/package validation tests.
- Modify: `README.md` — operator instructions, package types, CLI commands, and security warnings.
- Create: `docs/VISTA_BACKUP_RESTORE.md` — detailed migration/rollback runbook if README becomes too large.

---

### Task 1: Add the versioned ZIP package primitives

**Files:**
- Modify: `backend/Cargo.toml`
- Modify: `backend/Cargo.lock`
- Create: `backend/src/backup/mod.rs`
- Create: `backend/src/backup/package.rs`
- Modify: `backend/src/main.rs`

**Interfaces:**
- Produces `crate::backup::package::BackupKind` with variants `Configuration` and `Full`.
- Produces `BackupManifest`, `BackupFileEntry`, `BackupLimits`, and `ValidatedArchive`.
- Produces `validate_archive(path: &Path, limits: &BackupLimits) -> Result<ValidatedArchive, BackupError>`.
- Produces `write_archive(path: &Path, entries: &[ArchiveEntry], manifest: &BackupManifest) -> Result<(), BackupError>`.

- [ ] **Step 1: Add the direct ZIP dependency and module registration.**

Add `zip = "3.0.0"` to `backend/Cargo.toml`, keep the existing `ZipStore` in `zip_util.rs` unchanged because dataset exports use it, add `mod backup;` in `main.rs`, and create `backend/src/backup/mod.rs` with `pub mod config; pub mod package;`.

- [ ] **Step 2: Write failing package tests.**

In `package.rs`, add tests that create a temporary ZIP and assert:

```rust
#[test]
fn rejects_path_traversal_and_duplicate_members() {
    assert!(validate_member_name("vista-backup-v1/../secret").is_err());
    assert!(validate_member_name("/absolute/file").is_err());
    assert!(validate_member_name("vista-backup-v1/data/key").is_ok());
    assert!(validate_member_names(["vista-backup-v1/a", "vista-backup-v1/a"]).is_err());
}

#[test]
fn writes_manifest_and_verifies_sha256_entries() {
    let archive = write_test_archive();
    let checked = validate_archive(&archive, &BackupLimits::test()).unwrap();
    assert_eq!(checked.manifest.format_version, 1);
    assert_eq!(checked.manifest.package_type, BackupKind::Configuration);
    assert!(checked.files.iter().any(|f| f.path == "vista-backup-v1/config/config.json"));
}
```

- [ ] **Step 3: Run the focused backend tests and verify the new tests fail.**

Run:

```bash
cd backend
SQLX_OFFLINE=true cargo test backup::package --lib
```

Expected: compilation/test failure because the package types and validators do not exist yet.

- [ ] **Step 4: Implement package validation and archive writing.**

Implement `BackupManifest` with `format_version`, `package_type`, `created_at`, `app_version`, `schema_version`, `included_sections`, `file_count`, `total_bytes`, `has_env`, and `files`. Implement `validate_member_name` using `Path::components` and require the first component to be exactly `vista-backup-v1`. Reject directory entries, symlink external attributes, duplicate names, absolute paths, parent components, and names outside the package root. Use `Sha256` for each file and `zip::ZipArchive`/`zip::ZipWriter` with deflate for the new format. Verify `checksums.sha256` and the manifest before returning `ValidatedArchive`.

- [ ] **Step 5: Run the focused tests and commit.**

Run:

```bash
cd backend
SQLX_OFFLINE=true cargo test backup::package --lib
```

Expected: all package tests pass.

Commit:

```bash
git add backend/Cargo.toml backend/Cargo.lock backend/src/main.rs backend/src/backup
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(backup): add versioned archive primitives"
```

---

### Task 2: Implement configuration snapshot export/import

**Files:**
- Create: `backend/src/backup/config.rs`
- Test: `backend/src/backup/config.rs`
- Modify: `backend/src/backup/mod.rs`

**Interfaces:**
- Produces `ConfigurationSnapshot` with `format_version`, `schema_version`, and typed vectors for `users`, `settings`, `cameras`, `allow_list`, `custom_actions`, `plate_corrections`, `history_anomaly_categories`, `camera_groups`, and `camera_group_members`.
- Produces `export_configuration(pool: &SqlitePool) -> Result<ConfigurationSnapshot, BackupError>`.
- Produces `restore_configuration(tx: &mut Transaction<'_, Sqlite>, snapshot: &ConfigurationSnapshot) -> Result<RestoreMapping, BackupError>`.
- Produces `RestoreMapping` containing source-to-target camera and group ID maps for post-import synchronization.

- [ ] **Step 1: Define typed rows and the exact configuration table set.**

Use `serde::{Serialize, Deserialize}` structs for the columns currently present in migrations. Include encrypted fields exactly as stored (`rtsp_auth_enc`, `display_token_enc`) and never call the camera-auth decryption helper. Exclude `plate_reads`, `plate_model_opinions`, `plate_crop_edits`, `plate_correction_evidence`, `plate_read_anomalies`, `group_display_events`, and character annotation tables because those are history/evidence or annotation data.

- [ ] **Step 2: Write failing export/import tests against an in-memory SQLite schema.**

Create a test database with the migration runner, insert a camera, encrypted credential text, group, action, allowlist row, setting, user, and correction. Insert one `plate_reads` row as a sentinel. Assert export contains every configuration row but no history field/table. Restore into a clean migrated database and assert the camera/group/action relationships and encrypted values match. Add a rollback test that supplies an invalid foreign-key relationship and asserts the transaction leaves the target unchanged.

- [ ] **Step 3: Run the focused tests and verify they fail.**

Run:

```bash
cd backend
SQLX_OFFLINE=true cargo test backup::config --lib
```

Expected: failure because `ConfigurationSnapshot`, export, and import are not implemented.

- [ ] **Step 4: Implement export using explicit queries and import in dependency order.**

Export each table with a fixed column list, not user-provided identifiers. Restore only into a transaction and use the following order: clear/reconcile actions and group members; reconcile groups; reconcile cameras; reconcile allowlist, settings, anomaly categories, corrections, and users; then recreate actions and group members with the `RestoreMapping`. Preserve encrypted values byte-for-byte. Before UI restore, reject a target containing existing `plate_reads` or `group_display_events` with a conflict error instead of orphaning history or silently deleting it; the intended migration target is a clean installation. Validate `format_version` and schema compatibility before beginning the transaction.

- [ ] **Step 5: Run tests and commit.**

Run the focused test command again and expect all tests to pass.

Commit:

```bash
git add backend/src/backup/config.rs backend/src/backup/mod.rs
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(backup): export and restore configuration records"
```

---

### Task 3: Build staged archives and safety backups

**Files:**
- Modify: `backend/src/backup/mod.rs`
- Modify: `backend/src/state.rs`
- Modify: `backend/src/main.rs`
- Modify: `backend/src/backup/package.rs`
- Test: `backend/src/backup/mod.rs`

**Interfaces:**
- Produces `BackupManager::start_export(kind: BackupKind) -> BackupJob`.
- Produces `BackupManager::status() -> BackupStatus`.
- Produces `BackupManager::archive_path(id: &str) -> Option<PathBuf>`.
- Produces `BackupManager::create_safety_backup() -> Result<BackupArtifact, BackupError>`.
- Produces `BackupManager::build_archive(kind, destination) -> Result<BackupArtifact, BackupError>`.

- [ ] **Step 1: Write failing tests for entry selection and safety metadata.**

Test that configuration archives include `config/config.json`, `.env`, `data/keys`, `data/models`, and `data/branding`, but exclude `data/anpr.db` and `snapshots/`. Test that full archives include `data/anpr.db` and `snapshots/`. Test that a generated safety backup is tagged `pre-restore` and appears in the status listing.

- [ ] **Step 2: Add the backup manager and file-backed staging layout.**

Use `BACKUP_DIR` (default `/app/data/backups`) with subdirectories `portable/`, `staging/`, and `safety/`. Keep job state in memory for active jobs and derive completed artifacts from the directory and manifest. Give each job a timestamp plus process ID, write to a temporary `.part` file, validate the finished ZIP, then rename it to `.zip`.

- [ ] **Step 3: Implement file collection and consistent database export.**

For both package types, copy `.env` from `HOST_ENV_PATH`, the key files from the configured key paths, `data/models`, and `data/branding` into staging. For full packages, run `VACUUM INTO` to a staging database file through the active pool, then copy the snapshot tree into staging while preserving relative filenames and reject files outside the snapshot root. For configuration packages, serialize `ConfigurationSnapshot` to `config/config.json`. Add checksums and manifest only after all entries are staged.

- [ ] **Step 4: Implement safety backup creation before restore.**

`create_safety_backup` always builds a full package into `safety/pre-restore-<timestamp>.zip` before any configuration or full restore. If safety backup creation fails, the restore must not proceed.

- [ ] **Step 5: Run focused tests and commit.**

Run:

```bash
cd backend
SQLX_OFFLINE=true cargo test backup --lib
```

Expected: package, configuration, entry-selection, and safety-backup tests pass.

Commit:

```bash
git add backend/src/backup backend/src/state.rs backend/src/main.rs
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(backup): stage configuration and full archives"
```

---

### Task 4: Add admin backup API and Docker env mount

**Files:**
- Create: `backend/src/handlers/backup.rs`
- Modify: `backend/src/handlers/mod.rs`
- Modify: `backend/src/router.rs`
- Modify: `backend/src/state.rs`
- Modify: `docker-compose.yml`
- Modify: `.env.example`
- Test: `backend/src/handlers/backup.rs`

**Interfaces:**
- `POST /api/backup/export` with JSON `{ "type": "configuration" | "full" }` returns `202` and `{ job_id, status }`.
- `GET /api/backup/status` returns active jobs, recent artifacts, safety backups, and last integrity result without secret values.
- `GET /api/backup/download/{id}` streams a staged ZIP with `Content-Disposition: attachment`.
- `POST /api/backup/validate` accepts multipart field `file` and returns a non-sensitive `BackupSummary`.
- `POST /api/backup/restore/configuration` accepts multipart field `file` plus `confirmation=RESTORE` and returns `{ status: "restart_required", safety_backup }`.

- [ ] **Step 1: Write handler tests for authorization-facing behavior and secret-free responses.**

Test the JSON response shape for export/status, assert a validation response contains package type/count/size but not `.env` contents, key bytes, password hashes, or encrypted field values, and assert any confirmation other than exactly `RESTORE` returns `400`.

- [ ] **Step 2: Implement handlers and route registration.**

Use the existing `Extension<User>` and admin route layer. Parse only `configuration|full`. Start exports through `BackupManager`, poll status by job ID, validate uploaded files into a staging directory, and stream only validated artifacts. Set `Content-Type: application/zip` and a safe generated filename. Add routes to `admin_routes` and `handlers/mod.rs`.

- [ ] **Step 3: Implement configuration restore orchestration.**

For a validated configuration archive: create the safety backup; stop all camera supervisors; copy keys/models/branding to a staged data directory; import `config/config.json` inside one transaction; leave the current host `.env` unchanged; schedule a controlled backend exit after the response so Docker restarts with the restored encryption/JWT keys and model files. If any copy/import fails, retain the safety archive and leave the active configuration unchanged.

- [ ] **Step 4: Set the upload limit and env mount.**

Keep full restore out of the UI upload path. Set the backup validation/configuration upload route limit to 128 MiB, document that full packages exceeding the limit use CLI validation, mount `./.env:/app/host.env:ro`, and pass `HOST_ENV_PATH=${HOST_ENV_PATH:-/app/host.env}`. Do not mount the Docker socket.

- [ ] **Step 5: Run backend tests and commit.**

Run:

```bash
cd backend
SQLX_OFFLINE=true cargo test backup --lib
```

Expected: all backup package and handler tests pass.

Commit:

```bash
git add backend/src/handlers/backup.rs backend/src/handlers/mod.rs backend/src/router.rs backend/src/state.rs docker-compose.yml .env.example
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(backup): expose admin backup API"
```

---

### Task 5: Add the host backup/restore CLI

**Files:**
- Create: `tools/vista_backup.py`
- Create: `tools/test_vista_backup.py`
- Modify: `README.md`

**Interfaces:**
- `python tools/vista_backup.py export --type configuration --api-url URL --token TOKEN --output FILE`.
- `python tools/vista_backup.py export --type full --api-url URL --token TOKEN --output FILE`.
- `python tools/vista_backup.py validate FILE`.
- `python tools/vista_backup.py restore FILE --project-dir PATH`.
- `python tools/vista_backup.py restore FILE --project-dir PATH --rollback-from FILE`.

- [ ] **Step 1: Write failing Python tests for archive validation and command construction.**

Use `unittest` and temporary directories. Test valid manifest/checksum acceptance, path traversal rejection, missing full members rejection, and that restore plans issue `docker compose stop`, `docker compose run --rm --no-deps backend ...`, `docker compose up -d backend frontend`, and `docker compose restart frontend` in that order. Mock `subprocess.run` and HTTP calls; do not contact the live stack.

- [ ] **Step 2: Implement standard-library ZIP validation.**

Use `argparse`, `zipfile`, `hashlib`, `json`, `pathlib`, `tempfile`, `subprocess`, `urllib.request`, and `urllib.error`. Require the same `vista-backup-v1/` root, reject unsafe/duplicate members, verify `manifest.json` and `checksums.sha256`, enforce the declared package type, and print only non-sensitive summary fields.

- [ ] **Step 3: Implement API-backed export.**

`export` posts the requested type to `/api/backup/export` with bearer token, polls `/api/backup/status` until the job is complete, downloads `/api/backup/download/{id}`, validates the downloaded ZIP locally, and writes it atomically to the requested output. Never print the token or archive contents.

- [ ] **Step 4: Implement full restore with rollback.**

Before changing the host, validate the archive and require `package_type=full`. Create a safety package by calling API full export while the current stack is running; if the API is unavailable, abort rather than replace data. Stop backend/frontend, copy the current `.env` to the safety directory, extract the package to a temporary directory, use `docker compose run --rm --no-deps backend` with temporary read-only restore mounts to replace `/app/data` and `/app/snapshots`, then atomically replace the project `.env` after preserving the old one. Start the stack with `docker compose up -d backend frontend`, restart frontend to refresh nginx backend resolution, wait for `/api/health` and `/api/ready`, and run SQLite `PRAGMA integrity_check` through a temporary container. On failure, stop the stack and apply the safety package before restarting and reporting rollback status.

- [ ] **Step 5: Implement configuration restore and documentation.**

For a configuration package, post the ZIP and `confirmation=RESTORE` to the backend endpoint instead of touching volumes. Refuse to apply a full package through this command unless `--full` is explicitly handled by the host restore path. Document `VISTA_API_TOKEN`, project directory, Windows Git Bash path handling, and the warning that packages contain secrets.

- [ ] **Step 6: Run tests and commit.**

Run:

```bash
python -m unittest tools.test_vista_backup -v
```

Expected: all CLI tests pass without Docker or HTTP access.

Commit:

```bash
git add tools/vista_backup.py tools/test_vista_backup.py README.md
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(backup): add host migration CLI"
```

---

### Task 6: Add the Settings UI

**Files:**
- Create: `frontend/lib/backup.ts`
- Create: `frontend/lib/backup-utils.ts`
- Create: `frontend/lib/backup-utils.test.ts`
- Create: `frontend/src/components/settings/BackupRestoreSettings.tsx`
- Modify: `frontend/src/components/Settings.tsx`

**Interfaces:**
- `startBackupExport(type: BackupType): Promise<BackupJob>`.
- `getBackupStatus(): Promise<BackupStatus>`.
- `validateBackup(file: File): Promise<BackupSummary>`.
- `restoreConfiguration(file: File, confirmation: string): Promise<RestoreResult>`.
- `downloadBackup(id: string, filename: string): Promise<void>`.
- `isRestoreConfirmationValid(value: string): boolean`.

- [ ] **Step 1: Write failing utility tests.**

Add tests:

```ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isRestoreConfirmationValid, safeBackupFilename } from './backup-utils.ts';

test('requires exact restore confirmation', () => {
  assert.equal(isRestoreConfirmationValid('RESTORE'), true);
  assert.equal(isRestoreConfirmationValid('restore'), false);
  assert.equal(isRestoreConfirmationValid('RESTORE '), false);
});

test('creates a safe timestamped filename', () => {
  assert.match(safeBackupFilename('full', '2026-12-23T10:20:30Z'), /^vista-full-20261223-102030\.zip$/);
});
```

- [ ] **Step 2: Implement the API helper and utilities.**

Use the existing `AXIOS_INSTANCE` and `getErrorMessage` conventions. Create download anchors from a blob response, poll export status at one-second intervals until success/failure, and expose only manifest summary fields to the component.

- [ ] **Step 3: Build the Settings panel.**

Add `BackupRestoreSettings` with cards for Configuration and Full exports, a file input for validation/configuration restore, a manifest summary, an exact `RESTORE` confirmation input, progress/error/success states, safety-backup status, and a prominent warning that archives contain `.env`, keys, password hashes, and RTSP credential material. If a validated package is `full`, do not show an in-app restore button; show the exact CLI command pattern and explain that full restore replaces Docker volumes.

- [ ] **Step 4: Register the new Settings section.**

Add a `Backup & Restore` submenu entry with a hard-drive icon and place it after Storage. Keep the existing mobile horizontal submenu behavior and admin-only page guard.

- [ ] **Step 5: Run frontend tests/build and commit.**

Run:

```bash
cd frontend
node --test lib/backup-utils.test.ts
npm run build
```

Expected: utility tests and TypeScript/Vite build pass.

Commit:

```bash
git add frontend/lib/backup.ts frontend/lib/backup-utils.ts frontend/lib/backup-utils.test.ts frontend/src/components/settings/BackupRestoreSettings.tsx frontend/src/components/Settings.tsx
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(ui): add backup and restore settings"
```

---

### Task 7: Add runbook and integration verification

**Files:**
- Modify: `README.md`
- Create: `docs/VISTA_BACKUP_RESTORE.md`
- Test: `backend/src/backup/*`, `tools/test_vista_backup.py`, `frontend/lib/backup-utils.test.ts`

- [ ] **Step 1: Document the operator workflow.**

Document package contents, the secret warning, UI configuration restore, CLI commands, required `.env` mount, full restore replacement semantics, the pre-restore safety package, health/integrity checks, rollback, and Windows Git Bash examples. State explicitly that configuration-only packages omit history/evidence and full packages include them.

- [ ] **Step 2: Run all focused tests.**

Run:

```bash
cd backend && SQLX_OFFLINE=true cargo test backup --lib
cd ../frontend && node --test lib/backup-utils.test.ts && npm run build
cd .. && python -m unittest tools.test_vista_backup -v
```

Expected: all focused tests pass and the frontend build completes.

- [ ] **Step 3: Run the live configuration export smoke test.**

With the local stack running and actions left in their existing state, call the admin export endpoint through the UI or CLI, download a configuration ZIP, run CLI validation, and inspect only the manifest names/counts. Verify that the ZIP contains no `plate_reads` database and no `snapshots/` entries. Do not print or upload the archive.

- [ ] **Step 4: Run the isolated full restore acceptance test.**

Use a disposable Compose project/volume copy, not the production volumes. Export a full package, record database integrity and one evidence SHA-256, restore it into the disposable project, wait for health/readiness, rerun integrity, and compare the evidence SHA-256. Simulate a failed startup with an invalid image/config in the disposable project and verify the safety package restores the previous state.

- [ ] **Step 5: Commit documentation and final verification.**

Run `git diff --check`, `git status --short`, and the full focused test commands above. Stage only the documentation and test changes from this task.

Commit:

```bash
git add README.md docs/VISTA_BACKUP_RESTORE.md
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "docs: document VISTA backup restore operations"
```

## Plan Self-Review

- **Spec coverage:** Package format and checksums are Task 1; configuration-only table selection/import is Task 2; staged archives and safety backups are Task 3; admin API and env mount are Task 4; CLI full restore/rollback is Task 5; Settings UI is Task 6; documentation and integration acceptance are Task 7.
- **Safety coverage:** Path traversal, duplicate entries, checksums, limits, pre-restore backups, no Docker socket, no secret responses/logs, camera stop/restart, SQLite integrity, and rollback are explicitly assigned.
- **Type consistency:** `BackupKind`, `BackupManifest`, `ValidatedArchive`, `ConfigurationSnapshot`, `BackupManager`, and frontend API names are introduced before consumers use them.
- **Scope check:** Backend package logic, HTTP integration, CLI, UI, and verification are separate testable tasks but remain one feature with one shared archive contract.
- **Placeholder scan:** No unresolved placeholder or unspecified implementation step is used in the plan.
