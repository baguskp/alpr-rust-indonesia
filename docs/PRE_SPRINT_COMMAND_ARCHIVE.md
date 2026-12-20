# Pre-Sprint Command Archive

> Arsip ini merekonstruksi instruksi proyek sebelum pekerjaan Sprint 1 dan Sprint 2 dari
> konteks percakapan yang tersedia. Ini bukan transkrip verbatim prompt awal karena sebagian
> history sudah dikompaksi.

## Perintah dan tujuan awal

Tingkatkan reliability VISTA ALPR secara bertahap, dengan fokus pada:

- reliability capture kamera;
- kualitas frame dan evidence;
- akurasi serta ketidakpastian OCR;
- integritas koreksi operator;
- kualitas dataset training;
- konsistensi tracking dan passage;
- performa runtime, batching, dan observability.

Pekerjaan harus dilakukan bertahap melalui sprint terpisah. Setiap fase harus dianalisis,
diimplementasikan secara minimal, diuji, memiliki acceptance criteria, didokumentasikan,
dan disimpan dalam commit terpisah.

## Batasan yang harus dipertahankan

1. Backend tetap Rust/Axum.
2. Python boleh digunakan untuk OCR sidecar dan training.
3. Evidence asli dan historical data bersifat immutable.
4. Crop rectified, enhanced, atau super-resolution disimpan sebagai evidence turunan dan
tidak menggantikan evidence asli.
5. Verifikasi operator adalah sumber kebenaran final.
6. OCR confidence tidak boleh dianggap sebagai verifikasi manusia.
7. Data tidak boleh auto-train atau auto-merge sebelum diverifikasi.
8. Migrasi database bersifat additive dan API lama tetap kompatibel.
9. Model production tidak boleh diganti otomatis.
10. Promosi model memerlukan benchmark dan persetujuan manual.
11. Jangan mengubah UI, branding, atau konfigurasi production yang tidak terkait.
12. Hasil uncertain lebih aman daripada hasil salah yang tampak yakin.
13. Dimensi engine/model harus bounded dan tidak menjadi metric-name label.
14. Klaim numerik akurasi CCTV harus didukung replay berlabel atau dataset lapangan.

## Urutan pekerjaan awal

### Sprint 1 — fondasi dan integritas data

- Tambahkan baseline metrics dan funnel observability.
- Persist original, rectified, dan enhanced crop secara terpisah.
- Tambahkan camera groups/displays dan recovery WebSocket.
- Tambahkan tracking, batching, correction UI, adaptive OCR memory, serta similarity grouping.
- Tambahkan history sorting/filtering, second-opinion suggestions, dan bulk correction.
- Tambahkan trainer lokal, monitoring, hardware selection, training controls, ONNX export,
  login, serta upload model/dictionary manual.
- Tambahkan correction provenance, persistent passage identity, transactional verification,
  exact-only correction memory, dan batas distinct passage/agreement.
- Selaraskan benchmark OCR dengan preprocessing Rust dan validasi dataset secara ketat.
- Hentikan implementasi setelah Sprint 1 untuk review sebelum masuk fase berikutnya.

### Sprint 2 — kualitas frame, tracking, dan acceptance tooling

- Pilih evidence dari frame berkualitas terbaik tanpa mengganti model production.
- Validasi konsistensi tracking dan passage.
- Siapkan replay/acceptance harness untuk data berlabel.
- Jangan mengklaim peningkatan akurasi sebelum ada RTSP replay dan ground truth.

Slice implementasi Sprint 2 yang sudah dilakukan:

- crop-quality scoring bounded;
- best-frame selection pada batch dan multi-frame vote;
- global IoU matching untuk tracker;
- `tools/replay_acceptance.py`;
- dokumentasi `docs/FIELD_TEST.md` dan `docs/SPRINT2_TRACKING_REPLAY.md`.

Ini belum mencakup seluruh Sprint 2 pada spesifikasi utama. Weighted track-based consensus,
cross-track fuzzy deduplication hardening, adaptive rectification worker/queue, dan
multi-camera load acceptance masih tersisa.

### Sprint 3 — menunggu spesifikasi

Sprint 3 tidak boleh langsung mengubah production tanpa spesifikasi konkret, review Sprint 2,
dan acceptance criteria. Tahap desain dan test/offline tooling boleh dimulai saat aktivitas
lapangan sepi. Model promotion, tuning threshold berbasis lapangan, dan klaim reliability
tetap menunggu data penerimaan.

## Acceptance dan validasi lapangan

Validasi lapangan memerlukan feed RTSP asli atau rekaman CCTV/NVR, bukan screen recording
Dashboard jika sumber asli tersedia. Ground truth minimal memuat:

```csv
camera_id,timestamp,plate,readable
4,2026-12-20T10:00:01Z,B1234CD,true
```

Event sistem minimal memuat:

```csv
camera_id,timestamp,plate
4,2026-12-20T10:00:02Z,B1234CD
```

Metrik yang harus dibandingkan:

- vehicle capture rate;
- exact plate match;
- duplicate rate;
- false-positive rate;
- frame drop;
- inference latency;
- reconnect dan recovery time;
- operasi kontinu;
- backup/restore dan isolasi kegagalan kamera.

Target awal berada di `docs/FIELD_TEST.md`, termasuk minimal 100 kendaraan untuk target
evaluasi. Production live boleh dipakai untuk smoke test dan pengumpulan data, tetapi tidak
cukup untuk klaim akurasi kuat tanpa denominator ground truth.

## Keputusan yang sudah dibuat

- Evidence asli tidak pernah ditimpa.
- Operator verification authoritative.
- Passage identity persisten; `track_id` tidak dianggap identitas historis.
- Correction memory hanya memakai provenance yang valid.
- Fuzzy auto-correction dinonaktifkan.
- Similarity grouping bersifat advisory dan tidak auto-merge.
- Training tidak otomatis mempromosikan model.
- Numeric CCTV accuracy claims ditunda sampai data berlabel tersedia.

## Arsip terkait

- `docs/PROJECT_BRIEF.md`
- `docs/SPRINT_STATUS.md`
- `docs/FIELD_TEST.md`
- `docs/SPRINT1_PHASE0_BASELINE.md`
- `docs/SPRINT1_CORRECTION_PROVENANCE.md`
- `docs/SPRINT1_OCR_BENCHMARK_DATASET.md`
- `docs/SPRINT2_TRACKING_REPLAY.md`
- `docs/superpowers/plans/2026-12-20-sprint-completion.md`
