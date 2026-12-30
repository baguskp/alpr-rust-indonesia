# Sprint Status

## Current status

| Sprint | Status | Catatan |
|---|---|---|
| Sprint 1 | **Selesai dan terverifikasi** | Instrumentasi, provenance koreksi, benchmark OCR, dataset eligibility, dan dokumentasi selesai. |
| Sprint 2 | **Sebagian selesai; full spec masih berjalan** | Quality selection, tracking consistency, dan replay harness selesai; adaptive rectification, weighted consensus, dan load acceptance belum tuntas. |
| Sprint 3 | **Belum dimulai** | Menunggu review Sprint 2 dan spesifikasi konkret. |

## Traffic counting slice — implemented, rollout-gated

Backend schema, NanoDet decoding/tracking, optional frame-worker integration, persistence,
traffic summary/crossing APIs, Admin-only balance adjustments, camera line configuration, and
the polling Traffic dashboard are implemented in commits `6cbe811` through `9bbf13e`.
Existing cameras remain `plate` by default; the vehicle model is not selected automatically.

Verification evidence:

- Rust Docker suite: **211 passed**, serial (`SQLX_OFFLINE=true cargo test --locked -- --test-threads=1`).
- Frontend Node tests: **55 passed**; production build and lint exit 0 (lint retains existing warnings).
- NanoDet Docker benchmark: **200 frames**, median **65.99 ms**, p95 **84.76 ms** at one thread.
- Local services were rebuilt/recreated and `http://localhost:8888/api/health` returned **200**.

Remaining rollout gates are a CCTV benchmark/manual crossing review and API acceptance with an
explicit Admin bearer token. No production traffic camera has been enabled by this feature.

## Stage B — offline YOLO character OCR (arsip)

Stage B tooling and the admin annotation workspace were completed as an offline experiment,
but the experiment remains **data-blocked and is now archived**: the **Character OCR** tab was
hidden from the dashboard navigation on 23 Dec 2026. Backend endpoints, tables, and frontend
components remain in the repository for archive/export compatibility; no character model is
installed, selected, or run by VISTA.

Archive data as of 23 Dec 2026: **22 VERIFIED** crops (156 boxes, 26/36 classes), **13 DRAFT**
records, last activity 21 Dec 2026 — only ~1.5% of eligible verified/corrected History reads.
Character-box annotations are not used by the active ONNX Sequence OCR training path
(History → Export ZIP → `run_history_candidate.py`). Stage C shadow integration is not
approved.

## Sprint 2 completion boundary

Commit sebelumnya menyelesaikan slice Sprint 2 yang sudah dikerjakan, bukan seluruh spesifikasi
Sprint 2 pada `docs/VISTA_ALPR_RELIABILITY_OCR_SPRINT.md`. Pekerjaan yang masih tersisa
meliputi weighted track-based consensus, cross-track fuzzy deduplication hardening, adaptive
rectification worker/queue, dan multi-camera load acceptance.

Sprint 2 juga belum diberi status **field-accepted** karena belum tersedia RTSP replay dan
ground truth berlabel. Dengan demikian, repository tidak membuat klaim numerik tentang
akurasi, capture rate, atau reliability lapangan.

Acceptance lapangan akan dilakukan kemudian dengan prosedur di [`FIELD_TEST.md`](FIELD_TEST.md)
dan input berlabel untuk [`tools/replay_acceptance.py`](../tools/replay_acceptance.py).

## Verification snapshot

- Rust backend tests: **84 passed**
- Python tool tests: **35 passed** for the current offline tooling suite
- Frontend annotation utility tests: **5 passed**; production frontend build passed
- Model production: tidak diganti otomatis
- Working tree: bersih saat status ini ditulis

## Next action

Selesaikan gap full Sprint 2 secara berurutan sesuai spesifikasi utama dan lakukan regression
test. Saat aktivitas kamera kembali cukup ramai, kumpulkan sesi berlabel, jalankan acceptance
replay, dan catat hasil aktual terhadap target di `FIELD_TEST.md`. Sprint 3 menunggu review
full Sprint 2.
