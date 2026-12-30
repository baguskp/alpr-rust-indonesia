//! Metrik runtime per kamera + funnel deteksi.
//!
//! Desain:
//! - counter pakai atomics (hot path tanpa lock)
//! - ring buffer (RwLock) hanya untuk sampel FPS & latency, ukuran tetap
//! - registry global berisi satu `CameraMetrics` per kamera
//!
//! Semua angka bersifat runtime (reset saat restart) — ini metrik operasional,
//! bukan data historis (itu domain tabel `plate_reads`).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

const LATENCY_SAMPLES: usize = 120;
const FPS_WINDOW_SECS: u64 = 10;
const ENGINE_MODEL_CAP: usize = 16;

pub static FRAMES_IN: AtomicU64 = AtomicU64::new(0);
pub static FRAMES_DROPPED: AtomicU64 = AtomicU64::new(0);
pub static INFERENCES: AtomicU64 = AtomicU64::new(0);
pub static PLATES_LOGGED: AtomicU64 = AtomicU64::new(0);
pub static GATE_SKIPPED: AtomicU64 = AtomicU64::new(0);

static START: OnceLock<Instant> = OnceLock::new();

pub fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

pub fn uptime_secs() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_secs()
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Apakah error mengandung kredensial/URL rahasia? Simpan versi aman saja.
pub fn sanitize_error(message: &str) -> String {
    let mut out = String::with_capacity(message.len().min(300));
    for token in message.split_whitespace() {
        let is_rtsp = token.starts_with("rtsp://") || token.starts_with("rtsps://");
        if !is_rtsp {
            out.push_str(token);
            out.push(' ');
            continue;
        }
        // rtsp://user:pass@host/path -> rtsp://***@host/path
        match (token.find("://"), token.find('@')) {
            (Some(scheme), Some(at)) if at > scheme + 3 => {
                out.push_str(&token[..scheme + 3]);
                out.push_str("***@");
                out.push_str(&token[at + 1..]);
                out.push(' ');
            }
            _ => {
                out.push_str(token);
                out.push(' ');
            }
        }
    }
    let trimmed = out.trim();
    let mut text: String = trimmed.chars().take(300).collect();
    if trimmed.chars().count() > 300 {
        text.push('…');
    }
    text
}

#[derive(Default)]
pub struct CameraMetrics {
    // frame level
    pub frames_in: AtomicU64,
    pub frames_submitted: AtomicU64,
    pub frames_dropped: AtomicU64,
    pub frames_processed: AtomicU64,
    // plate level (funnel)
    pub candidates: AtomicU64,
    /// Kandidat yang lolos normalisasi format plat RI.
    pub normalized_ok: AtomicU64,
    pub ocr_attempted: AtomicU64,
    pub ocr_ok: AtomicU64,
    pub ocr_empty: AtomicU64,
    pub ocr_conf_rejected: AtomicU64,
    pub rectify_attempted: AtomicU64,
    pub rectify_success: AtomicU64,
    pub rectify_rejected: AtomicU64,
    pub rectify_timeout: AtomicU64,
    pub uncertain_reads: AtomicU64,
    pub queue_depth: AtomicU64,
    pub normalize_rejected: AtomicU64,
    pub vote_pending: AtomicU64,
    pub vote_confirmed: AtomicU64,
    pub duplicate_suppressed: AtomicU64,
    pub persist_ok: AtomicU64,
    pub persist_failed: AtomicU64,
    // traffic counting
    pub vehicle_detector_calls: AtomicU64,
    pub vehicle_detector_errors: AtomicU64,
    pub vehicle_detections: AtomicU64,
    pub traffic_crossings_emitted: AtomicU64,
    pub traffic_duplicate_crossings_suppressed: AtomicU64,
    // connection health
    pub reconnects: AtomicU64,
    pub consecutive_failures: AtomicU64,
    pub fps_configured: AtomicU64,
    /// (width << 32) | height, diisi dari frame terakhir.
    pub frame_size: AtomicU64,
    // timestamps (epoch detik; 0 = belum pernah)
    pub last_frame_at: AtomicU64,
    pub last_inference_at: AtomicU64,
    pub last_plate_at: AtomicU64,
    pub last_success_at: AtomicU64,
    // rolling windows
    arrivals: RwLock<VecDeque<u64>>,
    inference_marks: RwLock<VecDeque<u64>>,
    latency_ms: RwLock<VecDeque<u32>>,
    queue_latency_ms: RwLock<VecDeque<u32>>,
    preprocess_latency_ms: RwLock<VecDeque<u32>>,
    recognition_latency_ms: RwLock<VecDeque<u32>>,
    persistence_latency_ms: RwLock<VecDeque<u32>>,
    last_error: RwLock<Option<(u64, String)>>,
    engine_model: RwLock<HashMap<String, Arc<EngineModelMetrics>>>,
}

#[derive(Default)]
struct EngineModelMetrics {
    engine: String,
    ocr_model: String,
    candidates: AtomicU64,
    normalized_ok: AtomicU64,
    ocr_attempted: AtomicU64,
    ocr_ok: AtomicU64,
    ocr_empty: AtomicU64,
    normalize_rejected: AtomicU64,
}

fn push_capped<T>(ring: &RwLock<VecDeque<T>>, value: T) {
    if let Ok(mut ring) = ring.write() {
        if ring.len() >= LATENCY_SAMPLES {
            ring.pop_front();
        }
        ring.push_back(value);
    }
}

pub fn on_frame(camera_id: i64) {
    let metrics = camera(camera_id);
    metrics.frames_in.fetch_add(1, Ordering::Relaxed);
    let now = now_secs();
    metrics.last_frame_at.store(now, Ordering::Relaxed);
    metrics.consecutive_failures.store(0, Ordering::Relaxed);
    push_capped(&metrics.arrivals, now);
    bump(&FRAMES_IN);
}

pub fn on_drop(camera_id: i64) {
    let metrics = camera(camera_id);
    metrics.frames_dropped.fetch_add(1, Ordering::Relaxed);
    bump(&FRAMES_DROPPED);
}

pub fn on_submitted(camera_id: i64) {
    camera(camera_id)
        .frames_submitted
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_processed(camera_id: i64, queue_latency_ms: u64, processing_latency_ms: u64) {
    let metrics = camera(camera_id);
    metrics.frames_processed.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut last_error) = metrics.last_error.write() {
        *last_error = None;
    }
    metrics
        .last_inference_at
        .store(now_secs(), Ordering::Relaxed);
    push_capped(
        &metrics.latency_ms,
        processing_latency_ms.min(u32::MAX as u64) as u32,
    );
    push_capped(
        &metrics.queue_latency_ms,
        queue_latency_ms.min(u32::MAX as u64) as u32,
    );
    push_capped(&metrics.inference_marks, now_secs());
    bump(&INFERENCES);
}

pub fn on_preprocess(camera_id: i64, latency_ms: u64) {
    push_capped(
        &camera(camera_id).preprocess_latency_ms,
        latency_ms.min(u32::MAX as u64) as u32,
    );
}

pub fn on_recognition(camera_id: i64, latency_ms: u64) {
    push_capped(
        &camera(camera_id).recognition_latency_ms,
        latency_ms.min(u32::MAX as u64) as u32,
    );
}

pub fn on_persistence(camera_id: i64, latency_ms: u64) {
    push_capped(
        &camera(camera_id).persistence_latency_ms,
        latency_ms.min(u32::MAX as u64) as u32,
    );
}

pub fn on_candidates(
    camera_id: i64,
    accepted: u64,
    stats: &EngineCounters,
    engine: &str,
    ocr_model: &str,
) {
    let metrics = camera(camera_id);
    // Kandidat plat = kotak yang masuk ke OCR (bukan hasil akhir).
    metrics
        .candidates
        .fetch_add(stats.ocr_attempted, Ordering::Relaxed);
    metrics.normalized_ok.fetch_add(accepted, Ordering::Relaxed);
    metrics
        .ocr_attempted
        .fetch_add(stats.ocr_attempted, Ordering::Relaxed);
    metrics.ocr_ok.fetch_add(stats.ocr_ok, Ordering::Relaxed);
    metrics
        .ocr_empty
        .fetch_add(stats.ocr_empty, Ordering::Relaxed);
    metrics
        .normalize_rejected
        .fetch_add(stats.normalize_rejected, Ordering::Relaxed);

    let engine = engine.chars().take(32).collect::<String>();
    let ocr_model = ocr_model.chars().take(120).collect::<String>();
    let key = format!("{engine}\u{1f}{ocr_model}");
    let dimension = metrics
        .engine_model
        .read()
        .ok()
        .and_then(|map| map.get(&key).cloned())
        .or_else(|| {
            let mut map = metrics.engine_model.write().ok()?;
            if map.len() >= ENGINE_MODEL_CAP {
                return None;
            }
            let dimension = Arc::new(EngineModelMetrics {
                engine,
                ocr_model,
                ..Default::default()
            });
            map.insert(key, dimension.clone());
            Some(dimension)
        });
    let Some(dimension) = dimension else { return };
    dimension
        .candidates
        .fetch_add(stats.ocr_attempted, Ordering::Relaxed);
    dimension
        .normalized_ok
        .fetch_add(accepted, Ordering::Relaxed);
    dimension
        .ocr_attempted
        .fetch_add(stats.ocr_attempted, Ordering::Relaxed);
    dimension.ocr_ok.fetch_add(stats.ocr_ok, Ordering::Relaxed);
    dimension
        .ocr_empty
        .fetch_add(stats.ocr_empty, Ordering::Relaxed);
    dimension
        .normalize_rejected
        .fetch_add(stats.normalize_rejected, Ordering::Relaxed);
}

#[derive(Debug, Default, Clone)]
pub struct EngineCounters {
    pub ocr_attempted: u64,
    pub ocr_ok: u64,
    pub ocr_empty: u64,
    pub normalize_rejected: u64,
    /// Contoh teks yang ditolak normalisasi (maks 5 per frame).
    pub rejected_samples: Vec<(String, f32)>,
}

/// Penolakan terbaru supaya operator tahu APA yang ditolak, bukan hanya jumlahnya.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Rejection {
    pub at: u64,
    pub camera_id: i64,
    pub raw: String,
    pub confidence: f32,
    pub reason: String,
}

const REJECTION_CAP: usize = 50;
static REJECTIONS: OnceLock<Mutex<std::collections::VecDeque<Rejection>>> = OnceLock::new();

pub fn record_rejection(camera_id: i64, raw: &str, confidence: f32, reason: &str) {
    let list = REJECTIONS.get_or_init(|| Mutex::new(std::collections::VecDeque::new()));
    let Ok(mut list) = list.lock() else { return };
    if list.len() >= REJECTION_CAP {
        list.pop_front();
    }
    list.push_back(Rejection {
        at: now_secs(),
        camera_id,
        raw: raw.chars().take(80).collect(),
        confidence: (confidence * 1000.0).round() / 1000.0,
        reason: reason.to_string(),
    });
}

pub fn rejections_json() -> Value {
    let list = REJECTIONS.get_or_init(|| Mutex::new(std::collections::VecDeque::new()));
    let items: Vec<Rejection> = list
        .lock()
        .map(|l| l.iter().rev().cloned().collect())
        .unwrap_or_default();
    serde_json::to_value(items).unwrap_or(Value::Null)
}

pub fn on_vehicle_detector_call(camera_id: i64) {
    camera(camera_id)
        .vehicle_detector_calls
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_vehicle_detector_error(camera_id: i64) {
    camera(camera_id)
        .vehicle_detector_errors
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_vehicle_detections(camera_id: i64, count: u64) {
    camera(camera_id)
        .vehicle_detections
        .fetch_add(count, Ordering::Relaxed);
}

pub fn on_traffic_crossing(camera_id: i64) {
    camera(camera_id)
        .traffic_crossings_emitted
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_traffic_duplicate_crossings(camera_id: i64, count: u64) {
    camera(camera_id)
        .traffic_duplicate_crossings_suppressed
        .fetch_add(count, Ordering::Relaxed);
}

pub fn on_conf_rejected(camera_id: i64) {
    camera(camera_id)
        .ocr_conf_rejected
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_uncertain(camera_id: i64) {
    camera(camera_id)
        .uncertain_reads
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_queue_depth(camera_id: i64, depth: usize) {
    camera(camera_id)
        .queue_depth
        .store(depth as u64, Ordering::Relaxed);
}

pub fn on_rectify_attempt(camera_id: i64) {
    camera(camera_id)
        .rectify_attempted
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_rectify_success(camera_id: i64) {
    camera(camera_id)
        .rectify_success
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_rectify_rejected(camera_id: i64) {
    camera(camera_id)
        .rectify_rejected
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_rectify_timeout(camera_id: i64) {
    camera(camera_id)
        .rectify_timeout
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_vote_pending(camera_id: i64) {
    camera(camera_id)
        .vote_pending
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_vote_confirmed(camera_id: i64) {
    let metrics = camera(camera_id);
    metrics.vote_confirmed.fetch_add(1, Ordering::Relaxed);
    metrics.last_plate_at.store(now_secs(), Ordering::Relaxed);
}

pub fn on_duplicate(camera_id: i64) {
    camera(camera_id)
        .duplicate_suppressed
        .fetch_add(1, Ordering::Relaxed);
}

pub fn on_persist(camera_id: i64, ok: bool) {
    let metrics = camera(camera_id);
    if ok {
        metrics.persist_ok.fetch_add(1, Ordering::Relaxed);
        metrics.last_success_at.store(now_secs(), Ordering::Relaxed);
        bump(&PLATES_LOGGED);
    } else {
        metrics.persist_failed.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn on_reconnect(camera_id: i64) {
    camera(camera_id).reconnects.fetch_add(1, Ordering::Relaxed);
}

pub fn on_error(camera_id: i64, message: &str) {
    let metrics = camera(camera_id);
    metrics.consecutive_failures.fetch_add(1, Ordering::Relaxed);

    // Guard diikat ke variabel supaya urutan drop aman (guard sebelum Arc).
    let sanitized = sanitize_error(message);
    let guard = metrics.last_error.write();
    if let Ok(mut slot) = guard {
        *slot = Some((now_secs(), sanitized));
    }
}

pub fn set_frame_size(camera_id: i64, width: u32, height: u32) {
    camera(camera_id)
        .frame_size
        .store(((width as u64) << 32) | height as u64, Ordering::Relaxed);
}

pub fn set_fps(camera_id: i64, fps: u64) {
    camera(camera_id)
        .fps_configured
        .store(fps.max(1), Ordering::Relaxed);
}

// ---------------------------------------------------------------- registry

static REGISTRY: OnceLock<RwLock<HashMap<i64, Arc<CameraMetrics>>>> = OnceLock::new();

fn registry() -> &'static RwLock<HashMap<i64, Arc<CameraMetrics>>> {
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Ambil (atau buat) metrik untuk satu kamera.
pub fn camera(camera_id: i64) -> Arc<CameraMetrics> {
    if let Some(existing) = registry()
        .read()
        .ok()
        .and_then(|map| map.get(&camera_id).cloned())
    {
        return existing;
    }

    let mut map = registry().write().expect("metrics registry poisoned");
    map.entry(camera_id)
        .or_insert_with(|| Arc::new(CameraMetrics::default()))
        .clone()
}

pub fn forget(camera_id: i64) {
    if let Ok(mut map) = registry().write() {
        map.remove(&camera_id);
    }
}

fn rate_per_sec(ring: &RwLock<VecDeque<u64>>, window_secs: u64) -> f64 {
    let Ok(ring) = ring.read() else { return 0.0 };
    let Some(&last) = ring.back() else { return 0.0 };
    let cutoff = last.saturating_sub(window_secs);
    let count = ring.iter().filter(|&&ts| ts >= cutoff).count() as f64;
    let span = window_secs.min(
        last.saturating_sub(ring.front().copied().unwrap_or(last))
            .max(1),
    ) as f64;
    if count == 0.0 {
        0.0
    } else {
        count / span
    }
}

fn latency_stats(ring: &RwLock<VecDeque<u32>>) -> (f64, u64, u32) {
    let Ok(ring) = ring.read() else {
        return (0.0, 0, 0);
    };
    if ring.is_empty() {
        return (0.0, 0, 0);
    }
    let sum: u64 = ring.iter().map(|&v| v as u64).sum();
    let mut sorted: Vec<u32> = ring.iter().copied().collect();
    sorted.sort_unstable();
    let idx = ((sorted.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    (
        sum as f64 / sorted.len() as f64,
        sorted[idx] as u64,
        *sorted.last().unwrap(),
    )
}

/// Status operasional kamera. Tidak pernah "healthy" hanya karena handle ada.
pub fn camera_status(
    metrics: &CameraMetrics,
    running: bool,
    frame_age_secs: Option<u64>,
    warn_secs: u64,
    restart_secs: u64,
) -> &'static str {
    if !running {
        return "disabled";
    }
    let frames = metrics.frames_in.load(Ordering::Relaxed);
    let Some(age) = frame_age_secs else {
        return "starting";
    };
    if frames == 0 {
        // Belum pernah ada frame: masih start / lambat, atau memang gagal terus.
        let failures = metrics.consecutive_failures.load(Ordering::Relaxed);
        if age > restart_secs || (failures > 0 && age > warn_secs) {
            return "offline";
        }
        return if age > warn_secs {
            "degraded"
        } else {
            "starting"
        };
    }
    if age > restart_secs {
        return "offline";
    }
    if age > warn_secs {
        return "degraded";
    }

    let dropped = metrics.frames_dropped.load(Ordering::Relaxed);
    let total = frames.max(1);
    if dropped * 100 / total > 10 {
        return "degraded";
    }
    if metrics.consecutive_failures.load(Ordering::Relaxed) > 0 {
        return "degraded";
    }

    "healthy"
}

fn engine_model_json(metrics: &CameraMetrics) -> Value {
    let mut values: Vec<Value> = metrics
        .engine_model
        .read()
        .map(|map| {
            map.values()
                .map(|entry| {
                    json!({
                        "engine": entry.engine,
                        "ocr_model": entry.ocr_model,
                        "candidates": entry.candidates.load(Ordering::Relaxed),
                        "normalized_ok": entry.normalized_ok.load(Ordering::Relaxed),
                        "ocr_attempted": entry.ocr_attempted.load(Ordering::Relaxed),
                        "ocr_ok": entry.ocr_ok.load(Ordering::Relaxed),
                        "ocr_empty": entry.ocr_empty.load(Ordering::Relaxed),
                        "normalize_rejected": entry.normalize_rejected.load(Ordering::Relaxed),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    values.sort_by(|left, right| left["engine"].to_string().cmp(&right["engine"].to_string()));
    Value::Array(values)
}

fn traffic_json(metrics: &CameraMetrics) -> Value {
    json!({
        "vehicle_detector_calls": metrics.vehicle_detector_calls.load(Ordering::Relaxed),
        "vehicle_detector_errors": metrics.vehicle_detector_errors.load(Ordering::Relaxed),
        "vehicle_detections": metrics.vehicle_detections.load(Ordering::Relaxed),
        "traffic_crossings_emitted": metrics.traffic_crossings_emitted.load(Ordering::Relaxed),
        "traffic_duplicate_crossings_suppressed": metrics.traffic_duplicate_crossings_suppressed.load(Ordering::Relaxed),
    })
}

pub fn camera_json(id: i64, metrics: &CameraMetrics) -> Value {
    let frames_in = metrics.frames_in.load(Ordering::Relaxed);
    let dropped = metrics.frames_dropped.load(Ordering::Relaxed);
    let (avg_ms, p95_ms, max_ms) = latency_stats(&metrics.latency_ms);
    let (queue_avg, queue_p95, queue_max) = latency_stats(&metrics.queue_latency_ms);
    let (preprocess_avg, preprocess_p95, preprocess_max) =
        latency_stats(&metrics.preprocess_latency_ms);
    let (recognition_avg, recognition_p95, recognition_max) =
        latency_stats(&metrics.recognition_latency_ms);
    let (persistence_avg, persistence_p95, persistence_max) =
        latency_stats(&metrics.persistence_latency_ms);
    let size = metrics.frame_size.load(Ordering::Relaxed);
    let (frame_width, frame_height) = ((size >> 32) as u32, (size & 0xffff_ffff) as u32);

    let last_error = metrics
        .last_error
        .read()
        .ok()
        .and_then(|slot| slot.clone())
        .map(|(ts, message)| json!({ "at": ts, "message": message }));

    json!({
        "camera_id": id,
        "fps_configured": metrics.fps_configured.load(Ordering::Relaxed),
        "frame_width": frame_width,
        "frame_height": frame_height,
        "fps_actual": round2(rate_per_sec(&metrics.arrivals, FPS_WINDOW_SECS)),
        "fps_inference": round2(rate_per_sec(&metrics.inference_marks, FPS_WINDOW_SECS)),
        "frames_in": frames_in,
        "frames_submitted": metrics.frames_submitted.load(Ordering::Relaxed),
        "frames_processed": metrics.frames_processed.load(Ordering::Relaxed),
        "frames_dropped": dropped,
        "drop_pct": round2(if frames_in == 0 { 0.0 } else { dropped as f64 * 100.0 / frames_in as f64 }),
        "candidates": metrics.candidates.load(Ordering::Relaxed),
        "normalized_ok": metrics.normalized_ok.load(Ordering::Relaxed),
        "ocr_attempted": metrics.ocr_attempted.load(Ordering::Relaxed),
        "ocr_ok": metrics.ocr_ok.load(Ordering::Relaxed),
        "ocr_empty": metrics.ocr_empty.load(Ordering::Relaxed),
        "ocr_conf_rejected": metrics.ocr_conf_rejected.load(Ordering::Relaxed),
        "rectify_attempted": metrics.rectify_attempted.load(Ordering::Relaxed),
        "rectify_success": metrics.rectify_success.load(Ordering::Relaxed),
        "rectify_rejected": metrics.rectify_rejected.load(Ordering::Relaxed),
        "rectify_timeout": metrics.rectify_timeout.load(Ordering::Relaxed),
        "uncertain_reads": metrics.uncertain_reads.load(Ordering::Relaxed),
        "queue_depth": metrics.queue_depth.load(Ordering::Relaxed),
        "engine_model_metrics": engine_model_json(metrics),
        "normalize_rejected": metrics.normalize_rejected.load(Ordering::Relaxed),
        "vote_pending": metrics.vote_pending.load(Ordering::Relaxed),
        "vote_confirmed": metrics.vote_confirmed.load(Ordering::Relaxed),
        "duplicate_suppressed": metrics.duplicate_suppressed.load(Ordering::Relaxed),
        "persist_ok": metrics.persist_ok.load(Ordering::Relaxed),
        "persist_failed": metrics.persist_failed.load(Ordering::Relaxed),
        "traffic": traffic_json(metrics),
        "reconnects": metrics.reconnects.load(Ordering::Relaxed),
        "consecutive_failures": metrics.consecutive_failures.load(Ordering::Relaxed),
        "latency_ms": { "avg": round2(avg_ms), "p95": p95_ms, "max": max_ms },
        "queue_latency_ms": { "avg": round2(queue_avg), "p95": queue_p95, "max": queue_max },
        "stage_latency_ms": {
            "preprocess": { "avg": round2(preprocess_avg), "p95": preprocess_p95, "max": preprocess_max },
            "recognition": { "avg": round2(recognition_avg), "p95": recognition_p95, "max": recognition_max },
            "persistence": { "avg": round2(persistence_avg), "p95": persistence_p95, "max": persistence_max }
        },
        "last_frame_at": opt_ts(metrics.last_frame_at.load(Ordering::Relaxed)),
        "last_inference_at": opt_ts(metrics.last_inference_at.load(Ordering::Relaxed)),
        "last_plate_at": opt_ts(metrics.last_plate_at.load(Ordering::Relaxed)),
        "last_success_at": opt_ts(metrics.last_success_at.load(Ordering::Relaxed)),
        "last_error": last_error,
    })
}

fn opt_ts(value: u64) -> Value {
    if value == 0 {
        Value::Null
    } else {
        json!(value)
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Funnel agregat (frame-level dan plate-level dipisah).
pub fn funnel_json() -> Value {
    let cameras: Vec<(i64, Arc<CameraMetrics>)> = registry()
        .read()
        .map(|map| {
            map.iter()
                .map(|(id, metrics)| (*id, metrics.clone()))
                .collect()
        })
        .unwrap_or_default();

    let sum =
        |f: fn(&CameraMetrics) -> u64| cameras.iter().map(|(_, metrics)| f(metrics)).sum::<u64>();
    let queue_depth = cameras
        .iter()
        .map(|(_, metrics)| metrics.queue_depth.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    let engine_model_metrics = cameras
        .iter()
        .flat_map(|(camera_id, metrics)| match engine_model_json(metrics) {
            Value::Array(values) => values
                .into_iter()
                .filter_map(|value| match value {
                    Value::Object(mut object) => {
                        object.insert("camera_id".to_string(), json!(camera_id));
                        Some(Value::Object(object))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect::<Vec<_>>();

    json!({
        // frame level
        "frames_received": sum(|m| m.frames_in.load(Ordering::Relaxed)),
        "frames_submitted": sum(|m| m.frames_submitted.load(Ordering::Relaxed)),
        "frames_dropped": sum(|m| m.frames_dropped.load(Ordering::Relaxed)),
        "frames_processed": sum(|m| m.frames_processed.load(Ordering::Relaxed)),
        // plate level
        "plate_candidates": sum(|m| m.candidates.load(Ordering::Relaxed)),
        "normalized_ok": sum(|m| m.normalized_ok.load(Ordering::Relaxed)),
        "ocr_attempted": sum(|m| m.ocr_attempted.load(Ordering::Relaxed)),
        "ocr_successful": sum(|m| m.ocr_ok.load(Ordering::Relaxed)),
        "ocr_empty": sum(|m| m.ocr_empty.load(Ordering::Relaxed)),
        "ocr_confidence_rejected": sum(|m| m.ocr_conf_rejected.load(Ordering::Relaxed)),
        "rectify_attempted": sum(|m| m.rectify_attempted.load(Ordering::Relaxed)),
        "rectify_success": sum(|m| m.rectify_success.load(Ordering::Relaxed)),
        "rectify_rejected": sum(|m| m.rectify_rejected.load(Ordering::Relaxed)),
        "rectify_timeout": sum(|m| m.rectify_timeout.load(Ordering::Relaxed)),
        "uncertain_reads": sum(|m| m.uncertain_reads.load(Ordering::Relaxed)),
        "queue_depth": queue_depth,
        "engine_model_metrics": engine_model_metrics,
        "normalization_rejected": sum(|m| m.normalize_rejected.load(Ordering::Relaxed)),
        "voting_pending": sum(|m| m.vote_pending.load(Ordering::Relaxed)),
        "voting_confirmed": sum(|m| m.vote_confirmed.load(Ordering::Relaxed)),
        "duplicate_suppressed": sum(|m| m.duplicate_suppressed.load(Ordering::Relaxed)),
        "events_persisted": sum(|m| m.persist_ok.load(Ordering::Relaxed)),
        "events_failed": sum(|m| m.persist_failed.load(Ordering::Relaxed)),
        "vehicle_detector_calls": sum(|m| m.vehicle_detector_calls.load(Ordering::Relaxed)),
        "vehicle_detector_errors": sum(|m| m.vehicle_detector_errors.load(Ordering::Relaxed)),
        "vehicle_detections": sum(|m| m.vehicle_detections.load(Ordering::Relaxed)),
        "traffic_crossings_emitted": sum(|m| m.traffic_crossings_emitted.load(Ordering::Relaxed)),
        "traffic_duplicate_crossings_suppressed": sum(|m| m.traffic_duplicate_crossings_suppressed.load(Ordering::Relaxed)),
    })
}

pub fn snapshot() -> Value {
    // Field lama dipertahankan supaya integrasi/monitoring existing tidak pecah.
    json!({
        "frames_in": FRAMES_IN.load(Ordering::Relaxed),
        "frames_dropped": FRAMES_DROPPED.load(Ordering::Relaxed),
        "inferences": INFERENCES.load(Ordering::Relaxed),
        "plates_logged": PLATES_LOGGED.load(Ordering::Relaxed),
        "gate_skipped": GATE_SKIPPED.load(Ordering::Relaxed),
        "uptime_secs": uptime_secs(),
        "funnel": funnel_json(),
        "per_camera": per_camera_json(),
    })
}

pub fn per_camera_json() -> Value {
    let cameras: Vec<(i64, Arc<CameraMetrics>)> = registry()
        .read()
        .map(|map| map.iter().map(|(id, m)| (*id, m.clone())).collect())
        .unwrap_or_default();

    let mut out = serde_json::Map::new();
    for (id, metrics) in cameras {
        out.insert(id.to_string(), camera_json(id, &metrics));
    }
    Value::Object(out)
}

/// Umur frame terakhir untuk metrik satu kamera (detik).
pub fn frame_age_secs(camera_id: i64) -> Option<u64> {
    let metrics = camera(camera_id);
    let last = metrics.last_frame_at.load(Ordering::Relaxed);
    if last == 0 {
        None
    } else {
        Some(now_secs().saturating_sub(last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_rtsp_credentials() {
        let raw = "gst error rtsp://user:secret@10.0.0.1:554/path failed";
        let clean = sanitize_error(raw);
        assert!(!clean.contains("secret"));
        assert!(clean.contains("rtsp://***@10.0.0.1:554/path"));
    }

    #[test]
    fn keeps_camera_counters_separate() {
        let a = camera(9101);
        let b = camera(9102);
        a.frames_in.fetch_add(3, Ordering::Relaxed);
        b.frames_in.fetch_add(1, Ordering::Relaxed);
        assert_eq!(a.frames_in.load(Ordering::Relaxed), 3);
        assert_eq!(b.frames_in.load(Ordering::Relaxed), 1);
        forget(9101);
        forget(9102);
    }

    #[test]
    fn status_never_healthy_without_frames() {
        let metrics = CameraMetrics::default();
        assert_eq!(camera_status(&metrics, true, None, 15, 30), "starting");
        assert_eq!(camera_status(&metrics, true, Some(40), 15, 30), "offline");
        assert_eq!(camera_status(&metrics, true, Some(20), 15, 30), "degraded");
        assert_eq!(camera_status(&metrics, false, Some(0), 15, 30), "disabled");
        metrics.frames_in.fetch_add(10, Ordering::Relaxed);
        assert_eq!(camera_status(&metrics, true, Some(1), 15, 30), "healthy");
    }

    #[test]
    fn successful_inference_clears_stale_error() {
        let id = 9103;
        forget(id);
        on_error(id, "sidecar connection failed");
        assert!(camera(id).last_error.read().unwrap().is_some());

        on_processed(id, 1, 2);

        assert!(camera(id).last_error.read().unwrap().is_none());
        forget(id);
    }

    #[test]
    fn exposes_phase_zero_observation_counters() {
        let metrics = CameraMetrics::default();
        metrics.ocr_empty.fetch_add(2, Ordering::Relaxed);
        metrics.rectify_attempted.fetch_add(3, Ordering::Relaxed);
        metrics.rectify_timeout.fetch_add(1, Ordering::Relaxed);
        metrics.uncertain_reads.fetch_add(4, Ordering::Relaxed);
        metrics.queue_depth.store(5, Ordering::Relaxed);

        let json = camera_json(9104, &metrics);
        assert_eq!(json["ocr_empty"], 2);
        assert_eq!(json["rectify_attempted"], 3);
        assert_eq!(json["rectify_timeout"], 1);
        assert_eq!(json["uncertain_reads"], 4);
        assert_eq!(json["queue_depth"], 5);
    }

    #[test]
    fn exposes_stage_latency_metrics() {
        let id = 9106;
        forget(id);
        on_preprocess(id, 3);
        on_recognition(id, 12);
        on_persistence(id, 25);

        let json = camera_json(id, &camera(id));
        assert_eq!(json["stage_latency_ms"]["preprocess"]["avg"], 3.0);
        assert_eq!(json["stage_latency_ms"]["recognition"]["p95"], 12);
        assert_eq!(json["stage_latency_ms"]["persistence"]["max"], 25);
        forget(id);
    }

    #[test]
    fn records_counters_by_engine_and_model() {
        let id = 9105;
        forget(id);
        let mut counters = EngineCounters::default();
        counters.ocr_attempted = 4;
        counters.ocr_ok = 3;
        counters.ocr_empty = 1;
        on_candidates(id, 2, &counters, "rust", "ocr-model-a");

        let json = camera_json(id, &camera(id));
        let dimensions = json["engine_model_metrics"]
            .as_array()
            .expect("engine/model metrics array");
        assert_eq!(dimensions.len(), 1);
        assert_eq!(dimensions[0]["engine"], "rust");
        assert_eq!(dimensions[0]["ocr_model"], "ocr-model-a");
        assert_eq!(dimensions[0]["ocr_attempted"], 4);
        assert_eq!(dimensions[0]["ocr_empty"], 1);
        forget(id);
    }

    #[test]
    fn exposes_traffic_detector_metrics() {
        let id = 9107;
        forget(id);
        on_vehicle_detector_call(id);
        on_vehicle_detections(id, 3);
        on_traffic_crossing(id);
        on_traffic_duplicate_crossings(id, 2);
        on_vehicle_detector_error(id);

        let json = camera_json(id, &camera(id));
        assert_eq!(json["traffic"]["vehicle_detector_calls"], 1);
        assert_eq!(json["traffic"]["vehicle_detections"], 3);
        assert_eq!(json["traffic"]["traffic_crossings_emitted"], 1);
        assert_eq!(json["traffic"]["traffic_duplicate_crossings_suppressed"], 2);
        assert_eq!(json["traffic"]["vehicle_detector_errors"], 1);
        forget(id);
    }

    #[test]
    fn p95_from_ring() {
        let metrics = CameraMetrics::default();
        for value in 1..=100u32 {
            push_capped(&metrics.latency_ms, value);
        }
        let (avg, p95, max) = latency_stats(&metrics.latency_ms);
        assert!(avg > 0.0);
        assert_eq!(p95, 95);
        assert_eq!(max, 100);
    }
}
