# Camera Group Read-Only Display Design

## Goal

Provide public, read-only display pages for operator teams. Each page represents a camera group such as `Timbangan 1`, receives finalized ALPR events in realtime, and presents them in a chat-like interface similar to Telegram notifications without reply or control actions.

## Requirements

- A camera may belong to multiple groups.
- A group has a display name, stable slug, and revocable public display token.
- Display URLs require no application login; possession of the unguessable token grants read-only access.
- Events arrive without a page refresh through the existing realtime backend channel, with polling fallback.
- Default events are finalized voting results (`CONFIRMED`) and include plate, confidence/status, event time, source camera, and the rectified crop image when available.
- The same plate is deduplicated per group for 30 seconds. A repeated event during that window does not send another image/message.
- Display pages have no reply, gate, camera-control, or data-edit capabilities.

## Data model

Add:

- `camera_groups(id, name, slug, display_token_hash, enabled, created_at, updated_at)`.
- `camera_group_members(group_id, camera_id, UNIQUE(group_id, camera_id))`.
- `group_display_events(id, group_id, plate_read_id, plate, camera_id, confidence, detection_status, crop_path, occurred_at, dedupe_key, created_at)`.

The token is returned only when an administrator creates or regenerates a display URL. Store a cryptographic hash, never the raw token. Regeneration invalidates the old URL.

## Event flow

1. A confirmed `PlateRead` is persisted with its preferred rectified crop.
2. The group event broker finds all enabled groups containing the event camera.
3. For each group, it checks a recent dedupe record keyed by normalized group and plate within 30 seconds.
4. If no recent match exists, it records a group display event and broadcasts it to subscribers of that group.
5. If a duplicate exists, it does not broadcast another image. The existing event may update its last-seen timestamp/source camera without creating a new message.
6. Reconnects use `GET /api/display/groups/:slug/events?token=...&since=...` to catch up; the realtime channel remains an optimization rather than the source of truth.

Unconfirmed/uncertain reads are excluded by default to keep the display useful for transactions. The backend may expose status in the event payload but must not expose credentials or control endpoints.

## API and realtime

Public read-only endpoints:

- `GET /api/display/groups/:slug` — validates token and returns group display metadata.
- `GET /api/display/groups/:slug/events` — validates token and returns bounded recent events, with optional `since` cursor.
- WebSocket/SSE subscription scoped to the validated group token.

Admin endpoints manage groups, camera membership, enablement, and token regeneration. These remain authenticated and separate from public display routes.

Use the existing backend broadcast/event patterns where possible. Public display responses must use safe, bounded fields and server-side path handling for images.

## Frontend

Add a route/page separate from the authenticated dashboard:

- dark/light neutral display layout;
- newest event at the bottom or top consistently;
- rectified crop as the primary image, with original unavailable by default;
- plate text, confidence, status, camera, and timestamp;
- connection indicator and reconnect state;
- bounded history to avoid unbounded browser memory;
- no input box, reply button, or mutation action.

Add authenticated settings UI for creating groups, assigning cameras, copying the display URL, and regenerating its token.

## Failure handling

- Invalid/expired token returns 401/404 without revealing whether the group exists.
- Missing crop falls back to the available snapshot or a text-only event.
- WebSocket disconnect shows stale/offline state and retries with backoff.
- A slow subscriber cannot block LPR processing; broadcasts use bounded channels and reconnect catch-up.
- Dedupe storage is bounded by retention and must not affect gate/webhook execution.

## Testing

- Migration and unique membership tests.
- Token validation and regeneration tests.
- Camera-to-multiple-group fan-out test.
- 30-second per-group plate deduplication test, including the same plate from different cameras.
- Reconnect/catch-up cursor test.
- Frontend display rendering and read-only interaction test.
- Browser click-through with two cameras assigned to one group.

## Scope exclusions

- No chat replies.
- No gate controls.
- No user accounts for display viewers.
- No separate notification provider.
- No change to Telegram/webhook behavior.
