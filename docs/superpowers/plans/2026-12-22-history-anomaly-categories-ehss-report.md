# History Anomaly Categories and EHSS Report Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add configurable, multi-select History anomaly tags and a downloadable standalone HTML EHSS report containing full-frame photos and preferred plate crops, without changing verification state.

**Architecture:** Store category definitions and History-to-category marks in new SQLite tables. Keep category administration in Settings and marking/filtering in History; build the report from all marked records matching its own filters, embedding validated image files in HTML with print CSS.

**Tech Stack:** Rust, Axum, SQLx/SQLite, utoipa, React, TypeScript, Axios, existing base64 dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-history-anomaly-categories-ehss-report-design.md`

## Global Constraints

- Anomaly marks must not write `is_correct`, `corrected_plate`, `verification_status`, or verification timestamps.
- A History record can have multiple categories.
- Category management is admin-only; marking, viewing categories, and report generation require authentication.
- Deactivate used categories instead of deleting them; preserve existing marks and labels.
- Reports include all marked records matching date, camera, category, and plate-search filters, not just the visible page; verification status is not a report filter.
- The report is one offline-readable HTML attachment with embedded `snapshot_image` and preferred plate crop (`plate_crop`, falling back to `plate_crop_original`); missing images must not fail the entire report.
- Do not add a top-level page, public share URL, direct PDF engine, saved-report workflow, or OCR/model behavior changes.
- Escape user-controlled HTML and validate every stored image filename before reading it.

---

## File map

- Create `backend/migrations/20261222100000_add_history_anomalies.sql`: category and many-to-many mark tables plus lookup indexes.
- Create `.gitattributes`: pin only the new SQLx migration file to LF so Windows `core.autocrlf` cannot change its embedded checksum.
- Create `backend/src/handlers/history_anomalies.rs`: category CRUD, mark replacement, report summary/download endpoints, HTML rendering, and focused SQLite tests.
- Modify `backend/src/handlers/mod.rs` and `backend/src/router.rs`: register and protect the endpoints using existing auth/admin route layers.
- Modify `backend/src/models.rs`: `AnomalyCategory` response type and default-empty anomaly categories on `PlateRead`.
- Modify `backend/src/handlers/plates.rs`: category filter and batched mark enrichment for paginated History.
- Create `frontend/src/components/settings/AnomalyCategoriesSettings.tsx`: admin category setup.
- Create `frontend/src/components/HistoryAnomalyTags.tsx`: multi-select mark control for one History item.
- Create `frontend/src/components/AnomalyReportDialog.tsx`: matching-count preview and standalone HTML download.
- Modify `frontend/src/components/Settings.tsx`, `frontend/src/components/History.tsx`, and `frontend/src/App.tsx`: navigation, row controls, category filter, and report flow.
- Keep new API request/response types local to the new UI components; do not hand-edit the generated `frontend/lib/rust_api/schema.ts`.

## Task 1: Persist and manage anomaly categories

**Files:**
- Create: `backend/migrations/20261222100000_add_history_anomalies.sql`
- Create: `backend/src/handlers/history_anomalies.rs`
- Modify: `backend/src/models.rs`
- Modify: `backend/src/handlers/mod.rs`
- Modify: `backend/src/router.rs`

**Interfaces:**
- `AnomalyCategory { id: i64, name: String, is_active: bool }` in `models.rs`, deriving `Serialize`, `Deserialize`, `ToSchema`, and `Clone`.
- `POST /api/anomaly-categories` with `{ name: String }` (admin)
- `PATCH /api/anomaly-categories/{id}` with `{ name?: String, is_active?: bool }` (admin)
- `GET /api/anomaly-categories` returns active and inactive categories (authenticated)
- Category names are trimmed, non-empty, at most 80 characters, and unique case-insensitively.

- [x] **Step 1: Write the failing SQLite test** for category normalization and list output:

```rust
#[tokio::test]
async fn create_category_trims_name_and_lists_active_category() {
    let pool = test_db().await;
    let category = create_category(&pool, "  Plat tertutup lampu  ").await.unwrap();
    assert_eq!(category.name, "Plat tertutup lampu");
    assert!(category.is_active);
    assert_eq!(list_categories(&pool).await.unwrap(), vec![category]);
}
```

Add tests for case-insensitive duplicate names, empty/overlong names, and deactivation retaining an existing association.
- [x] **Step 2: Run the focused backend test** with `SQLX_OFFLINE=true cargo test --locked handlers::history_anomalies::tests::create_category_trims_name_and_lists_active_category -- --nocapture`; confirm it fails before implementation.
- [x] **Step 3: Add the migration and pin its line endings.** Create `history_anomaly_categories(id, name, is_active, created_at)` and `plate_read_anomalies(plate_read_id, category_id)` with cascading deletion only from `plate_reads`, category references retained, a composite primary key, and indexes beginning with `category_id` and `plate_read_id`. Add `backend/migrations/20261222100000_add_history_anomalies.sql text eol=lf` to `.gitattributes`; verify `git check-attr eol -- backend/migrations/20261222100000_add_history_anomalies.sql` reports `lf` and the worktree file contains no CRLF.
- [x] **Step 4: Add `AnomalyCategory` to `models.rs` and implement category handlers/validation.** Use parameterized SQL, trim names, cap them at 80 characters, preserve used rows on deactivation, and map unique-name conflicts to a clear 400 response.
- [x] **Step 5: Register the handlers.** Put category listing in authenticated routes and create/patch in existing admin routes.
- [x] **Step 6: Run the focused category tests and `git diff --check`.**

## Task 2: Mark History records and filter/enrich History responses

**Files:**
- Modify: `backend/src/models.rs`
- Modify: `backend/src/handlers/history_anomalies.rs`
- Modify: `backend/src/handlers/plates.rs`

**Interfaces:**
- `PUT /api/history/{id}/anomalies` with `{ category_ids: number[] }`; it replaces the marks for that History record and returns the resulting category list.
- `GET /api/history?anomaly_category_id=<id>` filters by a category while retaining existing History filters and pagination.
- `PlateRead.anomaly_categories` is default-empty for database queries and realtime events that do not enrich marks (`#[sqlx(skip)]` avoids treating this response-only field as a database column).

- [x] **Step 1: Write a failing test** that seeds `is_correct = 0`, `corrected_plate = 'B1234XYZ'`, and `verification_status = 'CORRECTED'`, calls `replace_anomaly_marks`, then asserts those values are unchanged and both category IDs are returned.
- [x] **Step 2: Add a failing History filter test** covering category-filtered count/items while preserving existing date, camera, and status filters.
- [x] **Step 3: Add `#[sqlx(skip)]`/`#[serde(default)] anomaly_categories: Vec<AnomalyCategory>` to `PlateRead`, so existing SQL `FromRow` call sites default to an empty list.
- [x] **Step 4: Implement transactional mark replacement.** Deduplicate submitted IDs, require all IDs to exist, accept inactive IDs only when already attached to that same History record, and never update `plate_reads` verification columns.
- [x] **Step 5: Add the category predicate to both count and item SQL in `get_history_handler`.** After pagination, fetch all marks for the returned IDs in one query and populate each `PlateRead` (no per-row query).
- [x] **Step 6: Run focused backend tests and the existing plate-handler tests.**

## Task 3: Add category setup and marking/filter controls in the UI

**Files:**
- Create: `frontend/src/components/settings/AnomalyCategoriesSettings.tsx`
- Create: `frontend/src/components/HistoryAnomalyTags.tsx`
- Modify: `frontend/src/components/Settings.tsx`
- Modify: `frontend/src/components/History.tsx`
- Modify: `frontend/src/App.tsx`

**Interfaces:**
- Settings exposes create, rename, and deactivate actions; inactive categories remain visible as inactive.
- History displays existing tags, offers active categories for new marks, and preserves already-attached inactive tags unless the user explicitly removes them.
- App passes an optional anomaly-category ID in History query params and resets to page 1 when the filter changes.

- [x] **Step 1: Implement the Settings category component** with local typed Axios calls to `/api/anomaly-categories`, empty/loading/error states, and controls for create, rename, and deactivate.
- [x] **Step 2: Add it to the existing Settings section list** with a clear “Kategori Anomali” label; leave admin gating to the existing Settings page.
- [x] **Step 3: Implement the History tag picker**; load categories once at the History level, pass them into each picker, submit the complete selected ID set with `PUT /api/history/{id}/anomalies`, and call the existing reload callback on success.
- [x] **Step 4: Add the anomaly category filter to History and App.** Include the optional parameter in the inferred query-param object (Axios already serializes the additional field); do not change status-filter behavior.
- [x] **Step 5: Place tags/marking controls in both desktop and mobile History rows.** Keep verification buttons in their existing component and do not call verification endpoints from anomaly controls.
- [x] **Step 6: Run `npm --prefix frontend run build`; correct all TypeScript errors.**

## Task 4: Generate safe, bounded standalone HTML reports

**Files:**
- Modify: `backend/src/handlers/history_anomalies.rs`
- Test: `backend/src/handlers/history_anomalies.rs`

**Interfaces:**
- `GET /api/history/anomaly-report/summary?from=&to=&camera_id=&category_id=&plate=` returns `{ count: number }`.
- `GET /api/history/anomaly-report?from=&to=&camera_id=&category_id=&plate=` returns `text/html` with `Content-Disposition: attachment; filename="ehss-anomaly-report.html"`.
- Summary and download use the same filter builder; only marked records are included.

- [x] **Step 1: Write failing tests** for matching count, excluding unmarked rows, filtering by date/camera/category/plate, both image fields embedded, escaping category/plate text, invalid or missing image filenames represented as unavailable, and a bounded-output error. Include an escaping assertion such as:

```rust
let html = render_report(&[row_with_category("<script>alert(1)</script>")]).unwrap();
assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
assert!(!html.contains("<script>alert(1)</script>"));
```

- [x] **Step 2: Implement one shared report query** that returns one row per History record (not one row per mark), camera name, record metadata, full-frame filename, preferred crop filename, and all category labels. Use `EXISTS` for optional category filtering and a second batched category query or grouped aggregation for labels; the summary must count distinct History IDs.
- [x] **Step 3: Implement the matching-count endpoint** using the same record predicate as the report query.
- [x] **Step 4: Implement HTML rendering.** Use the existing `base64` dependency; validate each filename with `validate_snapshot_filename`; check file size before reading; embed readable WebP files as data URIs; HTML-escape all text; emit a placeholder for missing/invalid files; add responsive and `@media print` styles.
- [x] **Step 5: Enforce a hard 25 MiB HTML output ceiling** and return an actionable 422 error asking the user to narrow report filters before exceeding it. The implementation also caps fetched report metadata at 10,000 rows to keep memory bounded; streaming is the upgrade path.
- [x] **Step 6: Implement the authenticated download response and test its content type, attachment filename, and report body.**

## Task 5: Add report preview/download to History

**Files:**
- Create: `frontend/src/components/AnomalyReportDialog.tsx`
- Modify: `frontend/src/components/History.tsx`

**Interfaces:**
- The dialog receives date, camera, category, and plate-search filters from History.
- Opening it requests the summary count; download requests the matching HTML as a Blob and saves `ehss-anomaly-report.html`.

- [x] **Step 1: Implement a dialog that loads the count** from `/api/history/anomaly-report/summary` and displays the report scope and count before enabling download.
- [x] **Step 2: Implement download** with `AXIOS_INSTANCE.get(..., { responseType: 'blob' })`, object-URL cleanup, busy state, and a visible error for auth, missing data, or the 25 MiB limit.
- [x] **Step 3: Add a “Buat laporan EHSS” button in History** and pass only the report’s date/camera/category/plate filters; do not pass verification status or max-confidence filters.
- [x] **Step 4: Run `npm --prefix frontend run build` and check the generated filename/download flow in the browser if an authenticated session is available. Build passed; browser download was not checked because no authenticated session is available.**

## Task 6: Final regression and review

**Files:** all changed files

- [x] **Step 1: Run backend tests** with `SQLX_OFFLINE=true cargo test --locked` in the repository’s Rust container.
- [x] **Step 2: Run `npm --prefix frontend run build`.**
- [x] **Step 3: Run `git diff --check` and inspect the diff for status-field writes, N+1 queries, unauthorized routes, unescaped HTML, and unvalidated image paths.**
- [x] **Step 4: Confirm only anomaly tables are added and existing History verification/correction tests remain green.**
