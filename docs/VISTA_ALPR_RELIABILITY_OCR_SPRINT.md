# VISTA ALPR — Reliability & OCR Improvement Sprint

## 1. Project Context

![Target VISTA architecture](assets/vista-target-architecture.png)

Project: VISTA
Vehicle Identification System for Terminal Activity
PT. Siam Maspion Terminal (SMT)

Repository:
https://github.com/baguskp/alpr-rust-indonesia

Reference commit:
4301fe94d5bccd9f450663bbc5559d56ee525526

VISTA merupakan sistem ALPR untuk lingkungan terminal pelabuhan, dengan karakteristik:

- Mayoritas kendaraan merupakan truk.
- Menggunakan IP Camera melalui RTSP.
- Mendukung multiple camera.
- Posisi plat nomor tidak selalu ideal.
- Kondisi pencahayaan berubah sepanjang hari.
- Plat nomor dapat kotor, terhalang, miring, pudar, atau tidak standar.
- Kendaraan dapat berhenti, bergerak lambat, atau berjalan beriringan.
- Sistem memiliki operator verification, correction memory, similarity grouping, dataset export, dan OCR training.

Tujuan improvement ini bukan menambahkan sebanyak mungkin fitur, tetapi meningkatkan:

1. Capture quality.
2. Detection reliability.
3. OCR accuracy.
4. Vehicle tracking consistency.
5. Correction memory integrity.
6. Training dataset quality.
7. Runtime performance.
8. Operational reliability.

---

## 2. Mandatory Development Rules

Sebelum melakukan implementasi:

- Periksa git status, branch aktif, dan commit terbaru.
- Analisis implementasi existing.
- Identifikasi improvement yang ternyata sudah tersedia.
- Jangan membuat ulang fitur yang sudah tersedia.
- Pertahankan Rust sebagai backend utama.
- Python tetap dapat digunakan untuk OCR sidecar dan training.
- Pertahankan kompatibilitas database dan API existing.
- Gunakan database migration untuk perubahan schema.
- Jangan menghapus dataset, model, maupun historical evidence.
- Jangan melakukan perubahan konfigurasi production secara otomatis.
- Jangan mengganti model OCR production tanpa benchmark.
- Jangan menganggap confidence OCR sebagai bukti bahwa OCR benar.
- Jangan melakukan auto-training dari hasil OCR yang belum diverifikasi.
- Jangan melakukan perubahan unrelated terhadap UI, branding, dan fitur lainnya.
- Hindari penambahan dependency apabila library existing mencukupi.

Implementasi dilakukan per fase.

Setiap fase wajib mempunyai:

- Analisis masalah.
- Perubahan source code.
- Unit test.
- Integration test jika relevan.
- Acceptance criteria.
- Dokumentasi konfigurasi.
- Hasil pengujian.
- Git commit terpisah.

Jangan lanjut ke fase berikutnya apabila fase sebelumnya mengalami regression.

---

# PHASE 0 — Baseline & Instrumentation

Priority: P0

## Objective

Mengetahui performa VISTA sebelum melakukan improvement.

Jangan mengoptimasi sistem tanpa mengetahui baseline.

Tambahkan atau lengkapi metrics existing untuk:

- Frames received.
- Frames processed.
- Frames skipped.
- Plate detected.
- OCR attempted.
- OCR successful.
- OCR empty.
- OCR rejected.
- Unique vehicle passages.
- Duplicate suppressed.
- Uncertain reads.
- Operator corrected.
- Rectification successful.
- Rectification rejected.
- Rectification timeout.
- Inference duration.
- OCR duration.
- Queue depth.
- End-to-end latency.

Metrics harus dapat dipisahkan berdasarkan:

- Camera ID.
- OCR engine.
- Model version.
- Day/night, jika data tersedia.

Hindari memasukkan nomor plat sebagai label metric karena dapat menyebabkan high-cardinality metrics.

Buat reporting baseline sebelum dan setelah improvement.

## Acceptance Criteria

- Dapat diketahui apakah masalah terjadi pada capture, detection, OCR, tracking, atau post-processing.
- Tidak ada perubahan behavior production selama baseline collection.
- Dataset evaluasi dapat digunakan kembali pada fase berikutnya.

---

# PHASE 1 — Correction Memory Integrity

Priority: P0 / Critical

## Files to inspect

- backend/src/lpr/plate.rs
- backend/src/lpr/system.rs
- backend/src/handlers/plates.rs
- Database migrations and schema.

## Existing Problem

Correction memory saat ini menggunakan raw plate sebagai key.

Confirmation counter dapat bertambah ketika operator melakukan koreksi berulang pada record yang sama.

Mapping sebelumnya juga berpotensi tertimpa apabila raw OCR yang sama mendapatkan corrected plate berbeda.

Contoh:

OCR incorrect: B1234TDA
Correction:    B1234TCA

Operator menyimpan koreksi pada record yang sama sebanyak tiga kali.

Sistem tidak boleh menganggapnya sebagai tiga independent confirmations.

Contoh kedua:

B1234TDA -> B1234TCA
B1234TDA -> B1234TGA

Kedua hasil koreksi merupakan conflicting evidence, bukan alasan untuk menimpa mapping sebelumnya secara langsung.

## Required Improvements

Pisahkan:

1. Raw OCR observation.
2. Normalized OCR result.
3. Track consensus.
4. Correction suggestion.
5. Operator verified result.
6. Correction learning evidence.

Raw OCR observation harus immutable.

Jangan menggunakan hasil yang sudah dikoreksi oleh correction memory sebagai raw observation untuk learning berikutnya.

Gunakan independent vehicle passage sebagai sumber confirmation.

Simpan history correction secara auditable.

### Suggested Schema

Adaptasikan dengan database dan tipe primary key existing.

```sql
CREATE TABLE plate_correction_evidence (
    read_id INTEGER PRIMARY KEY,
    passage_id TEXT NOT NULL,
    camera_id INTEGER NOT NULL,
    raw_plate TEXT NOT NULL,
    verified_plate TEXT NOT NULL,
    verified_by TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_correction_evidence_raw
ON plate_correction_evidence(raw_plate);

CREATE INDEX idx_correction_evidence_passage
ON plate_correction_evidence(passage_id);
```

Satu read_id hanya boleh mempunyai satu active verification.

Riwayat perubahan operator harus tetap tersedia pada audit log terpisah.

Jika satu passage mempunyai lebih dari satu read_id, passage tersebut tetap dihitung sebagai satu independent confirmation.

Jika passage ID belum tersedia, implementasikan persistent unique passage ID.

Jangan hanya menggunakan track_id yang dapat dipakai ulang setelah restart.

### Confirmation Calculation

```sql
SELECT
    camera_id,
    raw_plate,
    verified_plate,
    COUNT(DISTINCT passage_id) AS confirmations
FROM plate_correction_evidence
GROUP BY
    camera_id,
    raw_plate,
    verified_plate;
```

Pastikan conflicting verification dalam passage yang sama tidak dianggap independent evidence.

Simpan juga evidence ketika operator menyatakan bahwa raw OCR sebenarnya benar.

Hal ini penting untuk mendeteksi situasi ketika raw plate terkadang memang merupakan nomor kendaraan yang valid.

### Correction Rules

Recommended initial policy:

- Minimum independent confirmations: 3.
- Minimum agreement ratio: 90%.
- Conflicting mapping: requires review.
- Unverified OCR: never becomes learning evidence.
- Plate containing "?": excluded from automatic correction learning.
- Fuzzy correction: suggestion only.
- Correction memory must not overwrite original OCR output.
- High-confidence valid raw plate must not automatically be replaced by dictionary lookup.

Threshold tersebut bersifat configurable dan perlu dikalibrasi menggunakan data SMT.

Eligibility tidak berarti hasil boleh langsung menggantikan raw OCR.

Default behavior: tampilkan sebagai suggestion.

Automatic application hanya boleh diaktifkan setelah field validation dan tidak boleh dijadikan satu-satunya dasar keputusan transaksi atau akses kendaraan.

### Configuration Proposal

```env
CORRECTION_MODE=suggest
CORRECTION_MIN_CONFIRMATIONS=3
CORRECTION_MIN_AGREEMENT=0.90
CORRECTION_FUZZY_AUTO_APPLY=false
```

Gunakan mekanisme konfigurasi existing jika sudah tersedia.

## Required Tests

- Repeated correction of same read_id does not increase confirmations.
- Multiple reads from same passage count as one confirmation.
- Independent vehicle passages increase confirmations.
- Conflicting corrections are retained and flagged.
- Correct OCR verification can contradict previous memory.
- Re-verification updates active evidence.
- Uncertain plates are excluded from learning.
- Concurrent verification requests remain consistent.
- Raw OCR remains unchanged.
- API/database migration remains backward compatible.

Existing correction memory yang tidak memiliki independent provenance harus ditandai sebagai legacy/unvalidated, bukan dianggap otomatis valid setelah migration.

---

# PHASE 2 — OCR Benchmark Accuracy

Priority: P0 / Critical

## Files to inspect

- backend/src/lpr/recognition.rs
- tools/ocr_train/benchmark_ocr_candidates.py
- OCR model configuration.
- OCR dictionaries.

## Existing Problems

Benchmark preprocessing belum benar-benar identik dengan Rust production runtime.

Rust recognizer mempertahankan aspect ratio dan menggunakan zero-padding.

Python benchmark melakukan resize langsung menjadi 320x48.

Benchmark juga menggunakan charset_nospace.txt secara tetap, padahal model OCR yang berbeda dapat memerlukan dictionary berbeda.

Character accuracy menggunakan positional zip comparison, sehingga missing characters dan additional characters tidak dihitung dengan benar.

## Required Improvements

Jadikan production preprocessing sebagai reference implementation.

Ideal approach:

- Jalankan benchmark menggunakan Rust recognition pipeline yang sama dengan production.

Alternative:

- Python benchmark diperbolehkan jika preprocessing dan decoder telah diuji parity dengan Rust.

Setiap model harus memiliki metadata:

- Model name.
- Model version.
- Model checksum.
- Dictionary path.
- Dictionary checksum.
- Input dimensions.
- Channel order.
- Normalization.
- Resize strategy.
- CTC blank index.
- Space token configuration.
- Output type: logits/probabilities.

Jangan hardcode satu dictionary untuk semua model.

### Suggested Python Preprocessing

Referensi berdasarkan recognition.rs pada commit review.

```python
import math
import cv2
import numpy as np


def make_input(image: np.ndarray) -> np.ndarray:
    if image is None or image.size == 0:
        raise ValueError("Invalid OCR input")

    target_height = 48
    max_width = 320

    height, width = image.shape[:2]

    new_width = min(
        max_width,
        max(1, math.ceil(target_height * width / height))
    )

    resized = cv2.resize(
        image,
        (new_width, target_height),
        interpolation=cv2.INTER_LINEAR
    )

    normalized = resized.astype(np.float32) / 255.0
    normalized = (normalized - 0.5) / 0.5

    tensor = np.zeros(
        (1, 3, target_height, max_width),
        dtype=np.float32
    )

    tensor[0, :, :, :new_width] = normalized.transpose(2, 0, 1)

    return tensor
```

OpenCV image menggunakan BGR sehingga sesuai dengan urutan channel runtime yang direview.

Namun, interpolation OpenCV belum tentu menghasilkan pixel yang identik dengan Rust image::FilterType::Triangle.

Tambahkan parity test terhadap tensor actual Rust atau prioritaskan shared Rust preprocessing.

### Dictionary Validation

```python
def validate_vocabulary(output, vocabulary):
    output_classes = output.shape[-1]

    if output_classes != len(vocabulary):
        raise ValueError(
            f"Model classes={output_classes}, "
            f"vocabulary size={len(vocabulary)}"
        )
```

Mismatch harus menyebabkan benchmark gagal secara eksplisit, bukan decoder mengabaikan karakter yang tidak dikenal.

### Proper Character Error Rate

Implementasikan Levenshtein Distance.

```python
def edit_distance(reference: str, prediction: str) -> int:
    previous = list(range(len(prediction) + 1))

    for i, a in enumerate(reference, start=1):
        current = [i]

        for j, b in enumerate(prediction, start=1):
            current.append(min(
                current[j - 1] + 1,
                previous[j] + 1,
                previous[j - 1] + (a != b)
            ))

        previous = current

    return previous[-1]


def calculate_metrics(results):
    if not results:
        raise ValueError("Empty benchmark dataset")

    total_chars = sum(len(gt) for gt, pred in results)

    if total_chars == 0:
        raise ValueError("Empty ground truth")

    errors = sum(
        edit_distance(gt, pred)
        for gt, pred in results
    )

    exact_matches = sum(
        gt == pred for gt, pred in results
    )

    return {
        "samples": len(results),
        "exact_plate_accuracy": exact_matches / len(results),
        "character_error_rate": errors / total_chars,
        "exact_matches": exact_matches,
        "total_edit_errors": errors,
    }
```

CER dapat melebihi 100% jika insertion error sangat banyak. Jangan menyembunyikan kondisi tersebut.

### Required Benchmark Metrics

- Exact plate accuracy.
- Character error rate / CER.
- Empty result rate.
- Uncertain result rate.
- False confident read rate.
- Mean latency.
- P50 latency.
- P95 latency.
- P99 latency.
- Throughput.
- CPU utilization.
- Memory usage.

Pisahkan:

1. OCR-only benchmark.
2. End-to-end detection and recognition benchmark.

Model OCR tidak boleh dianggap lebih baik hanya karena berhasil membaca dataset crop yang sudah bersih.

## Dataset Rules

- Gunakan verified ground truth.
- Jangan benchmark menggunakan training dataset yang sama.
- Pisahkan training, validation, dan test berdasarkan vehicle passage.
- Untuk generalization test, pisahkan juga berdasarkan identitas plat dan/atau kamera.
- Hindari near-duplicate images pada split berbeda.
- Gunakan test dataset yang immutable.
- Gunakan sampel siang, malam, blur, glare, perspektif ekstrem, plat kotor, dan plat truk.
- Catat image yang gagal dibuka, timeout, atau gagal diproses.
- Jangan diam-diam mengeluarkan OCR failure dari perhitungan accuracy.

Laporkan jumlah sampel yang memenuhi syarat dan denominator setiap metric.

### Required Tests

```python
assert edit_distance("B1234AB", "B1234AB") == 0
assert edit_distance("B1234AB", "B123AB") == 1
assert edit_distance("B1234AB", "B12345AB") == 1
assert edit_distance("B1234AB", "B1234AC") == 1
assert edit_distance("B1234AB", "") == 7
```

Benchmark model default production serta model alternatif yang tersedia menggunakan dataset identik.

Jangan mengganti model production sampai hasil benchmark selesai dan disetujui.

---

# PHASE 3 — Best Frame Selection & Capture Quality

Priority: P1 / High Impact

## Files to inspect

- backend/src/lpr/system.rs
- backend/src/lpr/pipeline.rs
- backend/src/lpr/batch.rs
- backend/src/services/snapshot.rs
- RTSP capture and tracking modules.

## Objective

Jangan menjadikan frame pertama atau frame dengan confidence OCR tertinggi sebagai satu-satunya evidence terbaik.

Satu truk dapat menghasilkan banyak frame dalam satu passage.

VISTA harus memilih frame berdasarkan keterbacaan gambar.

## Capture Architecture

RTSP Frame
    -> Plate Detection
    -> Track Association
    -> Native Resolution Crop
    -> Image Quality Assessment
    -> Top-K Candidate Selection
    -> OCR
    -> Multi-frame Consensus
    -> Final Evidence Selection
    -> Database Event

Lakukan tracking berdasarkan plate detection, bukan hanya OCR yang berhasil.

Jika OCR gagal, tracking terhadap plate yang terdeteksi tetap dilanjutkan.

Gunakan detector bbox pada native source frame dengan transformasi koordinat yang benar.

Jangan mengambil crop dari low-resolution inference tensor apabila native frame tersedia.

## Quality Metrics

Tambahkan image quality evaluation berdasarkan:

### Sharpness

Variance of Laplacian atau metode lightweight equivalent.

### Native Resolution

Width, height, dan area plate crop dalam pixel sebelum upscaling.

### Exposure

- Underexposure.
- Overexposure.
- Clipped dark pixels.
- Clipped bright pixels.

### Contrast

Kontras karakter dengan background.

### Completeness

- Plate crop tidak terpotong.
- Bbox tidak keluar dari frame.
- Margin crop mencukupi.
- Plate tidak tertutup objek.

### Perspective

Gunakan geometry score dari rectification jika tersedia.

Jangan hanya mengandalkan aspect ratio untuk menilai plat dua baris.

### Detection Score

Confidence dari plate detector.

## Suggested Rust Structures

```rust
#[derive(Debug, Clone)]
pub struct CaptureQuality {
    pub sharpness: f32,
    pub resolution: f32,
    pub exposure: f32,
    pub contrast: f32,
    pub completeness: f32,
    pub detection_score: f32,
}

impl CaptureQuality {
    pub fn score(&self) -> f32 {
        let normalized = |value: f32| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };

        normalized(self.sharpness)       * 0.30 +
        normalized(self.resolution)      * 0.25 +
        normalized(self.exposure)        * 0.15 +
        normalized(self.contrast)        * 0.10 +
        normalized(self.completeness)    * 0.15 +
        normalized(self.detection_score) * 0.05
    }
}
```

Weights di atas merupakan starting point, bukan hasil kalibrasi CCTV SMT.

Normalize setiap quality metric berdasarkan distribusi real-world data.

Jangan memasukkan raw variance of Laplacian langsung ke formula tanpa normalization.

Crop yang terpotong atau invalid harus ditangani melalui hard rejection/gating, bukan hanya weighting.

## Top-K Frame Buffer

Per vehicle passage simpan:

- Total observation count.
- Best original crop.
- Top 3-5 candidate crops.
- OCR observations.
- Quality scores.
- First seen timestamp.
- Last seen timestamp.
- Camera ID.
- Track ID.
- Passage ID.

Recommended initial configuration:

```env
CAPTURE_TOP_K=5
CAPTURE_MIN_FRAME_INTERVAL_MS=100
CAPTURE_MAX_TRACK_DURATION_SECS=30
CAPTURE_QUALITY_ENABLED=true
```

Sesuaikan berdasarkan FPS, kecepatan kendaraan, kemampuan server, dan kondisi lapangan.

Top-K buffer harus bounded.

Jangan menyimpan semua full-resolution frames ke memory.

Pisahkan:

- Bounded evidence buffer.
- Lightweight voting/observation statistics.

Menghapus frame dari buffer tidak boleh menghilangkan statistik observation count.

Jika truk berhenti lama, selesaikan atau lanjutkan track berdasarkan lifecycle yang jelas. Jangan menciptakan passage baru hanya karena timeout tanpa pemeriksaan continuity.

## Original Evidence Policy

Simpan original plate crop pada native resolution sebelum upscaling, denoising, sharpening, atau rectification.

Pisahkan jenis evidence:

- Native crop.
- Full frame, jika diperlukan.
- Rectified crop.
- Enhanced crop.
- Actual OCR input.

Simpan metadata hubungan antar-image dengan frame ID dan passage ID.

Jika existing original crop merupakan hasil resize 3x atau WebP encoding, jangan menyebutnya native original tanpa metadata yang tepat.

Tambahkan optional lossless original crop jika storage budget memungkinkan.

## Failed Capture Handling

Plate terdeteksi tetapi OCR gagal tidak boleh langsung hilang.

Gunakan status:

- DETECTED_NO_READ.
- UNCERTAIN.
- RECOGNIZED.
- VERIFIED.

Sesuaikan dengan status existing; jangan merusak API compatibility.

Simpan maksimal satu evidence terbaik per failed passage secara configurable agar dapat direview operator.

Failed capture penting sebagai sumber dataset real-world.

## Acceptance Criteria

- Frame dipilih berdasarkan kualitas, bukan urutan kedatangan.
- OCR failure tidak menyebabkan detector observation hilang.
- Satu kendaraan mempunyai satu bounded candidate buffer.
- Native image tetap tersedia.
- Memory usage tidak terus naik saat truk berhenti lama.
- Evidence final berasal dari passage yang sama.
- Capture quality dapat dievaluasi per kamera.

---

# PHASE 4 — Track-Based Multi-frame OCR Consensus

Priority: P1 / High Impact

## Files to inspect

- backend/src/lpr/system.rs
- backend/src/lpr/batch.rs
- backend/src/lpr/plate.rs
- backend/src/lpr/recognition.rs

## Existing Implementation

Character voting per (camera_id, track_id) sudah tersedia.

Jangan membuat ulang fitur tersebut.

Improve existing implementation agar menggunakan weighted voting dan confidence yang konsisten.

## Existing Problems

Character vote menggunakan jumlah kemunculan, tanpa weighting kualitas frame.

Hasil tie berpotensi dipilih secara tidak deterministik.

Consensus dapat diproses kembali menggunakan confidence dari frame terakhir melalui mask_uncertain_chars.

Selain itu, fuzzy vote dan pass_cache masih berpotensi menggabungkan dua kendaraan berbeda berdasarkan kemiripan teks pada kamera yang sama.

Contoh:

B1234TDA
B1234TCA

Kedua kendaraan dapat benar-benar berbeda.

Kesamaan teks tidak boleh menjadi bukti bahwa kendaraan merupakan physical track yang sama.

## Required Improvements

Gunakan primary identity:

- Camera ID.
- Camera session / tracking generation.
- Track ID.
- Persistent passage ID.

Voting harus dibatasi pada satu physical passage.

Jangan melakukan fuzzy vote lintas track berdasarkan plate text saja.

Duplicate suppression harus mengutamakan physical track continuity.

Review pass_cache dan send_finalized_batch karena fuzzy distance <= 2 dalam 30 detik dapat menghilangkan event kendaraan berikutnya.

## Weighted Character Voting

Bobot karakter:

```text
character_weight =
    calibrated_character_confidence
    * frame_quality_score
    * observation_weight
```

Observation weight dapat digunakan untuk mengurangi pengaruh hampir-identical consecutive frames.

Jangan menghitung OCR original dan rectified dari frame yang sama sebagai dua independent frames.

Confidence dari OCR engine berbeda tidak boleh langsung dianggap comparable tanpa calibration.

### Suggested Rust Implementation

```rust
use std::collections::{HashMap, HashSet};

#[derive(Default, Debug)]
pub struct CharacterVote {
    pub weight: f32,
    pub frames: HashSet<u64>,
}

pub fn add_vote(
    votes: &mut HashMap<char, CharacterVote>,
    character: char,
    frame_id: u64,
    confidence: f32,
    quality: f32,
) {
    if !character.is_ascii_alphanumeric()
        || !confidence.is_finite()
        || !quality.is_finite()
    {
        return;
    }

    let weight = confidence.clamp(0.0, 1.0)
        * quality.clamp(0.0, 1.0);

    if weight <= 0.0 {
        return;
    }

    let vote = votes.entry(character).or_default();

    if vote.frames.insert(frame_id) {
        vote.weight += weight;
    }
}

pub fn resolve_character(
    votes: &HashMap<char, CharacterVote>,
    min_frames: usize,
    min_share: f32,
    min_margin: f32,
) -> Option<(char, f32)> {
    let mut ranked: Vec<_> = votes.iter().collect();

    ranked.sort_by(|a, b| {
        b.1.weight.total_cmp(&a.1.weight)
            .then_with(|| a.0.cmp(b.0))
    });

    let (best_char, best_vote) = ranked.first()?;

    let total: f32 = ranked
        .iter()
        .map(|(_, vote)| vote.weight)
        .sum();

    if total <= 0.0 {
        return None;
    }

    let runner_up = ranked
        .get(1)
        .map(|(_, vote)| vote.weight)
        .unwrap_or(0.0);

    let share = best_vote.weight / total;
    let margin = (best_vote.weight - runner_up) / total;

    if best_vote.frames.len() >= min_frames
        && share >= min_share
        && margin >= min_margin
        && best_vote.weight > runner_up
    {
        Some((**best_char, share))
    } else {
        None
    }
}
```

Tambahkan frame-level deduplication sebelum add_vote agar variant OCR dari satu frame tidak memberi multiple votes pada position yang sama.

Voting state harus bounded dan dibersihkan saat track selesai.

Share merupakan voting support, bukan calibrated probability of correctness.

### Suggested Config

```env
PLATE_CHAR_MIN_VOTES=3
PLATE_CHAR_MIN_SHARE=0.70
PLATE_CHAR_MIN_MARGIN=0.15
PLATE_VOTE_WINDOW_SECS=5
```

Threshold merupakan initial configuration untuk evaluasi.

## OCR Alignment

Jangan melakukan positional character voting secara langsung apabila panjang hasil OCR berbeda.

Contoh:

B1234AB
B124AB
B1234A8

Jika salah satu karakter hilang, index berikutnya dapat bergeser.

Implementasikan conservative sequence alignment menggunakan Levenshtein alignment atau equivalent.

Jika alignment ambiguous:

- Jangan memaksa character consensus.
- Simpan multiple candidate strings.
- Pilih hasil dengan support lebih kuat.
- Mark uncertain bila tidak dapat dipastikan.

## Uncertain Character Handling

Jika tidak ada sufficient consensus, gunakan "?" sesuai existing policy.

Hasil masking harus menggunakan consensus support yang baru, bukan raw confidence frame terakhir.

Character score harus tetap aligned setelah:

- Normalization.
- Removal of spaces.
- CTC decoding.
- Sequence alignment.
- Consensus generation.

Correction memory tidak boleh mencemari raw character voting.

## Required Tests

- Identical observations menghasilkan consensus yang sama.
- Single high-confidence outlier tidak mengalahkan beberapa good-quality frames tanpa alasan.
- Tie menghasilkan uncertain, bukan karakter acak.
- Missing character tidak menggeser seluruh voting.
- Kamera berbeda tidak berbagi voting state.
- Track berbeda tidak berbagi voting state.
- Track ID reuse setelah restart tidak membawa state lama.
- Dua truk dengan plat berbeda satu karakter menghasilkan dua event.
- Original dan rectified dari frame yang sama tidak double vote.
- Consensus yang valid tidak kembali tertimpa confidence frame terakhir.
- State dibersihkan ketika passage selesai.

---

# PHASE 5 — Adaptive Auto Rectification

Priority: P1

## Files to inspect

- alpr-ocr/rectify.py
- backend/src/lpr/system.rs
- backend/src/lpr/pipeline.rs
- backend/src/services/snapshot.rs
- docs/VISTA_AUTO_RECTIFY_RESULT.md

## Existing Implementation

Auto rectification sudah memiliki geometry detection dan validation.

Jangan mengganti algoritma tersebut tanpa bukti regression atau benchmark yang jelas.

Existing code menggunakan original crop untuk OCR dan rectified crop sebagai evidence.

Pertahankan original crop sebagai baseline.

## Existing Problem

Rectification dipanggil secara synchronous menggunakan block_on sebelum OCR.

Sidecar timeout dapat menambah inference latency dan menghambat multi-camera processing.

## Required Architecture

```text
Native Crop
    |
    +-- Original OCR ----------------------+
    |                                      |
    +-- Rectification Eligibility Check    |
            |                              |
            +-- Async Rectification        |
                    |                      |
                    +-- Rectified OCR -----+
                                           |
                                  Candidate Selection
                                           |
                                    Track Consensus
```

## Rectification Eligibility

Rectification tidak harus dilakukan pada semua frame.

Gunakan jika:

- Geometry menunjukkan perspective distortion.
- Original OCR menghasilkan empty result.
- Original OCR menghasilkan low confidence.
- Original OCR tidak memenuhi valid plate structure.
- Original OCR bertentangan dengan track consensus.

Jika frame sudah cukup baik, skip rectification.

Untuk menghemat CPU, prioritaskan rectification pada Top-K frame.

## Worker Requirements

- Separate bounded worker queue.
- Configurable concurrency.
- Timeout handling.
- Queue full handling.
- Per-camera fairness.
- Fallback to original OCR.
- Cancellation atau deadline ketika passage sudah tidak relevan.
- Tidak menghambat RTSP ingestion.
- Tidak menyebabkan unbounded memory growth.

Jangan melakukan tokio::spawn tanpa batas untuk setiap frame.

Gunakan fixed worker pool, bounded Tokio mpsc channel, atau equivalent implementation.

Jika queue penuh:

- Skip atau defer rectification low-priority.
- Original OCR tetap berjalan.
- Record metric.

## Suggested Configuration

```env
RECTIFY_ENABLED=true
RECTIFY_MODE=adaptive
RECTIFY_WORKERS=2
RECTIFY_QUEUE_CAPACITY=32
RECTIFY_TIMEOUT_MS=1000
RECTIFY_MAX_CANDIDATES_PER_PASSAGE=3
```

Nilai tersebut sebagai titik awal load test, bukan production SLA.

## Rectification Validation

Reject hasil rectification jika:

- Four-point geometry invalid.
- Polygon tidak convex.
- Crop terpotong.
- Aspect ratio tidak masuk akal untuk layout yang terdeteksi.
- Output image terlalu kecil.
- Geometry score rendah.
- Transform menghasilkan distortion ekstrem.

Jangan selalu menganggap gambar yang tampak lebih lurus pasti lebih akurat untuk OCR.

## Acceptance Criteria

- Sidecar failure tidak menghentikan original OCR.
- Queue penuh tidak menghentikan RTSP ingestion.
- Original evidence tetap tersedia.
- Native dan rectified berasal dari frame yang sama.
- Rectification dapat di-disable tanpa regression.
- Runtime latency dapat diukur.
- Multi-camera performance diuji dengan replay yang identik sebelum dan sesudah improvement.

---

# PHASE 6 — Multi-Variant OCR

Priority: P2

## Objective

Menentukan OCR input terbaik berdasarkan bukti, bukan asumsi bahwa enhancement selalu meningkatkan accuracy.

Supported image variants:

1. Original.
2. Rectified.
3. Mild contrast enhancement.
4. Grayscale/CLAHE, jika sesuai dengan model.
5. Mild sharpening, jika diperlukan.

Jangan menjalankan semua variant untuk semua frame.

Gunakan adaptive escalation.

## Suggested Recognition Flow

```text
Run Original OCR
    |
    +-- Result reliable and consistent?
           |
           +-- YES -> Add observation
           |
           +-- NO  -> Try validated rectification
                           |
                           +-- Still uncertain?
                                  |
                                  +-- Try enhancement
                                  |
                                  +-- Mark uncertain
```

Original OCR harus tetap menjadi fallback.

Gunakan candidate scoring berdasarkan:

- Calibrated OCR confidence.
- Per-character scores.
- Image quality.
- Plate syntax compatibility.
- Track consensus support.
- Number of independent observations.

Plate syntax hanya digunakan sebagai supporting signal.

Jangan memaksa mengganti karakter autentik agar cocok dengan format umum plat Indonesia.

Jangan menambahkan karakter yang tidak memiliki image evidence.

## Super Resolution Policy

AI super resolution tidak menjadi default OCR preprocessing pada sprint ini.

Super resolution berpotensi menciptakan detail visual yang tidak terdapat pada original image.

Jika akan dievaluasi:

- Jadikan experimental OCR variant.
- Pertahankan native evidence.
- Label reconstructed image sebagai enhanced.
- Benchmark menggunakan test dataset terpisah.
- Jangan otomatis menganggap reconstructed characters sebagai ground truth.

Prioritaskan kualitas capture, optical framing, native crop, dan multi-frame consensus terlebih dahulu.

---

# PHASE 7 — Training Dataset Integrity & Character Segmentation

Priority: P0 for dataset safety
Priority: P2 for advanced segmentation

## Files to inspect

- tools/ocr_train/build_character_dataset.py
- tools/ocr_train/trainer_server.py
- Dataset export handlers.
- Training launcher.
- Model management modules.

## Existing Problem

Character dataset builder membagi gambar berdasarkan equal-width approximation.

Contoh:

```python
x1 = round(index * width / len(label))
x2 = round((index + 1) * width / len(label))
```

Metode tersebut tidak memperhitungkan:

- Perbedaan lebar karakter.
- Spasi antara kode wilayah dan angka.
- Margin plat.
- Plat dua baris.
- Baut.
- Tanggal masa berlaku.
- Perspective distortion.
- Karakter yang menyatu atau terputus.

Jika langsung digunakan sebagai training ground truth, hasil training dapat menjadi lebih buruk.

## Immediate Safety Improvement

Tandai equal-width segmentation sebagai:

```text
UNVERIFIED_SEGMENTATION
```

Jangan memasukkannya ke production training dataset tanpa verification.

## Primary Training Strategy

Prioritaskan full-plate OCR sequence training menggunakan existing verified text labels jika architecture OCR mendukung CTC sequence recognition.

Character segmentation tidak wajib untuk melatih sequence recognizer.

Per-character training dibuat jika terdapat kebutuhan model character classifier atau diagnostic yang jelas.

## Advanced Character Segmentation

Implementasikan secara terpisah dan hanya jika diperlukan.

Possible pipeline:

```text
Original/rectified crop
    -> Text region detection
    -> Polarity detection
    -> Adaptive threshold
    -> Connected component analysis
    -> Character candidate filtering
    -> Row detection
    -> Left-to-right ordering per row
    -> Alignment with verified label
    -> Operator validation
    -> Character dataset export
```

Connected components bukan jaminan character boundary selalu benar.

Reject atau flag:

- Component count berbeda dari label length.
- Ambiguous merged character.
- Split character.
- Full character tidak masuk bbox.
- Expiry date ikut dianggap registration number.
- Row ordering tidak jelas.

## Suggested Export Manifest

```json
{
  "source_read_id": 123,
  "passage_id": "example-passage-id",
  "camera_id": 2,
  "label": "B1234AB",
  "verification_status": "VERIFIED",
  "image_variant": "native",
  "segmentation_method": "connected_components",
  "segmentation_status": "REQUIRES_REVIEW",
  "dataset_version": "example-version"
}
```

Simpan:

- Source evidence reference.
- Dataset version.
- Verified label.
- Verification provenance.
- Crop coordinates.
- Preprocessing version.
- Image checksum.
- Train/validation/test split.
- Model compatibility.

## Dataset Eligibility

Only include:

- Operator verified plate.
- Complete label.
- Valid source image.
- No unresolved correction conflict.
- No uncertain character "?".

OCR confidence tinggi bukan syarat cukup untuk training dataset.

## Dataset Quality Control

Tambahkan laporan:

- Total images.
- Total unique passages.
- Total unique plate identities.
- Camera distribution.
- Day/night distribution.
- Character frequency.
- Duplicate and near-duplicate images.
- Invalid labels.
- Missing files.
- Rejected segmentation.
- Unverified samples.
- Training/validation/test leakage.

## Model Release Flow

```text
Verified Dataset
    -> Dataset Validation
    -> Immutable Dataset Version
    -> Training
    -> Validation
    -> Independent Test Benchmark
    -> Candidate Model
    -> Shadow Evaluation
    -> Manual Approval
    -> Production Model
```

Jangan melakukan automatic promotion setelah training selesai.

Simpan previous production model untuk rollback.

---

# PHASE 8 — Visual Similarity Improvement

Priority: P2

## Files to inspect

- backend/src/lpr/similarity.rs
- backend/src/handlers/plates.rs

## Existing Implementation

Gradient hash 16x16 dengan Hamming distance threshold 24 sudah tersedia.

Implementasi ini berguna untuk:

- Operator review.
- Similarity search.
- Duplicate dataset identification.
- Prioritization of labeling.

## Required Improvements

Jangan menggunakan visual similarity sebagai bukti bahwa dua nomor plat pasti sama.

Similarity grouping hanya merupakan suggestion.

Perceptual hash dapat menganggap dua plat berbeda tetapi mempunyai layout dan karakter hampir sama sebagai gambar yang mirip.

### Required Behavior

- Group similar plate images.
- Display individual members.
- Display verified-label conflicts.
- Allow operator to split groups.
- Allow operator to exclude incorrect members.
- Do not silently propagate labels.
- Do not automatically merge vehicle passages.
- Preserve label history.

Jika tersedia bulk verification, tampilkan preview seluruh anggota dan minta explicit operator confirmation.

## Threshold Calibration

Gunakan verified image pairs:

- Same plate, different passage.
- Same plate, different lighting.
- Same plate, different perspective.
- Different plate, one character difference.
- Different plate, same layout.
- Different plate, similar character shapes.

Hitung:

- Similarity precision.
- Similarity recall.
- False match rate.
- False non-match rate.

Jadikan threshold configurable.

Pertahankan threshold existing sebagai baseline sampai calibration selesai.

Pastikan grouping deterministik dan tidak membentuk grup besar hanya karena transitive similarity yang lemah.

## Acceptance Criteria

- Tidak ada perubahan ground truth otomatis.
- Conflicting labels terlihat jelas.
- Similarity grouping tidak memengaruhi vehicle identity.
- Threshold dapat dievaluasi menggunakan dataset nyata.
- Tidak ada duplicate leakage antar training/test split.

---

# PHASE 9 — Multi-Camera Performance & Operational Reliability

Priority: P1

## Objective

Memastikan improvement tidak membuat VISTA lambat atau tidak stabil ketika jumlah CCTV bertambah.

## Requirements

- Bounded RTSP frame queues.
- Bounded OCR queues.
- Bounded rectification queues.
- Fair scheduling antar-camera.
- Backpressure policy.
- Per-camera frame processing rate.
- Per-camera inference latency.
- Independent RTSP reconnect.
- Timeout and error isolation.
- Proper shutdown.
- Bounded tracking state.
- Database write latency monitoring.

Untuk live recognition, hindari memproses backlog frame lama tanpa batas.

Jika server overload, prioritaskan freshness dan effective capture rate, sambil tetap mencatat dropped frames dan mengevaluasi missed passages.

Satu kamera yang bermasalah tidak boleh menghentikan kamera lain.

Uji minimal:

- Single camera.
- Multiple cameras sesuai jumlah deployment SMT.
- RTSP interruption.
- Slow rectification sidecar.
- OCR sidecar timeout.
- Truk berhenti lama.
- Dua truk beriringan.
- Full queue.
- Server restart.

Protect RTSP credentials dan evidence dari exposure melalui log.

Gunakan konfigurasi retention dan access control sesuai kebijakan internal SMT.

---

# PHASE 10 — Global Acceptance Test

Gunakan recorded RTSP sample atau replay dataset yang sama untuk membandingkan baseline dengan candidate implementation.

## Test Cases

TC-01
Satu truk melewati kamera.
Expected: satu vehicle passage, evidence terbaik tersimpan.

TC-02
Dua truk beriringan dengan plat berbeda satu karakter.
Expected: dua vehicle passages, tidak terhapus oleh fuzzy deduplication.

TC-03
Plat terdeteksi tetapi OCR gagal.
Expected: failed capture tetap tercatat untuk review.

TC-04
Plat miring.
Expected: original tersimpan, rectification divalidasi, hasil OCR dapat dibandingkan.

TC-05
Truk berhenti dalam waktu lama.
Expected: memory bounded dan tidak menghasilkan duplicate passage tanpa alasan.

TC-06
Operator menyimpan koreksi berulang.
Expected: independent confirmation count tidak bertambah.

TC-07
Correction mapping berkonflik.
Expected: conflicting evidence dipertahankan, automatic correction tidak dijalankan.

TC-08
OCR menghasilkan panjang teks berbeda antar-frame.
Expected: sequence alignment atau uncertain status, bukan positional voting yang salah.

TC-09
Rectification sidecar offline.
Expected: original OCR dan RTSP tetap berjalan.

TC-10
Kamera terputus.
Expected: kamera lainnya tetap berfungsi.

TC-11
Training dataset memiliki sample tanpa verification.
Expected: sample tidak eligible untuk training.

TC-12
Dictionary model tidak cocok dengan output classes.
Expected: benchmark gagal secara eksplisit.

TC-13
Banyak CCTV aktif bersamaan.
Expected: queue dan memory tetap bounded, tidak ada starvation pada salah satu kamera.

TC-14
Operator mengoreksi kembali verification sebelumnya.
Expected: active evidence direvisi dan riwayat tetap tersimpan.

TC-15
Dua plat berbeda masuk similarity group yang sama.
Expected: tidak terjadi automatic label propagation maupun merging passage.

---

# RELEASE METRICS

Bandingkan before dan after:

1. Vehicle passage recall.
2. Exact plate recognition accuracy.
3. Character error rate.
4. False confident read rate.
5. Missed vehicle events.
6. Duplicate vehicle events.
7. Operator correction rate.
8. Uncertain read rate.
9. Failed capture rate.
10. P95 end-to-end latency.
11. CPU and RAM usage.
12. Performance per camera.

Gunakan manually annotated passages untuk menghitung missed events.

Laporkan exact plate accuracy terhadap seluruh eligible actual passages, bukan hanya terhadap hasil OCR yang sukses.

Pisahkan juga accuracy among accepted reads dan coverage, sehingga sistem tidak tampak lebih akurat hanya karena menolak banyak hasil.

Jangan memilih release candidate berdasarkan satu metric saja.

Improvement harus mempertahankan atau meningkatkan recognition reliability tanpa meningkatkan false confident reads dan missed events secara tidak dapat diterima.

Target numerical improvement ditentukan setelah baseline tersedia.

---

# IMPLEMENTATION PRIORITY

Sprint 1 — Data Integrity & Measurement

- Phase 0: Baseline and instrumentation.
- Phase 1: Correction memory integrity.
- Phase 2: OCR benchmark accuracy.
- Phase 7: Dataset eligibility protection.

Sprint 2 — Capture & Recognition

- Phase 3: Best frame selection.
- Phase 4: Weighted track-based consensus.
- Fix cross-track fuzzy deduplication.
- Phase 5: Adaptive rectification.
- Phase 9: Performance and reliability.

Sprint 3 — Learning Quality

- Phase 6: Multi-variant OCR.
- Phase 7: Advanced dataset improvements.
- Phase 8: Similarity calibration.
- Phase 10: Global acceptance testing.

Do not execute all sprints in one large implementation.

Start with Sprint 1.

---

# REQUIRED AGENT OUTPUT

Before coding, provide:

1. Current HEAD commit.
2. Existing implementation assessment.
3. Features already implemented.
4. Confirmed problems with source file references.
5. Proposed files to modify.
6. Database migration plan.
7. Unit test and integration test plan.
8. Implementation risks.
9. Rollback plan.
10. Sprint 1 acceptance criteria.

After implementation, provide:

- Files changed.
- Features implemented.
- Tests executed.
- Actual test results.
- Benchmark before/after, if data available.
- Database migration impact.
- Remaining technical debt.
- New configuration variables.
- Git commit references.

If field dataset or RTSP recording is unavailable, state which tests could not be executed.

Do not fabricate performance or accuracy improvement numbers.

Stop at the end of Sprint 1 and wait for review before implementing Sprint 2.

Final principle:

VISTA must prefer an honest uncertain result over a confident incorrect plate recognition.
