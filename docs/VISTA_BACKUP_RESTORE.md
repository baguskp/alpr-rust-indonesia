# VISTA Backup & Restore Runbook

## Security warning

Portable ZIP packages are secret-bearing files. They contain the deployment `.env`,
Ed25519/AES keys, password hashes, and encrypted RTSP credentials. Treat them like a
production secret: keep them off Git, public uploads, chat attachments, and shared
logs. The UI and API show only manifest metadata; they never show archive contents.

The backend receives no Docker socket or broad host filesystem access. For export it
uses only the explicit read-only mount:

```yaml
- ./.env:/app/host.env:ro
HOST_ENV_PATH=/app/host.env
```

If the host `.env` is unavailable, export fails rather than creating an incomplete
migration package.

## Package types

Both types use the root `vista-backup-v1/`, `manifest.json`, and `checksums.sha256`.
Every member is checked for safe paths, duplicate names, symlinks, size limits, and
SHA-256 integrity before it is used.

- **configuration**: configuration records, encrypted values as stored, users, actions,
  cameras/groups, correction memory, anomaly categories, keys, custom models, branding,
  and `.env`. It excludes `plate_reads`, display-event history, annotations, snapshots,
  and crop evidence.
- **full**: everything in the configuration package plus a consistent SQLite database
  and the complete snapshots/evidence tree.

Configuration restore is replace-based and intended for a clean target with no history.
Full restore replaces the Docker data and snapshot volumes and applies the package
`.env` on the host.

## Export and validation

Set the admin JWT without putting it in shell history where possible. The CLI reads
`VISTA_API_TOKEN` and never prints it:

```bash
export VISTA_API_TOKEN='ADMIN_JWT'
python tools/vista_backup.py export \
  --type configuration --api-url http://localhost:8888 --output vista-config.zip
python tools/vista_backup.py export \
  --type full --api-url http://localhost:8888 --output vista-full.zip
python tools/vista_backup.py validate vista-config.zip
```

Validation prints only package type, timestamp, versions, section names, file count,
size, and whether `.env` is present.

## UI configuration restore

1. Open **Settings → Backup & Restore** as an administrator.
2. Upload the ZIP. The UI validates the manifest and checksums and shows only its
   non-sensitive summary.
3. For a `configuration` package, type exactly `RESTORE` and choose **Pulihkan
   konfigurasi**.
4. The backend creates a full pre-restore safety package, stops camera supervisors,
   imports configuration in one database transaction, replaces keys/models/branding,
   and restarts. The current host `.env` is not changed by UI restore.
5. Confirm `/api/health` after the restart before re-enabling any external action.

A full package is intentionally not restorable from the UI. The UI shows the host CLI
command instead.

## Full host restore

Run from the Compose project directory. Full restore requires the exact confirmation
argument and an admin token because the CLI first creates a current-state safety
package through the API:

```bash
export VISTA_API_TOKEN='ADMIN_JWT'
python tools/vista_backup.py restore vista-full.zip \
  --project-dir . --api-url http://localhost:8888 --confirm RESTORE
```

The CLI sequence is:

1. Validate the ZIP before changing anything.
2. Export/download a timestamped full safety package in `.vista-backup-safety/`.
3. Preserve the current `.env` beside that safety package.
4. Stop backend and frontend.
5. Mount a verified temporary extraction read-only and replace `/app/data` and
   `/app/snapshots` through `docker compose run --rm --no-deps backend`.
6. Replace the project `.env`, start `backend` and `frontend`, and restart frontend so
   nginx resolves the recreated backend.
7. Wait for `/api/health` and `/api/ready`, then run SQLite `PRAGMA integrity_check`.

If startup, readiness, or integrity verification fails, the CLI stops the stack and
restores the safety package and preserved `.env` before restarting. A previously
validated full package may be supplied as the rollback source:

```bash
python tools/vista_backup.py restore vista-new.zip \
  --project-dir . --confirm RESTORE \
  --rollback-from .vista-backup-safety/pre-restore-YYYYMMDD-HHMMSS.zip
```

Do not test full restore against production volumes. Use a disposable Compose project
and copied volumes for acceptance tests; compare SQLite integrity and one evidence
SHA-256 before and after.

## Windows / Git Bash

Run from the repository root. The Python CLI calls Docker directly, so normal Windows
paths work from PowerShell or Git Bash. If invoking Docker manually with absolute
container paths, use `MSYS_NO_PATHCONV=1` as described in `AGENTS.md`.

## Recovery notes

- Never apply an archive that fails validation.
- Keep the safety ZIP until health, readiness, and integrity checks have passed.
- If an archive is lost, the automatic daily SQLite backups in `BACKUP_DIR` are a
  separate recovery path, but they do not replace a full portable package because
  snapshots and `.env` must be restored separately.
- After restore, verify camera credentials decrypt, camera supervisors reconnect, and
  gate/webhook actions are in the intended state before allowing external notifications.
