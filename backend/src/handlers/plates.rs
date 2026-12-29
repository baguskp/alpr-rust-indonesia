use axum::{
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use utoipa::{IntoParams, ToSchema};

use crate::{
    config,
    error::{AppError, AppErrorResponse},
    lpr::{
        fastalpr::FastAlprClient,
        plate::plate_distance,
        services::snapshot::{RectifyFailure, RectifyResult},
        similarity,
    },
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
    /// Sumber crop manual: original (default) atau full_frame.
    pub source: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct ManualRectifySource {
    filename: String,
    source: &'static str,
}

struct ManualCropProvenance<'a> {
    source: &'a str,
    source_filename: &'a str,
    source_width: Option<i64>,
    source_height: Option<i64>,
    points_json: &'a str,
    method: Option<&'a str>,
}

async fn manual_rectify_source(
    db: &sqlx::SqlitePool,
    id: i64,
    requested_source: Option<&str>,
) -> Result<ManualRectifySource, AppError> {
    let source = match requested_source.map(str::trim) {
        Some("full_frame") => "full_frame",
        Some("original") | None => "original",
        Some(_) => {
            return Err(AppError::bad_request(
                "Sumber crop harus original atau full_frame",
            ))
        }
    };
    let sql = if source == "full_frame" {
        "SELECT NULLIF(snapshot_image, '') FROM plate_reads WHERE id = ?"
    } else {
        "SELECT COALESCE(NULLIF(plate_crop_original, ''), NULLIF(snapshot_image, ''))
         FROM plate_reads WHERE id = ?"
    };
    let row: Option<(Option<String>,)> = sqlx::query_as(sql)
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let filename = row.and_then(|(filename,)| filename).ok_or_else(|| {
        AppError::not_found(if source == "full_frame" {
            "Full frame tidak tersedia untuk data ini"
        } else {
            "Crop asli plat tidak ditemukan"
        })
    })?;
    let safe =
        crate::validation::validate_snapshot_filename(&filename).map_err(AppError::bad_request)?;
    Ok(ManualRectifySource {
        filename: safe.to_string(),
        source,
    })
}

async fn persist_manual_rectified_crop(
    db: &sqlx::SqlitePool,
    snapshot_dir: &str,
    id: i64,
    bytes: &[u8],
    provenance: &ManualCropProvenance<'_>,
) -> Result<String, AppError> {
    let mut tx = db
        .begin()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let previous: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT plate_crop, plate_crop_original FROM plate_reads WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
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
        .execute(&mut *tx)
        .await;
    match update {
        Ok(result) if result.rows_affected() == 1 => {}
        other => {
            drop(tx);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(match other {
                Ok(_) => AppError::not_found("Data history tidak ditemukan"),
                Err(error) => AppError::internal(error.to_string()),
            });
        }
    }
    let insert = sqlx::query(
        "INSERT INTO plate_crop_edits
         (plate_read_id, source, source_filename, source_width, source_height, points_json, method)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(provenance.source)
    .bind(provenance.source_filename)
    .bind(provenance.source_width)
    .bind(provenance.source_height)
    .bind(provenance.points_json)
    .bind(provenance.method)
    .execute(&mut *tx)
    .await;
    if let Err(error) = insert {
        drop(tx);
        let _ = tokio::fs::remove_file(&path).await;
        return Err(AppError::internal(error.to_string()));
    }
    if let Err(error) = tx.commit().await {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(AppError::internal(error.to_string()));
    }

    if let Some(previous_crop) =
        previous_crop.filter(|previous| Some(previous.as_str()) != original_crop.as_deref())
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
    Ok(filename)
}

async fn build_crop_correction_zip(
    db: &sqlx::SqlitePool,
    snapshot_dir: &str,
) -> Result<Vec<u8>, AppError> {
    let rows: Vec<(
        i64,
        String,
        Option<String>,
        Option<bool>,
        String,
        String,
        Option<i64>,
        Option<i64>,
        String,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT e.plate_read_id, p.plate, p.corrected_plate, p.is_correct,
                e.source, e.source_filename, e.source_width, e.source_height,
                e.points_json, e.method, CAST(e.created_at AS TEXT)
         FROM plate_crop_edits e
         JOIN plate_reads p ON p.id = e.plate_read_id
         WHERE e.id = (
             SELECT MAX(e2.id) FROM plate_crop_edits e2
             WHERE e2.plate_read_id = e.plate_read_id
         )
         ORDER BY e.id DESC
         LIMIT 1000",
    )
    .fetch_all(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let mut zip = crate::zip_util::ZipStore::new();
    let mut csv = String::from(
        "plate_read_id,plate,label,source,source_filename,source_width,source_height,points_json,method,created_at\n",
    );
    let mut added = std::collections::HashSet::<String>::new();
    for (
        plate_read_id,
        plate,
        corrected_plate,
        is_correct,
        source,
        source_filename,
        source_width,
        source_height,
        points_json,
        method,
        created_at,
    ) in rows
    {
        let label = if is_correct == Some(true) {
            plate.clone()
        } else {
            corrected_plate.clone().unwrap_or_else(|| plate.clone())
        };
        let safe_name = crate::validation::validate_snapshot_filename(&source_filename).ok();
        if let Some(safe_name) = safe_name {
            let path = PathBuf::from(snapshot_dir).join(safe_name);
            if !added.contains(safe_name) {
                if let Ok(metadata) = tokio::fs::metadata(&path).await {
                    if metadata.is_file() && metadata.len() <= 8 * 1024 * 1024 {
                        if let Ok(bytes) = tokio::fs::read(&path).await {
                            let entry = format!("frames/{safe_name}");
                            zip.add(&entry, &bytes);
                            added.insert(safe_name.to_string());
                        }
                    }
                }
            }
        }
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            plate_read_id,
            csv_field(&plate),
            csv_field(&label),
            csv_field(&source),
            csv_field(&source_filename),
            source_width.map_or_else(String::new, |v| v.to_string()),
            source_height.map_or_else(String::new, |v| v.to_string()),
            csv_field(&points_json),
            csv_field(method.as_deref().unwrap_or("")),
            csv_field(&created_at),
        ));
    }
    zip.add("crop_corrections.csv", csv.as_bytes());
    Ok(zip.finish())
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
    let manual_source = if manual_rectify {
        Some(manual_rectify_source(&state.db, id, payload.source.as_deref()).await?)
    } else {
        None
    };
    let crop = if let Some(source) = &manual_source {
        source.filename.clone()
    } else {
        sqlx::query_scalar("SELECT plate_crop FROM plate_reads WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .flatten()
            .ok_or_else(|| AppError::not_found("Crop plat tidak ditemukan"))?
    };
    let safe =
        crate::validation::validate_snapshot_filename(&crop).map_err(AppError::bad_request)?;

    let mut rectify_metadata: Option<RectifyResult> = None;
    let filename = match mode.as_str() {
        "esrgan" => {
            crate::lpr::services::snapshot::upscale_crop_on_demand(Some(safe), &state.snapshot_dir)
                .await
                .ok_or_else(|| AppError::bad_request("Gagal membuat gambar ESRGAN"))?
        }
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
            let method = result.method.clone();
            let points_json = result
                .points
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|error| AppError::internal(error.to_string()))?
                .or_else(|| {
                    payload
                        .points
                        .as_ref()
                        .and_then(|points| serde_json::to_string(points).ok())
                })
                .unwrap_or_else(|| "[]".to_string());
            let filename = if let Some(manual_source) = manual_source.as_ref() {
                let provenance = ManualCropProvenance {
                    source: manual_source.source,
                    source_filename: &manual_source.filename,
                    source_width: result.source_width,
                    source_height: result.source_height,
                    points_json: &points_json,
                    method: method.as_deref(),
                };
                persist_manual_rectified_crop(
                    &state.db,
                    &state.snapshot_dir,
                    id,
                    &encoded,
                    &provenance,
                )
                .await?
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
                method,
                score: result.score,
                points: result.points,
            });
            filename
        }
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
            tokio::fs::write(
                PathBuf::from(&state.snapshot_dir).join(&filename),
                &*encoded,
            )
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
            filename
        }
        _ => {
            return Err(AppError::bad_request(
                "Mode harus gray, rectify, atau esrgan",
            ))
        }
    };

    Ok(Json(DerivedImageResponse {
        filename,
        method: rectify_metadata
            .as_ref()
            .and_then(|value| value.method.clone()),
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
    /// Batas confidence minimum (0..1 atau persen), inklusif.
    pub min_confidence: Option<f64>,
    /// Batas confidence maksimum (0..1 atau persen), inklusif.
    pub max_confidence: Option<f64>,
    /// Filter kategori ketidaksesuaian; nilai 0 berarti semua record bertanda.
    pub anomaly_category_id: Option<i64>,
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
    // Terima 0..1 atau persen (mis. 80 -> 0.8).
    let min_conf = params
        .min_confidence
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| if v > 1.0 { v / 100.0 } else { v })
        .map(|v| v.min(1.0));
    let max_conf = params
        .max_confidence
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| if v > 1.0 { v / 100.0 } else { v })
        .map(|v| v.min(1.0));
    let anomaly_only = if params.anomaly_category_id == Some(0) {
        1_i64
    } else {
        0_i64
    };
    let anomaly_category_id = params.anomaly_category_id.filter(|id| *id > 0);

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
          AND (?6 IS NULL OR confidence >= ?6)
          AND (?7 IS NULL OR confidence <= ?7)
          AND (?8 IS NULL OR EXISTS (
                SELECT 1 FROM plate_read_anomalies a
                WHERE a.plate_read_id = plate_reads.id AND a.category_id = ?8
          ))
          AND (?9 = 0 OR EXISTS (
                SELECT 1 FROM plate_read_anomalies a
                WHERE a.plate_read_id = plate_reads.id
          ))
        "#,
    )
    .bind(&search_pattern)
    .bind(params.camera_id)
    .bind(from)
    .bind(to)
    .bind(&status)
    .bind(min_conf)
    .bind(max_conf)
    .bind(anomaly_category_id)
    .bind(anomaly_only)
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
          AND (? IS NULL OR confidence >= ?)
          AND (? IS NULL OR confidence <= ?)
          AND (? IS NULL OR EXISTS (
                SELECT 1 FROM plate_read_anomalies a
                WHERE a.plate_read_id = plate_reads.id AND a.category_id = ?
          ))
          AND (? = 0 OR EXISTS (
                SELECT 1 FROM plate_read_anomalies a
                WHERE a.plate_read_id = plate_reads.id
          ))
        "#,
    );
    reads_query
        .push(" ORDER BY ")
        .push(order_by)
        .push(" LIMIT ? OFFSET ?");
    let mut reads = reads_query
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
        .bind(min_conf)
        .bind(min_conf)
        .bind(max_conf)
        .bind(max_conf)
        .bind(anomaly_category_id)
        .bind(anomaly_category_id)
        .bind(anomaly_only)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await
        .map_err(|e| AppError::internal(format!("Failed to load history: {e}")))?;
    crate::handlers::history_anomalies::attach_anomaly_categories(&state.db, &mut reads).await?;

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
    pub crop: Option<String>,
    pub corrected_plate: Option<String>,
    pub verification_status: Option<String>,
    pub is_correct: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SimilarGroupItem {
    pub id: i64,
    pub plate: String,
    pub confidence: f64,
    pub camera_id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub crop: String,
    pub verification_status: Option<String>,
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
    let from = params
        .from
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let to = params
        .to
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let status = params
        .status
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| {
            matches!(
                value.as_str(),
                "unverified" | "verified" | "corrected" | "uncertain" | "unverifiable"
            )
        });
    let max_confidence = params
        .max_confidence
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| if value > 1.0 { value / 100.0 } else { value })
        .map(|value| value.min(1.0));

    let rows = sqlx::query_as::<_, (i64, String, f64, Option<i64>, DateTime<Utc>, Option<String>, Option<String>, Option<String>)>(
        r#"SELECT id, plate, confidence, camera_id, timestamp, plate_crop_original, plate_crop, verification_status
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
    for (id, plate, confidence, camera_id, timestamp, original, rectified, verification_status) in
        rows
    {
        let Some(crop) = original.or(rectified) else {
            continue;
        };
        let Ok(name) = crate::validation::validate_snapshot_filename(&crop) else {
            continue;
        };
        let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await else {
            continue;
        };
        let Ok(image) = image::load_from_memory(&bytes) else {
            continue;
        };
        hashed.push((id, similarity::hash_image(&image)));
        metadata.insert(
            id,
            SimilarGroupItem {
                id,
                plate,
                confidence,
                camera_id,
                timestamp,
                crop,
                verification_status,
            },
        );
    }

    let groups = similarity::group_by_similarity(&hashed)
        .into_iter()
        .filter(|items| items.len() > 1)
        .map(|ids| SimilarHistoryGroup {
            items: ids
                .into_iter()
                .filter_map(|id| metadata.remove(&id))
                .collect(),
        })
        .collect();

    Ok(Json(groups))
}

fn history_reference_match(visual_distance: u32, ocr_distance: usize, trusted: bool) -> bool {
    visual_distance <= 24 || (trusted && ocr_distance <= 2)
}

fn history_reference_bounds(source: DateTime<Utc>, minutes: u64) -> (DateTime<Utc>, DateTime<Utc>) {
    let safe_minutes = minutes.min(i64::MAX as u64) as i64;
    (
        source - Duration::minutes(safe_minutes),
        source + Duration::minutes(safe_minutes),
    )
}

fn history_candidate_pattern(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '?')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn history_candidate_pattern_matches(pattern: &str, candidate: &str) -> bool {
    pattern.len() == candidate.len()
        && pattern
            .chars()
            .zip(candidate.chars())
            .all(|(left, right)| left == '?' || left == right)
}

fn history_wildcard_contains(pattern: &str, candidate: &str) -> bool {
    let pattern = pattern.chars().collect::<Vec<_>>();
    let candidate = candidate.chars().collect::<Vec<_>>();
    if pattern.is_empty() || candidate.len() < pattern.len() {
        return false;
    }
    candidate.windows(pattern.len()).any(|window| {
        window
            .iter()
            .zip(pattern.iter())
            .all(|(left, right)| *right == '?' || left == right)
    })
}

fn history_search_match_score(query: &str, candidate: &str) -> Option<f32> {
    if query.is_empty() {
        return None;
    }
    if query.contains('?') {
        if history_candidate_pattern_matches(query, candidate) {
            return Some(1.0);
        }
        return history_wildcard_contains(query, candidate).then_some(0.75);
    }
    if candidate == query {
        return Some(1.0);
    }
    if candidate.starts_with(query) {
        return Some(0.9);
    }
    if let Some(position) = candidate.find(query) {
        return Some((0.8 - position as f32 * 0.01).max(0.55));
    }
    if query.len() >= 5 {
        let distance = plate_distance(query, candidate);
        if distance <= 2 {
            return Some(0.65 - distance as f32 * 0.05);
        }
    }
    None
}

fn history_candidate_is_doubtful(
    plate: &str,
    detection_status: Option<&str>,
    confidence: f64,
    min_confidence: f64,
    verification_status: Option<&str>,
    is_correct: Option<bool>,
) -> bool {
    let decided = is_correct.is_some()
        || matches!(verification_status, Some("VERIFIED" | "CORRECTED"));
    !decided
        && (plate.contains('?')
            || detection_status == Some("UNCERTAIN")
            || confidence < min_confidence)
}

#[derive(Debug, Clone)]
struct HistoryFleetAccumulator {
    plate: String,
    count: usize,
    verified_count: usize,
    corrected_count: usize,
    last_seen: DateTime<Utc>,
    camera_ids: BTreeSet<i64>,
    crop: Option<String>,
    sample_id: i64,
    camera_id: Option<i64>,
    timestamp: DateTime<Utc>,
    confidence: f64,
    verification_status: Option<String>,
    is_correct: Option<bool>,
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

    let source_path = source
        .1
        .or(source.2)
        .ok_or_else(|| AppError::bad_request("Crop plat tidak tersedia untuk mencari kemiripan"))?;
    let source_name = crate::validation::validate_snapshot_filename(&source_path)
        .map_err(AppError::bad_request)?;
    let source_bytes = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(source_name))
        .await
        .map_err(|e| AppError::internal(format!("Gagal membaca crop sumber: {e}")))?;
    let source_image = image::load_from_memory(&source_bytes)
        .map_err(|e| AppError::internal(format!("Crop sumber tidak valid: {e}")))?;
    let source_hash = similarity::hash_image(&source_image);
    let window_minutes = config::u64_var("HISTORY_REFERENCE_WINDOW_MINUTES", 30).clamp(1, 120);
    let max_candidates = config::usize_var("HISTORY_REFERENCE_MAX_CANDIDATES", 3).clamp(1, 10);
    let (window_start, window_end) = history_reference_bounds(source.3, window_minutes);

    let candidates = sqlx::query_as::<
        _,
        (
            i64,
            String,
            f64,
            Option<i64>,
            DateTime<Utc>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<bool>,
        ),
    >(
        "SELECT id, plate, confidence, camera_id, timestamp, plate_crop_original, plate_crop,
                corrected_plate, verification_status, is_correct
         FROM plate_reads
         WHERE id <> ? AND datetime(timestamp) >= datetime(?) AND datetime(timestamp) <= datetime(?)
         ORDER BY timestamp DESC, id DESC
         LIMIT 1000",
    )
    .bind(id)
    .bind(window_start)
    .bind(window_end)
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    let window_seconds = window_minutes.saturating_mul(60).max(1) as f32;
    let mut matches = Vec::new();
    for (
        candidate_id,
        plate,
        confidence,
        camera_id,
        timestamp,
        original,
        rectified,
        corrected_plate,
        verification_status,
        is_correct,
    ) in candidates {
        let crop = original.or(rectified);
        let Some(path) = crop.clone() else {
            continue;
        };
        let Ok(name) = crate::validation::validate_snapshot_filename(&path) else {
            continue;
        };
        let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await else {
            continue;
        };
        let Ok(image) = image::load_from_memory(&bytes) else {
            continue;
        };
        let candidate_hash = similarity::hash_image(&image);
        let visual_distance = similarity::distance(&source_hash, &candidate_hash);
        let comparison_plate = corrected_plate.as_deref().unwrap_or(&plate);
        let ocr_distance = plate_distance(&source.0, comparison_plate);
        let trusted = matches!(verification_status.as_deref(), Some("VERIFIED" | "CORRECTED"))
            || is_correct.is_some();
        if !history_reference_match(visual_distance, ocr_distance, trusted) {
            continue;
        }

        let seconds = (source.3 - timestamp).num_seconds().unsigned_abs();
        let visual = 1.0 - visual_distance as f32 / 256.0;
        let temporal = 1.0 - seconds as f32 / window_seconds;
        let ocr = 1.0 - (ocr_distance.min(4) as f32 / 4.0);
        let score = 0.60 * visual + 0.25 * temporal + 0.15 * ocr;
        if score >= 0.55 {
            matches.push(SimilarHistoryItem {
                id: candidate_id,
                plate,
                confidence,
                camera_id,
                timestamp,
                visual_distance,
                score,
                crop,
                corrected_plate,
                verification_status,
                is_correct,
            });
        }
    }
    matches.sort_by(|a, b| b.score.total_cmp(&a.score));
    matches.truncate(max_candidates);
    Ok(Json(matches))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HistoryFleetCandidate {
    pub sample_id: i64,
    pub plate: String,
    pub count: usize,
    pub verified_count: usize,
    pub corrected_count: usize,
    pub last_seen: DateTime<Utc>,
    pub timestamp: DateTime<Utc>,
    pub camera_id: Option<i64>,
    pub camera_ids: Vec<i64>,
    pub crop: Option<String>,
    pub confidence: f64,
    pub verification_status: Option<String>,
    pub is_correct: Option<bool>,
    pub visual_distance: Option<u32>,
    pub ocr_distance: usize,
    pub score: f32,
}

#[derive(Debug, Deserialize, IntoParams, Default)]
pub struct HistoryCandidatesParams {
    /// Paksa pencarian walau record sumber tidak dianggap ragu (untuk “Cari mirip”).
    pub force: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HistoryFleetResponse {
    pub doubtful: bool,
    pub min_confidence: f64,
    pub suggested: Option<String>,
    pub candidates: Vec<HistoryFleetCandidate>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HistoryFleetSearchResponse {
    pub query: String,
    pub candidates: Vec<HistoryFleetCandidate>,
}

#[derive(Debug, Deserialize, IntoParams, Default)]
#[into_params(parameter_in = Query)]
pub struct HistoryFleetSearchParams {
    pub q: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/history/{id}/history-candidates",
    params(("id" = i64, Path, description = "Id pembacaan plat")),
    responses((status = 200, description = "Kandidat armada dari seluruh history", body = HistoryFleetResponse)),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn history_candidates(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
    Query(params): Query<HistoryCandidatesParams>,
) -> Result<Json<HistoryFleetResponse>, AppError> {
    let source = sqlx::query_as::<
        _,
        (
            String,
            Option<String>,
            f64,
            Option<String>,
            Option<bool>,
            Option<String>,
            Option<String>,
            Option<String>,
            DateTime<Utc>,
        ),
    >(
        "SELECT plate, plate_raw, confidence, verification_status, is_correct, detection_status,
                plate_crop_original, plate_crop, timestamp
         FROM plate_reads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(|| AppError::not_found("Data tidak ditemukan"))?;

    let min_confidence =
        config::f32_var("HISTORY_REFERENCE_MIN_CONFIDENCE", 0.95).clamp(0.5, 1.0) as f64;
    let doubtful = history_candidate_is_doubtful(
        &source.0,
        source.5.as_deref(),
        source.2,
        min_confidence,
        source.3.as_deref(),
        source.4,
    );
    let forced = params.force.unwrap_or(false);
    if !doubtful && !forced {
        return Ok(Json(HistoryFleetResponse {
            doubtful: false,
            min_confidence,
            suggested: None,
            candidates: Vec::new(),
        }));
    }

    let source_plate = history_candidate_pattern(&source.0);
    let source_raw = history_candidate_pattern(source.1.as_deref().unwrap_or(""));
    let mut source_hash = None;
    if let Some(path) = source.6.as_deref().or(source.7.as_deref()) {
        if let Ok(name) = crate::validation::validate_snapshot_filename(path) {
            if let Ok(bytes) = tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await {
                if let Ok(image) = image::load_from_memory(&bytes) {
                    source_hash = Some(similarity::hash_image(&image));
                }
            }
        }
    }

    let rows = sqlx::query_as::<
        _,
        (
            i64,
            String,
            Option<String>,
            Option<String>,
            Option<bool>,
            DateTime<Utc>,
            Option<i64>,
            Option<String>,
            Option<String>,
            f64,
        ),
    >(
        "SELECT id, plate, corrected_plate, verification_status, is_correct, timestamp, camera_id,
                plate_crop_original, plate_crop, confidence
         FROM plate_reads
         WHERE id <> ? AND verification_status IN ('VERIFIED', 'CORRECTED')
         ORDER BY timestamp DESC, id DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    let mut groups: HashMap<String, HistoryFleetAccumulator> = HashMap::new();
    for (row_id, plate, corrected, status, is_correct, timestamp, camera_id, original, rectified, confidence) in rows {
        let status = status.unwrap_or_default();
        let label = if status == "CORRECTED" {
            corrected.unwrap_or_default()
        } else {
            plate
        };
        let Some(label) = crate::lpr::plate::normalize_plate(&label) else {
            continue;
        };
        let crop = original.or(rectified);
        let entry = groups
            .entry(label.clone())
            .or_insert_with(|| HistoryFleetAccumulator {
                plate: label.clone(),
                count: 0,
                verified_count: 0,
                corrected_count: 0,
                last_seen: timestamp,
                camera_ids: BTreeSet::new(),
                crop: None,
                sample_id: row_id,
                camera_id,
                timestamp,
                confidence,
                verification_status: Some(status.clone()),
                is_correct,
            });
        entry.count += 1;
        if status == "CORRECTED" {
            entry.corrected_count += 1;
        } else {
            entry.verified_count += 1;
        }
        if entry.crop.is_none() {
            entry.crop = crop;
        }
        if let Some(camera_id) = camera_id {
            entry.camera_ids.insert(camera_id);
        }
    }

    let mut shortlisted: Vec<(bool, usize, HistoryFleetAccumulator)> = groups
        .into_values()
        .filter_map(|group| {
            let pattern_match = history_candidate_pattern_matches(&source_plate, &group.plate);
            let ocr_distance = [
                (!source_plate.is_empty())
                    .then(|| plate_distance(&source_plate, &group.plate))
                    .unwrap_or(usize::MAX),
                (!source_raw.is_empty())
                    .then(|| plate_distance(&source_raw, &group.plate))
                    .unwrap_or(usize::MAX),
            ]
            .into_iter()
            .min()
            .unwrap_or(usize::MAX);
            (pattern_match || ocr_distance <= 3)
                .then_some((pattern_match, ocr_distance, group))
        })
        .collect();
    shortlisted.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.cmp(&b.1))
            .then(b.2.count.cmp(&a.2.count))
            .then(b.2.last_seen.cmp(&a.2.last_seen))
            .then(a.2.plate.cmp(&b.2.plate))
    });
    shortlisted.truncate(64);

    let mut candidates = Vec::new();
    for (pattern_match, ocr_distance, group) in shortlisted {
        let visual_distance = match (&source_hash, group.crop.as_deref()) {
            (Some(source_hash), Some(path)) => {
                if let Ok(name) = crate::validation::validate_snapshot_filename(path) {
                    if let Ok(bytes) =
                        tokio::fs::read(PathBuf::from(&state.snapshot_dir).join(name)).await
                    {
                        image::load_from_memory(&bytes).ok().map(|image| {
                            similarity::distance(source_hash, &similarity::hash_image(&image))
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if !pattern_match && ocr_distance > 2 && visual_distance.is_none_or(|distance| distance > 24) {
            continue;
        }
        let visual_score = visual_distance
            .filter(|distance| *distance <= 24)
            .map(|distance| 1.0 - distance as f32 / 24.0)
            .unwrap_or(0.0);
        let ocr_score = 1.0 - (ocr_distance.min(8) as f32 / 8.0);
        let count_score = ((group.count as f32 + 1.0).ln() / 6.0).clamp(0.0, 1.0);
        let score = (0.45 * visual_score
            + 0.25 * ocr_score
            + 0.15 * count_score
            + if pattern_match { 0.15 } else { 0.0 })
            .clamp(0.0, 1.0);
        candidates.push(HistoryFleetCandidate {
            sample_id: group.sample_id,
            plate: group.plate,
            count: group.count,
            verified_count: group.verified_count,
            corrected_count: group.corrected_count,
            last_seen: group.last_seen,
            timestamp: group.timestamp,
            camera_id: group.camera_id,
            camera_ids: group.camera_ids.into_iter().collect(),
            crop: group.crop,
            confidence: group.confidence,
            verification_status: group.verification_status,
            is_correct: group.is_correct,
            visual_distance,
            ocr_distance,
            score,
        });
    }
    candidates.sort_by(|a, b| {
        let pattern_a = history_candidate_pattern_matches(&source_plate, &a.plate);
        let pattern_b = history_candidate_pattern_matches(&source_plate, &b.plate);
        pattern_b
            .cmp(&pattern_a)
            .then(a.ocr_distance.cmp(&b.ocr_distance))
            .then(
                a.visual_distance
                    .filter(|distance| *distance <= 24)
                    .unwrap_or(u32::MAX)
                    .cmp(
                        &b.visual_distance
                            .filter(|distance| *distance <= 24)
                            .unwrap_or(u32::MAX),
                    ),
            )
            .then(b.count.cmp(&a.count))
            .then(b.last_seen.cmp(&a.last_seen))
            .then(a.plate.cmp(&b.plate))
    });
    let max_candidates =
        config::usize_var("HISTORY_REFERENCE_MAX_CANDIDATES", 3).clamp(1, 10);
    candidates.truncate(max_candidates);
    let suggested = candidates.first().map(|candidate| candidate.plate.clone());
    Ok(Json(HistoryFleetResponse {
        doubtful,
        min_confidence,
        suggested,
        candidates,
    }))
}

#[utoipa::path(
    get,
    path = "/api/history/fleet-search",
    params(HistoryFleetSearchParams),
    responses((status = 200, description = "Kandidat plat dari seluruh history", body = HistoryFleetSearchResponse)),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn history_fleet_search(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<HistoryFleetSearchParams>,
) -> Result<Json<HistoryFleetSearchResponse>, AppError> {
    let query = history_candidate_pattern(params.q.as_deref().unwrap_or(""));
    if query.chars().filter(|character| *character != '?').count() < 2 || query.len() < 3 {
        return Ok(Json(HistoryFleetSearchResponse {
            query,
            candidates: Vec::new(),
        }));
    }

    let rows = sqlx::query_as::<
        _,
        (
            i64,
            String,
            Option<String>,
            Option<String>,
            Option<bool>,
            DateTime<Utc>,
            Option<i64>,
            Option<String>,
            Option<String>,
            f64,
        ),
    >(
        "SELECT id, plate, corrected_plate, verification_status, is_correct, timestamp, camera_id,
                plate_crop_original, plate_crop, confidence
         FROM plate_reads
         ORDER BY timestamp DESC, id DESC",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    let mut groups: HashMap<String, HistoryFleetAccumulator> = HashMap::new();
    for (row_id, plate, corrected, status, is_correct, timestamp, camera_id, original, rectified, confidence) in rows {
        let status_value = status.clone().unwrap_or_default();
        let label = if status_value == "CORRECTED" {
            corrected.unwrap_or_default()
        } else {
            plate
        };
        let clean = history_candidate_pattern(&label);
        if clean.contains('?') {
            continue;
        }
        let Some(label) = crate::lpr::plate::normalize_plate(&clean) else {
            continue;
        };
        let crop = original.or(rectified);
        let entry = groups
            .entry(label.clone())
            .or_insert_with(|| HistoryFleetAccumulator {
                plate: label.clone(),
                count: 0,
                verified_count: 0,
                corrected_count: 0,
                last_seen: timestamp,
                camera_ids: BTreeSet::new(),
                crop: None,
                sample_id: row_id,
                camera_id,
                timestamp,
                confidence,
                verification_status: status.clone(),
                is_correct,
            });
        entry.count += 1;
        if status_value == "VERIFIED" {
            entry.verified_count += 1;
        } else if status_value == "CORRECTED" {
            entry.corrected_count += 1;
        }
        if entry.crop.is_none() {
            entry.crop = crop;
        }
        if let Some(camera_id) = camera_id {
            entry.camera_ids.insert(camera_id);
        }
    }

    let mut candidates = groups
        .into_values()
        .filter_map(|group| {
            let match_score = history_search_match_score(&query, &group.plate)?;
            Some((match_score, group))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then((b.1.verified_count + b.1.corrected_count).cmp(&(a.1.verified_count + a.1.corrected_count)))
            .then(b.1.count.cmp(&a.1.count))
            .then(b.1.last_seen.cmp(&a.1.last_seen))
            .then(a.1.plate.cmp(&b.1.plate))
    });
    candidates.truncate(20);
    let candidates = candidates
        .into_iter()
        .map(|(score, group)| HistoryFleetCandidate {
            sample_id: group.sample_id,
            plate: group.plate,
            count: group.count,
            verified_count: group.verified_count,
            corrected_count: group.corrected_count,
            last_seen: group.last_seen,
            timestamp: group.timestamp,
            camera_id: group.camera_id,
            camera_ids: group.camera_ids.into_iter().collect(),
            crop: group.crop,
            confidence: group.confidence,
            verification_status: group.verification_status,
            is_correct: group.is_correct,
            visual_distance: None,
            ocr_distance: 0,
            score,
        })
        .collect();
    Ok(Json(HistoryFleetSearchResponse { query, candidates }))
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
    let crop: Option<String> =
        sqlx::query_scalar("SELECT plate_crop FROM plate_reads WHERE id = ?")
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

    let url = std::env::var("FASTALPR_URL").unwrap_or_else(|_| "http://alpr-ocr:8000".to_string());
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
        // A correction equal to the stored OCR plate is not a correction: mark
        // it verified so accuracy statistics are not inflated with CORRECTED.
        let unchanged = match (&corrected, payload.correct) {
            (Some(value), false) if !value.contains('?') => {
                let current: Option<String> =
                    sqlx::query_scalar("SELECT plate FROM plate_reads WHERE id = ?")
                        .bind(id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| AppError::internal(e.to_string()))?;
                current.as_deref() == Some(value.as_str())
            }
            _ => false,
        };
        let correct = payload.correct || unchanged;
        let corrected = if unchanged { None } else { corrected };

        let status = if correct {
            VerificationStatus::Verified
        } else {
            VerificationStatus::Corrected
        };

        // Store one current evidence row per read. A repeated correction of the
        // same read updates this row and cannot create another confirmation.
        if let Some(corrected_plate) = if correct { None } else { corrected.as_ref() } {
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
        .bind(correct)
        .bind(&corrected)
        .bind(status.as_db_value())
        .bind(status.as_db_value())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    }

    if let Some(category_ids) = payload.anomaly_category_ids.as_deref() {
        crate::handlers::history_anomalies::replace_anomaly_marks_in_transaction(
            &mut tx,
            id,
            category_ids,
        )
        .await?;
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
        let Some(label) = dataset_label(&label) else {
            continue;
        };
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
        let Some(label) = dataset_label(&label) else {
            continue;
        };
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

#[utoipa::path(
    get,
    path = "/api/history/crop-corrections/export",
    responses(
        (status = 200, description = "ZIP provenance koreksi crop (CSV + full frame)", content_type = "application/zip"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn export_crop_corrections(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Response, AppError> {
    let bytes = build_crop_correction_zip(&state.db, &state.snapshot_dir).await?;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        "application/zip".parse().unwrap(),
    );
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        "attachment; filename=\"crop-corrections.zip\""
            .parse()
            .unwrap(),
    );
    Ok((headers, bytes).into_response())
}

#[cfg(test)]
mod history_reference_tests {
    use super::{
        history_candidate_is_doubtful, history_candidate_pattern_matches, history_reference_bounds,
        history_reference_match,
    };
    use chrono::{Duration, TimeZone, Utc};

    #[test]
    fn searches_the_configured_period_around_the_current_read() {
        let source = Utc.with_ymd_and_hms(2026, 12, 25, 10, 0, 0).unwrap();
        assert_eq!(
            history_reference_bounds(source, 30),
            (
                source - Duration::minutes(30),
                source + Duration::minutes(30),
            ),
        );
    }

    #[test]
    fn trusted_fuzzy_plate_can_match_when_crop_alignment_differs() {
        assert!(history_reference_match(125, 2, true));
        assert!(!history_reference_match(125, 2, false));
        assert!(!history_reference_match(25, 3, true));
    }

    #[test]
    fn wildcard_pattern_matches_complete_fleet_plates() {
        assert!(history_candidate_pattern_matches("W811?UK", "W8114UK"));
        assert!(!history_candidate_pattern_matches("W811?UK", "W8114UB"));
        assert!(!history_candidate_pattern_matches("W811?UK", "W8114UKK"));
    }

    #[test]
    fn fleet_search_matches_partial_wildcard_and_fuzzy_queries() {
        assert_eq!(super::history_search_match_score("W811?UK", "W8114UK"), Some(1.0));
        assert!(super::history_search_match_score("L84?2", "L8442UUC").is_some());
        assert!(super::history_search_match_score("W811", "W8114UK").is_some());
        assert!(super::history_search_match_score("W8113UK", "W8114UK").is_some());
        assert_eq!(super::history_search_match_score("ZZZZZ", "W8114UK"), None);
    }

    #[test]
    fn history_prefill_only_for_undecided_doubtful_reads() {
        assert!(history_candidate_is_doubtful(
            "W811?UK",
            Some("CONFIRMED"),
            0.99,
            0.95,
            None,
            None
        ));
        assert!(history_candidate_is_doubtful(
            "W8114UK",
            Some("UNCERTAIN"),
            0.99,
            0.95,
            None,
            None
        ));
        assert!(history_candidate_is_doubtful(
            "W8114UK",
            Some("CONFIRMED"),
            0.94,
            0.95,
            None,
            None
        ));
        assert!(!history_candidate_is_doubtful(
            "W8114UK",
            Some("CONFIRMED"),
            0.99,
            0.95,
            None,
            None
        ));
        assert!(!history_candidate_is_doubtful(
            "W811?UK",
            Some("CONFIRMED"),
            0.80,
            0.95,
            Some("VERIFIED"),
            Some(true)
        ));
        assert!(!history_candidate_is_doubtful(
            "W8114UK",
            Some("CONFIRMED"),
            0.80,
            0.95,
            Some("CORRECTED"),
            Some(false)
        ));
    }
}

#[cfg(test)]
mod manual_rectify_tests {
    use super::{
        build_crop_correction_zip, manual_rectify_source, persist_manual_rectified_crop,
        ManualCropProvenance,
    };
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
                plate TEXT,
                corrected_plate TEXT,
                is_correct BOOLEAN,
                plate_crop TEXT,
                plate_crop_original TEXT,
                plate_crop_enhanced TEXT,
                snapshot_image TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE plate_crop_edits (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                plate_read_id INTEGER NOT NULL,
                source TEXT NOT NULL,
                source_filename TEXT NOT NULL,
                source_width INTEGER,
                source_height INTEGER,
                points_json TEXT NOT NULL,
                method TEXT,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn provenance<'a>(source_filename: &'a str, points_json: &'a str) -> ManualCropProvenance<'a> {
        ManualCropProvenance {
            source: if source_filename == "frame.webp" {
                "full_frame"
            } else {
                "original"
            },
            source_filename,
            source_width: Some(1920),
            source_height: Some(1080),
            points_json,
            method: Some("manual"),
        }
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
            manual_rectify_source(&pool, 1, None)
                .await
                .unwrap()
                .filename,
            "original.webp"
        );
        assert_eq!(
            manual_rectify_source(&pool, 2, None)
                .await
                .unwrap()
                .filename,
            "frame-legacy.webp"
        );

        let first_filename = persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"first-rectified",
            &provenance("original.webp", "[[1,2],[3,4],[5,6],[7,8]]"),
        )
        .await
        .unwrap();
        let filename = persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"rectified-image",
            &provenance("original.webp", "[[9,10],[11,12],[13,14],[15,16]]"),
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
        let edits: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT source, source_filename, points_json FROM plate_crop_edits
             WHERE plate_read_id = 1 ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[1].0, "original");
        assert_eq!(edits[1].1, "original.webp");
        assert_eq!(edits[1].2, "[[9,10],[11,12],[13,14],[15,16]]");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn manual_rectify_can_source_full_frame_for_cut_off_original_crops() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        sqlx::query(
            "INSERT INTO plate_reads (id, plate, plate_crop, plate_crop_original, snapshot_image)
             VALUES (1, 'B1234XYZ', 'automatic.webp', 'original.webp', 'frame.webp'),
                    (2, 'B5678ABC', 'automatic2.webp', 'original2.webp', NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        std::fs::write(dir.join("frame.webp"), b"full-frame").unwrap();

        let source = manual_rectify_source(&pool, 1, Some("full_frame"))
            .await
            .unwrap();
        assert_eq!(source.source, "full_frame");
        assert_eq!(source.filename, "frame.webp");
        assert!(manual_rectify_source(&pool, 2, Some("full_frame"))
            .await
            .is_err());

        let filename = persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"repaired-from-frame",
            &ManualCropProvenance {
                source: "full_frame",
                source_filename: "frame.webp",
                source_width: Some(1920),
                source_height: Some(1080),
                points_json: "[[100,100],[300,100],[300,200],[100,200]]",
                method: Some("manual"),
            },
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
        let (source, source_filename, width, height, points): (
            String,
            String,
            Option<i64>,
            Option<i64>,
            String,
        ) = sqlx::query_as(
            "SELECT source, source_filename, source_width, source_height, points_json
             FROM plate_crop_edits WHERE plate_read_id = 1 ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(source, "full_frame");
        assert_eq!(source_filename, "frame.webp");
        assert_eq!(width, Some(1920));
        assert_eq!(height, Some(1080));
        assert_eq!(points, "[[100,100],[300,100],[300,200],[100,200]]");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn crop_correction_export_contains_latest_edits_and_full_frame_images() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        sqlx::query(
            "INSERT INTO plate_reads
             (id, plate, corrected_plate, is_correct, plate_crop, plate_crop_original, snapshot_image)
             VALUES (1, 'B123?XYZ', 'B1234XYZ', 0, 'preferred.webp', 'original.webp', 'frame.webp')",
        )
        .execute(&pool)
        .await
        .unwrap();
        std::fs::write(dir.join("frame.webp"), b"frame-bytes").unwrap();
        persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"first",
            &ManualCropProvenance {
                source: "full_frame",
                source_filename: "frame.webp",
                source_width: Some(1920),
                source_height: Some(1080),
                points_json: "[[1,2],[3,4],[5,6],[7,8]]",
                method: Some("manual"),
            },
        )
        .await
        .unwrap();
        persist_manual_rectified_crop(
            &pool,
            dir.to_str().unwrap(),
            1,
            b"second",
            &ManualCropProvenance {
                source: "full_frame",
                source_filename: "frame.webp",
                source_width: Some(1920),
                source_height: Some(1080),
                points_json: "[[10,20],[30,40],[50,60],[70,80]]",
                method: Some("manual"),
            },
        )
        .await
        .unwrap();

        let zip = build_crop_correction_zip(&pool, dir.to_str().unwrap())
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&zip);
        assert!(text.contains("crop_corrections.csv"));
        assert!(text.contains("frames/frame.webp"));
        assert!(text.contains("B1234XYZ"));
        assert!(text.contains("[[10,20],[30,40],[50,60],[70,80]]"));
        assert!(text.contains("frame-bytes"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
