# Sprint Status

## Current status

| Sprint | Status | Catatan |
|---|---|---|
| Sprint 1 | **Selesai dan terverifikasi** | Instrumentasi, provenance koreksi, benchmark OCR, dataset eligibility, dan dokumentasi selesai. |
| Sprint 2 | **Implementasi selesai; acceptance lapangan tertunda** | Quality-based frame selection, tracking consistency, dan replay acceptance harness selesai. |
| Sprint 3 | **Belum dimulai** | Menunggu review Sprint 2 dan spesifikasi konkret. |

## Sprint 2 completion boundary

Sprint 2 dianggap selesai secara engineering karena kode, test, dan dokumentasi sudah selesai.
Sprint 2 belum diberi status **field-accepted** karena belum tersedia RTSP replay dan ground
truth berlabel. Dengan demikian, repository tidak membuat klaim numerik tentang akurasi,
capture rate, atau reliability lapangan.

Acceptance lapangan akan dilakukan kemudian dengan prosedur di [`FIELD_TEST.md`](FIELD_TEST.md)
dan input berlabel untuk [`tools/replay_acceptance.py`](../tools/replay_acceptance.py).

## Verification snapshot

- Rust backend tests: **69 passed**
- Python tool tests: **5 passed**
- Model production: tidak diganti otomatis
- Working tree: bersih saat status ini ditulis

## Next action

Saat aktivitas kamera kembali cukup ramai, kumpulkan sesi berlabel, jalankan acceptance
replay, dan catat hasil aktual terhadap target di `FIELD_TEST.md`. Setelah itu lakukan review
Sprint 2 sebelum menyusun spesifikasi Sprint 3.
