# Paket Trainer OCR (alpr-rust-indonesia)

Paket Windows untuk menyiapkan lingkungan OCR di host GPU. Jalur baru membuat
candidate bundle nonaktif dari ZIP History; alur trainer interaktif lama tetap tersedia
terpisah dan dapat memasang model melalui dashboard.

## Isi
- `trainer_server.py`, `export_onnx.py` — service trainer lama (port 8890) + ekspor ONNX
- `prepare_history_candidate.py`, `run_history_candidate.py`, `finalize_history_candidate.py` — alur kandidat History lokal
- `benchmark_ocr_candidates.py`, `benchmark_utils.py`, `split_dataset.py` — evaluasi crop dan split data
- `synth_ocr_dataset.py`, `build_colab_dataset.py` — generator dataset & penggabung crop asli
- `fonts/` — 2 font plat (Indonesia License Plate + FE_FONT)
- `config_ppocrv4_en_plat.yml` — template config PaddleOCR
- `scripts/setup.ps1` — buat venv Python, install PaddlePaddle GPU + CUDA/cuDNN via pip,
  unduh PaddleOCR 2.7 + bobot pra-latih, siapkan dataset & config (sekali jalan)
- `scripts/run_history_candidate.ps1` — jalankan alur kandidat History secara lokal
- `scripts/start_trainer.ps1` — jalankan service trainer lama
- `trainer.exe` — launcher siap klik (dibangun dari source Go)
- `scripts/build_trainer_exe.ps1` — build launcher Go menjadi `trainer.exe`
- `launcher/` — source launcher CPU/CUDA/ROCm dan test
- `scripts/make_config.py` — pembuat config_gpu.yml sesuai folder kerja

## Prasyarat
Windows 10/11 + GPU NVIDIA (driver terpasang), Python 3.12, Git, internet.

## Training kandidat dari History (V1)

1. Di dashboard VISTA, buka **History → Export ZIP** dan simpan `plate-dataset.zip` secara lokal.
   ZIP ini berisi crop dan label privat; jangan masukkan ke Git atau trainer pack.
2. Dari folder hasil ekstrak pack, jalankan:

   ```powershell
   .\scripts\run_history_candidate.ps1 `
     -DatasetZip D:\Downloads\plate-dataset.zip `
     -WorkDir D:\alpr_ocr_work `
     -VenvDir D:\alpr_ocr_venv `
     -OutputDir D:\alpr_ocr_work\candidates
   ```

   Setup dependency, PaddleOCR, dan checkpoint hanya dijalankan bila belum tersedia; proses
   pertama memerlukan internet. ZIP History tidak diteruskan ke `setup.ps1`.
3. Hasil `candidate_<run-id>.zip` dibuat terpisah dari trainer pack. Isinya hanya ONNX,
   dictionary, manifest/hash, metrik crop holdout, dan README. Crop/label kerja tetap lokal di
   `WorkDir\runs\<run-id>\`; lindungi folder tersebut seperti data History asli.

Dataset dibagi deterministik per label plat (seed default `20261222`, target 74/12/14),
dengan 1.000 sintetis untuk train dan 200 untuk validation; test hanya crop History.
Karena ZIP tidak menyertakan `passage_id`, split tidak membuktikan isolasi per kejadian.
Metrik adalah OCR crop-only, bukan deteksi/full-frame ALPR. Input dibatasi ke 5.000 image,
16 MiB per image, 20 juta decoded pixels, dan 512 MiB total tidak terkompresi; path/symlink berbahaya
ditolak. Kandidat tidak diaktifkan, di-deploy, atau disalin ke VISTA. Jalankan benchmark Rust
full-frame dan field review terpisah; aktivasi memerlukan persetujuan eksplisit.

Trainer pack default tidak menyertakan dataset apa pun. Opsi `python tools/ocr_train/build_trainer_pack.py --dataset-zip PATH`
hanya untuk opt-in dataset format PaddleOCR; jangan gunakan untuk `plate-dataset.zip` History.

## Jalur trainer interaktif lama

Alur berikut tetap tersedia untuk service trainer/dashboard.
1. Ekstrak zip, mis. ke `D:\alpr_ocr_pack`.
2. Siapkan lingkungan + data (PowerShell, sekali saja; ±5–10 menit, unduh ±1 GB):
   ```powershell
   cd D:\alpr_ocr_pack
   powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1 `
     -WorkDir D:\alpr_ocr_work -VenvDir D:\alpr_ocr_venv `
     -DatasetZip D:\Downloads\dataset_ocr.zip
   ```
   `-DatasetZip` opsional dan hanya untuk ZIP format PaddleOCR; jangan berikan `plate-dataset.zip` History. Tanpa itu script membuat dataset sintetis 500 gambar sebagai contoh.
3. Jalankan `trainer.exe`. Pada komputer baru, EXE akan menawarkan instalasi Python
   melalui `winget`, membuat environment trainer, dan menjalankan setup dependency
   otomatis. Proses pertama membutuhkan internet dan bisa cukup lama.
4. (Opsional) Build ulang launcher dari source; hanya perlu Go 1.23+:
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\build_trainer_exe.ps1
   ```
5. Jalankan `trainer.exe` atau script lama. Launcher menawarkan CPU/CUDA/ROCm,
   mendeteksi dukungan lokal, menjalankan trainer, lalu membuka dashboard ALPR
   (`http://localhost:8888`) untuk status training. API trainer tetap berjalan di
   `http://127.0.0.1:8890`. AMD Windows diberi peringatan dan memakai CPU untuk training.
6. Buka dashboard → **Settings → Pelatihan Model OCR**:
   - tombol **Mulai latih** (pantau epoch/akurasi/log),
   - setelah selesai otomatis ekspor `rec_plat.onnx`,
   - tombol **Pasang model ini** (backend copy + restart otomatis).
   Trainer di PC lain? Atur di backend: `OCR_TRAINER_URL=http://<IP-PC-GPU>:8890`
   dan `OCR_TRAINER_TOKEN` yang sama.

## Autostart (opsional, Windows Task Scheduler)
```powershell
schtasks /Create /SC ONLOGON /TN "ALPR-OCR-Trainer" /RL LIMITED /TR ^
 "powershell -ExecutionPolicy Bypass -WindowStyle Hidden -File D:\alpr_ocr_pack\scripts\start_trainer.ps1"
```
(atur dulu variabel lingkungan `OCR_TRAINER_TOKEN` permanen via System Properties).

## Catatan
- GPU tidak bisa dipakai dari Docker (runtime di mesin ini); karena itu trainer
  berjalan di host dan dihubungi backend lewat HTTP.
- Dataset asli: ambil dari Dashboard → History → Export dataset/atau
  `tools/ocr_train/build_colab_dataset.py` (sintetis + crop asli terverifikasi).
- Lisensi font: lihat `fonts/README.txt`.
