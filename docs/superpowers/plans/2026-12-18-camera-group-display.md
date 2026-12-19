# Camera Group Read-Only Display Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add many-to-many camera groups and public, read-only realtime display pages that show deduplicated confirmed ALPR events with rectified crops.

**Architecture:** Store groups, camera membership, hashed display tokens, and bounded group events in SQLite. Fan out persisted confirmed plate reads to every matching group through a bounded realtime channel; the public display uses token-authenticated REST catch-up plus the existing websocket/event mechanism. Add a standalone React display route with no mutation controls.

**Tech Stack:** Rust/Axum, SQLx SQLite, existing websocket/broadcast infrastructure, React/Vite, TypeScript, existing image serving and frontend UI components.

**Spec:** `docs/superpowers/specs/2026-12-18-camera-group-display-design.md`

## Global Constraints

- A camera may belong to multiple groups.
- Public display URLs require an unguessable revocable token and no login.
- Display pages are read-only and cannot control gates, cameras, or plate data.
- Only finalized `CONFIRMED` events are displayed by default.
- Deduplicate per group and plate for 30 seconds; duplicate images are not broadcast again.
- Rectified crop is preferred; missing crop falls back to available snapshot or text-only event.
- Public endpoints return bounded safe fields and never credentials.
- A slow display subscriber must not block LPR processing.

---

### Task 1: Database schema and domain types

**Files:**
- Create: `backend/migrations/20261218130000_add_camera_groups.sql`
- Modify: `backend/src/models.rs`
- Modify: `backend/src/cameras.rs` or existing camera query helpers
- Test: `backend/src/models.rs` unit tests for slug/token-safe validation where appropriate

**Interfaces:**
- Produce tables `camera_groups`, `camera_group_members`, and `group_display_events`.
- Produce Rust types `CameraGroup`, `CameraGroupMember`, and `GroupDisplayEvent` with SQLx/serde mappings.
- Enforce unique `(group_id, camera_id)` and unique group slug.

- [ ] Add the migration with foreign keys, timestamps, enabled flag, token hash, and indexes on membership and `(group_id, dedupe_key, created_at)`.
- [ ] Add bounded validation helpers for group names/slugs and public display event fields.
- [ ] Add tests for duplicate membership rejection and slug validation.
- [ ] Run the migration-focused test/SQL validation available in the repository.
- [ ] Commit: `feat: add camera group display schema`.

### Task 2: Token generation and authenticated group repository

**Files:**
- Create: `backend/src/display_groups.rs`
- Modify: `backend/src/state.rs`
- Modify: `backend/src/router.rs`
- Test: `backend/src/display_groups.rs`

**Interfaces:**
- `create_display_token() -> (String, String)` returns raw token and hash.
- `hash_display_token(token: &str) -> String` uses a cryptographic one-way hash.
- `verify_display_token(raw: &str, hash: &str) -> bool` uses constant-time comparison.
- Repository methods create/list/update groups, assign/remove camera membership, regenerate tokens, and resolve a group by slug plus raw token.

- [ ] Use the project’s existing crypto dependency/pattern; do not persist raw display tokens.
- [ ] Return the raw token only on create/regenerate responses.
- [ ] Make invalid token and missing group indistinguishable to public callers.
- [ ] Test valid token, invalid token, regenerated token invalidating the old token, and duplicate membership.
- [ ] Commit: `feat: add camera group repository and display tokens`.

### Task 3: Admin API for groups and camera membership

**Files:**
- Create: `backend/src/handlers/camera_groups.rs`
- Modify: `backend/src/router.rs`
- Modify: `backend/src/openapi.rs` if route registration requires it
- Test: `backend/src/handlers/camera_groups.rs`

**Interfaces:**
- Authenticated endpoints:
  - `GET /api/camera-groups`
  - `POST /api/camera-groups`
  - `PATCH /api/camera-groups/:id`
  - `DELETE /api/camera-groups/:id`
  - `POST /api/camera-groups/:id/cameras/:camera_id`
  - `DELETE /api/camera-groups/:id/cameras/:camera_id`
  - `POST /api/camera-groups/:id/regenerate-token`
- Responses include group, assigned cameras, and display URL only for authenticated administrators.

- [ ] Validate name, slug, camera existence, and enabled state at the boundary.
- [ ] Keep deletion safe: remove membership/events according to foreign-key policy, never delete plate reads or evidence files.
- [ ] Test CRUD, membership fan-out setup, authorization, and token regeneration.
- [ ] Commit: `feat: add camera group management API`.

### Task 4: Group event fan-out and 30-second deduplication

**Files:**
- Create: `backend/src/lpr/group_display.rs`
- Modify: `backend/src/lpr/system.rs`
- Modify: `backend/src/main.rs` or `backend/src/state.rs` to initialize the broker
- Test: `backend/src/lpr/group_display.rs`

**Interfaces:**
- `GroupDisplayBroker::publish(read: &PlateRead, db: &Pool<Sqlite>) -> ...`.
- `GroupDisplayBroker::subscribe(group_id: i64) -> broadcast::Receiver<GroupDisplayEvent>`.
- `load_recent_events(group_id, since, limit) -> Vec<GroupDisplayEvent>`.
- Deduplication key is normalized plate per group, with a 30-second window.

- [ ] Publish only after a confirmed plate read has been persisted and only for enabled groups containing `camera_id`.
- [ ] Store one bounded event row per non-duplicate group event with preferred rectified crop path.
- [ ] Do not block persistence or gate/webhook tasks on a slow subscriber; use bounded broadcast and log dropped subscribers.
- [ ] On duplicate, suppress a new broadcast/image and update only last-seen metadata if needed.
- [ ] Add tests for same plate/same group suppression, same plate/different groups fan-out, same plate/different cameras in one group suppression, and different plates passing.
- [ ] Commit: `feat: fan out deduplicated group display events`.

### Task 5: Public display REST and realtime endpoints

**Files:**
- Create: `backend/src/handlers/display.rs`
- Modify: `backend/src/router.rs`
- Modify: `backend/src/lpr/group_display.rs`
- Test: `backend/src/handlers/display.rs`

**Interfaces:**
- `GET /api/display/groups/:slug?token=...` returns bounded group metadata.
- `GET /api/display/groups/:slug/events?token=...&since=...&limit=...` returns recent safe events.
- `GET /api/display/groups/:slug/stream?token=...` provides SSE or the repository’s existing websocket-compatible subscription.

- [ ] Validate token before revealing group data.
- [ ] Clamp event limit and since cursor; never accept filesystem paths from the client.
- [ ] Return image references through existing safe snapshot serving behavior.
- [ ] Send keepalive/reconnect-friendly events and close cleanly when the receiver is dropped.
- [ ] Test invalid token, bounded history, cursor catch-up, and live event delivery.
- [ ] Commit: `feat: expose public camera group display API`.

### Task 6: Admin group settings UI

**Files:**
- Create: `frontend/src/components/settings/CameraGroupsSettings.tsx`
- Modify: `frontend/src/components/settings/Settings.tsx`
- Modify: `frontend/lib/rust_api/schema.ts`
- Test: `frontend/src/components/settings/CameraGroupsSettings.test.tsx`

**Interfaces:**
- List groups and assigned cameras.
- Create/edit/delete group.
- Assign/remove cameras.
- Copy display URL.
- Regenerate display token with explicit confirmation.

- [ ] Follow existing settings components and API client patterns.
- [ ] Never render the raw token after the API response is dismissed unless the user copies the newly generated URL.
- [ ] Show clear warning that anyone with the URL can view the display.
- [ ] Test rendering, camera assignment, copy URL, and regeneration confirmation.
- [ ] Commit: `feat: manage camera groups in settings`.

### Task 7: Read-only chat-style display page

**Files:**
- Create: `frontend/src/pages/CameraGroupDisplay.tsx`
- Create: `frontend/src/lib/camera-group-display.ts`
- Modify: `frontend/src/App.tsx`
- Modify: `frontend/src/App.css`
- Test: `frontend/src/pages/CameraGroupDisplay.test.tsx`

**Interfaces:**
- Route `/display/group/:slug` reads the `token` query parameter.
- REST client loads metadata/history; realtime client subscribes and reconnects with exponential backoff.
- Display event shape contains plate, confidence, status, camera, timestamp, and image reference.

- [ ] Render newest events in a bounded chat-like list with rectified crop as primary image.
- [ ] Include connection state (`connected`, `reconnecting`, `offline`) and last update time.
- [ ] Keep the page strictly read-only: no input, reply, gate, edit, or camera-control action.
- [ ] Avoid duplicate client messages when reconnect catch-up overlaps live events by event ID.
- [ ] Test token-missing state, event rendering, deduped reconnect, bounded list, and absence of mutation controls.
- [ ] Commit: `feat: add read-only camera group display`.

### Task 8: Retention, integration verification, and documentation

**Files:**
- Modify: `backend/src/lpr/services/db.rs`
- Modify: `README.md` or `docs/FIELD_TEST.md`
- Create: `docs/CAMERA_GROUP_DISPLAY.md`
- Test: existing backend/frontend test suites and manual browser verification

- [ ] Include group display event files in cleanup protection/deletion without deleting the underlying plate read evidence.
- [ ] Add operator instructions for creating `Timbangan 1`, assigning cameras, copying the URL, and regenerating access.
- [ ] Run frontend tests/build, Python tests unaffected by this feature, and Docker backend build using a reduced build context if needed.
- [ ] Verify two cameras assigned to one group produce one deduplicated display message within 30 seconds.
- [ ] Verify one camera assigned to two groups produces one event on each display.
- [ ] Verify reconnect catch-up and missing-image text fallback.
- [ ] Commit: `docs: document camera group displays`.

## Final verification commands

```bash
cd backend && cargo test
cd ../frontend && npm run test -- --run && npm run build
cd .. && git diff --check
```

Native Windows Rust linking may remain blocked by the existing `link.exe` environment issue; Docker build is the release verification path.
