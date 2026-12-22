use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
};
use std::path::PathBuf;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    error::{AppError, AppErrorResponse},
    lpr::{fastalpr::FastAlprClient, plate::plate_distance, services::snapshot::{RectifyFailure, RectifyResult}, similarity},
    models::{PlateRead, User, VerificationStatus, VerifyPlatePayload},
    state::AppState,
};

#[derive(Debug, Serialize, ToSchema)]
pub struct DerivedImageResponse {
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<[[i32; 2]; 4]>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DerivedImagePayload {
    pub points: Option<[[f32; 2]; 4]>,
}

async fn manual_rectify_source(db: &sqlx::SqlitePool, id: i64) -> Result<String, AppError> {
    let source: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT COALESCE(NULLIF(plate_crop_original, ''), NULLIF(snapshot_image, ''))
         FROM plate_reads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let source = source
        .and_then(|(filename,)| filename)
        .ok_or_else(|| AppError::not_found("Crop asli plat tidak ditemukan"))?;
    crate::validation::validate_snapshot_filename(&source)
        .map(str::to_string)
        .map_err(AppError::bad_request)
}

async fn persist_manual_rectified_crop(
    db: &sqlx::SqlitePool,
    snapshot_dir: &str,
    id: i64,
    bytes: &[u8],
) -> Result<String, AppError> {
    let previous: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT plate_crop, plate_crop_original FROM plate_reads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let (previous_crop, original_crop) =
        previous.ok_or_else(|| AppError::not_found("Data history tidak ditemukan"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| AppError::internal(error.to_string()))?
        .as_nanos();
    let filename = format!("history_{id}_manual_rectified_{nonce}.webp");
    let path = PathBuf::from(snapshot_dir).join(&filename);
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

    let update = sqlx::query("UPDATE plate_reads SET plate_crop = ? WHERE id = ?")
        .bind(&filename)
        .bind(id)
        .execute(db)
        .await;
    let result = match update {
        Ok(result) if result.rows_affected() == 1 => Ok(filename.clone()),
        Ok(_) => Err(AppError::not_found("Data history tidak ditemukan")),
        Err(error) => Err(AppError::internal(error.to_string())),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(path).await;
        return result;
    }
    if let Some(previous_crop) = previous_crop
        .filter(|previous| Some(previous.as_str()) != original_crop.as_deref())
    {
        let references: Result<i64, _> = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_reads
             WHERE plate_crop = ? OR plate_crop_original = ?
                OR plate_crop_enhanced = ? OR snapshot_image = ?",
        )
        .bind(&previous_crop)
        .bind(&previous_crop)
        .bind(&previous_crop)
        .bind(&previous_crop)
        .fetch_one(db)
        .await;
        if matches!(references, Ok(0)) {
            if let Ok(safe) = crate::validation::validate_snapshot_filename(&previous_crop) {
                let _ = tokio::fs::remove_file(PathBuf::from(snapshot_dir).join(safe)).await;
            }
        }
    }
    result
}

#[utoipa::path(
    post,
    path = "/api/history/{id}/enhance/{mode}",
    params(
        ("id" = i64, Path, description = "History ID"),
        ("mode" = String, Path, description = "gray, rectify, atau esrgan")
    ),
    responses(
        (status = 200, description = "Derived image generated; manual rectification is saved as the preferred crop", body = DerivedImageResponse),
        (status = 400, description = "Invalid mode or image", body = AppErrorResponse),
        (status = 422, description = "Plate quadrilateral not found with confidence", body = AppErrorResponse),
        (status = 404, description = "History/crop not found", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn enhance_history_image(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path((id, mode)): Path<(i64, String)>,
    Json(payload): Json<DerivedImagePayload>,
) -> Result<Json<DerivedImageResponse>, AppError> {
    let mode = mode.trim().to_ascii_lowercase();
    let manual_rectify = mode == "rectify" && payload.points.is_some();
    let crop = if manual_rectify {
        manual_rectify_source(&state.db, id).await?
    } else {
        sqlx::query_scalar("SELECT plate_crop FROM plate_reads WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .flatten()
            .ok_or_else(|| AppError::not_found("Crop plat tidak ditemukan"))?
    };
    let safe = crate::validation::validate_snapshot_filename(&crop)
        .map_err(AppError::bad_request)?;

    let mut rectify_metadata: Option<RectifyResult> = None;
    let filename = match mode.as_str() {
        "esrgan" => crate::lpr::services::snapshot::upscale_crop_on_demand(
            Some(safe),
            &state.snapshot_dir,
        )
        .await
        .ok_or_else(|| AppError::bad_request("Gagal membuat gambar ESRGAN"))?,
        "rectify" => {
            let result = crate::lpr::services::snapshot::rectify_crop_bytes_on_demand(
                Some(safe),
                &state.snapshot_dir,
                payload.points.as_ref(),
            )
            .await
            .map_err(|failure| match failure {
                RectifyFailure::Geometry(message) => AppError::unprocessable(message),
                RectifyFailure::Service(message) => AppError::internal(message),
            })?;
            let warped = image::load_from_memory(&result.bytes)
                .map_err(|_| AppError::bad_request("Hasil rectify bukan gambar yang valid"))?;
            let normalized = crate::lpr::utils::normalize_ocr_image(&warped);
            let encoded = webp::Encoder::from_image(&normalized)
                .map_err(|_| AppError::bad_request("Gagal encode gambar rectify"))?
                .encode(88.0)
                .to_vec();
            let filename = if manual_rectify {
                persist_manual_rectified_crop(&state.db, &state.snapshot_dir, id, &encoded).await?
            } else {
                let stem = std::path::Path::new(safe)
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .ok_or_else(|| AppError::bad_request("Nama crop tidak valid"))?;
                let filename = format!("{stem}_rectify_preview.webp");
                tokio::fs::write(
                    PathBuf::from(&state.snapshot_dir).join(&filename),
                    &*encoded,
                )
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
                filename
            };
            rectify_metadata = Some(RectifyResult {
                filename: filename.clone(),
                method: result.method,
                score: result.score,
                points: result.points,
            });
            filename
        },
        "gray" => {
            let (filename, encoded) = {
                let input = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(safe))
                    .await
                    .map_err(|_| AppError::not_found("File crop tidak ditemukan"))?;
                let image = image::load_from_memory(&input)
                    .map_err(|_| AppError::bad_request("Crop bukan gambar yang valid"))?;
                let gray = crate::lpr::utils::normalize_ocr_image(&image);
                let encoded = webp::Encoder::from_image(&gray)
                    .map_err(|_| AppError::bad_request("Gagal encode gambar gray"))?
                    .encode(88.0)
                    .to_vec();
                let stem = std::path::Path::new(safe)
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .ok_or_else(|| AppError::bad_request("Nama crop tidak valid"))?;
                (format!("{stem}_gray.webp"), encoded)
            };
            tokio::fs::write(PathBuf::from(&state.snapshot_dir).join(&filename), &*encoded)
                .await
                .map_err(|e| AppError::internal(e.to_string()))?;
            filename
        }
        _ => return Err(AppError::bad_request("Mode harus gray, rectify, atau esrgan")),
    };

    Ok(Json(DerivedImageResponse {
        filename,
        method: rectify_metadata.as_ref().and_then(|value| value.method.clone()),
        score: rectify_metadata.as_ref().and_then(|value| value.score),
        points: rectify_metadata.as_ref().and_then(|value| value.points),
    }))
}


#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
pub struct PaginationParams {
    pub page: Option<u64>,
    pub per_page: Option<u64>,
    pub plate: Option<String>,
    /// Filter kamera.
    pub camera_id: Option<i64>,
    /// Tanggal awal (YYYY-MM-DD), inklusif.
    pub from: Option<String>,
    /// Tanggal akhir (YYYY-MM-DD), inklusif.
    pub to: Option<String>,
    /// Filter status: unverified | verified | corrected | uncertain | unverifiable ('?').
    pub status: Option<String>,
    /// Hanya yang confidence-nya di bawah nilai ini (0..1, mis. 0.8 = <80%).
    pub max_confidence: Option<f32>,
    /// Pengurutan: time_desc, time_asc, confidence_desc, confidence_asc.
    pub sort: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PaginatedHistoryResponse {
    pub items: Vec<PlateRead>,
    pub page: u64,
    pub per_page: u64,
    pub total: i64,
    pub total_pages: u64,
}

#[utoipa::path(
    get,
    path = "/api/history",
    params(
        PaginationParams
    ),
    responses(
        (status = 200, description = "Paginated list of plate reads", body = PaginatedHistoryResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "History"
)]
pub async fn get_history_handler(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<PaginationParams>,
) -> Result<Json<PaginatedHistoryResponse>, AppError> {
    let page = params.page.unwrap_or(1).max(1);
    let per_page = params.per_page.unwrap_or(50).clamp(1, 100);

    let offset = (page - 1)
        .checked_mul(per_page)
        .and_then(|value| i64::try_from(value).ok())
        .ok_or_else(|| AppError::bad_request("Pagination range is too large"))?;
    let limit = per_page as i64;
    let order_by = match params.sort.as_deref() {
        Some("time_asc") => "timestamp ASC, id ASC",
        Some("confidence_desc") => "confidence DESC, id DESC",
        Some("confidence_asc") => "confidence ASC, id DESC",
        _ => "timestamp DESC, id DESC",
    };

    let search_pattern = params.plate.as_ref().map(|p| format!("%{p}%"));
    let from = params
        .from
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let to = params
        .to
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let status = params
        .status
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| {
            matches!(
                v.as_str(),
                "unverified" | "verified" | "corrected" | "uncertain" | "unverifiable"
            )
        });
    // Terima 0..1 atau persen (mis. 80 -> 0.8); nilai <= 0 diabaikan.
    let max_conf = params
        .max_confidence
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| if v > 1.0 { v / 100.0 } else { v })
        .map(|v| v.min(1.0));

    let total: i64 = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM plate_reads
        WHERE (?1 IS NULL OR plate LIKE ?1 OR corrected_plate LIKE ?1)
          AND (?2 IS NULL OR camera_id = ?2)
          AND (?3 IS NULL OR date(timestamp) >= date(?3))
          AND (?4 IS NULL OR date(timestamp) <= date(?4))
          AND (?5 IS NULL OR (
                (?5 = 'unverified' AND is_correct IS NULL AND COALESCE(verification_status, '') <> 'UNVERIFIABLE')
             OR (?5 = 'unverifiable' AND verification_status = 'UNVERIFIABLE')
             OR (?5 = 'verified' AND (verification_status = 'VERIFIED' OR (verification_status IS NULL AND is_correct = 1)))
             OR (?5 = 'corrected' AND (verification_status = 'CORRECTED' OR (verification_status IS NULL AND is_correct = 0 AND COALESCE(corrected_plate, '') NOT LIKE '%?%')))
             OR (?5 = 'uncertain' AND (COALESCE(corrected_plate, '') LIKE '%?%' OR (verification_status IS NULL AND is_correct IS NULL AND (COALESCE(plate, '') LIKE '%?%' OR detection_status = 'UNCERTAIN'))))
          ))
          AND (?6 IS NULL OR confidence < ?6)
        "#,
    )
    .bind(&search_pattern)
    .bind(params.camera_id)
    .bind(from)
    .bind(to)
    .bind(&status)
    .bind(max_conf)
    .fetch_one(&state.db)
    .await
    .map_err(|e| AppError::internal(format!("Failed to load history count: {e}")))?;

    let mut reads_query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        r#"
        SELECT id, plate, confidence, snapshot_image, timestamp, was_allowed, camera_id,
               plate_raw, plate_crop, plate_crop_original, plate_crop_enhanced, is_correct,
               corrected_plate, verification_status, verified_at, raw_scores, detection_status,
               captured_at, processed_at, created_at, processing_latency_ms, queue_latency_ms,
               engine, ocr_model, bbox, source_timestamp
        FROM plate_reads
        WHERE (? IS NULL OR plate LIKE ? OR corrected_plate LIKE ?)
          AND (? IS NULL OR camera_id = ?)
          AND (? IS NULL OR date(timestamp) >= date(?))
          AND (? IS NULL OR date(timestamp) <= date(?))
          AND (? IS NULL OR (
                (? = 'unverified' AND is_correct IS NULL AND COALESCE(verification_status, '') <> 'UNVERIFIABLE')
             OR (? = 'unverifiable' AND verification_status = 'UNVERIFIABLE')
             OR (? = 'verified' AND (verification_status = 'VERIFIED' OR (verification_status IS NULL AND is_correct = 1)))
             OR (? = 'corrected' AND (verification_status = 'CORRECTED' OR (verification_status IS NULL AND is_correct = 0 AND COALESCE(corrected_plate, '') NOT LIKE '%?%')))
             OR (? = 'uncertain' AND (COALESCE(corrected_plate, '') LIKE '%?%' OR (verification_status IS NULL AND is_correct IS NULL AND (COALESCE(plate, '') LIKE '%?%' OR detection_status = 'UNCERTAIN'))))
          ))
          AND (? IS NULL OR confidence < ?)
        "#,
    );
    reads_query
        .push(" ORDER BY ")
        .push(order_by)
        .push(" LIMIT ? OFFSET ?");
    let reads = reads_query
        .build_query_as::<PlateRead>()
        .bind(&search_pattern)
        .bind(&search_pattern)
        .bind(&search_pattern)
        .bind(params.camera_id)
        .bind(params.camera_id)
        .bind(from)
        .bind(from)
        .bind(to)
        .bind(to)
        .bind(&status)
        .bind(&status)
        .bind(&status)
        .bind(&status)
        .bind(&status)
        .bind(&status)
        .bind(max_conf)
        .bind(max_conf)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await
        .map_err(|e| AppError::internal(format!("Failed to load history: {e}")))?;

    let total_pages = (total.max(0) as u64 + per_page - 1) / per_page;

    Ok(Json(PaginatedHistoryResponse {
        items: reads,
        page,
        per_page,
        total,
        total_pages,
    }))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SimilarHistoryItem {
    pub id: i64,
    pub plate: String,
    pub confidence: f64,
    pub camera_id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub visual_distance: u32,
    pub score: f32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SimilarGroupItem {
    pub id: i64,
    pub plate: String,
    pub confidence: f64,
    pub camera_id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub crop: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SimilarHistoryGroup {
    pub items: Vec<SimilarGroupItem>,
}

#[utoipa::path(
    get,
    path = "/api/history/similar-groups",
    responses((status = 200, body = Vec<SimilarHistoryGroup>)),
    tag = "history"
)]
pub async fn similar_history_groups(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<PaginationParams>,
) -> Result<Json<Vec<SimilarHistoryGroup>>, AppError> {
    let search_pattern = params.plate.as_ref().map(|plate| format!("%{plate}%"));
    let from = params.from.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let to = params.to.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let status = params
        .status
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| matches!(value.as_str(), "unverified" | "verified" | "corrected" | "uncertain" | "unverifiable"));
    let max_confidence = params
        .max_confidence
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| if value > 1.0 { value / 100.0 } else { value })
        .map(|value| value.min(1.0));

    let rows = sqlx::query_as::<_, (i64, String, f64, Option<i64>, DateTime<Utc>, Option<String>, Option<String>)>(
        r#"SELECT id, plate, confidence, camera_id, timestamp, plate_crop_original, plate_crop
           FROM plate_reads
           WHERE (?1 IS NULL OR plate LIKE ?1 OR corrected_plate LIKE ?1)
             AND (?2 IS NULL OR camera_id = ?2)
             AND (?3 IS NULL OR date(timestamp) >= date(?3))
             AND (?4 IS NULL OR date(timestamp) <= date(?4))
             AND (?5 IS NULL OR (
                   (?5 = 'unverified' AND is_correct IS NULL AND COALESCE(verification_status, '') <> 'UNVERIFIABLE')
                OR (?5 = 'unverifiable' AND verification_status = 'UNVERIFIABLE')
                OR (?5 = 'verified' AND (verification_status = 'VERIFIED' OR (verification_status IS NULL AND is_correct = 1)))
                OR (?5 = 'corrected' AND (verification_status = 'CORRECTED' OR (verification_status IS NULL AND is_correct = 0 AND COALESCE(corrected_plate, '') NOT LIKE '%?%')))
                OR (?5 = 'uncertain' AND (COALESCE(corrected_plate, '') LIKE '%?%' OR (verification_status IS NULL AND is_correct IS NULL AND (COALESCE(plate, '') LIKE '%?%' OR detection_status = 'UNCERTAIN'))))
             ))
             AND (?6 IS NULL OR confidence < ?6)
             AND (plate_crop_original IS NOT NULL OR plate_crop IS NOT NULL)
           ORDER BY timestamp DESC, id DESC"#,
    )
    .bind(&search_pattern)
    .bind(params.camera_id)
    .bind(from)
    .bind(to)
    .bind(&status)
    .bind(max_confidence)
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(format!("Gagal memuat data similarity: {e}")))?;

    let mut hashed = Vec::new();
    let mut metadata = std::collections::HashMap::new();
    for (id, plate, confidence, camera_id, timestamp, original, rectified) in rows {
        let Some(crop) = original.or(rectified) else { continue };
        let Ok(name) = crate::validation::validate_snapshot_filename(&crop) else { continue };
        let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await else { continue };
        let Ok(image) = image::load_from_memory(&bytes) else { continue };
        hashed.push((id, similarity::hash_image(&image)));
        metadata.insert(id, SimilarGroupItem { id, plate, confidence, camera_id, timestamp, crop });
    }

    let groups = similarity::group_by_similarity(&hashed)
        .into_iter()
        .filter(|items| items.len() > 1)
        .map(|ids| SimilarHistoryGroup {
            items: ids.into_iter().filter_map(|id| metadata.remove(&id)).collect(),
        })
        .collect();

    Ok(Json(groups))
}

#[utoipa::path(
    get,
    path = "/api/history/{id}/similar",
    params(("id" = i64, Path, description = "Id pembacaan plat")),
    responses((status = 200, description = "Kandidat pembacaan yang mirip", body = [SimilarHistoryItem])),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn similar_history(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<SimilarHistoryItem>>, AppError> {
    let source = sqlx::query_as::<_, (String, Option<String>, Option<String>, DateTime<Utc>)>(
        "SELECT plate, plate_crop_original, plate_crop, timestamp FROM plate_reads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(|| AppError::not_found("Data tidak ditemukan"))?;

    let source_path = source.1.or(source.2).ok_or_else(|| {
        AppError::bad_request("Crop plat tidak tersedia untuk mencari kemiripan")
    })?;
    let source_name = crate::validation::validate_snapshot_filename(&source_path)
        .map_err(AppError::bad_request)?;
    let source_bytes = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(source_name))
        .await
        .map_err(|e| AppError::internal(format!("Gagal membaca crop sumber: {e}")))?;
    let source_image = image::load_from_memory(&source_bytes)
        .map_err(|e| AppError::internal(format!("Crop sumber tidak valid: {e}")))?;
    let source_hash = similarity::hash_image(&source_image);

    let candidates = sqlx::query_as::<_, (i64, String, f64, Option<i64>, DateTime<Utc>, Option<String>, Option<String>)>(
        "SELECT id, plate, confidence, camera_id, timestamp, plate_crop_original, plate_crop
         FROM plate_reads WHERE id <> ? ORDER BY id DESC LIMIT 1000",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    let mut matches = Vec::new();
    for (candidate_id, plate, confidence, camera_id, timestamp, original, rectified) in candidates {
        let Some(path) = original.or(rectified) else { continue };
        let Ok(name) = crate::validation::validate_snapshot_filename(&path) else { continue };
        let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await else { continue };
        let Ok(image) = image::load_from_memory(&bytes) else { continue };
        let candidate_hash = similarity::hash_image(&image);
        let visual_distance = similarity::distance(&source_hash, &candidate_hash);
        if !similarity::is_similar(&source_hash, &candidate_hash) { continue; }

        let seconds = (source.3 - timestamp).num_seconds().unsigned_abs();
        if seconds > 1800 { continue; }
        let visual = 1.0 - visual_distance as f32 / 256.0;
        let temporal = 1.0 - seconds as f32 / 1800.0;
        let ocr = 1.0 - (plate_distance(&source.0, &plate).min(4) as f32 / 4.0);
        let score = 0.60 * visual + 0.25 * temporal + 0.15 * ocr;
        if score >= 0.55 {
            matches.push(SimilarHistoryItem { id: candidate_id, plate, confidence, camera_id, timestamp, visual_distance, score });
        }
    }
    matches.sort_by(|a, b| b.score.total_cmp(&a.score));
    matches.truncate(12);
    Ok(Json(matches))
}

/// Verifikasi manusia: plat benar / salah, plat yang seharusnya, atau tidak dapat diverifikasi.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SecondOpinionSuggestion {
    pub plate: String,
    pub raw: String,
    pub confidence: f32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SecondOpinionResponse {
    pub model: String,
    pub suggestions: Vec<SecondOpinionSuggestion>,
}

#[utoipa::path(
    post,
    path = "/api/history/{id}/second-opinion",
    params(("id" = i64, Path, description = "ID pembacaan history")),
    responses(
        (status = 200, description = "Saran model pembanding", body = SecondOpinionResponse),
        (status = 404, description = "Crop tidak tersedia", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn second_opinion(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
) -> Result<Json<SecondOpinionResponse>, AppError> {
    let crop: Option<String> = sqlx::query_scalar("SELECT plate_crop FROM plate_reads WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .flatten();

    let crop = crop
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::not_found("Crop plat belum tersedia"))?;
    let filename = crate::validation::validate_snapshot_filename(&crop)
        .map_err(|message| AppError::bad_request(message))?;
    let path = std::path::Path::new(&state.snapshot_dir).join(filename);
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| AppError::not_found("File crop plat tidak ditemukan"))?;

    let url = std::env::var("FASTALPR_URL")
        .unwrap_or_else(|_| "http://alpr-ocr:8000".to_string());
    let client = FastAlprClient::new(url);
    let candidate = client
        .recognize(bytes)
        .await
        .map_err(|e| AppError::bad_request(format!("Model pembanding tidak tersedia: {e}")))?;

    Ok(Json(SecondOpinionResponse {
        model: "FastALPR".to_string(),
        suggestions: candidate
            .into_iter()
            .map(|candidate| SecondOpinionSuggestion {
                plate: candidate.plate,
                raw: candidate.raw,
                confidence: candidate.confidence,
            })
            .collect(),
    }))
}

#[utoipa::path(
    patch,
    path = "/api/history/{id}/verify",
    params(("id" = i64, Path, description = "Id pembacaan plat")),
    request_body = VerifyPlatePayload,
    responses(
        (status = 200, description = "Hasil verifikasi tersimpan", body = PlateRead),
        (status = 400, description = "Payload tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Data tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn verify_plate(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<VerifyPlatePayload>,
) -> Result<Json<PlateRead>, AppError> {
    let requested_status = match payload.verification_status.as_deref() {
        None => None,
        Some(value) => Some(
            VerificationStatus::parse(value)
                .ok_or_else(|| AppError::bad_request("Status verifikasi tidak valid"))?,
        ),
    };

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    if requested_status == Some(VerificationStatus::Unverifiable) {
        sqlx::query(
            "UPDATE plate_reads
             SET is_correct = NULL,
                 corrected_plate = NULL,
                 verification_status = ?,
                 verified_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(VerificationStatus::Unverifiable.as_db_value())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        sqlx::query("DELETE FROM plate_correction_evidence WHERE plate_read_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
    } else {
        let corrected = match payload.correct {
            true => None,
            false => {
                let raw = payload
                    .corrected_plate
                    .as_deref()
                    .ok_or_else(|| AppError::bad_request("Isi plat yang benar untuk koreksi"))?;
                // '?' harus lewat jalur pola; normalize_plate biasa akan membuang '?'.
                let normalized = if raw.contains('?') {
                    crate::lpr::plate::normalize_plate_pattern(raw)
                } else {
                    crate::lpr::plate::normalize_plate(raw)
                }
                .ok_or_else(|| {
                    AppError::bad_request(
                        "Plat koreksi tidak berbentuk plat RI (boleh pakai '?' untuk huruf/angka yang tidak yakin)",
                    )
                })?;
                Some(normalized)
            }
        };

        let status = if payload.correct {
            VerificationStatus::Verified
        } else {
            VerificationStatus::Corrected
        };

        // Store one current evidence row per read. A repeated correction of the
        // same read updates this row and cannot create another confirmation.
        if let Some(corrected_plate) = &corrected {
            if let Some((raw_plate, passage_id)) = sqlx::query_as::<_, (String, String)>(
                "SELECT plate, passage_id FROM plate_reads WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
            {
                if !corrected_plate.contains('?')
                    && !raw_plate.contains('?')
                    && raw_plate != *corrected_plate
                {
                    sqlx::query(
                        "INSERT INTO plate_correction_evidence
                            (plate_read_id, passage_id, raw, corrected)
                         VALUES (?, ?, ?, ?)
                         ON CONFLICT(plate_read_id) DO UPDATE SET
                            passage_id = excluded.passage_id,
                            raw = excluded.raw,
                            corrected = excluded.corrected,
                            verified_at = CURRENT_TIMESTAMP",
                    )
                    .bind(id)
                    .bind(&passage_id)
                    .bind(&raw_plate)
                    .bind(corrected_plate)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))?;

                    // Keep the legacy table synchronized for old operators/tools;
                    // runtime correction memory reads only the provenance table.
                    let confirmations: i64 = sqlx::query_scalar(
                        "SELECT COUNT(DISTINCT passage_id)
                         FROM plate_correction_evidence
                         WHERE raw = ? AND corrected = ?",
                    )
                    .bind(&raw_plate)
                    .bind(corrected_plate)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))?;
                    sqlx::query(
                        "INSERT INTO plate_corrections (raw, corrected, hits, confirmations)
                         VALUES (?, ?, 0, ?)
                         ON CONFLICT(raw) DO UPDATE SET
                            corrected = excluded.corrected,
                            confirmations = excluded.confirmations,
                            updated_at = CURRENT_TIMESTAMP",
                    )
                    .bind(&raw_plate)
                    .bind(corrected_plate)
                    .bind(confirmations)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))?;
                } else {
                    sqlx::query("DELETE FROM plate_correction_evidence WHERE plate_read_id = ?")
                        .bind(id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| AppError::internal(e.to_string()))?;
                }
            }
        } else {
            sqlx::query("DELETE FROM plate_correction_evidence WHERE plate_read_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|e| AppError::internal(e.to_string()))?;
        }

        sqlx::query(
            "UPDATE plate_reads
             SET is_correct = ?,
                 corrected_plate = ?,
                 verification_status = ?,
                 verified_at = CURRENT_TIMESTAMP,
                 detection_status = ?
             WHERE id = ?",
        )
        .bind(payload.correct)
        .bind(&corrected)
        .bind(status.as_db_value())
        .bind(status.as_db_value())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    }

    tx.commit()
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    let read = sqlx::query_as::<_, PlateRead>(
        r#"
        SELECT id, plate, confidence, snapshot_image, timestamp, was_allowed, camera_id,
               plate_raw, plate_crop, plate_crop_original, plate_crop_enhanced, is_correct, corrected_plate, verification_status, verified_at, raw_scores,
               detection_status, captured_at, processed_at, created_at,
               processing_latency_ms, queue_latency_ms, engine, ocr_model, bbox, source_timestamp
        FROM plate_reads WHERE id = ?
        "#,
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(|| AppError::not_found("Data tidak ditemukan"))?;

    Ok(Json(read))
}

fn dataset_label(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_uppercase().replace(' ', "");
    if normalized.contains('?') {
        return None;
    }
    let valid = crate::lpr::plate::normalize_plate(&normalized)?;
    (valid == normalized).then_some(valid)
}

fn csv_field(value: &str) -> String {
    if value
        .chars()
        .any(|character| matches!(character, ',' | '"' | '\n' | '\r'))
    {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DatasetParams {
    pub camera_id: Option<i64>,
    pub limit: Option<u32>,
}

#[utoipa::path(
    get,
    path = "/api/history/dataset",
    params(DatasetParams),
    responses(
        (status = 200, description = "CSV dataset (hanya baris terverifikasi)", content_type = "text/csv"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
/// Export dataset untuk retrain OCR: file crop + label terverifikasi manusia.
pub async fn export_dataset(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<DatasetParams>,
) -> Result<Response, AppError> {
    let limit = params.limit.unwrap_or(2000).clamp(1, 10_000) as i64;

    let rows: Vec<(
        String,
        Option<String>,
        Option<String>,
        Option<bool>,
        Option<String>,
    )> = sqlx::query_as(
        r#"
            SELECT plate, plate_raw, corrected_plate, is_correct, plate_crop
            FROM plate_reads
            WHERE plate_crop IS NOT NULL
              AND is_correct IS NOT NULL
              AND (verification_status IN ('VERIFIED', 'CORRECTED') OR verification_status IS NULL)
              AND (?1 IS NULL OR camera_id = ?1)
            ORDER BY id DESC
            LIMIT ?2
            "#,
    )
    .bind(params.camera_id)
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    let mut csv = String::from(
        "file,label,plate_ocr,plate_raw
",
    );
    let mut exported = 0usize;

    for (plate, raw, corrected, is_correct, crop) in rows {
        let Some(crop) = crop else { continue };
        let Some(is_correct) = is_correct else {
            continue;
        };

        let label = if is_correct {
            plate.clone()
        } else {
            match corrected {
                Some(c) => c,
                None => continue,
            }
        };
        let Some(label) = dataset_label(&label) else { continue };
        let Ok(safe_crop) = crate::validation::validate_snapshot_filename(&crop) else {
            continue;
        };
        let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(safe_crop)).await
        else {
            continue;
        };
        if image::load_from_memory(&bytes).is_err() {
            continue;
        }
        csv.push_str(&format!(
            "{},{},{},{}
",
            csv_field(safe_crop),
            csv_field(&label),
            csv_field(&plate),
            csv_field(&raw.unwrap_or_default())
        ));
        exported += 1;
    }

    tracing::info!("[DATASET] export {} baris terverifikasi", exported);

    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"plate-dataset.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DatasetZipParams {
    pub camera_id: Option<i64>,
    /// Tanggal awal (YYYY-MM-DD), inklusif.
    pub from: Option<String>,
    /// Tanggal akhir (YYYY-MM-DD), inklusif.
    pub to: Option<String>,
    /// Cari plat (LIKE).
    pub plate: Option<String>,
    /// Filter status: verified | corrected | uncertain (opsional).
    pub status: Option<String>,
    /// Hanya yang confidence < nilai ini (0..1 atau persen).
    pub max_confidence: Option<f32>,
    pub limit: Option<u32>,
}

#[utoipa::path(
    get,
    path = "/api/history/dataset-zip",
    params(DatasetZipParams),
    responses(
        (status = 200, description = "ZIP dataset: dataset.csv + images/* (crop plat terverifikasi, tanpa '?')", content_type = "application/zip"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
/// Export dataset latih sebagai ZIP (CSV + gambar crop) mengikuti filter History.
pub async fn export_dataset_zip(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<DatasetZipParams>,
) -> Result<Response, AppError> {
    let limit = params.limit.unwrap_or(2000).clamp(1, 5000) as i64;
    let search_pattern = params.plate.as_ref().map(|p| format!("%{}%", p.trim()));
    let from = params
        .from
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let to = params
        .to
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let status = params
        .status
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| matches!(v.as_str(), "verified" | "corrected" | "uncertain"));
    let max_conf = params
        .max_confidence
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| if v > 1.0 { v / 100.0 } else { v })
        .map(|v| v.min(1.0));

    let rows: Vec<(String, Option<String>, Option<String>, Option<bool>, Option<String>, Option<String>)> =
        sqlx::query_as(
            r#"
            SELECT plate, plate_raw, corrected_plate, is_correct, plate_crop, ocr_model
            FROM plate_reads
            WHERE plate_crop IS NOT NULL
              AND is_correct IS NOT NULL
              AND (verification_status IN ('VERIFIED', 'CORRECTED') OR verification_status IS NULL)
              AND (?1 IS NULL OR camera_id = ?1)
              AND (?2 IS NULL OR date(timestamp) >= date(?2))
              AND (?3 IS NULL OR date(timestamp) <= date(?3))
              AND (?4 IS NULL OR plate LIKE ?4 OR corrected_plate LIKE ?4)
              AND (?5 IS NULL OR confidence < ?5)
              AND (?6 IS NULL OR (
                    (?6 = 'verified' AND (verification_status = 'VERIFIED' OR (verification_status IS NULL AND is_correct = 1)))
                 OR (?6 = 'corrected' AND (verification_status = 'CORRECTED' OR (verification_status IS NULL AND is_correct = 0 AND COALESCE(corrected_plate, '') NOT LIKE '%?%')))
                 OR (?6 = 'uncertain' AND (COALESCE(corrected_plate, '') LIKE '%?%' OR (verification_status IS NULL AND is_correct IS NULL AND (COALESCE(plate, '') LIKE '%?%' OR detection_status = 'UNCERTAIN'))))
              ))
            ORDER BY id DESC
            LIMIT ?7
            "#,
        )
        .bind(params.camera_id)
        .bind(from)
        .bind(to)
        .bind(&search_pattern)
        .bind(max_conf)
        .bind(&status)
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    let snapshot_dir = state.snapshot_dir.clone();
    let mut zip = crate::zip_util::ZipStore::new();
    let mut csv = String::from("file,label,plate_ocr,plate_raw,ocr_model,verification\n");
    let mut exported = 0usize;
    let mut skipped = 0usize;

    for (plate, raw, corrected, is_correct, crop, model) in rows {
        let Some(crop) = crop else { continue };
        let Some(is_correct) = is_correct else {
            continue;
        };
        let label = if is_correct {
            plate.clone()
        } else {
            match corrected {
                Some(c) => c,
                None => continue,
            }
        };
        let Some(label) = dataset_label(&label) else { continue };
        let Ok(safe_crop) = crate::validation::validate_snapshot_filename(&crop) else {
            skipped += 1;
            continue;
        };
        let base = std::path::Path::new(safe_crop)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| safe_crop.to_string());
        let path = std::path::Path::new(&snapshot_dir).join(&base);
        let Ok(bytes) = std::fs::read(&path) else {
            skipped += 1;
            continue;
        };
        if image::load_from_memory(&bytes).is_err() {
            skipped += 1;
            continue;
        }
        csv.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_field(&format!("images/{base}")),
            csv_field(&label),
            csv_field(&plate),
            csv_field(&raw.unwrap_or_default()),
            csv_field(&model.unwrap_or_default()),
            if is_correct { "verified" } else { "corrected" }
        ));
        zip.add(&format!("images/{base}"), &bytes);
        exported += 1;
    }
    zip.add("dataset.csv", csv.as_bytes());
    zip.add(
        "README.txt",
        b"Dataset OCR plat (crop + label terverifikasi).\n\
          Isi: dataset.csv (file,label,plate_ocr,plate_raw,ocr_model,verification) + images/.\n\
          Pakai dengan tools/ocr_train/build_colab_dataset.py:\n\
          python build_colab_dataset.py --out dataset_ocr.zip --synth 3000 --val 300 \\\n\
            --export-csv dataset.csv --crops-dir images\n\
          Label berpola '?' tidak disertakan. File yang hilang di server dilewati.\n",
    );
    let bytes = zip.finish();
    tracing::info!(
        "[DATASET] export zip: {} gambar ({} dilewati karena file crop hilang)",
        exported,
        skipped
    );
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        "application/zip".parse().unwrap(),
    );
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        "attachment; filename=\"plate-dataset.zip\""
            .parse()
            .unwrap(),
    );
    Ok((headers, bytes).into_response())
}

#[cfg(test)]
mod manual_rectify_tests {
    use super::{manual_rectify_source, persist_manual_rectified_crop};
    use sqlx::{sqlite::SqlitePoolOptions, SqlitePool};
    use std::time::{SystemTime, UNIX_EPOCH};

    async fn test_db() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE plate_reads (
                id INTEGER PRIMARY KEY,
                plate_crop TEXT,
                plate_crop_original TEXT,
                plate_crop_enhanced TEXT,
                snapshot_image TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn temp_snapshot_dir() -> std::path::PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("vista-manual-rectify-{suffix}"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn manual_rectify_uses_source_crop_and_saves_preferred_crop_without_replacing_source() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        sqlx::query(
            "INSERT INTO plate_reads (id, plate_crop, plate_crop_original, snapshot_image)
             VALUES (1, 'automatic.webp', 'original.webp', 'frame.webp'),
                    (2, 'automatic-legacy.webp', NULL, 'frame-legacy.webp')",
        )
        .execute(&pool)
        .await
        .unwrap();

        std::fs::write(dir.join("original.webp"), b"original-image").unwrap();
        assert_eq!(
            manual_rectify_source(&pool, 1).await.unwrap(),
            "original.webp"
        );
        assert_eq!(
            manual_rectify_source(&pool, 2).await.unwrap(),
            "frame-legacy.webp"
        );

        let first_filename =
            persist_manual_rectified_crop(&pool, dir.to_str().unwrap(), 1, b"first-rectified")
                .await
                .unwrap();
        let filename = persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"rectified-image",
        )
        .await
        .unwrap();
        let (preferred, original): (String, String) =
            sqlx::query_as("SELECT plate_crop, plate_crop_original FROM plate_reads WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(preferred, filename);
        assert_eq!(original, "original.webp");
        assert_ne!(filename, "original.webp");
        assert!(!dir.join(first_filename).exists());
        assert_eq!(
            std::fs::read(dir.join(filename)).unwrap(),
            b"rectified-image"
        );
        assert_eq!(
            std::fs::read(dir.join(original)).unwrap(),
            b"original-image"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
