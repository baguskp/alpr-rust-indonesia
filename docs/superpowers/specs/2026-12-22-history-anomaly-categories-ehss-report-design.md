# History Anomaly Categories and EHSS Report

## Status

Draft for user review. No implementation changes are included in this document.

## Goal

Let operators mark one History record with one or more configured anomaly categories (for example, plate obscured by a light), without changing plate verification or correction state. Let authorized users download a self-contained HTML report that can be shared with EHSS and printed to PDF.

## Decisions

- Keep marking and report generation in the existing History flow; do not add a top-level page in V1.
- Anomaly marks are independent metadata. They must not write `is_correct`, `corrected_plate`, `verification_status`, or verification timestamps.
- A History record may have multiple anomaly categories.
- Administrators manage category definitions in Settings. Categories that have been used are deactivated rather than deleted, preserving old marks and report labels.
- Authenticated users may mark History records and generate reports; category management remains admin-only, matching the existing History/Settings access split.
- A report includes every anomaly-marked record matching its date, camera, category, and plate-search filters, not just the visible page. Verification status is not a report filter.
- The downloaded report is one standalone HTML file with embedded images, offline-readable and styled for browser printing. There is no public share URL and no server-side PDF dependency in V1.

## User flow

1. An administrator opens Settings and adds or deactivates anomaly categories.
2. An operator opens a History record and adds/removes one or more anomaly tags. The existing verification UI and state remain unchanged.
3. The operator filters marked records by date, camera, and category, then previews and downloads an EHSS HTML report.
4. The recipient can open the file offline or print it to PDF.

## Report contents

Each entry includes timestamp, camera, displayed plate value, anomaly categories, the full-frame source photo (`snapshot_image`), and the preferred plate crop (`plate_crop`, falling back to `plate_crop_original`). Image bytes are embedded in the HTML so images do not depend on the VISTA server after download. Missing/expired images produce a clear placeholder and do not fail the whole report.

The report uses print CSS and a generated-at timestamp. It does not include unmarked records. Free-text notes, saved report history, approvals, and scheduled reports are out of scope for V1.

## Data and API shape

Add a migration with an anomaly-category table and a many-to-many link between categories and `plate_reads`. The link stores only the current marks; no changes to verification columns are made. Deactivation preserves category IDs and existing links.

Provide authenticated API operations to list/update categories for Settings, read and replace a History record's marks, filter History by category, and download the report. Category administration endpoints require admin authorization. Report and mark operations require a valid authenticated user.

The report endpoint queries all matching marked records (not only the current pagination page), validates stored image filenames with existing snapshot validation, and returns `text/html` as an attachment. User-controlled category labels and report text must be HTML-escaped. Image/file errors are handled per entry so one missing photo does not abort the report.

## UI

- Add a small anomaly-category management section to the existing Settings navigation.
- Show anomaly chips and a mark/edit control in History; add a category filter and a report button.
- The report action opens a lightweight preview/confirmation with the matching record count before download. Do not create a separate application route in V1.
- Existing verification controls remain separate and keep their current behavior.

## Validation

- Backend tests: category authorization and deactivation; multiple marks and idempotent updates; marking leaves verification fields untouched; category filtering; report includes all matching records and both image types; HTML escaping; missing images do not abort output.
- Frontend tests/build: category management and marking interactions, report filter/count flow, and unchanged verification actions.
- No OCR settings, camera behavior, plate correction behavior, or production model activation is changed.

## Risks and limits

- Standalone HTML files contain plate identifiers and camera imagery. Access to download is authenticated, but once downloaded the file is no longer protected by VISTA; recipients must use an approved EHSS sharing channel.
- Reports with many large frame photos can be large. The preview must show the record count before generation; implementation should enforce a bounded export size or return a clear actionable error rather than exhausting memory.
- Snapshot retention can remove source photos; reports must disclose missing images rather than imply the evidence exists.
