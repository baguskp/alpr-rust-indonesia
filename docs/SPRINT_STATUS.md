# Sprint Status

## Current status

| Sprint | Status | Catatan |
|---|---|---|
| Sprint 1 | **Selesai dan terverifikasi** | Instrumentasi, provenance koreksi, benchmark OCR, dataset eligibility, dan dokumentasi selesai. |
| Sprint 2 | **Sebagian selesai; full spec masih berjalan** | Quality selection, tracking consistency, dan replay harness selesai; adaptive rectification, weighted consensus, dan load acceptance belum tuntas. |
| Sprint 3 | **Belum dimulai** | Menunggu review Sprint 2 dan spesifikasi konkret. |

## Stage B — offline YOLO character OCR

Stage B tooling and the integrated admin annotation workspace are **complete; the experiment
is data-blocked**: verified manifest export, reviewed annotation validation, conservative
geometry decoding, passage-safe splitting, bounded augmentation, ONNX contract validation,
comparative benchmark tooling, and the single-app Character OCR workspace are implemented.
The experiment remains offline-only; no character model is installed or selected by VISTA.

The reviewed character-box dataset and experimental ONNX model are still unavailable, so no
accuracy or latency claim is made. The web annotation queue is ready for admin review. Stage C
shadow integration is not approved. Equal-width
boxes remain provisional only, and operator verification remains authoritative.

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
