use std::path::Path;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderValue},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqlitePool};

use crate::{
    character_annotations::{
        canonical_crop, equal_width_proposal, normalize_complete_label, sha256_hex, validate_boxes,
        AnnotationVersion, CharacterBox,
    },
    auth::UserRole,
    error::AppError,
    lpr::services::snapshot::{rectify_crop_bytes_on_demand, RectifyFailure},
    models::User,
    state::AppState,
    validation::validate_snapshot_filename,
    zip_util::ZipStore,
};

#[derive(Debug, Deserialize)]
pub struct CharacterAnnotationQueueParams {
    pub status: Option<String>,
    pub camera_id: Option<i64>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct CharacterAnnotationQueueItem {
    pub plate_read_id: i64,
    pub label: String,
    pub image_variant: String,
    pub source_filename: String,
    pub status: Option<String>,
    pub version: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct CharacterAnnotationQueueResponse {
    pub items: Vec<CharacterAnnotationQueueItem>,
    pub page: u64,
    pub per_page: u64,
    pub total: i64,
    pub total_pages: u64,
}

#[derive(Debug, Serialize)]
pub struct CharacterAnnotationDetail {
    pub plate_read_id: i64,
    pub label: String,
    pub image_variant: String,
    pub source_filename: String,
    pub native_source_filename: Option<String>,
    pub source_sha256: String,
    pub version: i64,
    pub status: Option<String>,
    pub boxes: Vec<CharacterBox>,
    pub proposal_boxes: Vec<CharacterBox>,
}

#[derive(Debug, Deserialize)]
pub struct SaveCharacterAnnotationPayload {
    pub expected_version: i64,
    pub boxes: Vec<CharacterBox>,
}

#[derive(Debug, Deserialize)]
pub struct RectifyCharacterAnnotationPayload {
    pub points: Option<[[f32; 2]; 4]>,
}

#[derive(Debug, Deserialize)]
pub struct VersionPayload {
    pub expected_version: i64,
}

#[derive(Debug, Deserialize)]
pub struct RejectCharacterAnnotationPayload {
    pub expected_version: i64,
    pub reason: String,
}

#[derive(Debug, FromRow)]
struct PlateAnnotationCandidate {
    id: i64,
    plate: String,
    corrected_plate: Option<String>,
    is_correct: Option<bool>,
    verification_status: Option<String>,
    camera_id: Option<i64>,
    timestamp: String,
    plate_crop: Option<String>,
    plate_crop_original: Option<String>,
}

#[derive(Debug, FromRow)]
struct StoredAnnotation {
    id: i64,
    plate_read_id: i64,
    image_variant: String,
    source_filename: String,
    source_sha256: String,
    version: i64,
    status: String,
    rejection_reason: Option<String>,
    boxes_json: String,
    reviewer_id: Option<i64>,
}

#[derive(Debug)]
struct CanonicalSource {
    label: String,
    image_variant: String,
    source_filename: String,
    source_sha256: String,
}

fn require_operator(user: &User) -> Result<(), AppError> {
    if matches!(user.role_enum(), UserRole::Admin | UserRole::Operator) {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "Character annotation membutuhkan operator",
        ))
    }
}

async fn candidate(
    pool: &SqlitePool,
    plate_read_id: i64,
) -> Result<PlateAnnotationCandidate, AppError> {
    sqlx::query_as::<_, PlateAnnotationCandidate>(
        "SELECT id, plate, corrected_plate, is_correct, verification_status, camera_id, CAST(timestamp AS TEXT) AS timestamp, plate_crop, plate_crop_original FROM plate_reads WHERE id = ?",
    )
    .bind(plate_read_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("History tidak ditemukan"))
}

async fn canonical_source(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
) -> Result<CanonicalSource, AppError> {
    let candidate = candidate(pool, plate_read_id).await?;
    let verified = candidate
        .verification_status
        .as_deref()
        .map(str::to_ascii_uppercase)
        .is_some_and(|status| matches!(status.as_str(), "VERIFIED" | "CORRECTED"));
    if candidate.is_correct.is_none() || !verified {
        return Err(AppError::unprocessable(
            "History belum diverifikasi sebagai label dataset",
        ));
    }
    let raw_label = if candidate.is_correct == Some(false) {
        candidate.corrected_plate.as_deref().unwrap_or("")
    } else {
        &candidate.plate
    };
    let label = normalize_complete_label(raw_label)
        .ok_or_else(|| AppError::unprocessable("Label History belum lengkap atau tidak valid"))?;
    let (source_filename, image_variant) = canonical_crop(
        candidate.plate_crop.as_deref(),
        candidate.plate_crop_original.as_deref(),
    )
    .ok_or_else(|| AppError::not_found("Crop canonical tidak tersedia"))?;
    let safe_filename = validate_snapshot_filename(source_filename)
        .map_err(AppError::bad_request)?
        .to_string();
    let image_variant = image_variant.to_string();
    let path = snapshot_dir.join(&safe_filename);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| AppError::not_found("File crop canonical tidak ditemukan"))?;
    image::load_from_memory(&bytes)
        .map_err(|_| AppError::unprocessable("File crop canonical bukan gambar valid"))?;
    Ok(CanonicalSource {
        label,
        image_variant,
        source_filename: safe_filename,
        source_sha256: sha256_hex(&bytes),
    })
}

async fn native_source_filename(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
) -> Result<Option<String>, AppError> {
    let candidate = candidate(pool, plate_read_id).await?;
    let Some(filename) = candidate
        .plate_crop_original
        .as_deref()
        .or(candidate.plate_crop.as_deref())
    else {
        return Ok(None);
    };
    let safe_filename = validate_snapshot_filename(filename)
        .map_err(AppError::bad_request)?
        .to_string();
    let bytes = tokio::fs::read(snapshot_dir.join(&safe_filename))
        .await
        .map_err(|_| AppError::not_found("Crop native tidak ditemukan"))?;
    image::load_from_memory(&bytes)
        .map_err(|_| AppError::unprocessable("Crop native bukan gambar valid"))?;
    Ok(Some(safe_filename))
}

async fn latest_annotation(
    pool: &SqlitePool,
    plate_read_id: i64,
    image_variant: &str,
) -> Result<Option<StoredAnnotation>, AppError> {
    sqlx::query_as::<_, StoredAnnotation>(
        "SELECT id, plate_read_id, image_variant, source_filename, source_sha256, version, status, rejection_reason, boxes_json, reviewer_id FROM character_annotation_sets WHERE plate_read_id = ? AND image_variant = ? ORDER BY version DESC LIMIT 1",
    )
    .bind(plate_read_id)
    .bind(image_variant)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

async fn stored_source(
    label: &str,
    annotation: &StoredAnnotation,
    snapshot_dir: &Path,
) -> Result<CanonicalSource, AppError> {
    let safe_filename = validate_snapshot_filename(&annotation.source_filename)
        .map_err(AppError::bad_request)?
        .to_string();
    let bytes = tokio::fs::read(snapshot_dir.join(&safe_filename))
        .await
        .map_err(|_| AppError::unprocessable("Crop anotasi tidak ditemukan"))?;
    image::load_from_memory(&bytes)
        .map_err(|_| AppError::unprocessable("Crop anotasi bukan gambar valid"))?;
    if sha256_hex(&bytes) != annotation.source_sha256 {
        return Err(AppError::unprocessable("Crop anotasi berubah sejak dibuat"));
    }
    Ok(CanonicalSource {
        label: label.to_string(),
        image_variant: annotation.image_variant.clone(),
        source_filename: safe_filename,
        source_sha256: annotation.source_sha256.clone(),
    })
}

fn stored_version(row: StoredAnnotation) -> Result<AnnotationVersion, AppError> {
    let boxes = serde_json::from_str::<Vec<CharacterBox>>(&row.boxes_json)
        .map_err(|error| AppError::internal(format!("Annotation boxes rusak: {error}")))?;
    Ok(AnnotationVersion {
        plate_read_id: row.plate_read_id,
        image_variant: row.image_variant,
        source_filename: row.source_filename,
        source_sha256: row.source_sha256,
        version: row.version,
        status: row.status,
        boxes,
        reviewer_id: row.reviewer_id,
        rejection_reason: row.rejection_reason,
    })
}

async fn active_source(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
) -> Result<CanonicalSource, AppError> {
    let canonical = canonical_source(pool, snapshot_dir, plate_read_id).await?;
    let Some(annotation) = latest_annotation(pool, plate_read_id, &canonical.image_variant).await?
    else {
        return Ok(canonical);
    };
    stored_source(&canonical.label, &annotation, snapshot_dir).await
}

async fn load_queue(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    params: &CharacterAnnotationQueueParams,
) -> Result<CharacterAnnotationQueueResponse, AppError> {
    let candidates = sqlx::query_as::<_, PlateAnnotationCandidate>(
        "SELECT id, plate, corrected_plate, is_correct, verification_status, camera_id, CAST(timestamp AS TEXT) AS timestamp, plate_crop, plate_crop_original FROM plate_reads WHERE is_correct IS NOT NULL AND verification_status IN ('VERIFIED', 'CORRECTED') ORDER BY timestamp DESC, id DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let status_filter = params
        .status
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase());
    let mut items = Vec::new();
    for row in candidates {
        if params
            .camera_id
            .is_some_and(|camera_id| row.camera_id != Some(camera_id))
        {
            continue;
        }
        if params
            .from
            .as_deref()
            .is_some_and(|from| row.timestamp.get(..10).unwrap_or("") < from)
        {
            continue;
        }
        if params
            .to
            .as_deref()
            .is_some_and(|to| row.timestamp.get(..10).unwrap_or("") > to)
        {
            continue;
        }
        let source = match active_source(pool, snapshot_dir, row.id).await {
            Ok(source) => source,
            Err(_) => continue,
        };
        let annotation = latest_annotation(pool, row.id, &source.image_variant).await?;
        let annotation_status = annotation
            .as_ref()
            .map(|value| value.status.to_ascii_lowercase());
        let matches_status = match status_filter.as_deref() {
            None => true,
            Some("pending") => annotation.is_none(),
            Some(value) => annotation_status.as_deref() == Some(value),
        };
        if !matches_status {
            continue;
        }
        items.push(CharacterAnnotationQueueItem {
            plate_read_id: row.id,
            label: source.label,
            image_variant: source.image_variant,
            source_filename: source.source_filename,
            status: annotation.as_ref().map(|value| value.status.clone()),
            version: annotation.map(|value| value.version),
        });
    }
    let total = items.len() as i64;
    let page = params.page.unwrap_or(1).max(1);
    let per_page = params.per_page.unwrap_or(25).clamp(1, 100);
    let offset = ((page - 1) * per_page) as usize;
    let page_items = items
        .into_iter()
        .skip(offset)
        .take(per_page as usize)
        .collect::<Vec<_>>();
    let total_pages = (total.max(0) as u64 + per_page - 1) / per_page;
    Ok(CharacterAnnotationQueueResponse {
        items: page_items,
        page,
        per_page,
        total,
        total_pages,
    })
}

async fn load_detail(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
) -> Result<CharacterAnnotationDetail, AppError> {
    let canonical = canonical_source(pool, snapshot_dir, plate_read_id).await?;
    let latest = latest_annotation(pool, plate_read_id, &canonical.image_variant).await?;
    let (source, version, status, boxes) = match latest {
        Some(row) => {
            let source = stored_source(&canonical.label, &row, snapshot_dir).await?;
            let version = row.version;
            let status = Some(row.status.clone());
            let boxes = stored_version(row)?.boxes;
            (source, version, status, boxes)
        }
        None => (canonical, 0, None, Vec::new()),
    };
    let native_source_filename = native_source_filename(pool, snapshot_dir, plate_read_id).await?;
    Ok(CharacterAnnotationDetail {
        plate_read_id,
        label: source.label.clone(),
        image_variant: source.image_variant,
        source_filename: source.source_filename,
        native_source_filename,
        source_sha256: source.source_sha256,
        version,
        status,
        boxes,
        proposal_boxes: equal_width_proposal(&source.label),
    })
}

async fn save_draft(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
    expected_version: i64,
    boxes: Vec<CharacterBox>,
    reviewer_id: i64,
) -> Result<AnnotationVersion, AppError> {
    let source = active_source(pool, snapshot_dir, plate_read_id).await?;
    validate_boxes(&boxes, &source.label, false)
        .map_err(|errors| AppError::unprocessable(errors.join("; ")))?;
    let latest = latest_annotation(pool, plate_read_id, &source.image_variant).await?;
    if let Some(row) = &latest {
        if row.version != expected_version || row.status == "VERIFIED" {
            return Err(AppError::new(
                reqwest::StatusCode::CONFLICT,
                "Annotation version sudah berubah atau terkunci",
            ));
        }
    } else if expected_version != 0 {
        return Err(AppError::new(
            reqwest::StatusCode::CONFLICT,
            "Annotation version tidak cocok",
        ));
    }
    let version = latest.as_ref().map_or(1, |row| row.version + 1);
    let boxes_json =
        serde_json::to_string(&boxes).map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        "INSERT INTO character_annotation_sets (plate_read_id, image_variant, source_filename, source_sha256, version, status, boxes_json, reviewer_id) VALUES (?, ?, ?, ?, ?, 'DRAFT', ?, ?)",
    )
    .bind(plate_read_id)
    .bind(&source.image_variant)
    .bind(&source.source_filename)
    .bind(&source.source_sha256)
    .bind(version)
    .bind(boxes_json)
    .bind(reviewer_id)
    .execute(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(AnnotationVersion {
        plate_read_id,
        image_variant: source.image_variant,
        source_filename: source.source_filename,
        source_sha256: source.source_sha256,
        version,
        status: "DRAFT".to_string(),
        boxes,
        reviewer_id: Some(reviewer_id),
        rejection_reason: None,
    })
}

async fn verify_annotation(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
    expected_version: i64,
    reviewer_id: i64,
) -> Result<AnnotationVersion, AppError> {
    let source = active_source(pool, snapshot_dir, plate_read_id).await?;
    let latest = latest_annotation(pool, plate_read_id, &source.image_variant)
        .await?
        .ok_or_else(|| AppError::not_found("Draft annotation belum dibuat"))?;
    if latest.version != expected_version || latest.status != "DRAFT" {
        return Err(AppError::new(
            reqwest::StatusCode::CONFLICT,
            "Draft annotation sudah berubah atau terkunci",
        ));
    }
    if latest.source_sha256 != source.source_sha256 {
        return Err(AppError::unprocessable(
            "Evidence crop berubah sejak anotasi dibuat",
        ));
    }
    let annotation_id = latest.id;
    let version = stored_version(latest)?;
    validate_boxes(&version.boxes, &source.label, true)
        .map_err(|errors| AppError::unprocessable(errors.join("; ")))?;
    let result = sqlx::query(
        "UPDATE character_annotation_sets SET status = 'VERIFIED', reviewer_id = ?, verified_at = CURRENT_TIMESTAMP, updated_at = CURRENT_TIMESTAMP WHERE id = ? AND status = 'DRAFT' AND version = ?",
    )
    .bind(reviewer_id)
    .bind(annotation_id)
    .bind(expected_version)
    .execute(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if result.rows_affected() != 1 {
        return Err(AppError::new(
            reqwest::StatusCode::CONFLICT,
            "Draft annotation sudah berubah",
        ));
    }
    Ok(AnnotationVersion {
        status: "VERIFIED".to_string(),
        reviewer_id: Some(reviewer_id),
        ..version
    })
}

async fn reopen_annotation(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
    expected_version: i64,
    reviewer_id: i64,
) -> Result<AnnotationVersion, AppError> {
    let source = active_source(pool, snapshot_dir, plate_read_id).await?;
    let latest = latest_annotation(pool, plate_read_id, &source.image_variant)
        .await?
        .ok_or_else(|| AppError::not_found("Annotation belum pernah diverifikasi"))?;
    if latest.version != expected_version || latest.status != "VERIFIED" {
        return Err(AppError::new(
            reqwest::StatusCode::CONFLICT,
            "Hanya versi VERIFIED terbaru yang dapat dibuka ulang",
        ));
    }
    let mut boxes = stored_version(latest)?.boxes;
    for item in &mut boxes {
        item.reviewed = false;
        item.source = "proposal".to_string();
    }
    save_draft(
        pool,
        snapshot_dir,
        plate_read_id,
        expected_version,
        boxes,
        reviewer_id,
    )
    .await
}

async fn build_export_zip(pool: &SqlitePool, snapshot_dir: &Path) -> Result<Vec<u8>, AppError> {
    let candidates = sqlx::query_as::<_, (i64, String)>(
        "SELECT plate_read_id, image_variant FROM character_annotation_sets WHERE status = 'VERIFIED' ORDER BY plate_read_id, image_variant",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let mut zip = ZipStore::new();
    zip.add(
        "class_map.txt",
        format!(
            "{}\n",
            crate::character_annotations::CHARACTER_CLASSES.join("\n")
        )
        .as_bytes(),
    );
    let mut manifest = String::new();
    let mut exported = 0usize;
    for (plate_read_id, image_variant) in candidates {
        let Some(annotation) = latest_annotation(pool, plate_read_id, &image_variant).await? else {
            continue;
        };
        if annotation.status != "VERIFIED" {
            continue;
        }
        let canonical = canonical_source(pool, snapshot_dir, plate_read_id).await?;
        if canonical.image_variant != image_variant {
            return Err(AppError::unprocessable(
                "Varian crop berubah sejak anotasi diverifikasi",
            ));
        }
        let source = stored_source(&canonical.label, &annotation, snapshot_dir).await?;
        let version = stored_version(annotation)?;
        validate_boxes(&version.boxes, &source.label, true)
            .map_err(|errors| AppError::unprocessable(errors.join("; ")))?;
        let bytes = tokio::fs::read(snapshot_dir.join(&source.source_filename))
            .await
            .map_err(|_| AppError::not_found("File crop canonical tidak ditemukan saat export"))?;
        let basename = format!("{}_{}", plate_read_id, source.source_filename);
        let label_name = format!("labels/{basename}.txt");
        let image_name = format!("images/{basename}");
        let labels = version
            .boxes
            .iter()
            .map(|item| {
                format!(
                    "{} {:.8} {:.8} {:.8} {:.8}\n",
                    item.class_id, item.cx, item.cy, item.width, item.height
                )
            })
            .collect::<String>();
        zip.add(&image_name, &bytes);
        zip.add(&label_name, labels.as_bytes());
        manifest.push_str(
            &serde_json::to_string(&json!({
                "plate_read_id": plate_read_id,
                "label": source.label,
                "image_variant": source.image_variant,
                "source_filename": source.source_filename,
                "source_sha256": source.source_sha256,
                "version": version.version,
                "reviewer_id": version.reviewer_id,
                "image": image_name,
                "annotation": label_name,
            }))
            .map_err(|error| AppError::internal(error.to_string()))?,
        );
        manifest.push('\n');
        exported += 1;
    }
    zip.add("manifest.jsonl", manifest.as_bytes());
    zip.add(
        "review_report.json",
        serde_json::to_string_pretty(&json!({ "exported": exported, "verified_only": true }))
            .map_err(|error| AppError::internal(error.to_string()))?
            .as_bytes(),
    );
    Ok(zip.finish())
}

async fn rectify_annotation(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
    points: Option<[[f32; 2]; 4]>,
    reviewer_id: i64,
) -> Result<AnnotationVersion, AppError> {
    let canonical = canonical_source(pool, snapshot_dir, plate_read_id).await?;
    let native = native_source_filename(pool, snapshot_dir, plate_read_id)
        .await?
        .ok_or_else(|| AppError::not_found("Crop native tidak tersedia untuk rectify ulang"))?;
    let result = rectify_crop_bytes_on_demand(
        Some(&native),
        &snapshot_dir.to_string_lossy(),
        points.as_ref(),
    )
    .await
    .map_err(|failure| match failure {
        RectifyFailure::Geometry(message) => AppError::unprocessable(message),
        RectifyFailure::Service(message) => AppError::internal(message),
    })?;
    let warped = image::load_from_memory(&result.bytes)
        .map_err(|_| AppError::unprocessable("Hasil perspektif bukan gambar valid"))?;
    let normalized = crate::lpr::utils::normalize_ocr_image(&warped);
    let output = webp::Encoder::from_image(&normalized)
        .map_err(|error| AppError::internal(error.to_string()))?
        .encode(90.0)
        .to_vec();
    let filename = format!(
        "character_annotation_{}_{}_rectified.webp",
        plate_read_id,
        chrono::Utc::now().timestamp_millis()
    );
    tokio::fs::write(snapshot_dir.join(&filename), &output)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let latest = latest_annotation(pool, plate_read_id, &canonical.image_variant).await?;
    let version = latest.as_ref().map_or(1, |row| row.version + 1);
    let boxes = equal_width_proposal(&canonical.label);
    let boxes_json =
        serde_json::to_string(&boxes).map_err(|error| AppError::internal(error.to_string()))?;
    let source_sha256 = sha256_hex(&output);
    if let Err(error) = sqlx::query(
        "INSERT INTO character_annotation_sets (plate_read_id, image_variant, source_filename, source_sha256, version, status, boxes_json, reviewer_id) VALUES (?, ?, ?, ?, ?, 'DRAFT', ?, ?)",
    )
    .bind(plate_read_id)
    .bind(&canonical.image_variant)
    .bind(&filename)
    .bind(&source_sha256)
    .bind(version)
    .bind(boxes_json)
    .bind(reviewer_id)
    .execute(pool)
    .await
    {
        let _ = tokio::fs::remove_file(snapshot_dir.join(&filename)).await;
        return Err(AppError::internal(error.to_string()));
    }
    Ok(AnnotationVersion {
        plate_read_id,
        image_variant: canonical.image_variant,
        source_filename: filename,
        source_sha256,
        version,
        status: "DRAFT".to_string(),
        boxes,
        reviewer_id: Some(reviewer_id),
        rejection_reason: None,
    })
}

async fn reject_annotation(
    pool: &SqlitePool,
    snapshot_dir: &Path,
    plate_read_id: i64,
    expected_version: i64,
    reason: String,
    reviewer_id: i64,
) -> Result<AnnotationVersion, AppError> {
    let source = active_source(pool, snapshot_dir, plate_read_id).await?;
    let latest = latest_annotation(pool, plate_read_id, &source.image_variant)
        .await?
        .ok_or_else(|| AppError::not_found("Draft annotation belum dibuat"))?;
    if latest.version != expected_version || latest.status != "DRAFT" {
        return Err(AppError::new(
            reqwest::StatusCode::CONFLICT,
            "Draft annotation sudah berubah atau terkunci",
        ));
    }
    let reason = reason.trim().to_string();
    if reason.is_empty() {
        return Err(AppError::bad_request("Alasan reject wajib diisi"));
    }
    sqlx::query("UPDATE character_annotation_sets SET status = 'REJECTED', rejection_reason = ?, reviewer_id = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ? AND status = 'DRAFT'")
        .bind(&reason)
        .bind(reviewer_id)
        .bind(latest.id)
        .execute(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let mut version = stored_version(latest)?;
    version.status = "REJECTED".to_string();
    version.reviewer_id = Some(reviewer_id);
    version.rejection_reason = Some(reason);
    Ok(version)
}

pub async fn export_character_annotations(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
) -> Result<Response, AppError> {
    require_operator(&user)?;
    let bytes = build_export_zip(&state.db, Path::new(&state.snapshot_dir)).await?;
    let filename = format!(
        "character-annotations-{}.zip",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    );
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .map_err(|error| AppError::internal(error.to_string()))?,
    );
    Ok(response)
}

pub async fn get_character_annotation_queue(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    Query(params): Query<CharacterAnnotationQueueParams>,
) -> Result<Json<CharacterAnnotationQueueResponse>, AppError> {
    require_operator(&user)?;
    Ok(Json(
        load_queue(&state.db, Path::new(&state.snapshot_dir), &params).await?,
    ))
}

pub async fn get_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

pub async fn rectify_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
    Json(payload): Json<RectifyCharacterAnnotationPayload>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    let reviewer_id = user
        .id
        .ok_or_else(|| AppError::unauthorized("User admin tidak memiliki ID"))?;
    rectify_annotation(
        &state.db,
        Path::new(&state.snapshot_dir),
        plate_read_id,
        payload.points,
        reviewer_id,
    )
    .await?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

pub async fn save_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
    Json(payload): Json<SaveCharacterAnnotationPayload>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    let reviewer_id = user
        .id
        .ok_or_else(|| AppError::unauthorized("User admin tidak memiliki ID"))?;
    save_draft(
        &state.db,
        Path::new(&state.snapshot_dir),
        plate_read_id,
        payload.expected_version,
        payload.boxes,
        reviewer_id,
    )
    .await?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

pub async fn reopen_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
    Json(payload): Json<VersionPayload>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    let reviewer_id = user
        .id
        .ok_or_else(|| AppError::unauthorized("User admin tidak memiliki ID"))?;
    reopen_annotation(
        &state.db,
        Path::new(&state.snapshot_dir),
        plate_read_id,
        payload.expected_version,
        reviewer_id,
    )
    .await?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

pub async fn verify_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
    Json(payload): Json<VersionPayload>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    let reviewer_id = user
        .id
        .ok_or_else(|| AppError::unauthorized("User admin tidak memiliki ID"))?;
    verify_annotation(
        &state.db,
        Path::new(&state.snapshot_dir),
        plate_read_id,
        payload.expected_version,
        reviewer_id,
    )
    .await?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

pub async fn reject_character_annotation(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    AxumPath(plate_read_id): AxumPath<i64>,
    Json(payload): Json<RejectCharacterAnnotationPayload>,
) -> Result<Json<CharacterAnnotationDetail>, AppError> {
    require_operator(&user)?;
    let reviewer_id = user
        .id
        .ok_or_else(|| AppError::unauthorized("User admin tidak memiliki ID"))?;
    reject_annotation(
        &state.db,
        Path::new(&state.snapshot_dir),
        plate_read_id,
        payload.expected_version,
        payload.reason,
        reviewer_id,
    )
    .await?;
    Ok(Json(
        load_detail(&state.db, Path::new(&state.snapshot_dir), plate_read_id).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_annotations::equal_width_proposal;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    async fn test_db() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        pool
    }

    fn temp_snapshot_dir() -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("vista-character-annotations-{suffix}"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn valid_image() -> Vec<u8> {
        webp::Encoder::from_image(&image::DynamicImage::new_rgb8(2, 2))
            .unwrap()
            .encode(80.0)
            .to_vec()
    }

    async fn seed_verified(
        pool: &SqlitePool,
        id: i64,
        plate: &str,
        crop: Option<&str>,
        status: Option<&str>,
    ) {
        sqlx::query("INSERT INTO plate_reads (id, plate, confidence, was_allowed, timestamp, is_correct, corrected_plate, verification_status, plate_crop, plate_crop_original, passage_id) VALUES (?, ?, 0.9, 0, CURRENT_TIMESTAMP, 1, NULL, ?, ?, ?, ?)")
            .bind(id).bind(plate).bind(status).bind(crop).bind(crop).bind(format!("passage-{id}")).execute(pool).await.unwrap();
    }

    #[test]
    fn non_admin_is_rejected_before_mutation() {
        let user = User {
            id: Some(1),
            username: "operator".to_string(),
            password_hash: String::new(),
            is_admin: false,
            must_change_password: false,
            role: "viewer".to_string(),
            active: true,
            session_version: 0,
        };
        assert_eq!(
            require_operator(&user).unwrap_err().status,
            reqwest::StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn queue_only_returns_verified_complete_rows_with_canonical_crop() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), b"not-image-yet").unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        seed_verified(&pool, 2, "B1234CD", Some("verified.webp"), None).await;
        seed_verified(&pool, 3, "?1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let queue = load_queue(
            &pool,
            &dir,
            &CharacterAnnotationQueueParams {
                status: None,
                camera_id: None,
                from: None,
                to: None,
                page: None,
                per_page: None,
            },
        )
        .await
        .unwrap();
        assert!(
            queue.items.is_empty(),
            "invalid image bytes must not enter queue"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn detail_prefers_latest_derived_annotation_crop() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        let image = valid_image();
        std::fs::write(dir.join("canonical.webp"), &image).unwrap();
        std::fs::write(dir.join("derived.webp"), &image).unwrap();
        seed_verified(
            &pool,
            1,
            "B1234CD",
            Some("canonical.webp"),
            Some("VERIFIED"),
        )
        .await;
        let boxes = equal_width_proposal("B1234CD");
        sqlx::query("INSERT INTO character_annotation_sets (plate_read_id, image_variant, source_filename, source_sha256, version, status, boxes_json, reviewer_id) VALUES (?, 'rectified', ?, ?, 1, 'DRAFT', ?, ?)")
            .bind(1)
            .bind("derived.webp")
            .bind(sha256_hex(&image))
            .bind(serde_json::to_string(&boxes).unwrap())
            .bind(9)
            .execute(&pool)
            .await
            .unwrap();
        let detail = load_detail(&pool, &dir, 1).await.unwrap();
        assert_eq!(detail.source_filename, "derived.webp");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn saving_draft_persists_boxes_and_expected_version() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let boxes = equal_width_proposal("B1234CD");
        let saved = save_draft(&pool, &dir, 1, 0, boxes.clone(), 9)
            .await
            .unwrap();
        assert_eq!(saved.version, 1);
        assert_eq!(saved.status, "DRAFT");
        assert_eq!(saved.boxes, boxes);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn verifying_draft_updates_the_annotation_row_by_id() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("first.webp"), valid_image()).unwrap();
        std::fs::write(dir.join("second.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("first.webp"), Some("VERIFIED")).await;
        seed_verified(&pool, 2, "D5678EF", Some("second.webp"), Some("VERIFIED")).await;
        save_draft(
            &pool,
            &dir,
            1,
            0,
            equal_width_proposal("B1234CD")
                .into_iter()
                .map(|mut item| {
                    item.reviewed = true;
                    item.source = "manual".to_string();
                    item
                })
                .collect(),
            9,
        )
        .await
        .unwrap();
        let mut boxes = equal_width_proposal("D5678EF");
        for item in &mut boxes {
            item.reviewed = true;
            item.source = "manual".to_string();
        }
        save_draft(&pool, &dir, 2, 0, boxes, 9).await.unwrap();
        let verified = verify_annotation(&pool, &dir, 2, 1, 9).await.unwrap();
        assert_eq!(verified.status, "VERIFIED");
        let status: String = sqlx::query_scalar(
            "SELECT status FROM character_annotation_sets WHERE plate_read_id = 2",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status, "VERIFIED");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn stale_draft_version_returns_conflict() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let boxes = equal_width_proposal("B1234CD");
        save_draft(&pool, &dir, 1, 0, boxes.clone(), 9)
            .await
            .unwrap();
        let error = save_draft(&pool, &dir, 1, 0, boxes, 9).await.unwrap_err();
        assert_eq!(error.status, reqwest::StatusCode::CONFLICT);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn verified_version_cannot_be_mutated() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let mut boxes = equal_width_proposal("B1234CD");
        for item in &mut boxes {
            item.reviewed = true;
            item.source = "manual".to_string();
        }
        save_draft(&pool, &dir, 1, 0, boxes.clone(), 9)
            .await
            .unwrap();
        verify_annotation(&pool, &dir, 1, 1, 9).await.unwrap();
        let error = save_draft(&pool, &dir, 1, 1, boxes, 9).await.unwrap_err();
        assert_eq!(error.status, reqwest::StatusCode::CONFLICT);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn export_contains_only_latest_verified_annotations() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let mut boxes = equal_width_proposal("B1234CD");
        for item in &mut boxes {
            item.reviewed = true;
            item.source = "manual".to_string();
        }
        save_draft(&pool, &dir, 1, 0, boxes, 9).await.unwrap();
        verify_annotation(&pool, &dir, 1, 1, 9).await.unwrap();
        let zip = build_export_zip(&pool, &dir).await.unwrap();
        let bytes = String::from_utf8_lossy(&zip);
        assert!(bytes.contains("images/1_verified.webp"));
        assert!(bytes.contains("labels/1_verified.webp.txt"));
        assert!(bytes.contains("11 0."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn export_rejects_changed_source_hash() {
        let pool = test_db().await;
        let dir = temp_snapshot_dir();
        std::fs::write(dir.join("verified.webp"), valid_image()).unwrap();
        seed_verified(&pool, 1, "B1234CD", Some("verified.webp"), Some("VERIFIED")).await;
        let mut boxes = equal_width_proposal("B1234CD");
        for item in &mut boxes {
            item.reviewed = true;
            item.source = "manual".to_string();
        }
        save_draft(&pool, &dir, 1, 0, boxes, 9).await.unwrap();
        verify_annotation(&pool, &dir, 1, 1, 9).await.unwrap();
        std::fs::write(dir.join("verified.webp"), b"changed").unwrap();
        let error = build_export_zip(&pool, &dir).await.unwrap_err();
        assert_eq!(error.status, reqwest::StatusCode::UNPROCESSABLE_ENTITY);
        let _ = std::fs::remove_dir_all(dir);
    }
}
