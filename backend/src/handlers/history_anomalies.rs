use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Extension, Json,
};
use base64::Engine as _;
use serde::Deserialize;
use sqlx::SqlitePool;
use utoipa::ToSchema;

use crate::{
    error::{AppError, AppErrorResponse},
    models::{AnomalyCategory, User},
    state::AppState,
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateAnomalyCategoryPayload {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateAnomalyCategoryPayload {
    pub name: Option<String>,
    pub is_active: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReplaceAnomalyMarksPayload {
    pub category_ids: Vec<i64>,
}

fn category_name(value: &str) -> Result<String, AppError> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(AppError::bad_request("Nama kategori harus 1–80 karakter"));
    }
    Ok(name.to_string())
}

fn category_db_error(error: sqlx::Error) -> AppError {
    if error
        .as_database_error()
        .is_some_and(|database| database.is_unique_violation())
    {
        AppError::bad_request("Nama kategori sudah digunakan")
    } else {
        AppError::internal(error.to_string())
    }
}

async fn create_category(pool: &SqlitePool, value: &str) -> Result<AnomalyCategory, AppError> {
    let name = category_name(value)?;
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO history_anomaly_categories (name) VALUES (?) RETURNING id",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .map_err(category_db_error)?;
    get_category(pool, id).await
}

async fn get_category(pool: &SqlitePool, id: i64) -> Result<AnomalyCategory, AppError> {
    sqlx::query_as::<_, AnomalyCategory>(
        "SELECT id, name, is_active FROM history_anomaly_categories WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("Kategori ketidaksesuaian tidak ditemukan"))
}

async fn list_categories(pool: &SqlitePool) -> Result<Vec<AnomalyCategory>, AppError> {
    sqlx::query_as::<_, AnomalyCategory>(
        "SELECT id, name, is_active FROM history_anomaly_categories ORDER BY is_active DESC, name COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

#[utoipa::path(
    get,
    path = "/api/anomaly-categories",
    responses(
        (status = 200, description = "Kategori ketidaksesuaian", body = [AnomalyCategory]),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn list_anomaly_categories(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Vec<AnomalyCategory>>, AppError> {
    Ok(Json(list_categories(&state.db).await?))
}

#[utoipa::path(
    post,
    path = "/api/anomaly-categories",
    request_body = CreateAnomalyCategoryPayload,
    responses(
        (status = 201, description = "Kategori dibuat", body = AnomalyCategory),
        (status = 400, description = "Nama tidak valid atau duplikat", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Admin privileges required", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn create_anomaly_category(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<CreateAnomalyCategoryPayload>,
) -> Result<(StatusCode, Json<AnomalyCategory>), AppError> {
    Ok((
        StatusCode::CREATED,
        Json(create_category(&state.db, &payload.name).await?),
    ))
}

#[utoipa::path(
    patch,
    path = "/api/anomaly-categories/{id}",
    params(("id" = i64, Path, description = "Category ID")),
    request_body = UpdateAnomalyCategoryPayload,
    responses(
        (status = 200, description = "Kategori diperbarui", body = AnomalyCategory),
        (status = 400, description = "Nama tidak valid atau duplikat", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Admin privileges required", body = AppErrorResponse),
        (status = 404, description = "Kategori tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn update_anomaly_category(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateAnomalyCategoryPayload>,
) -> Result<Json<AnomalyCategory>, AppError> {
    let current = get_category(&state.db, id).await?;
    let name = payload.name.as_deref().map(category_name).transpose()?;
    sqlx::query(
        "UPDATE history_anomaly_categories
         SET name = COALESCE(?, name), is_active = COALESCE(?, is_active)
         WHERE id = ?",
    )
    .bind(name)
    .bind(payload.is_active)
    .bind(current.id)
    .execute(&state.db)
    .await
    .map_err(category_db_error)?;
    Ok(Json(get_category(&state.db, id).await?))
}

async fn categories_for_history(
    pool: &SqlitePool,
    id: i64,
) -> Result<Vec<AnomalyCategory>, AppError> {
    sqlx::query_as::<_, AnomalyCategory>(
        "SELECT c.id, c.name, c.is_active
         FROM history_anomaly_categories c
         JOIN plate_read_anomalies a ON a.category_id = c.id
         WHERE a.plate_read_id = ?
         ORDER BY c.name COLLATE NOCASE",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

pub(crate) async fn replace_anomaly_marks_in_transaction(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    plate_read_id: i64,
    category_ids: &[i64],
) -> Result<(), AppError> {
    if category_ids.len() > 100 {
        return Err(AppError::bad_request(
            "Terlalu banyak kategori ketidaksesuaian",
        ));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM plate_reads WHERE id = ?)")
        .bind(plate_read_id)
        .fetch_one(&mut **transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if !exists {
        return Err(AppError::not_found("Data History tidak ditemukan"));
    }

    let current_ids: std::collections::BTreeSet<i64> =
        sqlx::query_scalar("SELECT category_id FROM plate_read_anomalies WHERE plate_read_id = ?")
            .bind(plate_read_id)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .into_iter()
            .collect();
    let requested_ids: std::collections::BTreeSet<i64> = category_ids.iter().copied().collect();
    if !requested_ids.is_empty() {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, is_active FROM history_anomaly_categories WHERE id IN (",
        );
        let mut separated = query.separated(", ");
        for id in &requested_ids {
            separated.push_bind(id);
        }
        separated.push_unseparated(")");
        let found: Vec<(i64, bool)> = query
            .build_query_as()
            .fetch_all(&mut **transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        if found.len() != requested_ids.len()
            || found
                .iter()
                .any(|(id, active)| !active && !current_ids.contains(id))
        {
            return Err(AppError::bad_request(
                "Kategori tidak aktif atau tidak ditemukan",
            ));
        }
    }

    sqlx::query("DELETE FROM plate_read_anomalies WHERE plate_read_id = ?")
        .bind(plate_read_id)
        .execute(&mut **transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    for category_id in requested_ids {
        sqlx::query("INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?)")
            .bind(plate_read_id)
            .bind(category_id)
            .execute(&mut **transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}

async fn replace_anomaly_marks(
    pool: &SqlitePool,
    plate_read_id: i64,
    category_ids: &[i64],
) -> Result<Vec<AnomalyCategory>, AppError> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    replace_anomaly_marks_in_transaction(&mut transaction, plate_read_id, category_ids).await?;
    transaction
        .commit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    categories_for_history(pool, plate_read_id).await
}

#[utoipa::path(
    put,
    path = "/api/history/{id}/anomalies",
    params(("id" = i64, Path, description = "History ID")),
    request_body = ReplaceAnomalyMarksPayload,
    responses(
        (status = 200, description = "Kategori ketidaksesuaian History", body = [AnomalyCategory]),
        (status = 400, description = "ID kategori tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "History tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn replace_history_anomalies(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<ReplaceAnomalyMarksPayload>,
) -> Result<Json<Vec<AnomalyCategory>>, AppError> {
    Ok(Json(
        replace_anomaly_marks(&state.db, id, &payload.category_ids).await?,
    ))
}

pub(crate) async fn attach_anomaly_categories(
    pool: &SqlitePool,
    reads: &mut [crate::models::PlateRead],
) -> Result<(), AppError> {
    let ids: Vec<i64> = reads.iter().filter_map(|read| read.id).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT a.plate_read_id, c.id, c.name, c.is_active
         FROM plate_read_anomalies a
         JOIN history_anomaly_categories c ON c.id = a.category_id
         WHERE a.plate_read_id IN (",
    );
    let mut separated = query.separated(", ");
    for id in &ids {
        separated.push_bind(id);
    }
    separated.push_unseparated(") ORDER BY c.name COLLATE NOCASE");
    let rows: Vec<(i64, i64, String, bool)> = query
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let mut by_read = std::collections::HashMap::<i64, Vec<AnomalyCategory>>::new();
    for (read_id, id, name, is_active) in rows {
        by_read.entry(read_id).or_default().push(AnomalyCategory {
            id,
            name,
            is_active,
        });
    }
    for read in reads {
        if let Some(id) = read.id {
            read.anomaly_categories = by_read.remove(&id).unwrap_or_default();
        }
    }
    Ok(())
}

const MAX_REPORT_BYTES: usize = 25 * 1024 * 1024;
// shortcut: cap fetched metadata at 10k records; stream report rows if larger exports are needed.
const MAX_REPORT_RECORDS: i64 = 10_000;
const REPORT_TOO_LARGE: &str =
    "Laporan melebihi batas 10.000 record atau 25 MiB; persempit filter tanggal, kamera, kategori, atau plat.";

#[derive(Debug, Default, Deserialize, utoipa::IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
pub struct AnomalyReportFilters {
    pub from: Option<String>,
    pub to: Option<String>,
    pub camera_id: Option<i64>,
    pub category_id: Option<i64>,
    pub plate: Option<String>,
}

#[derive(Debug, serde::Serialize, ToSchema)]
pub struct AnomalyReportSummary {
    pub count: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct AnomalyReportRecord {
    id: i64,
    timestamp: String,
    plate: String,
    camera_name: Option<String>,
    snapshot_image: Option<String>,
    preferred_crop: Option<String>,
}

fn push_report_filters(
    query: &mut sqlx::QueryBuilder<sqlx::Sqlite>,
    filters: &AnomalyReportFilters,
    include_category: bool,
) {
    query.push(
        " WHERE EXISTS (SELECT 1 FROM plate_read_anomalies marked WHERE marked.plate_read_id = p.id",
    );
    if include_category {
        if let Some(category_id) = filters.category_id {
            query
                .push(" AND marked.category_id = ")
                .push_bind(category_id);
        }
    }
    query.push(")");
    if let Some(from) = filters
        .from
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        query
            .push(" AND date(p.timestamp) >= date(")
            .push_bind(from.to_string())
            .push(")");
    }
    if let Some(to) = filters
        .to
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        query
            .push(" AND date(p.timestamp) <= date(")
            .push_bind(to.to_string())
            .push(")");
    }
    if let Some(camera_id) = filters.camera_id {
        query.push(" AND p.camera_id = ").push_bind(camera_id);
    }
    if let Some(plate) = filters
        .plate
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let pattern = format!("%{plate}%");
        query
            .push(" AND (p.plate LIKE ")
            .push_bind(pattern.clone())
            .push(" OR p.corrected_plate LIKE ")
            .push_bind(pattern)
            .push(")");
    }
}

async fn anomaly_report_count(
    pool: &SqlitePool,
    filters: &AnomalyReportFilters,
) -> Result<i64, AppError> {
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new("SELECT COUNT(*) FROM plate_reads p");
    push_report_filters(&mut query, filters, true);
    query
        .build_query_scalar::<i64>()
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))
}

#[utoipa::path(
    get,
    path = "/api/history/anomaly-report/summary",
    params(AnomalyReportFilters),
    responses(
        (status = 200, description = "Jumlah record ketidaksesuaian yang cocok", body = AnomalyReportSummary),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn anomaly_report_summary(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    axum::extract::Query(filters): axum::extract::Query<AnomalyReportFilters>,
) -> Result<Json<AnomalyReportSummary>, AppError> {
    Ok(Json(AnomalyReportSummary {
        count: anomaly_report_count(&state.db, &filters).await?,
    }))
}

fn report_too_large() -> AppError {
    AppError::unprocessable(REPORT_TOO_LARGE)
}

fn push_report_text(output: &mut String, text: &str) -> Result<(), AppError> {
    if output.len().saturating_add(text.len()) > MAX_REPORT_BYTES {
        return Err(report_too_large());
    }
    output.push_str(text);
    Ok(())
}

fn push_report_escaped(output: &mut String, text: &str) -> Result<(), AppError> {
    for character in text.chars() {
        let escaped = match character {
            '&' => Some("&amp;"),
            '<' => Some("&lt;"),
            '>' => Some("&gt;"),
            '\"' => Some("&quot;"),
            '\'' => Some("&#39;"),
            _ => None,
        };
        if let Some(escaped) = escaped {
            push_report_text(output, escaped)?;
        } else {
            let mut buffer = [0; 4];
            push_report_text(output, character.encode_utf8(&mut buffer))?;
        }
    }
    Ok(())
}

const REPORT_IMAGE_MAX_EDGE: u32 = 1024;

fn compress_report_image(bytes: &[u8]) -> Option<Vec<u8>> {
    let source = image::load_from_memory(bytes).ok()?;
    let resized =
        if source.width() > REPORT_IMAGE_MAX_EDGE || source.height() > REPORT_IMAGE_MAX_EDGE {
            source.resize(
                REPORT_IMAGE_MAX_EDGE,
                REPORT_IMAGE_MAX_EDGE,
                image::imageops::FilterType::Triangle,
            )
        } else {
            return None;
        };
    webp::Encoder::from_image(&resized)
        .ok()
        .map(|encoder| encoder.encode(78.0).to_vec())
}

fn report_timestamp_utc(value: &str) -> String {
    let value = value.trim();
    if value.to_ascii_uppercase().ends_with("UTC") {
        value.to_string()
    } else {
        format!("{value} UTC")
    }
}

fn report_filter_summary(
    filters: &AnomalyReportFilters,
    camera_name: Option<&str>,
    category_name: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if let Some(from) = filters
        .from
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        parts.push(format!("Dari {from}"));
    }
    if let Some(to) = filters
        .to
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        parts.push(format!("sampai {to}"));
    }
    if let Some(camera_id) = filters.camera_id {
        parts.push(format!(
            "Kamera: {}",
            camera_name
                .map(str::to_string)
                .unwrap_or_else(|| format!("#{camera_id}"))
        ));
    }
    if let Some(category_id) = filters.category_id {
        parts.push(format!(
            "Kategori: {}",
            category_name
                .map(str::to_string)
                .unwrap_or_else(|| format!("#{category_id}"))
        ));
    }
    if let Some(plate) = filters
        .plate
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        parts.push(format!("Plat memuat \"{plate}\""));
    }
    if parts.is_empty() {
        "Semua periode, kamera, kategori, dan plat".to_string()
    } else {
        parts.join(" · ")
    }
}

async fn report_image_data_uri(
    snapshot_dir: &str,
    filename: Option<&str>,
    current_html_len: usize,
) -> Result<Option<String>, AppError> {
    let Some(filename) = filename else {
        return Ok(None);
    };
    let Ok(filename) = crate::validation::validate_snapshot_filename(filename) else {
        return Ok(None);
    };
    if !std::path::Path::new(filename)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("webp"))
    {
        return Ok(None);
    }
    let path = std::path::PathBuf::from(snapshot_dir).join(filename);
    let Ok(metadata) = tokio::fs::symlink_metadata(&path).await else {
        return Ok(None);
    };
    if !metadata.file_type().is_file() {
        return Ok(None);
    }
    if metadata.len() > MAX_REPORT_BYTES as u64 {
        return Err(report_too_large());
    }
    const PREFIX: &str = "data:image/webp;base64,";
    let expected_encoded_len = ((metadata.len() as usize).saturating_add(2) / 3).saturating_mul(4);
    if current_html_len
        .saturating_add(PREFIX.len())
        .saturating_add(expected_encoded_len)
        > MAX_REPORT_BYTES
    {
        return Err(report_too_large());
    }
    let Ok(bytes) = tokio::fs::read(path).await else {
        return Ok(None);
    };
    let bytes = compress_report_image(&bytes).unwrap_or(bytes);
    let encoded_len = bytes
        .len()
        .saturating_add(2)
        .saturating_div(3)
        .saturating_mul(4);
    if current_html_len
        .saturating_add(PREFIX.len())
        .saturating_add(encoded_len)
        > MAX_REPORT_BYTES
    {
        return Err(report_too_large());
    }
    Ok(Some(format!(
        "{PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )))
}

async fn append_report_image(
    html: &mut String,
    snapshot_dir: &str,
    filename: Option<&str>,
    label: &str,
) -> Result<(), AppError> {
    push_report_text(html, "<figure><figcaption>")?;
    push_report_escaped(html, label)?;
    push_report_text(html, "</figcaption>")?;
    if let Some(data_uri) = report_image_data_uri(snapshot_dir, filename, html.len()).await? {
        push_report_text(html, "<img src=\"")?;
        push_report_text(html, &data_uri)?;
        push_report_text(html, "\" alt=\"")?;
        push_report_escaped(html, label)?;
        push_report_text(html, "\">")?;
    } else {
        push_report_text(html, "<p class=\"missing\">Foto tidak tersedia</p>")?;
    }
    push_report_text(html, "</figure>")
}

async fn render_anomaly_report(
    records: &[AnomalyReportRecord],
    categories: &std::collections::HashMap<i64, Vec<AnomalyCategory>>,
    snapshot_dir: &str,
    filter_summary: &str,
) -> Result<String, AppError> {
    let mut html = String::new();
    push_report_text(
        &mut html,
        "<!doctype html><html lang=\"id\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Laporan Ketidaksesuaian</title><style>*{box-sizing:border-box}@page{size:A4;margin:12mm}body{font:13px Arial,sans-serif;color:#17202a;margin:24px}h1{margin:0 0 4px;font-size:22px}.muted{color:#667085}.summary{margin:10px 0 14px;padding:10px 12px;border:1px solid #d0d5dd;border-radius:8px;background:#f8fafc;font-size:12px;line-height:1.55}.summary p{margin:0}.record{border:1px solid #ccd2d8;border-radius:8px;padding:12px;margin:12px 0;break-inside:avoid;page-break-inside:avoid}.record h2{margin:0 0 4px;font-size:18px}.record .time{margin:0;color:#475467;font-size:12px}.tags{display:flex;gap:6px;flex-wrap:wrap;margin-top:6px}.tag{background:#edf2f7;border-radius:999px;padding:3px 8px;font-size:11px}.photos{display:grid;grid-template-columns:minmax(0,1.7fr) minmax(0,1fr);gap:10px;margin-top:8px;align-items:start}figure{margin:0;min-width:0}figcaption{font-size:11px;color:#667085;margin-bottom:4px}img{display:block;max-width:100%;max-height:300px;width:auto;height:auto;object-fit:contain;border:1px solid #d0d5dd;border-radius:4px}.missing{border:1px dashed #98a2b3;padding:24px;text-align:center;color:#667085}.record p{margin:4px 0}@media(max-width:700px){.photos{grid-template-columns:1fr}}@media print{html,body{-webkit-print-color-adjust:exact;print-color-adjust:exact}body{margin:0;font-size:11px}h1{font-size:18px}.summary{margin:8px 0 10px;padding:8px 10px}.record{margin:8px 0;padding:8px;border-radius:6px}.record h2{font-size:15px}.photos{gap:8px}img{max-height:62mm}.tag{font-size:10px;padding:2px 7px}.missing{padding:14px}}</style></head><body><h1>Laporan Ketidaksesuaian</h1><div class=\"summary\"><p>Dibuat: ",
    )?;
    push_report_escaped(
        &mut html,
        &chrono::Utc::now()
            .format("%Y-%m-%d %H:%M:%S UTC")
            .to_string(),
    )?;
    push_report_text(&mut html, "</p><p>Total record: ")?;
    push_report_text(&mut html, &records.len().to_string())?;
    push_report_text(&mut html, "</p><p>Filter: ")?;
    push_report_escaped(&mut html, filter_summary)?;
    push_report_text(&mut html, "</p></div>")?;
    if records.is_empty() {
        push_report_text(
            &mut html,
            "<p>Tidak ada data ketidaksesuaian yang cocok dengan filter.</p>",
        )?;
    }
    for record in records {
        push_report_text(&mut html, "<section class=\"record\"><h2>")?;
        push_report_escaped(&mut html, &record.plate)?;
        push_report_text(&mut html, "</h2><p class=\"time\">")?;
        push_report_escaped(&mut html, &report_timestamp_utc(&record.timestamp))?;
        push_report_text(&mut html, " · ")?;
        push_report_escaped(
            &mut html,
            record
                .camera_name
                .as_deref()
                .unwrap_or("Kamera tidak diketahui"),
        )?;
        push_report_text(&mut html, "</p><div class=\"tags\">")?;
        if let Some(record_categories) = categories.get(&record.id) {
            for category in record_categories {
                push_report_text(&mut html, "<span class=\"tag\">")?;
                push_report_escaped(&mut html, &category.name)?;
                push_report_text(&mut html, "</span>")?;
            }
        }
        push_report_text(&mut html, "</div><div class=\"photos\">")?;
        append_report_image(
            &mut html,
            snapshot_dir,
            record.snapshot_image.as_deref(),
            "Foto kendaraan",
        )
        .await?;
        append_report_image(
            &mut html,
            snapshot_dir,
            record.preferred_crop.as_deref(),
            "Crop plat",
        )
        .await?;
        push_report_text(&mut html, "</div></section>")?;
    }
    push_report_text(&mut html, "</body></html>")?;
    Ok(html)
}

#[utoipa::path(
    get,
    path = "/api/history/anomaly-report",
    params(AnomalyReportFilters),
    responses(
        (status = 200, description = "Standalone HTML EHSS report", content_type = "text/html"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 422, description = "Report exceeds size limit", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "History"
)]
pub async fn download_anomaly_report(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    axum::extract::Query(filters): axum::extract::Query<AnomalyReportFilters>,
) -> Result<axum::response::Response, AppError> {
    let count = anomaly_report_count(&state.db, &filters).await?;
    if count > MAX_REPORT_RECORDS {
        return Err(report_too_large());
    }
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT p.id, CAST(p.timestamp AS TEXT) AS timestamp, p.plate, c.name AS camera_name,
                p.snapshot_image, COALESCE(NULLIF(p.plate_crop, ''), p.plate_crop_original) AS preferred_crop
         FROM plate_reads p LEFT JOIN cameras c ON c.id = p.camera_id",
    );
    push_report_filters(&mut query, &filters, true);
    query.push(" ORDER BY p.timestamp DESC, p.id DESC");
    let records: Vec<AnomalyReportRecord> = query
        .build_query_as()
        .fetch_all(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

    let mut categories_query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT p.id, c.id, c.name, c.is_active
         FROM plate_reads p
         JOIN plate_read_anomalies a ON a.plate_read_id = p.id
         JOIN history_anomaly_categories c ON c.id = a.category_id",
    );
    push_report_filters(&mut categories_query, &filters, false);
    categories_query.push(" ORDER BY c.name COLLATE NOCASE");
    let category_rows: Vec<(i64, i64, String, bool)> = categories_query
        .build_query_as()
        .fetch_all(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let mut categories = std::collections::HashMap::<i64, Vec<AnomalyCategory>>::new();
    for (record_id, id, name, is_active) in category_rows {
        categories
            .entry(record_id)
            .or_default()
            .push(AnomalyCategory {
                id,
                name,
                is_active,
            });
    }
    let camera_label: Option<String> = if let Some(camera_id) = filters.camera_id {
        sqlx::query_scalar("SELECT name FROM cameras WHERE id = ?")
            .bind(camera_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
    } else {
        None
    };
    let category_label: Option<String> = if let Some(category_id) = filters.category_id {
        sqlx::query_scalar("SELECT name FROM history_anomaly_categories WHERE id = ?")
            .bind(category_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
    } else {
        None
    };
    let filter_summary =
        report_filter_summary(&filters, camera_label.as_deref(), category_label.as_deref());
    let html =
        render_anomaly_report(&records, &categories, &state.snapshot_dir, &filter_summary).await?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"ehss-anomaly-report.html\"",
            ),
        ],
        html,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::Instant,
    };

    use axum::http::StatusCode;
    use ed25519_dalek::{
        pkcs8::{spki::der::pem::LineEnding, EncodePrivateKey, EncodePublicKey},
        SigningKey,
    };
    use jsonwebtoken::{encode, Algorithm, DecodingKey, EncodingKey, Header};
    use sqlx::sqlite::SqlitePoolOptions;
    use tokio::sync::{broadcast, mpsc, watch};

    use crate::{
        backup::BackupManager,
        cameras::CameraSupervisor,
        models::{
            Claims, DetectionUpdate, GroupDisplayUpdate, PipelineConfig, PlateRead, TrafficWsEvent,
        },
        router,
        state::{AppState, JWT},
    };

    struct TestApp {
        base_url: String,
        token: String,
        operator_token: String,
        pool: sqlx::SqlitePool,
        server: tokio::task::JoinHandle<()>,
    }

    impl TestApp {
        async fn request(
            &self,
            method: &str,
            path: &str,
            body: Option<serde_json::Value>,
        ) -> reqwest::Response {
            self.request_as(&self.token, method, path, body).await
        }

        async fn request_as(
            &self,
            token: &str,
            method: &str,
            path: &str,
            body: Option<serde_json::Value>,
        ) -> reqwest::Response {
            let mut request = reqwest::Client::new()
                .request(
                    method.parse().unwrap(),
                    format!("{}{}", self.base_url, path),
                )
                .bearer_auth(token);
            if let Some(body) = body {
                request = request
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(body.to_string());
            }
            request.send().await.unwrap()
        }
    }

    async fn test_app() -> TestApp {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO users (username, password_hash, is_admin, must_change_password, role)
             VALUES ('anomaly_admin', 'test', 1, 0, 'admin')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO users (username, password_hash, is_admin, must_change_password, role)
             VALUES ('anomaly_operator', 'test', 0, 0, 'operator')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let signing_key = SigningKey::from_bytes(&[7; 32]);
        let private_pem = signing_key.to_pkcs8_pem(LineEnding::LF).unwrap();
        let public_pem = signing_key
            .verifying_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        let header = Header::new(Algorithm::EdDSA);
        let encoding_key = EncodingKey::from_ed_pem(private_pem.as_bytes()).unwrap();
        let decoding_key = DecodingKey::from_ed_pem(public_pem.as_bytes()).unwrap();
        let token = encode(
            &header,
            &Claims {
                sub: "anomaly_admin".to_string(),
                iat: 0,
                exp: 4_000_000_000,
                is_admin: true,
                role: "admin".to_string(),
                session_version: 0,
            },
            &encoding_key,
        )
        .unwrap();
        let operator_token = encode(
            &header,
            &Claims {
                sub: "anomaly_operator".to_string(),
                iat: 0,
                exp: 4_000_000_000,
                is_admin: false,
                role: "operator".to_string(),
                session_version: 0,
            },
            &encoding_key,
        )
        .unwrap();

        let (plate_tx, _) = broadcast::channel::<PlateRead>(1);
        let (detection_tx, _) = broadcast::channel::<DetectionUpdate>(1);
        let (display_tx, _) = broadcast::channel::<GroupDisplayUpdate>(1);
        let (traffic_tx, _) = broadcast::channel::<TrafficWsEvent>(1);
        let (frame_tx, _) = mpsc::channel(1);
        let (shutdown_tx, _) = broadcast::channel(1);
        let cameras = Arc::new(CameraSupervisor::new(frame_tx, shutdown_tx, vec![0; 32]));
        let (pipeline_config_tx, _) = watch::channel(PipelineConfig {
            trim_snapshots_mb: None,
            trim_history_days: None,
            min_confidence: 0.0,
            gate_enabled: false,
            webhook_enabled: false,
        });
        let state = AppState {
            db: pool.clone(),
            plate_tx,
            detection_tx,
            display_tx,
            traffic_tx,
            pipeline_config_tx,
            cameras,
            login_attempts: Arc::new(Mutex::new(HashMap::<String, (u32, Instant)>::new())),
            jwt: JWT {
                encoding_key,
                decoding_key,
                header,
            },
            encryption_key: vec![0; 32],
            snapshot_dir: std::env::temp_dir().to_string_lossy().into_owned(),
            backup: Arc::new(BackupManager::new(
                pool.clone(),
                std::env::temp_dir().to_string_lossy().into_owned(),
            )),
        };
        let app = router::build_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        TestApp {
            base_url: format!("http://{address}"),
            token,
            operator_token,
            pool,
            server,
        }
    }

    async fn response_json(response: reqwest::Response) -> serde_json::Value {
        serde_json::from_str(&response.text().await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn non_admin_can_list_but_cannot_manage_anomaly_categories() {
        let app = test_app().await;
        let list = app
            .request_as(&app.operator_token, "GET", "/api/anomaly-categories", None)
            .await;
        assert_eq!(list.status(), StatusCode::OK);
        let create = app
            .request_as(
                &app.operator_token,
                "POST",
                "/api/anomaly-categories",
                Some(serde_json::json!({ "name": "Lampu" })),
            )
            .await;
        assert_eq!(create.status(), StatusCode::FORBIDDEN);
        app.server.abort();
    }

    #[tokio::test]
    async fn create_category_trims_name_and_lists_active_category() {
        let app = test_app().await;
        let response = app
            .request(
                "POST",
                "/api/anomaly-categories",
                Some(serde_json::json!({ "name": "  Plat tertutup lampu  " })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let created = response_json(response).await;
        assert_eq!(created["name"], "Plat tertutup lampu");
        assert_eq!(created["is_active"], true);

        let response = app.request("GET", "/api/anomaly-categories", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response_json(response).await[0]["name"],
            "Plat tertutup lampu"
        );
        app.server.abort();
    }

    #[tokio::test]
    async fn create_category_rejects_case_insensitive_duplicates() {
        let app = test_app().await;
        let create = |name: &str| {
            app.request(
                "POST",
                "/api/anomaly-categories",
                Some(serde_json::json!({ "name": name })),
            )
        };
        assert_eq!(create("Lampu").await.status(), StatusCode::CREATED);
        assert_eq!(create("lampu").await.status(), StatusCode::BAD_REQUEST);
        app.server.abort();
    }

    #[tokio::test]
    async fn create_category_rejects_blank_and_overlong_names() {
        let app = test_app().await;
        for name in ["  ".to_string(), "x".repeat(81)] {
            let response = app
                .request(
                    "POST",
                    "/api/anomaly-categories",
                    Some(serde_json::json!({ "name": name })),
                )
                .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
        app.server.abort();
    }

    #[tokio::test]
    async fn deactivating_category_preserves_existing_history_marks() {
        let app = test_app().await;
        let response = app
            .request(
                "POST",
                "/api/anomaly-categories",
                Some(serde_json::json!({ "name": "Lampu" })),
            )
            .await;
        let category_id = response_json(response).await["id"].as_i64().unwrap();
        sqlx::query(
            "INSERT INTO plate_reads (plate, confidence, was_allowed) VALUES ('B1234XYZ', 0.9, 0)",
        )
        .execute(&app.pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (1, ?)")
            .bind(category_id)
            .execute(&app.pool)
            .await
            .unwrap();

        let response = app
            .request(
                "PATCH",
                &format!("/api/anomaly-categories/{category_id}"),
                Some(serde_json::json!({ "name": "Lampu terhalang", "is_active": false })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let updated = response_json(response).await;
        assert_eq!(updated["name"], "Lampu terhalang");
        assert_eq!(updated["is_active"], false);
        let marks: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_read_anomalies WHERE plate_read_id = 1 AND category_id = ?",
        )
        .bind(category_id)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(marks, 1);
        app.server.abort();
    }

    async fn create_category_id(app: &TestApp, name: &str) -> i64 {
        let response = app
            .request(
                "POST",
                "/api/anomaly-categories",
                Some(serde_json::json!({ "name": name })),
            )
            .await;
        response_json(response).await["id"].as_i64().unwrap()
    }

    async fn insert_history_read(
        app: &TestApp,
        plate: &str,
        is_correct: Option<bool>,
        corrected_plate: Option<&str>,
        verification_status: Option<&str>,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO plate_reads
             (plate, confidence, was_allowed, is_correct, corrected_plate, verification_status)
             VALUES (?, 0.9, 0, ?, ?, ?) RETURNING id",
        )
        .bind(plate)
        .bind(is_correct)
        .bind(corrected_plate)
        .bind(verification_status)
        .fetch_one(&app.pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn replacing_anomaly_marks_preserves_verification_state() {
        let app = test_app().await;
        let first = create_category_id(&app, "Lampu").await;
        let second = create_category_id(&app, "Kotor").await;
        let id = insert_history_read(
            &app,
            "B1234XYZ",
            Some(false),
            Some("B1234XYZ"),
            Some("CORRECTED"),
        )
        .await;
        let before: (Option<bool>, Option<String>, Option<String>, Option<String>) =
            sqlx::query_as(
                "SELECT is_correct, corrected_plate, verification_status, CAST(verified_at AS TEXT)
                 FROM plate_reads WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&app.pool)
            .await
            .unwrap();

        let response = app
            .request(
                "PUT",
                &format!("/api/history/{id}/anomalies"),
                Some(serde_json::json!({ "category_ids": [first, first, second] })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let categories = response_json(response).await;
        let mut category_ids = categories
            .as_array()
            .unwrap()
            .iter()
            .map(|category| category["id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        category_ids.sort_unstable();
        assert_eq!(category_ids, vec![first, second]);

        let after: (Option<bool>, Option<String>, Option<String>, Option<String>) = sqlx::query_as(
            "SELECT is_correct, corrected_plate, verification_status, CAST(verified_at AS TEXT)
                 FROM plate_reads WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(after, before);
        app.server.abort();
    }

    #[tokio::test]
    async fn history_category_filter_returns_only_matching_records_with_tags() {
        let app = test_app().await;
        let first_category = create_category_id(&app, "Lampu").await;
        let second_category = create_category_id(&app, "Kotor").await;
        let first_camera: i64 = sqlx::query_scalar(
            "INSERT INTO cameras (name, rtsp_url) VALUES ('Camera A', 'rtsp://a') RETURNING id",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        let second_camera: i64 = sqlx::query_scalar(
            "INSERT INTO cameras (name, rtsp_url) VALUES ('Camera B', 'rtsp://b') RETURNING id",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        let first_read = insert_history_read(
            &app,
            "B1234XYZ",
            Some(false),
            Some("B1234XYZ"),
            Some("CORRECTED"),
        )
        .await;
        let second_read = insert_history_read(&app, "D5678ABC", None, None, None).await;
        sqlx::query(
            "UPDATE plate_reads SET camera_id = ?, timestamp = '2026-12-21 12:00:00' WHERE id = ?",
        )
        .bind(first_camera)
        .bind(first_read)
        .execute(&app.pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE plate_reads SET camera_id = ?, timestamp = '2026-12-20 12:00:00' WHERE id = ?",
        )
        .bind(second_camera)
        .bind(second_read)
        .execute(&app.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?), (?, ?)",
        )
        .bind(first_read)
        .bind(first_category)
        .bind(second_read)
        .bind(second_category)
        .execute(&app.pool)
        .await
        .unwrap();

        let response = app
            .request(
                "GET",
                &format!("/api/history?anomaly_category_id={first_category}&camera_id={first_camera}&status=corrected&from=2026-12-21&to=2026-12-21"),
                None,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let history = response_json(response).await;
        assert_eq!(history["total"], 1);
        assert_eq!(history["items"][0]["id"], first_read);
        assert_eq!(
            history["items"][0]["anomaly_categories"][0]["id"],
            first_category
        );
        app.server.abort();
    }

    #[tokio::test]
    async fn history_all_anomalies_filter_excludes_unmarked_records() {
        let app = test_app().await;
        let category = create_category_id(&app, "Lampu").await;
        let marked = insert_history_read(&app, "B1234XYZ", None, None, None).await;
        let unmarked = insert_history_read(&app, "D5678ABC", None, None, None).await;
        sqlx::query("INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?)")
            .bind(marked)
            .bind(category)
            .execute(&app.pool)
            .await
            .unwrap();

        let response = app
            .request("GET", "/api/history?anomaly_category_id=0", None)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let history = response_json(response).await;
        assert_eq!(history["total"], 1);
        assert_eq!(history["items"][0]["id"], marked);
        assert_ne!(history["items"][0]["id"], unmarked);
        app.server.abort();
    }

    #[tokio::test]
    async fn verify_save_replaces_anomaly_marks_with_verification() {
        let app = test_app().await;
        let category = create_category_id(&app, "Lampu").await;
        let read_id = insert_history_read(&app, "B1234XYZ", None, None, None).await;

        let response = app
            .request(
                "PATCH",
                &format!("/api/history/{read_id}/verify"),
                Some(serde_json::json!({
                    "correct": false,
                    "corrected_plate": "B1235XYZ",
                    "anomaly_category_ids": [category]
                })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let saved = response_json(response).await;
        assert_eq!(saved["verification_status"], "CORRECTED");
        assert_eq!(saved["corrected_plate"], "B1235XYZ");

        let marked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_read_anomalies WHERE plate_read_id = ? AND category_id = ?",
        )
        .bind(read_id)
        .bind(category)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(marked, 1);
        app.server.abort();
    }

    #[tokio::test]
    async fn verify_save_marks_unchanged_plate_as_verified() {
        let app = test_app().await;
        let read_id = insert_history_read(&app, "B1234XYZ", None, None, None).await;

        let response = app
            .request(
                "PATCH",
                &format!("/api/history/{read_id}/verify"),
                Some(serde_json::json!({
                    "correct": false,
                    "corrected_plate": "B1234XYZ"
                })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let saved = response_json(response).await;
        assert_eq!(saved["verification_status"], "VERIFIED");
        assert_eq!(saved["is_correct"], true);
        assert!(saved["corrected_plate"].is_null());

        let evidence: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_correction_evidence WHERE plate_read_id = ?",
        )
        .bind(read_id)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(evidence, 0);
        app.server.abort();
    }

    #[tokio::test]
    async fn verify_save_can_mark_unverifiable_with_anomaly_marks() {
        let app = test_app().await;
        let category = create_category_id(&app, "Foto buram").await;
        let read_id = insert_history_read(&app, "B1234XYZ", None, None, None).await;

        let response = app
            .request(
                "PATCH",
                &format!("/api/history/{read_id}/verify"),
                Some(serde_json::json!({
                    "correct": false,
                    "corrected_plate": null,
                    "verification_status": "unverifiable",
                    "anomaly_category_ids": [category]
                })),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let saved = response_json(response).await;
        assert_eq!(saved["verification_status"], "UNVERIFIABLE");
        assert!(saved["is_correct"].is_null());

        let marked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_read_anomalies WHERE plate_read_id = ? AND category_id = ?",
        )
        .bind(read_id)
        .bind(category)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(marked, 1);
        app.server.abort();
    }

    #[tokio::test]
    async fn anomaly_report_summary_uses_all_report_filters_and_only_marked_records() {
        let app = test_app().await;
        let category = create_category_id(&app, "Lampu").await;
        let other_category = create_category_id(&app, "Kotor").await;
        let camera_id: i64 = sqlx::query_scalar(
            "INSERT INTO cameras (name, rtsp_url) VALUES ('Camera A', 'rtsp://a') RETURNING id",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        let matching = insert_history_read(&app, "B1234XYZ", None, None, None).await;
        let wrong_category = insert_history_read(&app, "B1234XYZ-OTHER", None, None, None).await;
        let unmarked = insert_history_read(&app, "B1234XYZ", None, None, None).await;
        for id in [matching, wrong_category, unmarked] {
            sqlx::query(
                "UPDATE plate_reads SET camera_id = ?, timestamp = '2026-12-21 12:00:00' WHERE id = ?",
            )
            .bind(camera_id)
            .bind(id)
            .execute(&app.pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?), (?, ?)",
        )
        .bind(matching)
        .bind(category)
        .bind(wrong_category)
        .bind(other_category)
        .execute(&app.pool)
        .await
        .unwrap();

        let response = app
            .request(
                "GET",
                &format!(
                    "/api/history/anomaly-report/summary?from=2026-12-21&to=2026-12-21&camera_id={camera_id}&category_id={category}&plate=B1234XYZ"
                ),
                None,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response_json(response).await["count"], 1);
        app.server.abort();
    }

    #[tokio::test]
    async fn anomaly_report_is_standalone_escaped_and_includes_all_matching_records() {
        let app = test_app().await;
        let category = create_category_id(&app, "<script>x</script>").await;
        let other_category = create_category_id(&app, "Tambahan").await;
        let first =
            insert_history_read(&app, "<img src=x onerror=alert(1)>", None, None, None).await;
        let second = insert_history_read(&app, "D5678ABC", None, None, None).await;
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let first_frame = format!("report-{suffix}-frame.webp");
        let first_crop = format!("report-{suffix}-crop.webp");
        let second_original = format!("report-{suffix}-original.webp");
        std::fs::write(std::env::temp_dir().join(&first_frame), b"full frame bytes").unwrap();
        std::fs::write(
            std::env::temp_dir().join(&first_crop),
            b"preferred crop bytes",
        )
        .unwrap();
        std::fs::write(
            std::env::temp_dir().join(&second_original),
            b"fallback crop bytes",
        )
        .unwrap();
        sqlx::query("UPDATE plate_reads SET snapshot_image = ?, plate_crop = ? WHERE id = ?")
            .bind(&first_frame)
            .bind(&first_crop)
            .bind(first)
            .execute(&app.pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE plate_reads SET snapshot_image = ?, plate_crop_original = ? WHERE id = ?",
        )
        .bind(&first_frame)
        .bind(&second_original)
        .bind(second)
        .execute(&app.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plate_read_anomalies (plate_read_id, category_id)
             VALUES (?, ?), (?, ?), (?, ?)",
        )
        .bind(first)
        .bind(category)
        .bind(first)
        .bind(other_category)
        .bind(second)
        .bind(category)
        .execute(&app.pool)
        .await
        .unwrap();

        let response = app
            .request(
                "GET",
                &format!("/api/history/anomaly-report?category_id={category}"),
                None,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()[reqwest::header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        assert_eq!(
            response.headers()[reqwest::header::CONTENT_DISPOSITION],
            "attachment; filename=\"ehss-anomaly-report.html\""
        );
        let html = response.text().await.unwrap();
        assert!(html.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(html.contains("Tambahan"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(!html.contains("<script>x</script>"));
        assert!(html.contains("D5678ABC"));
        assert!(html.contains("ZnVsbCBmcmFtZSBieXRlcw=="));
        assert!(html.contains("cHJlZmVycmVkIGNyb3AgYnl0ZXM="));
        assert!(html.contains("ZmFsbGJhY2sgY3JvcCBieXRlcw=="));
        assert!(html.contains("Filter: Kategori: &lt;script&gt;x&lt;/script&gt;"));
        for filename in [first_frame, first_crop, second_original] {
            let _ = std::fs::remove_file(std::env::temp_dir().join(filename));
        }
        app.server.abort();
    }

    #[tokio::test]
    async fn anomaly_report_uses_placeholders_for_invalid_and_missing_images() {
        let app = test_app().await;
        let category = create_category_id(&app, "Foto hilang").await;
        let id = insert_history_read(&app, "B1234XYZ", None, None, None).await;
        sqlx::query(
            "UPDATE plate_reads SET snapshot_image = '../secret.webp', plate_crop = 'missing.webp' WHERE id = ?",
        )
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?)")
            .bind(id)
            .bind(category)
            .execute(&app.pool)
            .await
            .unwrap();

        let response = app
            .request("GET", "/api/history/anomaly-report", None)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.text().await.unwrap();
        assert_eq!(html.matches("Foto tidak tersedia").count(), 2);
        app.server.abort();
    }

    #[tokio::test]
    async fn history_confidence_range_is_inclusive() {
        let app = test_app().await;
        let mut ids = Vec::new();
        for (plate, confidence) in [
            ("B1000AAA", 0.79_f64),
            ("B1001AAA", 0.80),
            ("B1002AAA", 0.95),
            ("B1003AAA", 0.96),
        ] {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO plate_reads (plate, confidence, was_allowed) VALUES (?, ?, 0) RETURNING id",
            )
            .bind(plate)
            .bind(confidence)
            .fetch_one(&app.pool)
            .await
            .unwrap();
            ids.push(id);
        }

        let response = app
            .request(
                "GET",
                "/api/history?min_confidence=0.8&max_confidence=0.95&per_page=100",
                None,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let history = response_json(response).await;
        assert_eq!(history["total"], 2);
        let returned = history["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        assert!(returned.contains(&ids[1]));
        assert!(returned.contains(&ids[2]));
        app.server.abort();
    }

    #[tokio::test]
    async fn anomaly_report_rejects_output_over_25_mib() {
        let app = test_app().await;
        let category = create_category_id(&app, "Berukuran besar").await;
        let id = insert_history_read(&app, "B1234XYZ", None, None, None).await;
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let filename = format!("report-{suffix}-large.webp");
        let path = std::env::temp_dir().join(&filename);
        std::fs::File::create(&path)
            .unwrap()
            .set_len(20 * 1024 * 1024)
            .unwrap();
        sqlx::query("UPDATE plate_reads SET snapshot_image = ? WHERE id = ?")
            .bind(&filename)
            .bind(id)
            .execute(&app.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO plate_read_anomalies (plate_read_id, category_id) VALUES (?, ?)")
            .bind(id)
            .bind(category)
            .execute(&app.pool)
            .await
            .unwrap();

        let response = app
            .request("GET", "/api/history/anomaly-report", None)
            .await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(response.text().await.unwrap().contains("persempit filter"));
        let _ = std::fs::remove_file(path);
        app.server.abort();
    }

    #[test]
    fn report_image_compression_caps_large_images() {
        let source = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            1800,
            1200,
            image::Rgb([120, 130, 140]),
        ));
        let bytes = webp::Encoder::from_image(&source)
            .unwrap()
            .encode(90.0)
            .to_vec();
        let compressed = super::compress_report_image(&bytes).unwrap();
        let decoded = image::load_from_memory(&compressed).unwrap();
        assert!(decoded.width() <= 1280 && decoded.height() <= 1280);
    }
}
