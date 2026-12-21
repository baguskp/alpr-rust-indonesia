use moka::sync::Cache;
use sqlx::{Pool, Sqlite};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch, Semaphore};
use tokio::task::JoinSet;

use super::batch::{BBox, BatchEntry, PlateBatch};
use super::plate::plate_distance;
use crate::lpr::fastalpr::FastAlprClient;
use crate::lpr::pipeline::{LprPipeline, PlateCandidate};
use crate::lpr::tracker::Tracker;
use crate::lpr::services::{db, gate, snapshot};
use crate::models::{DetectionUpdate, GroupDisplayUpdate, PlateEvent, PlateRead, VideoFrame};

#[derive(Clone)]
struct VoteState {
    count: u32,
    first_seen: std::time::Instant,
    best_plate: String,
    best_confidence: f32,
    best_quality: f32,
    best_event: PlateEvent,
}

#[derive(Clone)]
struct PreviewSlot {
    id: String,
    crop_path: String,
    bbox: (f32, f32, f32, f32),
    last_seen: std::time::Instant,
}

fn preview_bbox_matches(left: (f32, f32, f32, f32), right: (f32, f32, f32, f32)) -> bool {
    let ix1 = left.0.max(right.0);
    let iy1 = left.1.max(right.1);
    let ix2 = left.2.min(right.2);
    let iy2 = left.3.min(right.3);
    let intersection = (ix2 - ix1).max(0.0) * (iy2 - iy1).max(0.0);
    let left_area = (left.2 - left.0).max(0.0) * (left.3 - left.1).max(0.0);
    let right_area = (right.2 - right.0).max(0.0) * (right.3 - right.1).max(0.0);
    let union = left_area + right_area - intersection;
    union > 0.0 && intersection / union >= 0.5
}

fn preview_id(camera_id: i64, bbox: (f32, f32, f32, f32), timestamp_ms: i64) -> String {
    format!(
        "preview-{camera_id}-{timestamp_ms}-{}-{}-{}-{}",
        bbox.0.round(),
        bbox.1.round(),
        bbox.2.round(),
        bbox.3.round()
    )
}

fn is_better_vote(quality: f32, confidence: f32, best_quality: f32, best_confidence: f32) -> bool {
    quality > best_quality || (quality == best_quality && confidence > best_confidence)
}

fn maybe_create_preview(
    camera_id: i64,
    bbox: (f32, f32, f32, f32),
    frame: &VideoFrame,
    snapshot_dir: &str,
    display_tx: &broadcast::Sender<GroupDisplayUpdate>,
    preview_slots: &mut std::collections::HashMap<i64, Vec<PreviewSlot>>,
    runtime: &tokio::runtime::Handle,
) -> Option<(String, String)> {
    if display_tx.receiver_count() == 0 {
        return None;
    }
    let now = std::time::Instant::now();
    let slots = preview_slots.entry(camera_id).or_default();
    slots.retain(|slot| now.duration_since(slot.last_seen) < Duration::from_secs(15));
    if let Some(slot) = slots.iter_mut().find(|slot| preview_bbox_matches(slot.bbox, bbox)) {
        slot.last_seen = now;
        return Some((slot.id.clone(), slot.crop_path.clone()));
    }

    let id = preview_id(camera_id, bbox, frame.captured_at.timestamp_millis());
    let crop_path = runtime.block_on(snapshot::save_crop(frame, bbox, &id, snapshot_dir))?;
    let _ = display_tx.send(GroupDisplayUpdate::Preview {
        preview_id: id.clone(),
        camera_id,
        crop_path: crop_path.clone(),
        timestamp: frame.captured_at,
    });
    slots.push(PreviewSlot {
        id: id.clone(),
        crop_path: crop_path.clone(),
        bbox,
        last_seen: now,
    });
    Some((id, crop_path))
}

pub fn start_lpr_system(
    mut frame_rx: mpsc::Receiver<(
        i64,
        Option<crate::models::Roi>,
        crate::models::Exclusions,
        VideoFrame,
    )>,
    plate_tx: broadcast::Sender<PlateRead>,
    detection_tx: broadcast::Sender<DetectionUpdate>,
    display_tx: broadcast::Sender<GroupDisplayUpdate>,
    db_pool: Pool<Sqlite>,
    encryption_key: Vec<u8>,
    snapshot_dir: String,
    config_rx: watch::Receiver<crate::models::PipelineConfig>,
    mut shutdown_rx: broadcast::Receiver<()>,
) -> tokio::task::JoinHandle<()> {
    let (event_tx, mut event_rx) = mpsc::channel::<PlateEvent>(100);

    // ---------------------------------------------------------
    // WORKER 1: Dedicated Inference Thread (Blocking)
    // ---------------------------------------------------------
    let mut shutdown_rx_w1 = shutdown_rx.resubscribe();
    let config_rx_w1 = config_rx.clone();
    let db_pool_corr = db_pool.clone();
    let snapshot_dir_w1 = snapshot_dir.clone();
    let display_tx_w1 = display_tx.clone();

    tokio::task::spawn_blocking(move || {
        // Kedua mesin disiapkan supaya bisa dipilih per kamera / dari panel Setting
        // tanpa restart: "rust" (YOLO+PaddleOCR lokal) atau "fastalpr" (sidecar Python).
        let fastalpr_url =
            std::env::var("FASTALPR_URL").unwrap_or_else(|_| "http://alpr-ocr:8000".to_string());
        tracing::info!(
            "[LPR] mesin tersedia: rust (lokal) & fastalpr (sidecar {})",
            fastalpr_url
        );

        // Semua model bisa diganti tanpa build ulang lewat env.
        let detector_path = std::env::var("PLATE_DETECTOR_MODEL")
            .unwrap_or_else(|_| "models/number-plate-yolo26n.onnx".to_string());
        // config::get = override DB (tune.*, mis. hasil "Pasang model" di UI) -> env -> default
        let ocr_model = crate::config::get("PLATE_OCR_MODEL")
            .unwrap_or_else(|| "models/rec_plat.onnx".to_string());
        let ocr_dict = crate::config::get("PLATE_OCR_DICT")
            .unwrap_or_else(|| "models/charset_nospace.txt".to_string());
        tracing::info!(
            "[LPR] detektor: {} | OCR: {} | dict: {}",
            detector_path,
            ocr_model,
            ocr_dict
        );

        let tile_grid: u32 = crate::config::u32_var("PLATE_TILE_GRID", 1).clamp(1, 4);
        let tile_overlap: f32 = crate::config::f32_var("PLATE_TILE_OVERLAP", 0.15).clamp(0.0, 0.4);

        // Identitas model OCR (nama file + ukuran KB) untuk mengukur akurasi per model.
        let local_model_id = {
            let name = std::path::Path::new(&ocr_model)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| ocr_model.clone());
            let kb = std::fs::metadata(&ocr_model)
                .map(|m| m.len() / 1024)
                .unwrap_or(0);
            format!("rust:{name} ({kb}KB)")
        };

        let fast_client = FastAlprClient::new(fastalpr_url);
        let mut local_engine = LprPipeline::new(&detector_path, &ocr_model, &ocr_dict)
            .expect("Failed to initialize ONNX pipeline");
        let mut preview_slots: std::collections::HashMap<i64, Vec<PreviewSlot>> =
            std::collections::HashMap::new();

        // Voting multi-frame: satu plat harus terbaca identik beberapa kali sebelum
        // dianggap sah (mengurangi salah-baca yang berujung gerbang terbuka).
        // Semua jendela waktu disimpan sebagai timestamp (bukan TTL cache) supaya
        // perubahan dari panel Setting langsung berlaku tanpa restart.
        // (plat terakhir disimpan utk UNCONFIRMED per kamera, waktu simpan, passage id)
        let unconfirmed_cache: Cache<i64, (String, std::time::Instant, String)> = Cache::builder()
            .time_to_idle(Duration::from_secs(3600))
            .build();
        // Vote state menyimpan evidence dari frame dengan kualitas terbaik.
        let votes: Cache<(i64, String), VoteState> = Cache::builder()
            .max_capacity(1024)
            .time_to_idle(Duration::from_secs(3600))
            .build();
        let debounce_cache: Cache<(i64, String), std::time::Instant> = Cache::builder()
            .time_to_idle(Duration::from_secs(3600))
            .build();
        // Satu kendaraan lewat = satu event: plat terakhir + passage id per kamera.
        let pass_cache: Cache<i64, (String, std::time::Instant, String)> = Cache::builder()
            .time_to_idle(Duration::from_secs(3600))
            .build();
        // Batch kendaraan per kamera: kandidat OCR yang berbeda tetapi berada pada
        // posisi plat yang sama ditahan sampai kendaraan tidak terlihat lagi.
        let mut plate_batches: std::collections::HashMap<(i64, u64), PlateBatch<PlateEvent>> =
            std::collections::HashMap::new();
        let mut trackers: std::collections::HashMap<i64, Tracker> =
            std::collections::HashMap::new();
        // Bukti karakter per track untuk memulihkan '?' yang konsisten antar-frame.
        let mut char_votes: std::collections::HashMap<
            (i64, u64),
            (
                std::time::Instant,
                Vec<std::collections::HashMap<char, u32>>,
            ),
        > = std::collections::HashMap::new();

        // Kamus koreksi hasil belajar dari koreksi manusia (dimuat ulang tiap 5 dtk).
        let mut corrections: std::collections::HashMap<String, (String, i64)> =
            std::collections::HashMap::new();
        // Pilihan mesin LPR per kamera (None = ikut global LPR_ENGINE).
        let mut camera_engines: std::collections::HashMap<i64, Option<String>> =
            std::collections::HashMap::new();
        let mut camera_batch_idle: std::collections::HashMap<i64, u64> =
            std::collections::HashMap::new();
        let mut corrections_at = std::time::Instant::now() - Duration::from_secs(60);

        let rt = tokio::runtime::Handle::current();

        'frames: loop {
            // Satu antrean untuk semua kamera: frame mana pun yang siap, diproses.
            let next = rt.block_on(async {
                tokio::select! {
                    Some(item) = frame_rx.recv() => Some(item),
                    _ = shutdown_rx_w1.recv() => None,
                }
            });

            let Some((camera_id, roi, excludes, frame)) = next else {
                break;
            };
            crate::metrics::on_queue_depth(camera_id, frame_rx.len());

            if !flush_due_batches(&mut plate_batches, std::time::Instant::now(), &event_tx, &pass_cache) {
                break;
            }

            // Muat ulang tiap 5 dtk, atau segera bila kamera baru belum ada di cache
            // (supaya pilihan mesin LPR kamera baru langsung berlaku di frame pertama).
            if corrections_at.elapsed().as_secs() >= 5 || !camera_engines.contains_key(&camera_id) {
                corrections_at = std::time::Instant::now();
                if let Ok(rows) = rt.block_on(
                    sqlx::query_as::<_, (String, String, i64)>(
                        r#"
                        WITH counts AS (
                            SELECT raw, corrected, COUNT(DISTINCT passage_id) AS confirmations
                            FROM plate_correction_evidence
                            WHERE raw NOT LIKE '%?%' AND corrected NOT LIKE '%?%'
                            GROUP BY raw, corrected
                        )
                        SELECT raw, corrected, confirmations
                        FROM counts AS selected
                        WHERE confirmations >= 3
                          AND confirmations * 100 >= (
                              SELECT SUM(all_counts.confirmations) * 90
                              FROM counts AS all_counts
                              WHERE all_counts.raw = selected.raw
                          )
                        "#,
                    )
                    .fetch_all(&db_pool_corr),
                ) {
                    corrections = rows
                        .into_iter()
                        .map(|(raw, corrected, confirmations)| (raw, (corrected, confirmations)))
                        .collect();
                }
                if let Ok(rows) = rt.block_on(
                    sqlx::query_as::<_, (i64, Option<String>, bool, i64)>(
                        "SELECT id, lpr_engine, batch_enabled, batch_idle_secs FROM cameras",
                    )
                    .fetch_all(&db_pool_corr),
                ) {
                    camera_engines = rows
                        .iter()
                        .map(|(id, engine, _, _)| (*id, engine.clone()))
                        .collect();
                    camera_batch_idle = rows
                        .into_iter()
                        .filter(|(_, _, enabled, _)| *enabled)
                        .map(|(id, _, _, idle)| (id, idle.clamp(5, 120) as u64))
                        .collect();
                }
            }

            let queue_latency_ms = frame.enqueued_at.elapsed().as_millis() as u64;
            crate::metrics::on_submitted(camera_id);

            let Ok(map) = frame.buffer.map_readable() else {
                break;
            };

            let started = std::time::Instant::now();
            // Salin RGB lalu hitamkan area yang dikecualikan (jendela, rangka atap, dll)
            // sebelum deteksi — kedua engine melihat gambar yang sama.
            let mut rgb = map.as_slice().to_vec();
            drop(map);
            excludes.apply(&mut rgb, frame.width, frame.height);

            // Pilih mesin per frame: pilihan kamera, kalau kosong ikut setelan global.
            let global_engine =
                crate::config::get("LPR_ENGINE").unwrap_or_else(|| "rust".to_string());
            let effective_engine = camera_engines
                .get(&camera_id)
                .and_then(|v| v.clone())
                .unwrap_or(global_engine);
            let use_fast = effective_engine.trim().eq_ignore_ascii_case("fastalpr");
            let use_fast_ocr = effective_engine.trim().eq_ignore_ascii_case("fastalpr-ocr");
            let engine_name = if use_fast || use_fast_ocr { "fastalpr" } else { "rust" };
            let ocr_model_id = if use_fast || use_fast_ocr {
                "fastalpr:cct-xs-v2".to_string()
            } else {
                local_model_id.clone()
            };

            let results: Result<(Vec<PlateCandidate>, crate::metrics::EngineCounters), String> =
                if use_fast_ocr {
                    match local_engine.detect_plate_crops_from_rgb(
                        &rgb,
                        frame.width,
                        frame.height,
                        roi,
                    ) {
                        Err(error) => Err(error.to_string()),
                        Ok(crops) => {
                            let mut candidates = Vec::new();
                            let mut counters = crate::metrics::EngineCounters::default();
                            let mut failure = None;
                            for (bbox, crop) in crops {
                                let bbox_tuple = (bbox.x1, bbox.y1, bbox.x2, bbox.y2);
                                let preview = maybe_create_preview(
                                    camera_id,
                                    bbox_tuple,
                                    &frame,
                                    &snapshot_dir_w1,
                                    &display_tx_w1,
                                    &mut preview_slots,
                                    &rt,
                                );
                                counters.ocr_attempted += 1;
                                // OCR kembali memakai crop asli; rectified tetap dibuat untuk evidence.
                                let evidence_crop = if crate::config::bool_var("RECTIFY_ENABLED", true) {
                                    crate::metrics::on_rectify_attempt(camera_id);
                                    match rt.block_on(snapshot::rectify_image_for_ocr(&crop)) {
                                        Ok(rectified) => {
                                            crate::metrics::on_rectify_success(camera_id);
                                            rectified
                                        }
                                        Err(error) => {
                                            let message = error.to_string();
                                            if message.contains("timeout") {
                                                crate::metrics::on_rectify_timeout(camera_id);
                                            } else {
                                                crate::metrics::on_rectify_rejected(camera_id);
                                            }
                                            tracing::debug!(
                                                "[RECTIFY] FastALPR evidence fallback ke crop asli: {:?}",
                                                error
                                            );
                                            crop.clone()
                                        }
                                    }
                                } else {
                                    crop.clone()
                                };
                                let Some(jpeg) = crate::lpr::fastalpr::image_to_jpeg(&crop, 90) else {
                                    failure = Some("gagal encode crop plat -> JPEG".to_string());
                                    break;
                                };
                                match rt.block_on(fast_client.recognize(jpeg)) {
                                    Ok(Some(mut candidate)) => {
                                        counters.ocr_ok += 1;
                                        candidate.rectified_crop = webp::Encoder::from_image(&evidence_crop)
                                            .ok()
                                            .map(|encoder| encoder.encode(90.0).to_vec());
                                        candidate.bbox = bbox;
                                        if let Some((preview_id, crop_path)) = preview {
                                            candidate.display_preview_id = Some(preview_id);
                                            candidate.display_preview_crop = Some(crop_path);
                                        }
                                        candidates.push(candidate);
                                    }
                                    Ok(None) => {}
                                    Err(error) => {
                                        failure = Some(error);
                                        break;
                                    }
                                }
                            }
                            match failure {
                                Some(error) => Err(error),
                                None => Ok((candidates, counters)),
                            }
                        }
                    }
                } else if use_fast {
                    if tile_grid <= 1 {
                        let encoded = crate::lpr::fastalpr::frame_to_jpeg(
                            &rgb,
                            frame.width,
                            frame.height,
                            roi,
                            90,
                        );

                        match encoded {
                            Some((jpeg, offset)) => rt.block_on(fast_client.detect(jpeg, offset)),
                            None => Err("gagal encode frame -> JPEG".to_string()),
                        }
                    } else {
                        let tiles = crate::lpr::fastalpr::tile_jpegs(
                            &rgb,
                            frame.width,
                            frame.height,
                            roi,
                            90,
                            tile_grid,
                            tile_overlap,
                        );

                        let mut merged: std::collections::HashMap<String, PlateCandidate> =
                            std::collections::HashMap::new();
                        let mut counters = crate::metrics::EngineCounters::default();

                        for (jpeg, offset) in tiles {
                            match rt.block_on(fast_client.detect(jpeg, offset)) {
                                Ok((candidates, tile_counters)) => {
                                    counters.ocr_attempted += tile_counters.ocr_attempted;
                                    counters.ocr_ok += tile_counters.ocr_ok;
                                    counters.ocr_empty += tile_counters.ocr_empty;
                                    counters.normalize_rejected += tile_counters.normalize_rejected;
                                    for sample in tile_counters.rejected_samples {
                                        if counters.rejected_samples.len() < 5 {
                                            counters.rejected_samples.push(sample);
                                        }
                                    }

                                    for candidate in candidates {
                                        // Gabungkan hasil antar tile: simpan skor tertinggi.
                                        merged
                                            .entry(candidate.plate.clone())
                                            .and_modify(|existing| {
                                                if candidate.confidence > existing.confidence {
                                                    *existing = candidate.clone();
                                                }
                                            })
                                            .or_insert(candidate);
                                    }
                                }
                                Err(e) => tracing::debug!("[FASTALPR] tile gagal: {}", e),
                            }
                        }

                        Ok((merged.into_values().collect(), counters))
                    }
                } else {
                    match local_engine.detect_plate_crops_from_rgb(&rgb, frame.width, frame.height, roi) {
                        Err(error) => Err(error.to_string()),
                        Ok(crops) => {
                            let mut counters = crate::metrics::EngineCounters::default();
                            let mut candidates = Vec::new();
                            for (bbox, crop) in crops {
                                let bbox_tuple = (bbox.x1, bbox.y1, bbox.x2, bbox.y2);
                                let preview = maybe_create_preview(
                                    camera_id,
                                    bbox_tuple,
                                    &frame,
                                    &snapshot_dir_w1,
                                    &display_tx_w1,
                                    &mut preview_slots,
                                    &rt,
                                );
                                let mut candidate = if crate::config::bool_var("RECTIFY_ENABLED", true) {
                                    crate::metrics::on_rectify_attempt(camera_id);
                                    let evidence_crop = match rt.block_on(snapshot::rectify_image_for_ocr(&crop)) {
                                        Ok(rectified) => {
                                            crate::metrics::on_rectify_success(camera_id);
                                            rectified
                                        }
                                        Err(error) => {
                                            let message = error.to_string();
                                            if message.contains("timeout") {
                                                crate::metrics::on_rectify_timeout(camera_id);
                                            } else {
                                                crate::metrics::on_rectify_rejected(camera_id);
                                            }
                                            tracing::debug!("[RECTIFY] evidence fallback ke crop asli: {:?}", error);
                                            crop.clone()
                                        }
                                    };
                                    local_engine.recognize_crop_with_evidence(
                                        &crop,
                                        &evidence_crop,
                                        bbox,
                                        &mut counters,
                                    )
                                } else {
                                    local_engine.recognize_crop(&crop, bbox, &mut counters)
                                };
                                if let Some(candidate) = candidate.as_mut() {
                                    if let Some((preview_id, crop_path)) = preview {
                                        candidate.display_preview_id = Some(preview_id);
                                        candidate.display_preview_crop = Some(crop_path);
                                    }
                                }
                                if let Some(candidate) = candidate {
                                    candidates.push(candidate);
                                }
                            }
                            Ok((candidates, counters))
                        }
                    }
                };

            let processing_latency_ms = started.elapsed().as_millis() as u64;
            crate::metrics::on_processed(camera_id, queue_latency_ms, processing_latency_ms);

            match results {
                Ok((results, counters)) => {
                    crate::metrics::on_candidates(
                        camera_id,
                        results.len() as u64,
                        &counters,
                        engine_name,
                        &ocr_model_id,
                    );
                    for (raw, conf) in &counters.rejected_samples {
                        crate::metrics::record_rejection(camera_id, raw, *conf, "format");
                    }

                    let min_width_px = crate::config::f32_var("PLATE_MIN_WIDTH_PX", 0.0).max(0.0);
                    let tracked = trackers
                        .entry(camera_id)
                        .or_default()
                        .update(&results.iter().map(|candidate| candidate.bbox.clone()).collect::<Vec<_>>());
                    for (candidate, tracked_box) in results.into_iter().zip(tracked) {
                        let bbox_w = candidate.bbox.x2 - candidate.bbox.x1;
                        if min_width_px > 0.0 && bbox_w < min_width_px {
                            crate::metrics::record_rejection(
                                camera_id,
                                &candidate.plate,
                                candidate.confidence,
                                "size",
                            );
                            tracing::debug!(
                                "[LPR] tolak plat terlalu kecil: {} (lebar {:.0}px < {:.0}px) kamera {}",
                                candidate.plate,
                                bbox_w,
                                min_width_px,
                                camera_id
                            );
                            continue;
                        }
                        let (raw_plate, confidence) = (candidate.plate, candidate.confidence);
                        let bbox = tracked_box.bbox;
                        let bbox_percent = [
                            (bbox.x1 / frame.width.max(1) as f32 * 100.0).clamp(0.0, 100.0),
                            (bbox.y1 / frame.height.max(1) as f32 * 100.0).clamp(0.0, 100.0),
                            (bbox.x2 / frame.width.max(1) as f32 * 100.0).clamp(0.0, 100.0),
                            (bbox.y2 / frame.height.max(1) as f32 * 100.0).clamp(0.0, 100.0),
                        ];
                        let _ = detection_tx.send(DetectionUpdate {
                            camera_id,
                            track_id: tracked_box.track_id,
                            bbox: bbox_percent,
                            confidence,
                            plate: Some(raw_plate.clone()),
                            timestamp: chrono::Utc::now(),
                        });
                        // Kamus koreksi: bacaan yang pernah dikoreksi manusia langsung
                        // dibetulkan (Settings > Pembelajaran dari Koreksi).
                        let mut plate = match crate::lpr::plate::apply_correction(
                            &corrections,
                            &raw_plate,
                        ) {
                            Some(fixed) => {
                                tracing::info!("[LPR] kamus koreksi: {} -> {}", raw_plate, fixed);
                                let _ = rt.block_on(
                                    sqlx::query(
                                        "UPDATE plate_corrections SET hits = hits + 1 WHERE raw = ?",
                                    )
                                    .bind(&raw_plate)
                                    .execute(&db_pool_corr),
                                );
                                fixed
                            }
                            None => raw_plate,
                        };
                        // Gunakan pembacaan berulang dari track yang sama sebelum menandai
                        // karakter sebagai '?'. Ini hanya memulihkan karakter yang konsisten;
                        // operator tetap menjadi sumber kebenaran final.
                        let track_key = (camera_id, tracked_box.track_id);
                        let char_vote_window = crate::config::u64_var("PLATE_VOTE_WINDOW_SECS", 5).max(1);
                        let char_now = std::time::Instant::now();
                        char_votes.retain(|_, (at, _)| {
                            char_now.duration_since(*at).as_secs() < char_vote_window
                        });
                        let raw_chars: Vec<char> = candidate
                            .raw
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric())
                            .collect();
                        let alnum_scores: Vec<f32> = candidate
                            .raw
                            .chars()
                            .zip(candidate.raw_scores.iter().copied())
                            .filter(|(c, _)| c.is_ascii_alphanumeric())
                            .map(|(_, score)| score)
                            .collect();
                        let plate_chars: Vec<char> = plate.chars().collect();
                        if raw_chars.len() == plate_chars.len() && !plate_chars.is_empty() {
                            let state = char_votes.entry(track_key).or_insert_with(|| {
                                (char_now, vec![std::collections::HashMap::new(); plate_chars.len()])
                            });
                            if state.1.len() != plate_chars.len() {
                                state.0 = char_now;
                                state.1 = vec![std::collections::HashMap::new(); plate_chars.len()];
                            }
                            state.0 = char_now;
                            for (index, character) in raw_chars.iter().copied().enumerate() {
                                *state.1[index].entry(character).or_insert(0) += 1;
                            }
                            let required = crate::config::u32_var("PLATE_CHAR_MIN_VOTES", 2).max(2);
                            let char_threshold =
                                crate::config::f32_var("PLATE_UNCERTAIN_CHAR_SCORE", 0.7);
                            let mut consensus = plate_chars;
                            for (index, character) in consensus.iter_mut().enumerate() {
                                if alnum_scores.get(index).copied().unwrap_or(1.0) >= char_threshold {
                                    continue;
                                }
                                if let Some((&best, &count)) = state.1[index]
                                    .iter()
                                    .max_by_key(|(_, count)| *count)
                                {
                                    if count >= required {
                                        *character = best;
                                    }
                                }
                            }
                            plate = consensus.into_iter().collect();
                        }

                        // Karakter dengan skor OCR rendah diganti '?' -> kategori ragu,
                        // panjang & posisi tetap; tidak memaksa menebak.
                        let char_uncertain = {
                            let threshold =
                                crate::config::f32_var("PLATE_UNCERTAIN_CHAR_SCORE", 0.7)
                                    .clamp(0.0, 0.95);
                            match crate::lpr::plate::mask_uncertain_chars(
                                &candidate.raw,
                                &candidate.raw_scores,
                                &plate,
                                threshold,
                            ) {
                                Some((masked, n)) => {
                                    tracing::debug!(
                                        "[LPR] ragu ({n} char): {plate} -> {masked} (kamera {camera_id})"
                                    );
                                    (masked, true)
                                }
                                None => (plate, false),
                            }
                        };
                        let (plate, char_uncertain) = char_uncertain;

                        if confidence < config_rx_w1.borrow().min_confidence {
                            crate::metrics::on_conf_rejected(camera_id);
                            crate::metrics::record_rejection(
                                camera_id,
                                &plate,
                                confidence,
                                "confidence",
                            );
                            tracing::debug!(
                                "⚠️ Low confidence plate read: {} ({:.2}) from camera {}",
                                plate,
                                confidence,
                                camera_id
                            );
                            continue;
                        }

                        if let Some(idle_secs) = camera_batch_idle.get(&camera_id).copied() {
                            let bbox = BBox::new(
                                candidate.bbox.x1,
                                candidate.bbox.y1,
                                candidate.bbox.x2,
                                candidate.bbox.y2,
                            );
                            let quality = candidate.quality;
                            let passage_id = pass_cache
                                .get(&camera_id)
                                .filter(|(previous, at, _)| {
                                    std::time::Instant::now().duration_since(*at).as_secs()
                                        < crate::config::u64_var("PLATE_PASS_WINDOW_SECS", 12).max(1)
                                        && plate_distance(previous, &plate) <= 2
                                })
                                .map(|(_, _, passage_id)| passage_id)
                                .unwrap_or_else(|| new_passage_id(camera_id));
                            let event = PlateEvent {
                                camera_id,
                                passage_id,
                                track_id: tracked_box.track_id,
                                plate: plate.clone(),
                                raw_text: candidate.raw,
                                raw_scores: candidate.raw_scores,
                                confidence,
                                rectified_crop: candidate.rectified_crop.clone(),
                                display_preview_id: candidate.display_preview_id.clone(),
                                display_preview_crop: candidate.display_preview_crop.clone(),
                                bbox: (bbox.x1, bbox.y1, bbox.x2, bbox.y2),
                                frame: frame.clone(),
                                captured_at: frame.captured_at,
                                processed_at: chrono::Utc::now(),
                                queue_latency_ms,
                                processing_latency_ms,
                                engine: engine_name.to_string(),
                                ocr_model: Some(ocr_model_id.clone()),
                                detection_status: if char_uncertain {
                                    "UNCERTAIN".to_string()
                                } else {
                                    "CONFIRMED".to_string()
                                },
                            };
                            let entry = BatchEntry::with_quality(
                                plate,
                                confidence,
                                bbox,
                                quality,
                                event,
                            );
                            let observed_at = std::time::Instant::now();
                            let batch_key = (camera_id, tracked_box.track_id);
                            let joined = plate_batches
                                .get_mut(&batch_key)
                                .map(|batch| batch.try_add(entry.clone(), observed_at))
                                .unwrap_or(false);

                            if !joined {
                                if let Some(previous) = plate_batches.remove(&batch_key) {
                                    if !send_finalized_batch(previous, &event_tx, &pass_cache) {
                                        break 'frames;
                                    }
                                }
                                plate_batches.insert(
                                    batch_key,
                                    PlateBatch::new(
                                        entry,
                                        observed_at,
                                        Duration::from_secs(idle_secs),
                                    ),
                                );
                            }
                            continue;
                        }

                        let min_votes = crate::config::u32_var("PLATE_MIN_VOTES", 2).max(1);
                        let vote_window =
                            crate::config::u64_var("PLATE_VOTE_WINDOW_SECS", 5).max(1);
                        let debounce_secs =
                            crate::config::u64_var("PLATE_DEBOUNCE_SECS", 30).max(1);
                        let cooldown_secs =
                            crate::config::u64_var("UNCONFIRMED_COOLDOWN_SECS", 60).max(1);
                        let store_unconfirmed = crate::config::bool_var("STORE_UNCONFIRMED", false);
                        let unconfirmed_min_conf =
                            crate::config::f32_var("UNCONFIRMED_MIN_CONFIDENCE", 0.85);
                        let pass_window =
                            crate::config::u64_var("PLATE_PASS_WINDOW_SECS", 12).max(1);

                        let now_instant = std::time::Instant::now();

                        if let Some(last) = debounce_cache.get(&(camera_id, plate.clone())) {
                            if now_instant.duration_since(last).as_secs() < debounce_secs {
                                crate::metrics::on_duplicate(camera_id);
                                continue;
                            }
                        }

                        let quality = candidate.quality;
                        let observation = PlateEvent {
                            camera_id,
                            passage_id: String::new(),
                            track_id: tracked_box.track_id,
                            plate: plate.clone(),
                            raw_text: candidate.raw.clone(),
                            raw_scores: candidate.raw_scores.clone(),
                            confidence,
                            rectified_crop: candidate.rectified_crop.clone(),
                            display_preview_id: candidate.display_preview_id.clone(),
                            display_preview_crop: candidate.display_preview_crop.clone(),
                            bbox: (
                                candidate.bbox.x1,
                                candidate.bbox.y1,
                                candidate.bbox.x2,
                                candidate.bbox.y2,
                            ),
                            frame: frame.clone(),
                            captured_at: frame.captured_at,
                            processed_at: chrono::Utc::now(),
                            queue_latency_ms,
                            processing_latency_ms,
                            engine: engine_name.to_string(),
                            ocr_model: Some(ocr_model_id.clone()),
                            detection_status: if char_uncertain {
                                "UNCERTAIN".to_string()
                            } else {
                                "CONFIRMED".to_string()
                            },
                        };

                        // Voting fuzzy: OCR sering berubah 1-2 huruf antar frame untuk
                        // plat yang sama (B/G, C/D, 7/4). Gabungkan kandidat mirip
                        // (jarak edit <= 2) dalam jendela vote supaya tidak tiap varian
                        // menjadi "plat baru".
                        let mut group: Option<((i64, String), VoteState)> = None;
                        for (k, state) in votes.iter() {
                            if k.0 != camera_id
                                || now_instant.duration_since(state.first_seen).as_secs() >= vote_window
                            {
                                continue;
                            }
                            if plate_distance(&k.1, &plate) <= 2
                                || plate_distance(&state.best_plate, &plate) <= 2
                            {
                                group = Some(((*k).clone(), state.clone()));
                                break;
                            }
                        }

                        let (key, previous) = group.unwrap_or_else(|| {
                            (
                                (camera_id, plate.clone()),
                                VoteState {
                                    count: 0,
                                    first_seen: now_instant,
                                    best_plate: plate.clone(),
                                    best_confidence: confidence,
                                    best_quality: quality,
                                    best_event: observation.clone(),
                                },
                            )
                        });
                        let seen = previous.count + 1;
                        let (best_plate, best_confidence, best_quality, best_event) =
                            if is_better_vote(
                                quality,
                                confidence,
                                previous.best_quality,
                                previous.best_confidence,
                            ) {
                                (plate.clone(), confidence, quality, observation.clone())
                            } else {
                                (
                                    previous.best_plate.clone(),
                                    previous.best_confidence,
                                    previous.best_quality,
                                    previous.best_event.clone(),
                                )
                            };
                        votes.insert(
                            key,
                            VoteState {
                                count: seen,
                                first_seen: previous.first_seen,
                                best_plate: best_plate.clone(),
                                best_confidence,
                                best_quality,
                                best_event: best_event.clone(),
                            },
                        );
                        if seen < min_votes {
                            crate::metrics::on_vote_pending(camera_id);
                            tracing::debug!(
                                "[LPR] {} vote {}/{} (kamera {})",
                                plate,
                                seen,
                                min_votes,
                                camera_id
                            );

                            // Mode monitoring: simpan kandidat single-vote sebagai
                            // UNCONFIRMED (tidak pernah dipakai untuk gate akses).
                            let cooldown_ok = match unconfirmed_cache.get(&camera_id) {
                                Some((p, at, _)) => {
                                    plate_distance(&p, &plate) > 2
                                        || now_instant.duration_since(at).as_secs() >= cooldown_secs
                                }
                                None => true,
                            };
                            let already_passed = pass_cache
                                .get(&camera_id)
                                .map(|(p, at, _)| {
                                    now_instant.duration_since(at).as_secs() < pass_window
                                        && plate_distance(&p, &plate) <= 2
                                })
                                .unwrap_or(false);

                            if store_unconfirmed
                                && seen == 1
                                && !already_passed
                                && confidence >= unconfirmed_min_conf
                                && cooldown_ok
                            {
                                let passage_id = unconfirmed_cache
                                    .get(&camera_id)
                                    .filter(|(previous, at, _)| {
                                        now_instant.duration_since(*at).as_secs() < pass_window
                                            && plate_distance(previous, &plate) <= 2
                                    })
                                    .map(|(_, _, passage_id)| passage_id)
                                    .unwrap_or_else(|| new_passage_id(camera_id));
                                unconfirmed_cache.insert(
                                    camera_id,
                                    (plate.clone(), now_instant, passage_id.clone()),
                                );
                                if char_uncertain {
                                    crate::metrics::on_uncertain(camera_id);
                                }
                                let mut event = observation.clone();
                                event.passage_id = passage_id;
                                event.detection_status = if char_uncertain {
                                    "UNCERTAIN"
                                } else {
                                    "UNCONFIRMED"
                                }
                                .to_string();
                                if event_tx.blocking_send(event).is_err() {
                                    break;
                                }
                            }
                            continue;
                        }

                        // Satu kendaraan lewat = satu event: varian OCR lain dari
                        // kendaraan yang sama dalam pass_window dianggap duplikat.
                        if let Some((last_plate, at, passage_id)) = pass_cache.get(&camera_id) {
                            if now_instant.duration_since(at).as_secs() < pass_window
                                && plate_distance(&last_plate, &best_plate) <= 2
                            {
                                // Jendela geser: selama varian kendaraan yang sama masih
                                // terlihat, ulur waktunya; event baru hanya setelah
                                // kendaraan hilang dari kamera selama pass_window.
                                pass_cache.insert(camera_id, (last_plate, now_instant, passage_id));
                                crate::metrics::on_duplicate(camera_id);
                                continue;
                            }
                        }
                        let passage_id = unconfirmed_cache
                            .get(&camera_id)
                            .filter(|(previous, at, _)| {
                                now_instant.duration_since(*at).as_secs() < pass_window
                                    && plate_distance(previous, &best_plate) <= 2
                            })
                            .map(|(_, _, passage_id)| passage_id)
                            .unwrap_or_else(|| new_passage_id(camera_id));
                        pass_cache.insert(
                            camera_id,
                            (best_plate.clone(), now_instant, passage_id.clone()),
                        );
                        debounce_cache.insert((camera_id, best_plate.clone()), now_instant);
                        crate::metrics::on_vote_confirmed(camera_id);

                        // Evidence, OCR text, and bbox come from the same best-quality frame.
                        let mut event = best_event;
                        event.passage_id = passage_id;
                        if event.detection_status == "UNCERTAIN" {
                            crate::metrics::on_uncertain(camera_id);
                        }

                        if event_tx.blocking_send(event).is_err() {
                            // The channel is closed, break the inner loop (outer loop will exit next iteration)
                            break;
                        }
                    }
                }
                Err(e) => {
                    crate::metrics::on_error(camera_id, &e);
                    tracing::error!("⚠️ Inference Error (camera {}): {}", camera_id, e);
                }
            }
        }
    });

    // ---------------------------------------------------------
    // WORKER 2: Business Logic Pipeline (Async)
    // ---------------------------------------------------------
    tokio::spawn(async move {
        // Track in-flight persistence and gate tasks so they aren't killed mid-flight
        let mut tasks = JoinSet::new();
        let second_opinion_slots = Arc::new(Semaphore::new(
            crate::config::usize_var("SECOND_OPINION_CONCURRENCY", 2).clamp(1, 4),
        ));

        loop {
            tokio::select! {
                // Receive incoming plate events from Worker 1
                Some(event) = event_rx.recv() => {
                    let event_for_db = event.clone();
                    let db_for_db = db_pool.clone();
                    let plate_tx_clone = plate_tx.clone();
                    let display_tx_clone = display_tx.clone();
                    let snapshot_dir = snapshot_dir.clone();
                    let webhook_enabled = config_rx.borrow().webhook_enabled;
                    let encryption_key_for_webhook = encryption_key.clone();
                    let second_opinion_slots_for_task = second_opinion_slots.clone();

                    // Branch A: Persistence Task
                    tasks.spawn(async move {
                        // Full-frame disimpan untuk semua status sebagai bukti transaksi;
                        // file yang belum terverifikasi tetap ikut auto-trim.
                        let snapshot_path =
                            snapshot::save(&event_for_db.frame, &event_for_db.plate, &snapshot_dir).await;
                        let original_crop_path = match event_for_db.display_preview_crop.clone() {
                            Some(path) => Some(path),
                            None => snapshot::save_crop(
                                &event_for_db.frame,
                                event_for_db.bbox,
                                &event_for_db.plate,
                                &snapshot_dir,
                            )
                            .await,
                        };
                        let rectified_crop_path = if crate::config::bool_var("RECTIFY_ENABLED", true) {
                            if let Some(bytes) = event_for_db.rectified_crop.as_deref() {
                                snapshot::save_rectified_bytes(
                                    original_crop_path.as_deref(),
                                    bytes,
                                    &snapshot_dir,
                                )
                                .await
                            } else {
                                crate::metrics::on_rectify_attempt(event_for_db.camera_id);
                                match snapshot::rectify_crop_on_demand(
                                    original_crop_path.as_deref(),
                                    &snapshot_dir,
                                    None,
                                )
                                .await
                                {
                                    Ok(result) => {
                                        crate::metrics::on_rectify_success(event_for_db.camera_id);
                                        Some(result.filename)
                                    }
                                    Err(error) => {
                                        let message = error.to_string();
                                        if message.contains("timeout") {
                                            crate::metrics::on_rectify_timeout(event_for_db.camera_id);
                                        } else {
                                            crate::metrics::on_rectify_rejected(event_for_db.camera_id);
                                        }
                                        tracing::debug!("[RECTIFY] fallback ke crop asli: {:?}", error);
                                        None
                                    }
                                }
                            }
                        } else {
                            None
                        };
                        let crop_path = rectified_crop_path
                            .clone()
                            .or_else(|| original_crop_path.clone());
                        let upscale_min_conf =
                            crate::config::f32_var("UPSCALE_MIN_CONFIDENCE", 0.85).clamp(0.0, 1.0);
                        let enhanced_crop_path = if event_for_db.confidence >= upscale_min_conf {
                            snapshot::upscale_crop(crop_path.as_deref(), &snapshot_dir).await
                        } else {
                            None
                        };
                        // Action memakai crop asli hasil Rust; rectified tetap untuk History/display.
                        let crop_path_for_webhook = original_crop_path.clone();
                        let crop_path_for_opinion = crop_path.clone();

                        let read = db::log_read(
                            &event_for_db,
                            snapshot_path,
                            crop_path,
                            original_crop_path,
                            enhanced_crop_path,
                            &db_for_db,
                        )
                        .await;
                        crate::metrics::on_persist(event_for_db.camera_id, read.is_some());

                        if let Some(plate_read) = read {
                            if let Err(error) = crate::display_groups::record_group_display_events(
                                &db_for_db,
                                &plate_read,
                            )
                            .await
                            {
                                tracing::warn!("[DISPLAY] gagal menyimpan event grup: {:?}", error);
                            }
                            if let Some(read_id) = plate_read.id {
                                let _ = display_tx_clone.send(GroupDisplayUpdate::Result {
                                    preview_id: event_for_db.display_preview_id.clone(),
                                    id: read_id,
                                    plate: plate_read.plate.clone(),
                                    confidence: plate_read.confidence,
                                    detection_status: plate_read.detection_status.clone(),
                                    camera_id: plate_read.camera_id,
                                    crop_path: plate_read.plate_crop_original.clone(),
                                    timestamp: plate_read.timestamp,
                                });
                            }
                            if crate::config::bool_var("SECOND_OPINION_ENABLED", true)
                                && event_for_db.engine.eq_ignore_ascii_case("rust")
                            {
                                if let (Some(read_id), Some(crop_path)) =
                                    (plate_read.id, crop_path_for_opinion)
                                {
                                    let db_for_opinion = db_for_db.clone();
                                    let snapshot_dir_for_opinion = snapshot_dir.clone();
                                    let rust_plate = plate_read.plate.clone();
                                    let slots = second_opinion_slots_for_task.clone();
                                    if let Ok(slot) = slots.try_acquire_owned() {
                                        tokio::spawn(async move {
                                            let _slot = slot;
                                            crate::lpr::second_opinion::compare_and_store(
                                                &db_for_opinion,
                                                read_id,
                                                &rust_plate,
                                                &crop_path,
                                                &snapshot_dir_for_opinion,
                                            )
                                            .await;
                                        });
                                    } else {
                                        tracing::debug!(
                                            plate_read_id = read_id,
                                            "[OCR] antrean saran model penuh; dilewati"
                                        );
                                    }
                                }
                            }
                            let _ = plate_tx_clone.send(plate_read);
                        }
                        // WEBHOOK: only confirmed plates, after crop persistence; keep the
                        // existing behavior even when the History insert failed.
                        if webhook_enabled && event_for_db.detection_status == "CONFIRMED" {
                            let _ = gate::trigger_webhook(
                                &db_for_db,
                                &encryption_key_for_webhook,
                                &event_for_db.plate,
                                event_for_db.camera_id,
                                event_for_db.confidence,
                                &event_for_db.detection_status,
                                crop_path_for_webhook.as_deref(),
                                &snapshot_dir,
                            )
                            .await;
                        }
                    });

                    // Branch B: Access Control Task
                    let event_for_gate = event.clone();
                    let db_for_gate = db_pool.clone();
                    let encryption_key_clone = encryption_key.clone();
                    let gate_enabled = config_rx.borrow().gate_enabled;

                    tasks.spawn(async move {
                        // Kandidat UNCONFIRMED tidak boleh memicu gate.
                        if event_for_gate.detection_status != "CONFIRMED" {
                            return;
                        }

                        // GATE: hanya plat di allow list dan hanya jika saklar gerbang aktif.
                        if !gate_enabled {
                            crate::metrics::bump(&crate::metrics::GATE_SKIPPED);
                            tracing::info!(
                                "[GATE] dilewati untuk {} (saklar gerbang mati di Settings)",
                                event_for_gate.plate
                            );
                            return;
                        }

                        let is_allowed =
                            db::check_whitelist(&event_for_gate.plate, &db_for_gate).await;
                        if is_allowed {
                            let _ = gate::trigger_gate(
                                &db_for_gate,
                                &encryption_key_clone,
                                &event_for_gate.plate,
                                event_for_gate.camera_id,
                                event_for_gate.confidence,
                            )
                            .await;
                        }
                    });
                }

                // Stop processing new events when shutdown is initiated
                _ = shutdown_rx.recv() => {
                    break;
                }

                // Worker 1 closed event_tx channel
                else => break,
            }
        }

        // Wait for all in-flight snapshot/DB/gate tasks to finish cleanly
        if !tasks.is_empty() {
            tracing::info!("Waiting for in-flight LPR tasks to complete...");
            while let Some(res) = tasks.join_next().await {
                if let Err(e) = res {
                    tracing::error!("Error in LPR background task during shutdown: {:?}", e);
                }
            }
        }
    })
}

fn send_finalized_batch(
    batch: PlateBatch<PlateEvent>,
    event_tx: &mpsc::Sender<PlateEvent>,
    pass_cache: &Cache<i64, (String, std::time::Instant, String)>,
) -> bool {
    let result = batch.finish();
    let mut event = result.selected.payload;
    let now = std::time::Instant::now();
    if let Some((last_plate, at, _passage_id)) = pass_cache.get(&event.camera_id) {
        if now.duration_since(at).as_secs() < 30 && plate_distance(&last_plate, &event.plate) <= 2 {
            crate::metrics::on_duplicate(event.camera_id);
            return true;
        }
    }
    pass_cache.insert(event.camera_id, (event.plate.clone(), now, event.passage_id.clone()));
    if result.uncertain {
        event.detection_status = "UNCERTAIN".to_string();
    }
    tracing::debug!(
        "[LPR] batch kamera {} selesai: {} observasi, plat {}, status {}",
        event.camera_id,
        result.observation_count,
        event.plate,
        event.detection_status
    );
    event_tx.blocking_send(event).is_ok()
}

fn new_passage_id(camera_id: i64) -> String {
    let bytes: [u8; 12] = rand::random();
    let token = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("camera-{camera_id}-{token}")
}

fn flush_due_batches(
    batches: &mut std::collections::HashMap<(i64, u64), PlateBatch<PlateEvent>>,
    now: std::time::Instant,
    event_tx: &mpsc::Sender<PlateEvent>,
    pass_cache: &Cache<i64, (String, std::time::Instant, String)>,
) -> bool {
    let due_ids: Vec<(i64, u64)> = batches
        .iter()
        .filter(|(_, batch)| batch.is_due(now))
        .map(|(batch_key, _)| *batch_key)
        .collect();

    for batch_key in due_ids {
        if let Some(batch) = batches.remove(&batch_key) {
            if !send_finalized_batch(batch, event_tx, pass_cache) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod dedupe_tests {
    use super::{is_better_vote, preview_bbox_matches};
    use crate::lpr::plate::plate_distance;

    #[test]
    fn best_vote_prefers_quality_before_confidence() {
        assert!(is_better_vote(0.95, 0.70, 0.40, 0.99));
        assert!(!is_better_vote(0.80, 0.95, 0.90, 0.70));
        assert!(is_better_vote(0.80, 0.95, 0.80, 0.70));
    }

    #[test]
    fn distances_match_real_ocr_variants() {
        // Varian nyata dari satu truk (POS 7 MASUK, 23:33)
        assert!(plate_distance("B7673TDA", "B7673TCA") <= 2);
        assert!(plate_distance("B7673TDA", "G7673TDA") <= 2);
        assert!(plate_distance("B7673TDA", "B7473TDA") <= 2);
        assert!(plate_distance("B7673TDA", "S7673TOA") <= 2);
        // Karakter '?' adalah wildcard untuk OCR yang tidak yakin.
        assert!(plate_distance("H3?35?", "H3635FK") <= 2);
        // Plat berbeda tidak boleh dianggap sama
        assert!(plate_distance("B7673TDA", "L5255T") > 2);
        assert!(plate_distance("W3007CH", "B1234XYZ") > 2);
        assert_eq!(plate_distance("W3007CH", "W3007CH"), 0);
    }

    #[test]
    fn overlapping_detection_reuses_preview_but_separate_detection_does_not() {
        assert!(preview_bbox_matches(
            (10.0, 10.0, 110.0, 50.0),
            (20.0, 12.0, 115.0, 51.0),
        ));
        assert!(!preview_bbox_matches(
            (10.0, 10.0, 110.0, 50.0),
            (180.0, 10.0, 280.0, 50.0),
        ));
    }
}
