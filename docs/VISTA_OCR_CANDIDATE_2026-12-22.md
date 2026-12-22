# Kandidat OCR dari History: hasil dan status lapangan

Tanggal catatan: 2026-12-22. Dokumen ini merekam benchmark, pelatihan offline, staging kandidat, deployment katalog, dan observasi status baca-saja. Status di bawah adalah snapshot bertanggal; trainer-pack workflow baru tidak dijalankan terhadap produksi.

## Ringkasan status

- Kandidat dibuat offline dari History yang telah diverifikasi/dikoreksi, lalu diuji pada holdout yang sama dengan model pembanding.
- File ONNX dan kamus awalnya disalin ke volume persisten VISTA sebagai kandidat. Katalog dan tombol **Segarkan daftar** hanya mendaftarkan/refetch kandidat; aksi **Pakai model ini** terpisah dan dapat mengaktifkan model serta me-restart backend.
- Setelah deployment katalog, backend sehat dan `http://localhost:8888/api/health` mengembalikan HTTP 200.
- Snapshot baca-saja pukul 07:20 WIB menemukan setting model aktif mengarah ke kandidat History. Catatan ini tidak menyimpulkan siapa atau kapan mengubah setting; implementasi workflow trainer pack yang didokumentasikan terpisah tidak mengubah setting tersebut.
- Operator melaporkan hasil awal terasa positif. Pada rentang 00:02:32–00:17:42 WIB tercatat 21 read: 6 `VERIFIED`, 7 `CORRECTED`, 6 `UNVERIFIABLE`, dan 2 tanpa status verifikasi. Ini hanya observasi operasional kecil, bukan akurasi atau benchmark.
- Pengujian daftar kandidat di browser tidak selesai: tab uji memakai sesi lama dan backend mengembalikan `User not found`. Listing kandidat belum dikonfirmasi melalui sesi login yang valid.

## Benchmark model A–D

Empat profil dijalankan pada 665 sampel passage-unique yang sama, lewat pipeline Rust, CPU-only. Angka berikut mencakup seluruh 665 sampel, bukan skor test-only.

| Profil | OCR exact / CER | End-to-end exact / CER | Coverage frame positif | p95 end-to-end |
|---|---:|---:|---:|---:|
| A (default) | 18.5% / 0.475 | 15.8% / 0.546 | 90.7% | 574 ms |
| B | 18.5% / 0.475 | 11.6% / 0.641 | 68.6% | 613 ms |
| C | 19.4% / 0.432 | 18.8% / 0.491 | 90.7% | 833 ms |
| D | 19.4% / 0.432 | 14.7% / 0.615 | 68.6% | 855 ms |

Profil A tetap default. C memberi exact match terbaik pada sampel ini, tetapi p95 CPU lebih tinggi. B dan D menurunkan coverage. Hasil ini tidak cukup untuk mengubah model produksi.

Batas benchmark: frame semuanya positif; bbox historis berasal dari detector dan bukan ground truth independen. Karena itu angka coverage bukan recall detector, dan benchmark ini tidak mengukur false-positive precision, mAP, precision, recall, atau F1.

## Dataset dan pelatihan kandidat History

Sumbernya adalah backup SQLite konsisten yang dibuka read-only (SHA-256 `4344ec5b7231f629121322348835c4487befcfe2d61a0c91f66058e2380101fe`) beserta evidence snapshot read-only.

- 727 row: 144 `VERIFIED` dan 583 `CORRECTED`.
- Setelah membuang 29 crop duplikat byte-identik dan 2 crop dengan byte sama tetapi label konflik, tersisa 696 crop asli dengan 249 label plat ternormalisasi.
- Split dikelompokkan berdasarkan label plat dengan seed `20261222`: 516 train, 85 validation, 95 test. Test mencakup 37 label yang tidak muncul di train maupun data sintetis.
- Ditambahkan 1.000 sampel sintetis ke train dan 200 ke validation. Model recognizer PP-OCRv4 fine-tune selama 20 epoch pada host RTX 4060; exact validation terbaik 69.2% pada epoch 20.

### Perbandingan pada 95 sampel test

Pipeline Rust yang sama dipakai untuk crop dan full frame, dengan YOLO26n, preprocessing tersimpan, dan CPU providers. Semua model mendeteksi 89/95 frame; tidak terjadi fallback.

| OCR | OCR exact / CER | OCR p95 | End-to-end exact / CER | E2E p95 |
|---|---:|---:|---:|---:|
| PP-OCRv6 Small (A) | 13.7% / 0.529 | 137 ms | 12.6% / 0.562 | 530 ms |
| PP-OCRv6 Medium | 18.9% / 0.391 | 399 ms | 20.0% / 0.447 | 836 ms |
| `rec_plat.onnx` yang ada | 18.9% / 0.318 | 115 ms | 20.0% / 0.354 | 484 ms |
| Kandidat History | **49.5% / 0.086** | 121 ms | **45.3% / 0.168** | 501 ms |

Holdout ini kecil, hanya berisi pembacaan positif yang pernah diverifikasi/dikoreksi, dan tidak mengukur false positive. Label historis dan bbox detector juga bukan evaluasi detector independen. Periksa lisensi checkpoint pretrained upstream sebelum pemakaian produksi dan lakukan field test lebih besar, terpisah waktu, sebelum mempertimbangkan aktivasi.

## Artefak dan status pada snapshot baca-saja

Direktori artefak offline: `D:/alpr_ocr_work/candidates/history_corrected_20261222/`.

Direktori staging volume: `/app/data/models/candidates/history_corrected_20261222/`.

| File | SHA-256 |
|---|---|
| `PP-OCRv4_history_corrected.onnx` | `5a823948c1395563f634b7961b1045caeef7ca10a755d6ef0aa00c293e4949f3` |
| `charset_nospace.txt` | `5ce71c968c35b9daa43c1c530b7ef257588aa52e8a1d9a7d555caa8e5b01a2d0` |

Hash di volume cocok dengan artefak staging. Pada snapshot baca-saja pukul 07:20 WIB, setting DB aktif ditemukan mengarah ke kandidat ini; implementasi workflow trainer pack tidak mengubah setting tersebut. Observasi read di atas bukan validasi akurasi. Untuk perubahan aktivasi/rollback berikutnya, lakukan evaluasi lapangan dan persetujuan operasional secara terpisah.

## Perubahan katalog dan deployment

Katalog backend sekarang mengabaikan folder kandidat yang tidak aman atau tidak lengkap: satu ONNX, `charset_nospace.txt` dengan format yang valid, dan nama/path yang lolos validasi diperlukan. Tombol **Segarkan daftar** hanya refetch katalog; ia tidak mengubah model aktif dan tidak me-restart backend.

Build bersih awal terhalang oleh ketidakcocokan signature `trigger_webhook` dengan pemanggil yang mengirim `detection_status`. Deployment terisolasi menyertakan perubahan action/webhook yang membawa status tersebut ke template action.

Percobaan startup pertama kemudian gagal karena DB sudah mencatat migrasi `20261221100000`, sedangkan source bersih tidak memuat file migrasi itu. Setelah file tersedia, line ending CRLF pada salinan Windows menyebabkan checksum tidak cocok. Setelah normalisasi, ditemukan pula 11 checksum migrasi historis source checkout yang berbeda dari checksum di DB:

`20260730113436`, `20260806093229`, `20260809173223`, `20261214250000`–`20261214320000`.

Agar deployment pulih tanpa mengubah DB, build terisolasi memakai SQL migrasi yang checksum-nya cocok dari image lokal `tilapia-backend-builder`, ditambah migrasi yang sudah ada di source dan tercatat di DB. Seluruh versi yang sudah diterapkan dicocokkan secara read-only; tidak ada migrasi baru yang dijalankan. Setelah rebuild dan restart frontend, container backend `healthy` dan health endpoint memberi HTTP 200.

**Risiko operasional:** build dari checkout biasa masih dapat gagal pada validasi SQLx sampai perbedaan historis checksum diselesaikan secara terencana. Jangan mengedit migrasi lama secara ad hoc; rekonsiliasi source dan riwayat DB terlebih dahulu.

## Verifikasi

- `SQLX_OFFLINE=true cargo test --locked`: **116 passed, 0 failed**.
- Lima file test frontend yang tracked, dijalankan dengan Node test runner: **20 passed, 0 failed**.
- `npm run build`: lulus; bundle frontend memuat label **Segarkan daftar**.
- Lint file `OcrTrainingSettings.tsx`: lulus. Full frontend lint sebelumnya memiliki kegagalan Hooks rule di `Display.tsx`, di luar perubahan kandidat.
- Pemeriksaan HTTP `/api/health`: **200**. Pemeriksaan UI terautentikasi tetap tertunda karena sesi browser uji mengembalikan `User not found`.

## Catatan keamanan

Saat troubleshooting proxy, output log diagnostik menampilkan URL request yang membawa token sesi dan token display-group. Nilai token sengaja tidak dicatat di dokumen ini. Anggap token display yang tercakup sebagai terekspos dan rotasi/revoke; token JWT yang tercetak mungkin masih berlaku sampai kedaluwarsa. Rotasi signing key akan membatalkan semua sesi JWT dan berdampak ke semua pengguna, jadi lakukan secara terencana.
