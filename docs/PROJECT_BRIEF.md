# VISTA ALPR Project Brief

> Arsip ini adalah rekonstruksi dari instruksi dan keputusan percakapan yang tersedia,
> bukan salinan verbatim dari prompt awal. Jika arsip verbatim diperlukan, prompt asli harus
> ditempel ulang.

## Tujuan

Meningkatkan reliability VISTA ALPR secara bertahap pada area berikut:

- kualitas capture dan evidence;
- akurasi OCR dan penanganan hasil tidak pasti;
- integritas koreksi operator;
- kualitas dataset latih;
- konsistensi tracking dan passage;
- performa runtime dan observability.

## Batasan teknis

- Backend tetap Rust/Axum.
- Python tetap boleh digunakan untuk sidecar OCR dan training.
- Evidence asli dan historical data tidak boleh ditimpa atau dihapus.
- Crop turunan disimpan terpisah dari evidence asli.
- Verifikasi operator adalah sumber kebenaran; confidence OCR bukan bukti final.
- Tidak boleh ada auto-training atau auto-merge dari data yang belum diverifikasi.
- Migrasi database harus additive dan API lama tetap kompatibel.
- Model production tidak diganti otomatis; promosi model memerlukan benchmark dan
  persetujuan manual.
- Perubahan UI, branding, dan konfigurasi production yang tidak terkait harus dihindari.
- Hasil ragu lebih baik daripada plate salah yang terlihat yakin.
- Dimensi engine/model harus bounded dan tidak dijadikan label nama metric.
- Klaim akurasi CCTV numerik memerlukan replay berlabel atau dataset lapangan berlabel.

## Aturan sprint

Setiap sprint memerlukan:

1. analisis dan scope yang jelas;
2. implementasi minimal yang diperlukan;
3. test;
4. acceptance criteria;
5. dokumentasi;
6. commit terpisah.

Sprint tidak boleh dinyatakan field-accepted tanpa data lapangan yang sesuai. Saat data belum
tersedia, status yang benar adalah implementation-complete atau field-validation-pending.

## Status saat ini

### Sprint 1

Selesai dan terverifikasi. Cakupan meliputi baseline metrics, rectification/evidence
persistence, correction provenance, OCR benchmark alignment, dataset eligibility, adaptive
OCR memory, similarity grouping, trainer tooling, dan dokumentasi terkait.

### Sprint 2

Slice implementasi berikut sudah selesai:

- bounded crop-quality scoring;
- quality-based evidence selection pada batch dan standard multi-frame vote;
- global IoU tracker matching yang tidak bergantung pada urutan deteksi;
- replay acceptance harness di `tools/replay_acceptance.py`;
- dokumentasi di `docs/SPRINT2_TRACKING_REPLAY.md` dan `docs/FIELD_TEST.md`.

Menurut spesifikasi sprint utama, Sprint 2 belum tuntas seluruhnya. Weighted track-based
consensus, hardening cross-track fuzzy deduplication, adaptive rectification worker/queue,
dan multi-camera load acceptance masih harus diselesaikan. Field acceptance juga tertunda
karena RTSP replay dan ground truth berlabel belum tersedia.

### Sprint 3

Belum dimulai. Desain/specification boleh disiapkan saat aktivitas lapangan sepi, tetapi
perubahan production dan klaim acceptance menunggu scope konkret, review Sprint 2, serta
acceptance criteria yang disetujui. Sprint 3 tidak diblokir untuk tahap desain; yang ditunda
adalah implementasi production yang belum memiliki spesifikasi dan data penerimaan.

## Validasi lapangan

Validasi ideal menggunakan feed RTSP asli atau rekaman CCTV/NVR, bukan rekaman layar
Dashboard. Ground truth minimal berisi:

```csv
camera_id,timestamp,plate,readable
4,2026-12-20T10:00:01Z,B1234CD,true
```

Event sistem minimal berisi:

```csv
camera_id,timestamp,plate
4,2026-12-20T10:00:02Z,B1234CD
```

Skoring:

```bash
python tools/replay_acceptance.py ground_truth.csv events.csv \
  --tolerance-seconds 3 --out acceptance.json
```

Target awal dan skenario lengkap ada di `docs/FIELD_TEST.md`. Tanpa ground truth, production
boleh dipakai untuk smoke test dan pengumpulan data, tetapi tidak untuk klaim akurasi kuat.

## Verification snapshot

- Rust backend tests: 69 passed pada completion Sprint 2.
- Python tool tests: 5 passed.
- Native Windows Rust test masih terhalang masalah linker `link.exe`.
- GPU training dan instalasi ONNX native belum dianggap teruji.
- Model production tidak dipromosikan otomatis.

## Commits utama

- `1f75683` — improve frame selection and tracking
- `f0d7b29` — retain best vote evidence
- `9916bb5` — record sprint completion status

## Archive note

Prompt awal tidak tersedia verbatim pada konteks arsip saat ini. `PROJECT_BRIEF.md` karena itu
menyimpan rekonstruksi keputusan, batasan, dan status yang dapat diverifikasi, bukan klaim
bahwa seluruh teks awal telah disalin persis.

## Referensi

- `docs/PRE_SPRINT_COMMAND_ARCHIVE.md`
- `docs/SPRINT_STATUS.md`
- `docs/FIELD_TEST.md`
- `docs/SPRINT1_PHASE0_BASELINE.md`
- `docs/SPRINT1_CORRECTION_PROVENANCE.md`
- `docs/SPRINT1_OCR_BENCHMARK_DATASET.md`
- `docs/SPRINT2_TRACKING_REPLAY.md`
- `docs/VISTA_ALPR_RELIABILITY_OCR_SPRINT.md`
