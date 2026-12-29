# User Access Roles and Lifecycle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace binary admin/user access with backend-enforced Admin/Operator/Viewer roles, safe account lifecycle controls, and a matching User Access UI.

**Architecture:** Add a canonical role and account-state model beside the legacy `is_admin` column, then make backend middleware and route grouping authoritative. JWTs carry role/session version for the UI and revocation, but each request reloads the current user row. Keep Display Keys independent and scoped to read-only display routes.

**Tech Stack:** Rust/Axum, SQLite/sqlx migrations, Ed25519 JWT, bcrypt, React/TypeScript, TanStack Query, Orval-generated API client, Docker.

**Spec:** `docs/superpowers/specs/2026-12-29-user-access-design.md`

## Global Constraints

- Roles are exactly `admin`, `operator`, and `viewer`; do not add per-camera permissions in this phase.
- `role` is the authorization source of truth; `is_admin` remains only for legacy backup/import compatibility.
- Backend authorization must reject forbidden direct API calls; frontend hiding is not security.
- New accounts are created with `must_change_password = 1` and default to `viewer` unless an admin selects another role.
- Passwords and password hashes never enter audit details, API responses, logs, or backup error messages.
- Deactivation must not remove the last active admin or allow an admin to deactivate the current account.
- Display Keys remain separate read-only credentials and keep their existing endpoint scope.
- Preserve existing uncommitted feature work; only touch files required by this feature.
- Run Rust verification in the Docker command documented in `AGENTS.md`; native Windows linking is not the test path.

---

### Task 1: Add the role/account domain and SQLite migration

**Files:**
- Create: `backend/migrations/20261229120000_add_user_roles_access.sql`
- Create: `backend/src/auth/access.rs`
- Modify: `backend/src/auth/mod.rs`
- Modify: `backend/src/models.rs`
- Test: `backend/src/auth/access.rs` unit tests

**Interfaces:**
- Produces `UserRole::{Admin, Operator, Viewer}` with `parse`, `as_str`, and `is_admin`/`is_operator` helpers.
- Produces `AccessPermission` and `UserRole::allows(permission)` for route-level decisions.
- Extends `models::User` with `role`, `active`, and `session_version`, while retaining `is_admin` only where legacy serialization requires it.
- Extends `Claims` later with the same canonical role/session fields.

- [ ] **Step 1: Write failing role and permission tests**

Add tests that assert:

```rust
#[test]
fn parses_only_canonical_roles() {
    assert_eq!(UserRole::parse("admin"), Some(UserRole::Admin));
    assert_eq!(UserRole::parse("Operator"), Some(UserRole::Operator));
    assert_eq!(UserRole::parse("viewer"), Some(UserRole::Viewer));
    assert_eq!(UserRole::parse("user"), None);
}

#[test]
fn operator_can_review_but_not_configure() {
    assert!(UserRole::Operator.allows(AccessPermission::VerifyHistory));
    assert!(UserRole::Operator.allows(AccessPermission::ManageAllowList));
    assert!(!UserRole::Operator.allows(AccessPermission::ManageUsers));
    assert!(!UserRole::Operator.allows(AccessPermission::ManageSettings));
}

#[test]
fn viewer_is_read_only() {
    assert!(UserRole::Viewer.allows(AccessPermission::ViewHistory));
    assert!(UserRole::Viewer.allows(AccessPermission::ViewStream));
    assert!(!UserRole::Viewer.allows(AccessPermission::VerifyHistory));
    assert!(!UserRole::Viewer.allows(AccessPermission::ManageAllowList));
}
```

- [ ] **Step 2: Run the focused Rust test and verify it fails for the missing domain types**

Run inside the backend Docker test environment:

```bash
SQLX_OFFLINE=true cargo test --bin alpr_backend auth::access -- --nocapture
```

Expected: compilation failure because `UserRole`, `AccessPermission`, and their methods do not exist.

- [ ] **Step 3: Add the migration**

Create the migration with these effects:

```sql
ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE users ADD COLUMN active BOOLEAN NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN session_version INTEGER NOT NULL DEFAULT 0;

UPDATE users SET role = CASE WHEN is_admin = 1 THEN 'admin' ELSE 'operator' END;

CREATE TABLE user_access_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_user_id INTEGER,
    target_user_id INTEGER,
    action TEXT NOT NULL,
    details TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(actor_user_id) REFERENCES users(id) ON DELETE SET NULL,
    FOREIGN KEY(target_user_id) REFERENCES users(id) ON DELETE SET NULL
);
CREATE INDEX idx_user_access_audit_created_at ON user_access_audit(created_at DESC);
CREATE INDEX idx_user_access_audit_target ON user_access_audit(target_user_id, created_at DESC);
```

- [ ] **Step 4: Implement the minimal role/permission domain and update `User`**

Use lowercase storage values and make `role` authoritative. Keep `is_admin` in `User` temporarily so old SQL rows and backup code can be migrated without a broad unrelated rewrite; all new authorization checks must use `role`.

- [ ] **Step 5: Run the focused test and migration compile check**

Run the focused test again and then the full backend test command from `AGENTS.md`. Expected: role tests pass; unrelated pre-existing test failures are reported separately.

- [ ] **Step 6: Commit the domain slice**

```bash
git add backend/migrations/20261229120000_add_user_roles_access.sql backend/src/auth/access.rs backend/src/auth/mod.rs backend/src/models.rs
git commit -m "feat(auth): add role and account access domain"
```

---

### Task 2: Enforce account state, token versioning, and password lifecycle

**Files:**
- Modify: `backend/src/models.rs`
- Modify: `backend/src/handlers/users.rs`
- Modify: `backend/src/auth/middleware.rs`
- Modify: `backend/src/router.rs`
- Modify: `backend/src/main.rs` only if startup migration/bootstrap code requires it
- Test: `backend/src/handlers/users.rs` and `backend/src/auth/middleware.rs` unit tests

**Interfaces:**
- `Claims` contains `role: String` and `session_version: i64`, with serde defaults for old tokens.
- Add authenticated `GET /api/auth/me` so every user can obtain their own database id, username, role, active state, and password-change state without exposing the user list.
- `ChangePasswordPayload` accepts `new_password` and optional `force_change`; only an admin resetting another account may use `force_change`.
- New handlers expose `PATCH /api/users/{id}/role` and `PATCH /api/users/{id}/status`.
- Existing `PUT /api/users/{id}/password` remains the password endpoint; the frontend obtains the self id from `/api/auth/me`.
- Remove the normal hard-delete user route from the router; account removal in this phase is deactivation.

- [ ] **Step 1: Write failing pure validation tests**

Add tests for:

```rust
#[test]
fn rejects_short_new_passwords() {
    assert!(validate_new_password("short7").is_err());
    assert!(validate_new_password("long-enough").is_ok());
}

#[test]
fn new_user_defaults_to_viewer_and_must_change_password() {
    let user = new_user_record("operator1", "hash", UserRole::Viewer);
    assert_eq!(user.role, UserRole::Viewer);
    assert!(user.must_change_password);
    assert!(user.active);
}
```

- [ ] **Step 2: Run focused tests and observe the expected failures**

```bash
SQLX_OFFLINE=true cargo test --bin alpr_backend handlers::users -- --nocapture
```

Expected: failures for missing validation/default helpers.

- [ ] **Step 3: Implement user creation and password validation**

`create_user` must accept `role`, validate it, hash the password, insert `must_change_password = 1`, `active = 1`, and reject invalid usernames/roles/passwords with 400. The API response includes `role`, `active`, and `must_change_password` but never password data.

Use `bcrypt::hash` as existing code does; enforce the spec's minimum eight-character password for new/changed passwords only.

- [ ] **Step 4: Add audit helper and lifecycle handlers**

Add one private helper in `handlers/users.rs`:

```rust
async fn audit_user_access(
    db: &sqlx::SqlitePool,
    actor_user_id: Option<i64>,
    target_user_id: Option<i64>,
    action: &str,
    details: Option<&str>,
) -> Result<(), AppError>
```

It inserts only non-secret details. Use it for create, role change, password change/reset, activate/deactivate, and rejected self/last-admin guards where an actor exists.

Role changes and status changes increment `session_version`. Password changes increment it too. Deactivation sets `active = 0`; do not physically delete in the UI/API path. Preserve the last-active-admin guard and add the self-deactivation guard.

- [ ] **Step 5: Add the current-user endpoint and update login/auth middleware**

Add `GET /api/auth/me` to the authenticated self-service routes. It returns only the current user's id, username, role, active state, and must-change state.

Login loads `active`, `role`, `session_version`, and `must_change_password`. It rejects inactive users before issuing a token and includes role/session version in claims.

`auth_middleware` reloads the user by username, rejects inactive users, and rejects a token whose session version differs. `admin_middleware` uses `role == admin`. Add an operator middleware that accepts admin or operator.

When `must_change_password` is true, continue allowing GET and the account's own password endpoint only; reject all other writes.

- [ ] **Step 6: Run focused tests, then full backend tests**

Run the focused tests, then the Docker command from `AGENTS.md`. Expected: lifecycle tests pass and the build catches all old `User`/`Claims` initializers that need explicit role/state fields.

- [ ] **Step 7: Commit the lifecycle slice**

```bash
git add backend/src/models.rs backend/src/handlers/users.rs backend/src/auth/middleware.rs backend/src/router.rs backend/src/main.rs
git commit -m "feat(auth): enforce user lifecycle and token revocation"
```

---

### Task 3: Split API route authorization into viewer/operator/admin boundaries

**Files:**
- Modify: `backend/src/router.rs`
- Modify: `backend/src/auth/middleware.rs`
- Modify: `backend/src/handlers/cameras.rs`
- Modify: `backend/src/handlers/character_annotations.rs`
- Modify: `backend/src/handlers/history_anomalies.rs`
- Modify: `backend/src/handlers/users.rs`
- Modify: other handler files only where an existing inline `is_admin` check is found by `rg`
- Test: `backend/src/auth/access.rs` and route-level handler tests where available

**Interfaces:**
- `viewer_routes` contains read-only history/snapshot/stream/camera-list/read-only allowlist/report endpoints.
- `operator_routes` contains viewer routes plus verification, anomaly writes, operational crop/annotation writes, allowlist writes/import, and operational exports.
- `admin_routes` contains system settings and user/security management.

- [ ] **Step 1: Write failing permission-matrix tests**

Extend the access tests with the complete boundary:

```rust
#[test]
fn role_matrix_matches_the_spec() {
    for permission in [AccessPermission::ViewHistory, AccessPermission::ViewStream] {
        assert!(UserRole::Viewer.allows(permission));
        assert!(UserRole::Operator.allows(permission));
        assert!(UserRole::Admin.allows(permission));
    }
    for permission in [
        AccessPermission::VerifyHistory,
        AccessPermission::ManageAllowList,
        AccessPermission::ExportOperationalData,
    ] {
        assert!(!UserRole::Viewer.allows(permission));
        assert!(UserRole::Operator.allows(permission));
        assert!(UserRole::Admin.allows(permission));
    }
    for permission in [
        AccessPermission::ManageUsers,
        AccessPermission::ManageCameras,
        AccessPermission::ManageSettings,
        AccessPermission::ManageModels,
        AccessPermission::ManageBackups,
    ] {
        assert!(!UserRole::Viewer.allows(permission));
        assert!(!UserRole::Operator.allows(permission));
        assert!(UserRole::Admin.allows(permission));
    }
}
```

- [ ] **Step 2: Run the matrix tests and verify the missing boundaries fail**

```bash
SQLX_OFFLINE=true cargo test --bin alpr_backend auth::access -- --nocapture
```

- [ ] **Step 3: Rebuild `router.rs` route groups**

Keep public routes unchanged. Apply `auth_middleware` to all authenticated routes, then put routes into the three role groups. Place `GET /api/auth/me` and `change_password` in the authenticated self-service group. Remove `DELETE /api/users/{id}` from the public router; expose only role and active-status changes for account administration. Do not put Display Key routes behind user-role middleware.

At minimum, classify:

- viewer: history GET/similar/search, snapshots, camera listing, MJPEG stream, read-only allowlist, read-only reports;
- operator: verify/correct, anomaly replacement, second opinion/derived crop, operational annotation actions, allowlist mutations/import, dataset/history exports;
- admin: user/role/status routes, camera CRUD, settings, actions, backup/restore, camera groups, display keys, branding, diagnostics, OCR training/model routes.

- [ ] **Step 4: Replace inline admin checks with role checks**

Update camera URL redaction and character-annotation guards to use the canonical role. Keep specialized annotation behavior explicitly admin-only if the spec's operator list does not include that action; do not accidentally broaden it while removing `is_admin` checks.

- [ ] **Step 5: Add direct API boundary tests or test helpers for every group**

Where handlers already have tests, add a non-admin forbidden case. Where route construction is difficult to unit-test, use the pure permission matrix plus the API acceptance script in Task 7 as the integration proof.

- [ ] **Step 6: Run the full backend test suite and commit**

```bash
SQLX_OFFLINE=true cargo test --bin alpr_backend

git add backend/src/router.rs backend/src/auth backend/src/handlers
git commit -m "feat(auth): enforce viewer operator and admin routes"
```

---

### Task 4: Make backup/restore round-trip role and account state

**Files:**
- Modify: `backend/src/backup/config.rs`
- Modify: `backend/src/handlers/backup.rs` only if format/version validation needs updates
- Test: `backend/src/backup/config.rs` existing unit-test module

**Interfaces:**
- `ConfigUser` includes `role`, `active`, `must_change_password`, and `session_version`.
- Export writes format version 2.
- Restore accepts format version 1 and 2; version 1 derives role from `is_admin`, active defaults true, and session version defaults zero.

- [ ] **Step 1: Write failing serialization/restore compatibility tests**

Add tests that construct a version-2 snapshot with an operator and disabled viewer, serialize it, and assert the fields survive. Add a version-1 JSON fixture without role/active/session fields and assert restore normalization derives `admin` from `is_admin`.

- [ ] **Step 2: Run the focused backup tests and confirm failure**

```bash
SQLX_OFFLINE=true cargo test --bin alpr_backend backup::config -- --nocapture
```

- [ ] **Step 3: Implement export/restore fields and compatibility defaults**

Update the explicit SELECT and INSERT statements; do not use `SELECT *` for backup data. Do not include password hashes in new logs or errors, but preserve encrypted/hash values in the backup because account restoration requires them.

- [ ] **Step 4: Run backup tests and the complete backend suite**

- [ ] **Step 5: Commit**

```bash
git add backend/src/backup/config.rs backend/src/handlers/backup.rs
git commit -m "feat(backup): preserve user roles and account state"
```

---

### Task 5: Update generated API types and frontend auth state

**Files:**
- Modify: `backend/src/models.rs` OpenAPI schemas as needed
- Modify: `frontend/lib/rust_api/schema.ts` via Orval generation, not hand-edited where possible
- Modify: `frontend/src/store/useAuthStore.ts`
- Modify: `frontend/src/App.tsx`
- Create: `frontend/src/components/ChangePasswordDialog.tsx`
- Test: `frontend/lib/auth-access-utils.test.ts`
- Create: `frontend/lib/auth-access-utils.ts`

**Interfaces:**
- Frontend canonical role type: `'admin' | 'operator' | 'viewer'`.
- Auth store exposes `role`, `isAdmin`, `isOperator`, and `isViewer` derived from the token.
- `auth-access-utils.ts` exports pure helpers used by tests and UI, for example `roleLabel` and `canManageSettings`.

- [ ] **Step 1: Write failing frontend role/helper tests**

```ts
import test from 'node:test';
import assert from 'node:assert/strict';
import { canManageSettings, roleLabel } from './auth-access-utils';

test('only admin can manage settings', () => {
  assert.equal(canManageSettings('admin'), true);
  assert.equal(canManageSettings('operator'), false);
  assert.equal(canManageSettings('viewer'), false);
});

test('labels roles for the user access UI', () => {
  assert.equal(roleLabel('admin'), 'Admin');
  assert.equal(roleLabel('operator'), 'Operator');
  assert.equal(roleLabel('viewer'), 'Viewer');
});
```

- [ ] **Step 2: Run the focused Node test and verify it fails**

```bash
node --experimental-strip-types --test frontend/lib/auth-access-utils.test.ts
```

- [ ] **Step 3: Regenerate the Orval client after backend OpenAPI changes**

With the backend API available:

```bash
cd frontend
npx orval --config orval.config.ts
```

Verify the generated types expose `role`, `active`, `must_change_password`, role/status payloads, and the password reset payload.

- [ ] **Step 4: Implement the auth store role state and pure helpers**

Read `role` from the JWT, fall back to `is_admin` for old tokens (`admin` if true, `operator` otherwise), and keep the current `isAdmin` compatibility property. Clear role on logout.

- [ ] **Step 5: Add the self-service password dialog**

Add a header action available to all authenticated users. It loads `/api/auth/me` and calls the existing password endpoint with the returned current-user ID. Validate eight characters client-side, show server errors, clear fields after success, and never use `window.prompt`.

- [ ] **Step 6: Update App navigation**

Keep Settings/admin tabs hidden for non-admin roles. Keep Live View, History, and Allowlist available according to the role policy; do not rely on this for security.

- [ ] **Step 7: Run focused frontend tests and build**

```bash
node --experimental-strip-types --test frontend/lib/auth-access-utils.test.ts
cd frontend && npm run build
```

- [ ] **Step 8: Commit**

```bash
git add frontend/lib/rust_api/schema.ts frontend/src/store/useAuthStore.ts frontend/src/App.tsx frontend/src/components/ChangePasswordDialog.tsx frontend/lib/auth-access-utils.ts frontend/lib/auth-access-utils.test.ts

git commit -m "feat(ui): expose role-aware account access"
```

---

### Task 6: Replace User Management with role/status/reset workflows

**Files:**
- Modify: `frontend/src/components/settings/UserManagement.tsx`
- Modify: `frontend/src/components/Settings.tsx` only if the section title/help changes
- Test: `frontend/lib/user-access-utils.test.ts`
- Create: `frontend/lib/user-access-utils.ts`

**Interfaces:**
- User list rows render username, role, active state, and must-change state.
- Admin actions call create, role update, status update, and password reset mutations.
- The create form defaults to Viewer and explicitly sends `role`.

- [ ] **Step 1: Write failing pure UI-state tests**

Cover least-privilege default, display labels, and disabling the last active admin/self guard messages. Keep these tests independent of React rendering, matching the repository's existing Node test style.

- [ ] **Step 2: Run focused tests and verify failure**

```bash
node --experimental-strip-types --test frontend/lib/user-access-utils.test.ts
```

- [ ] **Step 3: Implement the role/status/reset UI**

Replace the `Admin`/`User` select with `Admin`/`Operator`/`Viewer`, default Viewer, add role/status controls, and replace Delete with Disable/Enable. Add confirmation for deactivation and reset. Display “wajib ganti password” when returned by the API. Use an in-app modal/form for password reset.

- [ ] **Step 4: Run focused tests and frontend build**

```bash
node --experimental-strip-types --test frontend/lib/user-access-utils.test.ts
cd frontend && npm run build
```

- [ ] **Step 5: Commit**

```bash
git add frontend/src/components/settings/UserManagement.tsx frontend/src/components/Settings.tsx frontend/lib/user-access-utils.ts frontend/lib/user-access-utils.test.ts
git commit -m "feat(ui): manage user roles and account status"
```

---

### Task 7: Run API acceptance tests and deploy safely

**Files:**
- Create: `tools/test_user_access.py`
- Modify: `docs/SPRINT_STATUS.md` or the project status document only if the repository convention requires recording the completed feature

**Interfaces:**
- Test script creates temporary admin/operator/viewer users through the database only when needed, logs in through the official API, checks allowed/forbidden endpoints, and cleans up all temporary users.
- It must never call real custom actions or gate/webhook endpoints.

- [ ] **Step 1: Write the failing acceptance script**

The script must verify at least:

- viewer can GET `/api/history` and `/api/cameras`;
- viewer receives 403 for `PATCH /api/history/{id}/verify`, allowlist mutation, and `/api/settings/tuning`;
- operator can verify a disposable history row and manage a disposable allowlist entry;
- operator receives 403 for `/api/cameras` mutation, `/api/users`, and tuning;
- admin can create/list users, change role/status, and reset a password;
- disabled user and stale session version cannot use authenticated routes;
- Display Key behavior remains unchanged.

- [ ] **Step 2: Run it against a disposable test user/database setup**

Use the temporary-user and cleanup patterns in `AGENTS.md`. Disable custom actions before any camera/API test and remove all `uji_%` users and temporary allowlist/history records after the run.

- [ ] **Step 3: Build and recreate the backend/frontend containers**

```bash
docker compose build backend frontend
docker compose up -d backend frontend
docker compose restart frontend
curl -fsS http://localhost:8888/api/health
```

Expected: health `ok`, four active cameras, zero offline/stale.

- [ ] **Step 4: Verify deployment behavior**

Check that existing admin can log in, the User Access page loads, a new Viewer is forced to change its temporary password, and `/display` with an existing Display Key still works. Do not change the active OCR model as part of this feature.

- [ ] **Step 5: Run final verification**

```bash
node --experimental-strip-types --test frontend/lib/auth-access-utils.test.ts frontend/lib/user-access-utils.test.ts
cd frontend && npm run build
```

Run the Docker Rust tests again and inspect `git diff --check` plus `git status`.

- [ ] **Step 6: Commit the acceptance script and docs**

```bash
git add tools/test_user_access.py docs/SPRINT_STATUS.md
git commit -m "test(auth): verify role access boundaries"
```

## Verification checklist

- [ ] Role/permission unit tests pass.
- [ ] Migration applies to the existing SQLite volume without losing users.
- [ ] Viewer/operator/admin direct API boundaries are enforced.
- [ ] Passwords are never logged or returned.
- [ ] New users are forced to change the temporary password.
- [ ] Status/role/password changes revoke old sessions.
- [ ] Last-active-admin and self-deactivation guards work.
- [ ] Backup export/restore handles version 1 and version 2 user records.
- [ ] Frontend role/status UI and password dialogs build successfully.
- [ ] API acceptance cleanup leaves no temporary users or active test actions.
- [ ] Health remains `ok` after deployment.
