# VISTA ALPR User Access Design

## Status

Proposed design approved in chat on 2026-12-29; implementation starts after this spec is reviewed.

## Goal

Replace the binary admin/user access model with explicit `admin`, `operator`, and `viewer` roles, enforce those permissions in the Rust backend, and provide safe account lifecycle controls without adding per-camera authorization yet.

## Domain terms

- **User**: human login account.
- **Role**: fixed permission bundle: `admin`, `operator`, or `viewer`.
- **Permission**: backend-enforced operation.
- **Display Key**: separate scoped read-only credential for `/display`; not a User.

## Role policy

### Admin

Can do everything, including:

- manage users, roles, passwords, and account status;
- manage cameras, camera groups, display keys, branding, storage, backups, actions, tuning, OCR models, and system settings;
- perform all operator and viewer actions.

### Operator

Can perform daily ALPR operations:

- view Live View, camera streams, camera status, History, snapshots, and reports;
- request second opinions and derived crops;
- verify/correct History records and replace anomaly labels;
- use character-review workflows;
- add, edit, delete, and import allowlist entries;
- export operational History/dataset data;
- change only the operator's own password.

Cannot manage users, cameras, camera groups, display keys, backups/restores, actions/gerbang, tuning, branding, storage, or OCR model/training settings.

### Viewer

Can only observe:

- Live View and camera streams;
- History, snapshots, and read-only History reports;
- read-only allowlist data;
- change only the viewer's own password.

Viewer cannot verify/correct records, alter anomaly labels, call mutating crop/annotation endpoints, modify allowlist data, export data, or access system settings.

### Display Key

Existing display keys remain separate from user roles. They remain scoped to their display/group and authorize only the existing read-only display endpoints. They cannot authenticate dashboard routes or mutate data.

## Compatibility and migration

- Add canonical `role TEXT NOT NULL` to `users`; valid values are lowercase `admin`, `operator`, and `viewer`.
- Existing `is_admin = 1` users migrate to `admin`.
- Existing non-admin users migrate to `operator` to preserve their current operational ability; newly created users default to `viewer` unless the admin selects another role.
- Keep the legacy `is_admin` database field during the migration for backup/import compatibility, but make `role` the source of truth in application authorization. Code that still needs the legacy field must derive it from `role` or keep both values synchronized.
- Add `active BOOLEAN NOT NULL DEFAULT 1`.
- Add `session_version INTEGER NOT NULL DEFAULT 0` for token revocation.
- Add a user-access audit table recording actor, target, action, details, and timestamp for account creation, role changes, password changes/resets, activation/deactivation, and failed privileged account operations.
- Existing display-key records and permissions are unchanged.

## Authentication and lifecycle

- Login must reject inactive users.
- JWTs include the canonical role and `session_version`; backend authorization reads the current user row and rejects a token whose session version is stale. The role claim is a UI hint, not the backend authority.
- Password changes and account disable/enable or role changes increment `session_version`, invalidating existing tokens for that account.
- New users created by an admin are marked `must_change_password = 1`; they may authenticate only to read and change their own password until the change succeeds.
- Password creation/change/reset requires at least 8 characters. Existing passwords are not revalidated until changed.
- Admin password reset sets a temporary password and `must_change_password = 1`; an operator/viewer can change only their own password.
- Deactivation replaces normal user deletion in the UI and API. The last active admin cannot be deactivated, and an admin cannot deactivate their own account.
- Existing deleted-user behavior remains safe: a deleted legacy account's token is rejected because the user lookup fails.

## Backend authorization boundaries

Keep public routes and display-key routes separate. Split the current authenticated route set into:

1. viewer-readable routes;
2. operator routes (admin + operator);
3. admin-only routes.

Authorization must be applied by route middleware or a shared permission helper, not by frontend visibility. At minimum:

- `/api/users`, user role/status endpoints, settings, camera CRUD, camera groups, display keys, backups/restores, custom actions, diagnostics, branding, storage, tuning, OCR training/model endpoints: **admin**;
- History verification, anomaly replacement, mutating crop/annotation workflows, allowlist writes/import, and operational exports: **admin + operator**;
- History reads, snapshots, streams, camera listing, read-only allowlist, and read-only reports: **admin + operator + viewer**;
- password change: authenticated user for self; admin for another user.

The existing `admin_middleware` becomes role-based. A reusable `operator_middleware` or permission guard must cover admin plus operator. Do not trust `is_admin` from a client or JWT alone.

## User Access UI

Replace the binary `Admin`/`User` selector with `Admin`/`Operator`/`Viewer` labels. The page must:

- show role and active state;
- create users with the least-privileged default (`Viewer`);
- allow admins to change a user's role;
- allow admins to activate/deactivate accounts instead of deleting them;
- allow an admin to issue a password reset and clearly mark the temporary-password requirement;
- keep self-protection messages for the last admin and self-deactivation;
- use an in-app form/dialog rather than `window.prompt` for password changes;
- show backend validation errors without exposing password material.

Non-admin users should not see the Settings tab or admin-only controls. Backend rejection remains authoritative if a stale frontend is used.

## Data and audit safety

- Role/status/password changes must be transactional with their audit entry where practical.
- Audit details must never contain plaintext passwords or password hashes.
- Backup/restore must include role, active state, must-change state, and session version, while preserving compatibility with older backups that contain only `is_admin`.
- No per-camera or per-group user permission is included in this phase.

## Acceptance criteria

1. A viewer cannot mutate History, anomalies, allowlist, crops, users, cameras, settings, or exports through direct API calls, even if the UI is bypassed.
2. An operator can complete the daily review and allowlist workflows but receives 403 for system administration endpoints.
3. An admin can create each role, change roles, reset passwords, and deactivate/reactivate users.
4. A newly created account is forced to change its temporary password before write access.
5. Disabling a user and changing a user's role/password invalidate existing tokens.
6. The last active admin cannot be deactivated or removed.
7. Display keys continue to access only their scoped display endpoints and cannot use dashboard mutation routes.
8. Backup/restore round-trips the new fields and accepts legacy user records.
9. Backend unit/integration tests cover permission boundaries, lifecycle guards, migration compatibility, and audit redaction.
10. Frontend tests cover role/status rendering and the user-management flows' validation/error states.
