use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use utoipa::{IntoParams, ToSchema};

use crate::{
    error::{AppError, AppErrorResponse},
    models::{User, VerificationStatus},
    state::AppState,
    traffic::detector::VehicleClass,
};

#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
pub struct TrafficPeriodQuery {
    /// Tanggal/waktu awal. Tanggal YYYY-MM-DD bersifat inklusif.
    pub from: Option<String>,
    /// Tanggal/waktu akhir. Tanggal YYYY-MM-DD mencakup seluruh hari.
    pub to: Option<String>,
    /// Filter ID kamera.
    pub camera_id: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
pub struct TrafficCrossingsQuery {
    /// Tanggal/waktu awal. Tanggal YYYY-MM-DD bersifat inklusif.
    pub from: Option<String>,
    /// Tanggal/waktu akhir. Tanggal YYYY-MM-DD mencakup seluruh hari.
    pub to: Option<String>,
    /// Filter ID kamera.
    pub camera_id: Option<String>,
    /// Filter jenis efektif kendaraan.
    pub vehicle_class: Option<String>,
    /// Filter status: unverified, verified, corrected, atau unverifiable.
    pub status: Option<String>,
    /// Jumlah baris, maksimal 500.
    pub limit: Option<String>,
    /// Offset baris.
    pub offset: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TrafficAdjustmentPayload {
    pub amount: f64,
    /// opening_balance atau correction.
    pub kind: String,
    pub reason: String,
    pub effective_at: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct VerifyTrafficCrossingPayload {
    /// true = jenis detektor benar, false = isi corrected_vehicle_class.
    pub correct: bool,
    pub corrected_vehicle_class: Option<String>,
    /// Setel unverifiable bila evidence tidak cukup untuk menilai jenis kendaraan.
    pub verification_status: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficCameraTotal {
    pub camera_id: Option<i64>,
    pub camera_name: Option<String>,
    pub entries: i64,
    pub exits: i64,
    pub total: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficVehicleClassTotal {
    pub vehicle_class: String,
    pub entries: i64,
    pub exits: i64,
    pub total: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficSummaryResponse {
    pub from: String,
    pub to: String,
    pub current_balance: f64,
    pub opening_balance: f64,
    /// Koreksi yang sudah diterapkan pada current_balance.
    pub corrections: f64,
    /// Koreksi yang efektif pada periode yang dipilih.
    pub period_corrections: f64,
    /// Total periode terpilih.
    pub entries: i64,
    pub exits: i64,
    pub total: i64,
    pub current_entries: i64,
    pub current_exits: i64,
    pub cameras: Vec<TrafficCameraTotal>,
    pub vehicle_classes: Vec<TrafficVehicleClassTotal>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficCrossingResponse {
    pub id: i64,
    pub camera_id: Option<i64>,
    pub camera_name: Option<String>,
    pub plate_read_id: Option<i64>,
    pub occurred_at: String,
    pub direction: String,
    /// Kelas asli dari detektor; tidak pernah ditimpa koreksi.
    pub vehicle_class: String,
    /// Kelas yang dipakai laporan, memilih koreksi bila tersedia.
    pub effective_vehicle_class: String,
    pub corrected_vehicle_class: Option<String>,
    pub is_correct: Option<bool>,
    pub verification_status: Option<String>,
    pub verified_at: Option<String>,
    pub detector_confidence: f64,
    pub bbox: String,
    pub plate: Option<String>,
    pub evidence_path: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficCrossingsResponse {
    pub items: Vec<TrafficCrossingResponse>,
    pub total: i64,
    pub limit: u64,
    pub offset: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficAdjustmentResponse {
    pub id: i64,
    pub amount: f64,
    pub kind: String,
    pub reason: String,
    pub effective_at: String,
    pub actor_user_id: Option<i64>,
    pub created_at: String,
}

fn parse_datetime(value: &str, end_of_day: bool) -> Result<DateTime<Utc>, AppError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(AppError::bad_request(
            "Tanggal/waktu traffic tidak boleh kosong",
        ));
    }

    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let naive = if end_of_day {
            date.and_hms_nano_opt(23, 59, 59, 999_999_999)
        } else {
            date.and_hms_opt(0, 0, 0)
        }
        .ok_or_else(|| AppError::bad_request("Tanggal traffic tidak valid"))?;
        return Ok(Utc.from_utc_datetime(&naive));
    }

    DateTime::parse_from_rfc3339(value)
        .map(|date| date.with_timezone(&Utc))
        .map_err(|_| AppError::bad_request("Tanggal traffic harus YYYY-MM-DD atau RFC3339"))
}

fn parse_query_range(
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(DateTime<Utc>, DateTime<Utc>), AppError> {
    let now = Utc::now();
    let today = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| AppError::internal("Gagal menentukan awal hari"))?;
    let from = from
        .map(|value| parse_datetime(value, false))
        .transpose()?
        .unwrap_or_else(|| Utc.from_utc_datetime(&today));
    let to = to
        .map(|value| parse_datetime(value, true))
        .transpose()?
        .unwrap_or(now);
    if from > to {
        return Err(AppError::bad_request("Rentang tanggal traffic tidak valid"));
    }
    Ok((from, to))
}

fn parse_camera_id(value: Option<&str>) -> Result<Option<i64>, AppError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let id = value
        .parse::<i64>()
        .map_err(|_| AppError::bad_request("ID kamera tidak valid"))?;
    if id <= 0 {
        return Err(AppError::bad_request("ID kamera tidak valid"));
    }
    Ok(Some(id))
}

async fn validate_camera_id(pool: &SqlitePool, camera_id: Option<i64>) -> Result<(), AppError> {
    let Some(camera_id) = camera_id else {
        return Ok(());
    };
    let exists: i64 = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM cameras WHERE id = ?)")
        .bind(camera_id)
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if exists == 0 {
        return Err(AppError::bad_request("Kamera tidak ditemukan"));
    }
    Ok(())
}

fn effective_vehicle_class<'a>(raw: &'a str, corrected: Option<&'a str>) -> &'a str {
    corrected
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(raw)
}

fn parse_vehicle_class(value: &str) -> Result<VehicleClass, AppError> {
    VehicleClass::parse(value).ok_or_else(|| AppError::bad_request("Jenis kendaraan tidak valid"))
}

fn parse_review_filter(value: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let value = value.to_ascii_lowercase();
    if matches!(
        value.as_str(),
        "unverified" | "verified" | "corrected" | "unverifiable"
    ) {
        Ok(Some(value))
    } else {
        Err(AppError::bad_request(
            "Status verifikasi traffic tidak valid",
        ))
    }
}

struct VehicleReviewUpdate {
    is_correct: Option<bool>,
    corrected_vehicle_class: Option<String>,
    status: VerificationStatus,
}

fn review_update(
    raw: &str,
    payload: &VerifyTrafficCrossingPayload,
) -> Result<VehicleReviewUpdate, AppError> {
    let requested_status = match payload.verification_status.as_deref() {
        Some(value) => Some(
            VerificationStatus::parse(value)
                .ok_or_else(|| AppError::bad_request("Status verifikasi traffic tidak valid"))?,
        ),
        None => None,
    };
    if requested_status == Some(VerificationStatus::Unverifiable) {
        return Ok(VehicleReviewUpdate {
            is_correct: None,
            corrected_vehicle_class: None,
            status: VerificationStatus::Unverifiable,
        });
    }

    let corrected = if payload.correct {
        None
    } else {
        let value = payload
            .corrected_vehicle_class
            .as_deref()
            .ok_or_else(|| AppError::bad_request("Pilih jenis kendaraan yang benar"))?;
        Some(parse_vehicle_class(value)?.as_db_value().to_string())
    };
    let unchanged = !payload.correct && corrected.as_deref() == Some(raw);
    let correct = payload.correct || unchanged;
    Ok(VehicleReviewUpdate {
        is_correct: Some(correct),
        corrected_vehicle_class: if unchanged { None } else { corrected },
        status: if correct {
            VerificationStatus::Verified
        } else {
            VerificationStatus::Corrected
        },
    })
}

fn parse_adjustment_kind(value: &str) -> Result<&'static str, AppError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "opening_balance" => Ok("opening_balance"),
        "correction" => Ok("correction"),
        _ => Err(AppError::bad_request(
            "Jenis penyesuaian harus opening_balance atau correction",
        )),
    }
}

fn validate_adjustment_reason(value: &str) -> Result<String, AppError> {
    let reason = value.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(AppError::bad_request(
            "Alasan penyesuaian wajib diisi dan maksimal 500 karakter",
        ));
    }
    Ok(reason.to_string())
}

fn require_admin(user: &User) -> Result<(), AppError> {
    if user.role_enum().is_admin() {
        Ok(())
    } else {
        Err(AppError::forbidden("Admin privileges required"))
    }
}

async fn period_totals(
    pool: &SqlitePool,
    from: &str,
    to: &str,
    camera_id: Option<i64>,
) -> Result<(i64, i64), AppError> {
    sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN direction = 'entry' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings
         WHERE occurred_at >= ? AND occurred_at <= ?
           AND (? IS NULL OR camera_id = ?)",
    )
    .bind(from)
    .bind(to)
    .bind(camera_id)
    .bind(camera_id)
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

async fn period_corrections(pool: &SqlitePool, from: &str, to: &str) -> Result<f64, AppError> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount), 0.0)
         FROM traffic_balance_adjustments
         WHERE kind = 'correction' AND effective_at >= ? AND effective_at <= ?",
    )
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

async fn current_balance_for_scope(
    pool: &SqlitePool,
    group_id: Option<i64>,
) -> Result<(f64, f64, i64, i64), AppError> {
    let now = Utc::now().to_rfc3339();
    // shortcut: balance adjustments are area-wide while this is the sole traffic group; add group_id before independent group balances are needed.
    let opening: Option<(f64, String)> = sqlx::query_as(
        "SELECT amount, effective_at
         FROM traffic_balance_adjustments
         WHERE kind = 'opening_balance' AND effective_at <= ?
         ORDER BY effective_at DESC, id DESC
         LIMIT 1",
    )
    .bind(&now)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let opening_balance = opening.as_ref().map(|(amount, _)| *amount).unwrap_or(0.0);
    let cutoff = opening
        .as_ref()
        .map(|(_, effective_at)| effective_at.clone());

    let (entries, exits): (i64, i64) = if let Some(group_id) = group_id {
        sqlx::query_as(
            "SELECT
                COALESCE(SUM(CASE WHEN tc.direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tc.direction = 'exit' THEN 1 ELSE 0 END), 0)
             FROM traffic_crossings tc
             JOIN camera_group_members gm ON gm.camera_id = tc.camera_id
             WHERE gm.group_id = ? AND tc.occurred_at <= ?
               AND (? IS NULL OR tc.occurred_at > ?)",
        )
        .bind(group_id)
        .bind(&now)
        .bind(&cutoff)
        .bind(&cutoff)
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    } else {
        sqlx::query_as(
            "SELECT
                COALESCE(SUM(CASE WHEN direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN direction = 'exit' THEN 1 ELSE 0 END), 0)
             FROM traffic_crossings
             WHERE occurred_at <= ?
               AND (? IS NULL OR occurred_at > ?)",
        )
        .bind(&now)
        .bind(&cutoff)
        .bind(&cutoff)
        .fetch_one(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    };

    let corrections: f64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount), 0.0)
         FROM traffic_balance_adjustments
         WHERE kind = 'correction' AND effective_at <= ?
           AND (? IS NULL OR effective_at > ?)",
    )
    .bind(&now)
    .bind(&cutoff)
    .bind(&cutoff)
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    Ok((
        opening_balance + entries as f64 - exits as f64 + corrections,
        corrections,
        entries,
        exits,
    ))
}

async fn current_balance(pool: &SqlitePool) -> Result<(f64, f64, i64, i64), AppError> {
    current_balance_for_scope(pool, None).await
}

pub(crate) async fn current_balance_for_group(
    pool: &SqlitePool,
    group_id: i64,
) -> Result<(f64, f64, i64, i64), AppError> {
    current_balance_for_scope(pool, Some(group_id)).await
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TrafficDisplaySummary {
    pub group_name: String,
    pub group_slug: String,
    pub from: String,
    pub to: String,
    pub current_balance: f64,
    pub entries: i64,
    pub exits: i64,
    pub total: i64,
    pub cameras: Vec<TrafficCameraTotal>,
    pub vehicle_classes: Vec<TrafficVehicleClassTotal>,
}

pub(crate) async fn traffic_display_summary(
    pool: &SqlitePool,
    group_id: i64,
    group_name: String,
    group_slug: String,
) -> Result<TrafficDisplaySummary, AppError> {
    let (from, to) = parse_query_range(None, None)?;
    let from_text = from.to_rfc3339();
    let to_text = to.to_rfc3339();
    let (entries, exits): (i64, i64) = sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN tc.direction = 'entry' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN tc.direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings tc
         JOIN camera_group_members gm ON gm.camera_id = tc.camera_id
         WHERE gm.group_id = ? AND tc.occurred_at >= ? AND tc.occurred_at <= ?",
    )
    .bind(group_id)
    .bind(&from_text)
    .bind(&to_text)
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let camera_rows: Vec<(i64, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT tc.camera_id, c.name,
                COALESCE(SUM(CASE WHEN tc.direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tc.direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings tc
         JOIN camera_group_members gm ON gm.camera_id = tc.camera_id
         LEFT JOIN cameras c ON c.id = tc.camera_id
         WHERE gm.group_id = ? AND tc.occurred_at >= ? AND tc.occurred_at <= ?
         GROUP BY tc.camera_id, c.name
         ORDER BY tc.camera_id",
    )
    .bind(group_id)
    .bind(&from_text)
    .bind(&to_text)
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let cameras = camera_rows
        .into_iter()
        .map(
            |(camera_id, camera_name, entries, exits)| TrafficCameraTotal {
                camera_id: Some(camera_id),
                camera_name,
                entries,
                exits,
                total: entries + exits,
            },
        )
        .collect();

    let class_rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT COALESCE(tc.corrected_vehicle_class, tc.vehicle_class),
                COALESCE(SUM(CASE WHEN tc.direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tc.direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings tc
         JOIN camera_group_members gm ON gm.camera_id = tc.camera_id
         WHERE gm.group_id = ? AND tc.occurred_at >= ? AND tc.occurred_at <= ?
         GROUP BY COALESCE(tc.corrected_vehicle_class, tc.vehicle_class)
         ORDER BY COALESCE(tc.corrected_vehicle_class, tc.vehicle_class)",
    )
    .bind(group_id)
    .bind(&from_text)
    .bind(&to_text)
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let vehicle_classes = class_rows
        .into_iter()
        .map(|(vehicle_class, entries, exits)| TrafficVehicleClassTotal {
            vehicle_class,
            entries,
            exits,
            total: entries + exits,
        })
        .collect();

    let (current_balance, _, _, _) = current_balance_for_group(pool, group_id).await?;
    Ok(TrafficDisplaySummary {
        group_name,
        group_slug,
        from: from_text,
        to: to_text,
        current_balance,
        entries,
        exits,
        total: entries + exits,
        cameras,
        vehicle_classes,
    })
}

#[utoipa::path(
    get,
    path = "/api/traffic/summary",
    params(TrafficPeriodQuery),
    responses(
        (status = 200, description = "Ringkasan traffic dan saldo", body = TrafficSummaryResponse),
        (status = 400, description = "Filter tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Traffic"
)]
pub async fn get_traffic_summary(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<TrafficPeriodQuery>,
) -> Result<Json<TrafficSummaryResponse>, AppError> {
    let camera_id = parse_camera_id(params.camera_id.as_deref())?;
    validate_camera_id(&state.db, camera_id).await?;
    let (from, to) = parse_query_range(params.from.as_deref(), params.to.as_deref())?;
    let from_text = from.to_rfc3339();
    let to_text = to.to_rfc3339();

    let (entries, exits) = period_totals(&state.db, &from_text, &to_text, camera_id).await?;
    let corrections_for_period = period_corrections(&state.db, &from_text, &to_text).await?;
    // Opening balances and corrections are area-wide; a camera filter only affects
    // the selected-period totals and must not change the displayed area balance.
    let (current_balance, corrections, current_entries, current_exits) =
        current_balance(&state.db).await?;

    let camera_rows: Vec<(Option<i64>, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT tc.camera_id, c.name,
                COALESCE(SUM(CASE WHEN tc.direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tc.direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings tc
         LEFT JOIN cameras c ON c.id = tc.camera_id
         WHERE tc.occurred_at >= ? AND tc.occurred_at <= ?
           AND (? IS NULL OR tc.camera_id = ?)
         GROUP BY tc.camera_id, c.name
         ORDER BY tc.camera_id",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let cameras = camera_rows
        .into_iter()
        .map(
            |(camera_id, camera_name, entries, exits)| TrafficCameraTotal {
                camera_id,
                camera_name,
                entries,
                exits,
                total: entries + exits,
            },
        )
        .collect();

    let class_rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT COALESCE(corrected_vehicle_class, vehicle_class),
                COALESCE(SUM(CASE WHEN direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings
         WHERE occurred_at >= ? AND occurred_at <= ?
           AND (? IS NULL OR camera_id = ?)
         GROUP BY COALESCE(corrected_vehicle_class, vehicle_class)
         ORDER BY COALESCE(corrected_vehicle_class, vehicle_class)",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let vehicle_classes = class_rows
        .into_iter()
        .map(|(vehicle_class, entries, exits)| TrafficVehicleClassTotal {
            vehicle_class,
            entries,
            exits,
            total: entries + exits,
        })
        .collect();

    Ok(Json(TrafficSummaryResponse {
        from: from_text,
        to: to_text,
        current_balance,
        opening_balance: current_balance - current_entries as f64 + current_exits as f64
            - corrections,
        corrections,
        period_corrections: corrections_for_period,
        entries,
        exits,
        total: entries + exits,
        current_entries,
        current_exits,
        cameras,
        vehicle_classes,
    }))
}

type TrafficCrossingRow = (
    i64,
    Option<i64>,
    Option<String>,
    Option<i64>,
    String,
    String,
    String,
    Option<String>,
    Option<bool>,
    Option<String>,
    Option<String>,
    f64,
    String,
    Option<String>,
    Option<String>,
    String,
);

fn traffic_crossing_response(row: TrafficCrossingRow) -> TrafficCrossingResponse {
    let (
        id,
        camera_id,
        camera_name,
        plate_read_id,
        occurred_at,
        direction,
        vehicle_class,
        corrected_vehicle_class,
        is_correct,
        verification_status,
        verified_at,
        detector_confidence,
        bbox,
        plate,
        evidence_path,
        created_at,
    ) = row;
    let effective_vehicle_class =
        effective_vehicle_class(&vehicle_class, corrected_vehicle_class.as_deref()).to_string();
    TrafficCrossingResponse {
        id,
        camera_id,
        camera_name,
        plate_read_id,
        occurred_at,
        direction,
        vehicle_class,
        effective_vehicle_class,
        corrected_vehicle_class,
        is_correct,
        verification_status,
        verified_at,
        detector_confidence,
        bbox,
        plate,
        evidence_path,
        created_at,
    }
}

async fn fetch_traffic_crossing(
    pool: &SqlitePool,
    id: i64,
) -> Result<Option<TrafficCrossingResponse>, AppError> {
    sqlx::query_as::<_, TrafficCrossingRow>(
        "SELECT tc.id, tc.camera_id, c.name, tc.plate_read_id, tc.occurred_at,
                tc.direction, tc.vehicle_class, tc.corrected_vehicle_class, tc.is_correct,
                tc.verification_status, tc.verified_at, tc.detector_confidence, tc.bbox,
                tc.plate, tc.evidence_path, tc.created_at
         FROM traffic_crossings tc
         LEFT JOIN cameras c ON c.id = tc.camera_id
         WHERE tc.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map(|row| row.map(traffic_crossing_response))
    .map_err(|error| AppError::internal(error.to_string()))
}

#[utoipa::path(
    get,
    path = "/api/traffic/crossings",
    params(TrafficCrossingsQuery),
    responses(
        (status = 200, description = "Riwayat crossing traffic", body = TrafficCrossingsResponse),
        (status = 400, description = "Filter tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Traffic"
)]
pub async fn get_traffic_crossings(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Query(params): Query<TrafficCrossingsQuery>,
) -> Result<Json<TrafficCrossingsResponse>, AppError> {
    let camera_id = parse_camera_id(params.camera_id.as_deref())?;
    let status = parse_review_filter(params.status.as_deref())?;
    let vehicle_class = params
        .vehicle_class
        .as_deref()
        .map(parse_vehicle_class)
        .transpose()?
        .map(|class| class.as_db_value().to_string());
    validate_camera_id(&state.db, camera_id).await?;
    let (from, to) = parse_query_range(params.from.as_deref(), params.to.as_deref())?;
    let limit = params
        .limit
        .as_deref()
        .unwrap_or("100")
        .parse::<u64>()
        .map_err(|_| AppError::bad_request("Limit traffic tidak valid"))?;
    let offset = params
        .offset
        .as_deref()
        .unwrap_or("0")
        .parse::<u64>()
        .map_err(|_| AppError::bad_request("Offset traffic tidak valid"))?;
    if !(1..=500).contains(&limit) {
        return Err(AppError::bad_request("Limit traffic harus 1-500"));
    }
    let offset_i64 =
        i64::try_from(offset).map_err(|_| AppError::bad_request("Offset traffic terlalu besar"))?;
    let from_text = from.to_rfc3339();
    let to_text = to.to_rfc3339();
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM traffic_crossings
         WHERE occurred_at >= ? AND occurred_at <= ?
           AND (? IS NULL OR camera_id = ?)
           AND (? IS NULL OR COALESCE(corrected_vehicle_class, vehicle_class) = ?)
           AND (
                ? IS NULL OR CASE ?
                    WHEN 'unverified' THEN verification_status IS NULL AND is_correct IS NULL
                    WHEN 'verified' THEN verification_status = 'VERIFIED'
                    WHEN 'corrected' THEN verification_status = 'CORRECTED'
                    WHEN 'unverifiable' THEN verification_status = 'UNVERIFIABLE'
                    ELSE 0
                END
           )",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .bind(vehicle_class.as_deref())
    .bind(vehicle_class.as_deref())
    .bind(status.as_deref())
    .bind(status.as_deref())
    .fetch_one(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let rows: Vec<TrafficCrossingRow> = sqlx::query_as(
        "SELECT tc.id, tc.camera_id, c.name, tc.plate_read_id, tc.occurred_at,
                tc.direction, tc.vehicle_class, tc.corrected_vehicle_class, tc.is_correct,
                tc.verification_status, tc.verified_at, tc.detector_confidence, tc.bbox,
                tc.plate, tc.evidence_path, tc.created_at
         FROM traffic_crossings tc
         LEFT JOIN cameras c ON c.id = tc.camera_id
         WHERE tc.occurred_at >= ? AND tc.occurred_at <= ?
           AND (? IS NULL OR tc.camera_id = ?)
           AND (? IS NULL OR COALESCE(tc.corrected_vehicle_class, tc.vehicle_class) = ?)
           AND (
                ? IS NULL OR CASE ?
                    WHEN 'unverified' THEN tc.verification_status IS NULL AND tc.is_correct IS NULL
                    WHEN 'verified' THEN tc.verification_status = 'VERIFIED'
                    WHEN 'corrected' THEN tc.verification_status = 'CORRECTED'
                    WHEN 'unverifiable' THEN tc.verification_status = 'UNVERIFIABLE'
                    ELSE 0
                END
           )
         ORDER BY tc.occurred_at DESC, tc.id DESC
         LIMIT ? OFFSET ?",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .bind(vehicle_class.as_deref())
    .bind(vehicle_class.as_deref())
    .bind(status.as_deref())
    .bind(status.as_deref())
    .bind(i64::try_from(limit).unwrap_or(500))
    .bind(offset_i64)
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    Ok(Json(TrafficCrossingsResponse {
        items: rows.into_iter().map(traffic_crossing_response).collect(),
        total,
        limit,
        offset,
    }))
}

#[utoipa::path(
    patch,
    path = "/api/traffic/crossings/{id}/verify",
    params(("id" = i64, Path, description = "Id crossing traffic")),
    request_body = VerifyTrafficCrossingPayload,
    responses(
        (status = 200, description = "Hasil verifikasi kendaraan tersimpan", body = TrafficCrossingResponse),
        (status = 400, description = "Payload tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Crossing tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Traffic"
)]
pub async fn verify_traffic_crossing(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<VerifyTrafficCrossingPayload>,
) -> Result<Json<TrafficCrossingResponse>, AppError> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT vehicle_class FROM traffic_crossings WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    let raw = raw.ok_or_else(|| AppError::not_found("Crossing traffic tidak ditemukan"))?;

    let update = review_update(&raw, &payload)?;
    sqlx::query(
        "UPDATE traffic_crossings
         SET is_correct = ?,
             corrected_vehicle_class = ?,
             verification_status = ?,
             verified_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(update.is_correct)
    .bind(update.corrected_vehicle_class)
    .bind(update.status.as_db_value())
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let crossing = fetch_traffic_crossing(&state.db, id)
        .await?
        .ok_or_else(|| AppError::not_found("Crossing traffic tidak ditemukan"))?;
    Ok(Json(crossing))
}

#[utoipa::path(
    post,
    path = "/api/traffic/adjustments",
    request_body = TrafficAdjustmentPayload,
    responses(
        (status = 201, description = "Penyesuaian saldo dibuat", body = TrafficAdjustmentResponse),
        (status = 400, description = "Payload tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Traffic"
)]
pub async fn create_traffic_adjustment(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    Json(payload): Json<TrafficAdjustmentPayload>,
) -> Result<(StatusCode, Json<TrafficAdjustmentResponse>), AppError> {
    require_admin(&user)?;
    let kind = parse_adjustment_kind(&payload.kind)?;
    if !payload.amount.is_finite() {
        return Err(AppError::bad_request(
            "Amount penyesuaian harus berupa angka valid",
        ));
    }
    if kind == "opening_balance" && payload.amount < 0.0 {
        return Err(AppError::bad_request("Opening balance tidak boleh negatif"));
    }
    let reason = validate_adjustment_reason(&payload.reason)?;
    let effective_at = parse_datetime(&payload.effective_at, false)?.to_rfc3339();
    let actor_user_id = user.id;

    let row: (i64, f64, String, String, String, Option<i64>, String) = sqlx::query_as(
        "INSERT INTO traffic_balance_adjustments
             (amount, kind, reason, effective_at, actor_user_id)
         VALUES (?, ?, ?, ?, ?)
         RETURNING id, amount, kind, reason, effective_at, actor_user_id, created_at",
    )
    .bind(payload.amount)
    .bind(kind)
    .bind(reason)
    .bind(&effective_at)
    .bind(actor_user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    Ok((
        StatusCode::CREATED,
        Json(TrafficAdjustmentResponse {
            id: row.0,
            amount: row.1,
            kind: row.2,
            reason: row.3,
            effective_at: row.4,
            actor_user_id: row.5,
            created_at: row.6,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        VerifyTrafficCrossingPayload, current_balance, current_balance_for_group,
        effective_vehicle_class, parse_adjustment_kind, parse_query_range, require_admin,
        review_update, traffic_display_summary, validate_adjustment_reason,
    };
    use crate::models::{User, VerificationStatus};
    use chrono::{Duration, Utc};
    use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

    #[test]
    fn corrected_vehicle_class_is_used_for_reporting() {
        assert_eq!(effective_vehicle_class("car", Some("truck")), "truck");
        assert_eq!(effective_vehicle_class("car", None), "car");
    }

    #[test]
    fn vehicle_review_payload_produces_a_corrected_label() {
        let update = review_update(
            "car",
            &VerifyTrafficCrossingPayload {
                correct: false,
                corrected_vehicle_class: Some("truck".to_string()),
                verification_status: None,
            },
        )
        .unwrap();
        assert_eq!(update.is_correct, Some(false));
        assert_eq!(update.corrected_vehicle_class.as_deref(), Some("truck"));
        assert_eq!(update.status, VerificationStatus::Corrected);
    }

    #[test]
    fn vehicle_review_payload_can_mark_evidence_unverifiable() {
        let update = review_update(
            "car",
            &VerifyTrafficCrossingPayload {
                correct: false,
                corrected_vehicle_class: None,
                verification_status: Some("unverifiable".to_string()),
            },
        )
        .unwrap();
        assert_eq!(update.is_correct, None);
        assert_eq!(update.corrected_vehicle_class, None);
        assert_eq!(update.status, VerificationStatus::Unverifiable);
    }

    #[tokio::test]
    async fn traffic_class_reporting_prefers_the_corrected_class() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO cameras (name, rtsp_url) VALUES ('Uji', 'rtsp://uji')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO traffic_crossings
             (camera_id, occurred_at, direction, vehicle_class, detector_confidence, bbox)
             VALUES (1, '2026-12-30T10:00:00+00:00', 'entry', 'car', 0.9, '1,2,3,4')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE traffic_crossings SET corrected_vehicle_class = 'truck' WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();

        let class: String = sqlx::query_scalar(
            "SELECT COALESCE(corrected_vehicle_class, vehicle_class)
             FROM traffic_crossings WHERE id = 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(class, "truck");
    }

    #[test]
    fn traffic_handler_rejects_an_invalid_date_range() {
        assert!(parse_query_range(Some("2026-12-31"), Some("2026-12-30")).is_err());
    }

    #[test]
    fn traffic_handler_accepts_date_only_bounds_as_utc_days() {
        let (from, to) = parse_query_range(Some("2026-12-30"), Some("2026-12-31")).unwrap();
        assert_eq!(from.to_rfc3339(), "2026-12-30T00:00:00+00:00");
        assert_eq!(to.to_rfc3339(), "2026-12-31T23:59:59.999999999+00:00");
    }

    #[test]
    fn traffic_handler_accepts_only_known_adjustment_kinds() {
        assert!(parse_adjustment_kind("opening_balance").is_ok());
        assert!(parse_adjustment_kind("correction").is_ok());
        assert!(parse_adjustment_kind("entry").is_err());
    }

    #[test]
    fn traffic_handler_requires_a_non_blank_adjustment_reason() {
        assert!(validate_adjustment_reason("  ").is_err());
        assert!(validate_adjustment_reason("manual reconciliation").is_ok());
    }

    #[test]
    fn traffic_handler_allows_adjustments_only_for_admins() {
        let user = User {
            id: Some(1),
            username: "operator".into(),
            password_hash: String::new(),
            is_admin: false,
            must_change_password: false,
            role: "operator".into(),
            active: true,
            session_version: 0,
        };
        assert!(require_admin(&user).is_err());
        assert!(
            require_admin(&User {
                role: "admin".into(),
                is_admin: true,
                ..user
            })
            .is_ok()
        );
    }

    async fn balance_db() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE traffic_balance_adjustments (
                id INTEGER PRIMARY KEY,
                amount REAL NOT NULL,
                kind TEXT NOT NULL,
                reason TEXT NOT NULL,
                effective_at TEXT NOT NULL,
                actor_user_id INTEGER,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE traffic_crossings (
                id INTEGER PRIMARY KEY,
                camera_id INTEGER,
                occurred_at TEXT NOT NULL,
                direction TEXT NOT NULL
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn current_balance_uses_opening_entries_exits_and_signed_corrections() {
        let pool = balance_db().await;
        let now = Utc::now();
        let opening = (now - Duration::hours(1)).to_rfc3339();
        let entry = (now - Duration::minutes(30)).to_rfc3339();
        let exit = (now - Duration::minutes(20)).to_rfc3339();
        let correction = (now - Duration::minutes(10)).to_rfc3339();

        sqlx::query(
            "INSERT INTO traffic_balance_adjustments (id, amount, kind, reason, effective_at)
             VALUES (1, 5, 'opening_balance', 'start', ?),
                    (2, 2, 'correction', 'reconcile', ?)",
        )
        .bind(&opening)
        .bind(&correction)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO traffic_crossings (id, occurred_at, direction)
             VALUES (1, ?, 'entry'), (2, ?, 'exit')",
        )
        .bind(&entry)
        .bind(&exit)
        .execute(&pool)
        .await
        .unwrap();

        let (balance, corrections, entries, exits) = current_balance(&pool).await.unwrap();
        assert_eq!(balance, 7.0);
        assert_eq!(corrections, 2.0);
        assert_eq!(entries, 1);
        assert_eq!(exits, 1);
    }

    #[tokio::test]
    async fn group_balance_ignores_crossings_from_other_groups() {
        let pool = balance_db().await;
        sqlx::query(
            "CREATE TABLE camera_group_members (
                group_id INTEGER NOT NULL,
                camera_id INTEGER NOT NULL
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        let now = Utc::now();
        let opening = (now - Duration::hours(1)).to_rfc3339();
        let correction = (now - Duration::minutes(10)).to_rfc3339();
        let entry = (now - Duration::minutes(30)).to_rfc3339();
        let exit = (now - Duration::minutes(20)).to_rfc3339();
        sqlx::query(
            "INSERT INTO traffic_balance_adjustments (id, amount, kind, reason, effective_at)
             VALUES (1, 2, 'opening_balance', 'start', ?),
                    (2, 1, 'correction', 'reconcile', ?)",
        )
        .bind(&opening)
        .bind(&correction)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO camera_group_members (group_id, camera_id) VALUES (7, 1)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO traffic_crossings (id, camera_id, occurred_at, direction)
             VALUES (1, 1, ?, 'entry'), (2, 1, ?, 'exit'), (3, 2, ?, 'entry')",
        )
        .bind(&entry)
        .bind(&exit)
        .bind(&entry)
        .execute(&pool)
        .await
        .unwrap();

        let (balance, corrections, entries, exits) =
            current_balance_for_group(&pool, 7).await.unwrap();
        assert_eq!(balance, 3.0);
        assert_eq!(corrections, 1.0);
        assert_eq!(entries, 1);
        assert_eq!(exits, 1);
    }

    #[tokio::test]
    async fn traffic_display_summary_excludes_crossings_outside_the_group() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE traffic_balance_adjustments (
                id INTEGER PRIMARY KEY,
                amount REAL NOT NULL,
                kind TEXT NOT NULL,
                reason TEXT NOT NULL,
                effective_at TEXT NOT NULL,
                actor_user_id INTEGER,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE traffic_crossings (
                id INTEGER PRIMARY KEY,
                camera_id INTEGER,
                occurred_at TEXT NOT NULL,
                direction TEXT NOT NULL,
                vehicle_class TEXT NOT NULL,
                corrected_vehicle_class TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("CREATE TABLE camera_group_members (group_id INTEGER, camera_id INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE cameras (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query("INSERT INTO cameras (id, name) VALUES (1, 'Pintu Masuk'), (2, 'Grup Lain')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO camera_group_members (group_id, camera_id) VALUES (7, 1)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO traffic_crossings
             (id, camera_id, occurred_at, direction, vehicle_class, corrected_vehicle_class)
             VALUES (1, 1, ?, 'entry', 'car', NULL),
                    (2, 2, ?, 'exit', 'truck', NULL)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();

        let summary = traffic_display_summary(
            &pool,
            7,
            "Pintu Utama".to_string(),
            "pintu-utama".to_string(),
        )
        .await
        .unwrap();
        assert_eq!(summary.entries, 1);
        assert_eq!(summary.exits, 0);
        assert_eq!(summary.cameras.len(), 1);
        assert_eq!(summary.vehicle_classes[0].vehicle_class, "car");
    }
}
