# Fine-tune OCR plat Indonesia

Tujuan: membuat model pembaca karakter (OCR recognizer) lebih akurat untuk font plat
Indonesia, memakai **data sintetis** (font plat RI) + **crop asli** hasil koreksi di
History. Ini dilakukan **di komputer lain (offline)**; container produksi tidak
melatih model sendiri.

## Kondisi sekarang

- Model aktif dapat berubah lewat Settings; panduan ini tidak mengasumsikan model produksi
  tertentu. Snapshot baca-saja 2026-12-22 pukul 07:20 WIB mencatat setting mengarah ke
  kandidat History. Detail dan batas observasi ada di
  [`VISTA_OCR_CANDIDATE_2026-12-22.md`](VISTA_OCR_CANDIDATE_2026-12-22.md).
- Catatan baseline historis pada 120 sampel sintetis (font ini, augmentasi ringan):
  **90% teks persis benar**, ~98% karakter benar. Ini bukan benchmark lapangan.
- Kamus koreksi (Settings → Pembelajaran dari Koreksi) tetap melengkapi model aktif.

## Satu perintah: ZIP History → candidate bundle nonaktif

1. Di dashboard VISTA buka **History → Export ZIP** dan unduh `plate-dataset.zip` ke host
   training. ZIP ini berisi crop dan label privat; jangan commit, kirim bersama trainer pack,
   atau simpan di log.
2. Ekstrak trainer pack lalu jalankan dari PowerShell:

   ```powershell
   .\scripts\run_history_candidate.ps1 `
     -DatasetZip D:\Downloads\plate-dataset.zip `
     -WorkDir D:\alpr_ocr_work `
     -VenvDir D:\alpr_ocr_venv `
     -OutputDir D:\alpr_ocr_work\candidates
   ```

   Dependency, PaddleOCR, dan checkpoint diunduh sekali bila belum ada. Jangan berikan ZIP
   History ke `setup.ps1`; parameternya yang bernama `DatasetZip` untuk alur lama mengharapkan
   dataset format PaddleOCR, bukan History export.
3. Runner membuat run terpisah di `WorkDir\runs\<run-id>\` dan output
   `candidate_<run-id>.zip`. Folder run memuat crop/label privat dan harus tetap di host serta
   di luar Git. Candidate ZIP berisi ONNX, dictionary, hash/manifest, metrik agregat, dan
   caveat saja; tidak berisi gambar atau plat.

Split dikelompokkan per label ternormalisasi (seed default `20261222`, target train/validation/test
74/12/14); ditambah 1.000 sampel sintetis untuk train dan 200 untuk validation. Test hanya
memakai crop History dan tidak pernah sintetis. ZIP diperlakukan sebagai input tidak tepercaya:
path/symlink berbahaya ditolak, batasnya 5.000 image, 16 MiB per image, 20 juta decoded pixels,
dan 512 MiB total tidak terkompresi. History ZIP tidak memiliki `passage_id`, sehingga split tidak
membuktikan isolasi per kejadian. Metrik adalah OCR crop-only (exact, CER, p50/p95),
bukan recall detektor atau ALPR full-frame. Candidate tidak diaktifkan, di-deploy, atau dikirim ke
VISTA. Sebelum aktivasi, lakukan benchmark Rust full-frame terpisah, field test lebih besar, dan
minta persetujuan eksplisit. Trainer pack default tidak membawa dataset.

## Eksperimen offline YOLO character OCR (Stage B)

Eksperimen ini terpisah dari OCR Sequence produksi. Model character detector YOLOX-Nano
(36 kelas `0-9,A-Z`, dengan YOLOX-Tiny sebagai fallback) hanya boleh dilatih dan diuji
offline; model atau bobot tidak dibundel, dipilih, atau dijalankan oleh backend Rust.
Sumber kode kandidat harus memiliki referensi Apache-2.0, sedangkan lisensi bobot dan data
wajib diperiksa terpisah.

Aturan dataset:

- `character_dataset.py` hanya mengekspor crop dengan verifikasi operator dan label plat
  lengkap; crop native/rectified tetap memiliki provenance dan `passage_id` yang sama.
- Kotak karakter harus digambar dan diverifikasi manual pada setiap crop. Verifikasi plat
  penuh tidak memverifikasi kotak karakter; proposal equal-width tidak boleh menjadi label
  training final.
- Split train/validation/test dikelompokkan berdasarkan `passage_id`, sehingga varian crop
  satu kejadian tidak bocor antar split.
- Augmentasi hanya menambah variasi CCTV yang wajar dan tidak menggantikan sampel lapangan.

Contoh alur offline (jalankan dari root repository):

```bash
python tools/ocr_train/character_dataset.py --help
python tools/ocr_train/split_character_dataset.py --manifest verified/manifest.jsonl --out verified/split
python tools/ocr_train/check_character_model.py /path/plate_character_detector.onnx \\
  --manifest /path/CHARACTER_MODEL_MANIFEST.json
python tools/ocr_train/benchmark_character_ocr.py \\
  --manifest verified/split/test.jsonl \\
  --sequence-model backend/models/rec_plat.onnx \\
  --character-model /path/plate_character_detector.onnx \\
  --out character-benchmark.json
```

`CHARACTER_MODEL_MANIFEST.example.json` menunjukkan provenance model, preprocessing,
output `[1,N,6]`, NMS, class map, dataset manifest, commit, dan lisensi yang harus diisi.
Tidak ada model yang production-ready tanpa reviewed annotations, contract validation,
comparative labeled benchmark, and explicit approval. Stage B tidak mengubah OCR production, History, correction memory, gate, webhook, atau model
produksi.

### Anotasi karakter di web

Admin sekarang dapat membuka tab **Character OCR** langsung di dashboard VISTA. Tidak perlu
membuka aplikasi anotasi kedua. Queue hanya berisi History yang sudah `VERIFIED` atau
`CORRECTED`, memakai crop rectified sebagai canonical crop dan native sebagai fallback.

Di workspace tersebut admin dapat:

- meninjau proposal equal-width yang selalu berstatus provisional;
- menggeser, resize, menambah, menghapus, dan mengganti kelas box;
- menandai box sebagai sudah direview;
- membuka **Rectify ulang** dari native crop, mengatur empat sudut plat, lalu membuat crop turunan khusus versi anotasi tanpa mengubah evidence asli;
- menyimpan draft, menolak anotasi, atau mengunci versi dengan `Verifikasi & Lanjut`;
- mengunduh ZIP berisi hanya anotasi verified untuk proses offline.

Versi verified tidak dapat diedit. Membuka ulang atau melakukan `Rectify ulang` membuat versi baru sehingga provenance tetap
terjaga. Crop yang terlalu blur sebaiknya ditolak dari dataset, karena rectify/upscale tidak dapat
mengembalikan detail yang hilang. Tombol export tidak melatih, memasang, atau memilih model; training dan benchmark tetap
dilakukan offline setelah dataset manual memenuhi gate.

## 1. Buat dataset sintetis

```bash
# dari root repo; butuh pillow + numpy
docker run --rm -v "$PWD:/app" python:3.12-slim bash -c \
  "pip install -q pillow numpy && python /app/tools/synth_ocr_dataset.py \
     --out /app/dataset_ocr --count 5000 --val 500"
```

Keluaran `dataset_ocr/`:
- `images/*.jpg` — plat 24–96 px tinggi, gaya putih/hitam/kuning, miring, blur, noise, kotor, kilau, JPEG rendah
- `rec_gt_train.txt` / `rec_gt_val.txt` — `path<TAB>teks`, mis. `images/train_000001_KB513MIO.jpg	KB 513 MIO`
- `charset.txt` — A-Z, 0-9, spasi
- `preview.png` — 12 contoh untuk dicek kasat mata

Default memakai **semua** `.ttf` di `tools/fonts/` (`INDONESIA_LICENSE_PLATE.ttf` + `FE_FONT.ttf`,
campur per gambar) supaya model mengenal variasi gaya plat; pilih tertentu dengan `--font`
(boleh diulang). Atribusi & catatan lisensi: `tools/fonts/README.txt`.

## 2. Tambahkan data asli (penting)

Sintetis saja tidak cukup (plat asli = emboss, kotor, timpa, pencahayaan aneh):

1. Dashboard → **History → Export dataset** (atau `GET /api/history/dataset`) → CSV berisi
   `file,label,plate_ocr,plate_raw` + crop plat yang sudah dikoreksi/diverifikasi.
2. Salin crop ke `dataset_ocr/images/` lalu tambahkan barisnya ke `rec_gt_train.txt`:
   `images/<namafile>	<label>` (pakai kolom `label`, abaikan yang ragu).
3. Usahakan **20–40% data asli** dari total. Dengan 166 crop lengkap saat ini, mulai dari `--synth 500 --val 100`; `--synth 3000` akan membuat porsi data asli terlalu kecil.

## 3. Latih (PaddleOCR rec)

Gunakan lingkungan training PaddleOCR/PaddleX (Linux, GPU sangat disarankan; CPU bisa
tapi lambat). Konfigurasi recognizer harus sama bentuknya dengan backend:

| Hal | Nilai |
|---|---|
| Input | `[batch, 3, 48, 320]` float, **BGR**, `(x/255 - 0.5)/0.5` |
| Output | `[batch, T, C]` logits CTC (argmax per langkah, `0` = blank) |
| Dict | `charset.txt` (36 karakter: A-Z 0-9 + spasi), `use_space_char: true` |
| max_text_length | 12 (plat terpanjang 9 + 2 spasi) |

Contoh (PaddleOCR 2.x; versi 3.x/PaddleX memakai CLI setara — sesuaikan path config):

```bash
python tools/train.py -c configs/rec/PP-OCRv6/PP-OCRv6_rec_small.yml \
  -o Global.character_dict_path=dataset_ocr/charset.txt \
     Global.use_space_char=True \
     Global.max_text_length=12 \
     Train.dataset.data_dir=dataset_ocr \
     Train.dataset.label_file_list=dataset_ocr/rec_gt_train.txt \
     Eval.dataset.data_dir=dataset_ocr \
     Eval.dataset.label_file_list=dataset_ocr/rec_gt_val.txt \
     Global.epoch_num=30 \
     Global.pretrained_model=<path ke weight pra-latih PP-OCRv6 small rec> \
     Global.save_model_dir=out/rec
```

Catatan: weight pra-latih harus model **rec** dengan arsitektur yang sama (ONNX yang ada di
repo tidak bisa langsung di-fine-tune — perlu `.pdparams` asli dari PaddleOCR).


## Jalur yang sudah diuji di mesin ini (CPU)

Terverifikasi jalan di Docker `python:3.10-slim`, tanpa GPU:

```bash
pip install paddlepaddle==2.6.2 "numpy==1.26.4" requests visualdl   opencv-python-headless shapely scikit-image imgaug pyclipper lmdb tqdm rapidfuzz pyyaml attrdict3
git clone --depth 1 --branch release/2.7 https://github.com/PaddlePaddle/PaddleOCR.git
# unduh bobot pra-latih rec Inggris (head CTC 97 kelas; otomatis di-skip saat dict beda)
curl -LO https://paddleocr.bj.bcebos.com/PP-OCRv4/english/en_PP-OCRv4_rec_train.tar
tar -xf en_PP-OCRv4_rec_train.tar
# config contoh: tools/ocr_train/rec_ppocrv4_en_plat.yml (karakter A-Z 0-9, use_space_char)
cd PaddleOCR && python tools/train.py -c ../tools/ocr_train/rec_ppocrv4_en_plat.yml
```

`dataset_ocr/charset_nospace.txt` = 36 baris A-Z 0-9 (spasi ditambahkan otomatis oleh
`use_space_char: True`; jangan masukkan baris spasi ke dict).

Catatan performa terukur (CPU 16 thread, RTX tidak dipakai dari Docker "Kiri"):
- 400 gambar sintetis, PP-OCRv4 rec SVTR_LCNet (MultiHead CTC+NRTR): **±8 menit/epoch**
  (±0,85 gambar/detik) — 2.000 gambar x 10 epoch ≈ 6–7 jam.
- Di GPU (RTX 4060 host / Colab T4): perkiraan 20–40x lebih cepat — disarankan untuk
  training sesungguhnya.


## Jalur Colab T4 (disarankan — GPU gratis)

1. **Buat zip dataset** (sintetis + crop asli dari History):

```bash
# ambil CSV Export dataset dari dashboard (perlu JWT admin):
curl -s http://localhost:8888/api/history/dataset -H "Authorization: Bearer $TOKEN" -o dataset.csv
# lalu:
docker run --rm -v "$PWD:/app" -v "$PWD/..:/export" python:3.12-slim bash -c   "pip install -q pillow numpy && python /app/tools/ocr_train/build_colab_dataset.py      --out /export/dataset_ocr.zip --synth 500 --val 100      --export-csv /export/dataset.csv --api-url http://host.docker.internal:8888 --token $TOKEN"
```

`build_colab_dataset.py` mengunduh crop asli lewat `GET /api/snapshot/{file}`, mengubah label
menjadi format berspasi (`B 7673 TDA`), mencampur sintetis + asli, dan memisahkan crop asli
berdasarkan label plat agar plat yang sama tidak masuk train dan validation sekaligus.

2. **Buka `tools/ocr_train/colab_train_ocr.ipynb` di Google Colab** (unggah file notebook ke
   Colab atau buka lewat GitHub), pilih **Runtime → Change runtime type → T4 GPU**, lalu
   jalankan semua sel. Notebook akan: install PaddleOCR 2.7 + paddlepaddle-gpu 2.6.2 +
   paddle2onnx 1.2.11, unduh bobot `en_PP-OCRv4_rec`, training (±15–40 menit), ekspor ONNX
   via `export_onnx.py` (input `[1,3,48,320]`, output CTC `[1,T,38]`), mengevaluasi di val,
   dan mengunduh `rec_plat_export.zip` (`rec_plat.onnx` + `charset_nospace.txt`).

3. **Pasang di backend**: taruh kedua file di `backend/models/`, set
   `PLATE_OCR_MODEL=models/rec_plat.onnx` dan `PLATE_OCR_DICT=models/charset_nospace.txt`
   di `.env`, restart backend. Rollback: kembalikan env ke model lama.

Catatan penting:
- `paddle2onnx` harus versi **1.2.x** untuk paddle 2.6.x (versi 2.x menolak paddle < 3.0).
- Di sebagian lingkungan `import pyclipper` harus sebelum `import paddle` (kalau tidak
  muncul `zlib.error`); notebook sudah menulis `sitecustomize.py` untuk itu.
- Ekspor sudah diuji lokal: menghasilkan ONNX ±7,6 MB, input dinamis `[?,3,48,?]`,
  output `[1,?,38]` (37 karakter + blank), cocok dengan `recognition.rs` (vocab = blank +
  36 baris dict + spasi).


## Jalur GPU Host (RTX 4060 Windows) — teruji

Di mesin ini training dijalankan di **host Windows** (Docker tidak mendapat GPU karena runtime Kiri).

1. Venv: `python -m venv D:\alpr_ocr_venv`, lalu:
   ```powershell
   pip install "numpy==1.26.4" requests visualdl imgaug pyclipper lmdb rapidfuzz shapely scikit-image pyyaml attrdict3 onnxruntime pillow setuptools tqdm "paddle2onnx==1.3.1"
   pip install paddlepaddle-gpu==2.6.2.post120 --index-url https://www.paddlepaddle.org.cn/packages/stable/cu120/
   pip install nvidia-cuda-runtime-cu12==12.0.146 nvidia-cublas-cu12==12.0.2.224 nvidia-cufft-cu12==11.0.1.95 nvidia-curand-cu12==10.3.1.124 nvidia-cusolver-cu12==11.4.3.1 nvidia-cusparse-cu12==12.0.1.140 nvidia-cuda-nvrtc-cu12==12.0.140 nvidia-cudnn-cu12==8.9.7.29
   ```
   Tambahkan `sitecustomize.py` di `venv/Lib/site-packages` yang memanggil `os.add_dll_directory` untuk semua `nvidia/*/bin` (DLL CUDA/cuDNN).
2. PaddleOCR `release/2.7` + dataset (`build_colab_dataset.py`) + `en_PP-OCRv4_rec_train` di `D:/alpr_ocr_work`; config `config_gpu.yml` (batch 24 agar muat 8 GB VRAM).
3. Pantau & kendalikan dari UI: jalankan di host
   `D:\alpr_ocr_venv\Scripts\python.exe tools/ocr_train/trainer_server.py --workdir D:/alpr_ocr_work --no-autostart`
   (port 8890; backend meneruskan lewat `OCR_TRAINER_URL`, default `http://host.docker.internal:8890`).
   Lalu buka **Settings → Pelatihan Model OCR** (status, progres epoch, akurasi, log, Mulai/Hentikan/Ekspor ONNX).
4. Setelah selesai, `trainer_server` otomatis mengekspor `D:/alpr_ocr_work/rec_plat.onnx` (atau tekan "Ekspor ONNX").
   Pasang: salin ke `backend/models/` + `charset_nospace.txt`, set `PLATE_OCR_MODEL` / `PLATE_OCR_DICT`.

## 4. Ekspor ke ONNX & uji

- Konversi model terbaik ke ONNX dengan bentuk input tetap `[1,3,48,320]` dan output
  `[1,T,C]` (mis. `paddle2onnx` atau skrip export PaddleOCR). Pastikan preprocessing
  sama seperti di atas (BGR, lihat `backend/src/lpr/recognition.rs`).
- Uji cepat di dataset validasi:

```bash
docker run --rm -v "$PWD:/app" -v "$PWD/backend/models:/models:ro" python:3.12-slim \
  bash -c "pip install -q onnxruntime pillow numpy && python /app/tools/probe_plate.py --frames /frames"
```

- Bandingkan akurasi dengan model lama sebelum dipasang.

## 5. Pasang di backend

1. Taruh model baru di `backend/models/` (mis. `PP-OCRv6_small_rec_indonesia.onnx`) +
   dict `charset.txt` sebagai `backend/models/ppocr_id_dict.txt`.
2. Set env di `.env` / `docker-compose.yml`:
   ```
   PLATE_OCR_MODEL=models/PP-OCRv6_small_rec_indonesia.onnx
   PLATE_OCR_DICT=models/ppocr_id_dict.txt
   ```
   (atau timpa file lama `PP-OCRv6_small_rec_onnx.onnx` + `ppocrv6_dict.txt`).
3. `docker compose restart backend`, lalu pantau **Diagnostics → Alur Deteksi**
   (`normalization_rejected`, `plate_candidates`) dan hasil History beberapa hari.
4. Rollback: kembalikan env ke model lama — tidak ada migrasi data.

### Keamanan & akses dari PC lain

- `trainer_server.py` sebaiknya dijalankan dengan token: `--token <acak>` (atau env
  `OCR_TRAINER_TOKEN`); backend mengirim header `X-Trainer-Token` dari env
  `OCR_TRAINER_TOKEN` (sudah didukung di `docker-compose.yml`). Tanpa token, siapa pun di
  LAN bisa memulai/menghentikan training.
- Dashboard boleh dibuka dari PC lain (`http://<IP-server>:8888`) atau di belakang tunnel:
  browser hanya bicara ke backend; backend yang menghubungi trainer di host.
- Bila backend dipindah ke cloud/VPS tanpa GPU host: pakai tombol **"Unggah model dari
  komputer ini"** di Settings → Pelatihan Model OCR (unggah `rec_plat.onnx` +
  `charset_nospace.txt`), atau arahkan `OCR_TRAINER_URL` ke trainer di PC GPU lain.

### Model dibundel di image + unduh/pilih dari UI

Image backend membundel `rec_plat.onnx` + `charset_nospace.txt` sebagai fallback/default;
setting database dapat memilih model lain. Snapshot baca-saja 2026-12-22 pukul 07:20 WIB
mencatat History candidate aktif (lihat laporan kandidat). Di **Settings → Pelatihan Model
OCR → Model OCR tersedia** ada model bundled, legacy, upload, dan kandidat yang lolos katalog.
**Pakai model ini** adalah aksi terpisah yang mengubah setting aktif dan me-restart backend.
Endpoint: `GET /api/ocr-train/models`, `GET /api/ocr-train/models/{id}/{onnx|dict}`,
`POST /api/ocr-train/models/select`.

### Paket trainer (.zip) siap pakai

Dibundel di image (`/app/assets/trainer_pack.zip`) dan bisa diunduh dari **Settings →
Pelatihan Model OCR → "Unduh trainer_pack.zip"** (atau `GET /api/ocr-train/trainer-pack`,
butuh login admin; salinan lokal: `D:\Downloads\trainer_pack.zip`). Isinya: service
trainer lama, `prepare_history_candidate.py`, `run_history_candidate.py`,
`finalize_history_candidate.py`, benchmark/split helpers, skrip setup/PowerShell, font, dan
template config. Default ZIP tidak berisi dataset; `build_trainer_pack.py --dataset-zip PATH`
hanya memasukkan dataset format PaddleOCR secara opt-in. Jangan gunakan opsi itu untuk
`plate-dataset.zip` History. Bangun ulang dengan `python tools/ocr_train/build_trainer_pack.py`.

### Export dataset cepat (ZIP) & metrik akurasi

- **History → Export ZIP (CSV+gambar)** mengunduh `plate-dataset.zip` berisi `dataset.csv`
  + `images/` mengikuti filter aktif (kamera, tanggal, status, Confidence < X, cari plat).
  Label `?` tidak disertakan; endpoint `GET /api/history/dataset-zip`.
  Pakai: `python build_colab_dataset.py --out dataset_ocr.zip --synth 500 --val 100 --export-csv dataset.csv --crops-dir images`.
- **Diagnostics → Akurasi Pembacaan**: % perlu koreksi per model OCR/engine (30 hari) dan per
  hari (10 hari terakhir), dari verifikasi History. Kolom `plate_reads.ocr_model` menyimpan
  identitas model saat baris dibaca (mulai migrasi `20261214320000`).
- Backup harian (`data/backups`) kini ikut menyalin `models/` (model OCR kustom) dan `branding/` (logo).
