use axum::{
    extract::{Query, State},
    http::StatusCode,
    Extension, Json,
};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use utoipa::{IntoParams, ToSchema};

use crate::{
    error::{AppError, AppErrorResponse},
    models::User,
    state::AppState,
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
    pub vehicle_class: String,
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

async fn current_balance(pool: &SqlitePool) -> Result<(f64, f64, i64, i64), AppError> {
    let now = Utc::now().to_rfc3339();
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

    let (entries, exits): (i64, i64) = sqlx::query_as(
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
    .map_err(|error| AppError::internal(error.to_string()))?;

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
        "SELECT vehicle_class,
                COALESCE(SUM(CASE WHEN direction = 'entry' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN direction = 'exit' THEN 1 ELSE 0 END), 0)
         FROM traffic_crossings
         WHERE occurred_at >= ? AND occurred_at <= ?
           AND (? IS NULL OR camera_id = ?)
         GROUP BY vehicle_class
         ORDER BY vehicle_class",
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
           AND (? IS NULL OR camera_id = ?)",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .fetch_one(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let rows: Vec<(
        i64,
        Option<i64>,
        Option<String>,
        Option<i64>,
        String,
        String,
        String,
        f64,
        String,
        Option<String>,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT tc.id, tc.camera_id, c.name, tc.plate_read_id, tc.occurred_at,
                tc.direction, tc.vehicle_class, tc.detector_confidence, tc.bbox,
                tc.plate, tc.evidence_path, tc.created_at
         FROM traffic_crossings tc
         LEFT JOIN cameras c ON c.id = tc.camera_id
         WHERE tc.occurred_at >= ? AND tc.occurred_at <= ?
           AND (? IS NULL OR tc.camera_id = ?)
         ORDER BY tc.occurred_at DESC, tc.id DESC
         LIMIT ? OFFSET ?",
    )
    .bind(&from_text)
    .bind(&to_text)
    .bind(camera_id)
    .bind(camera_id)
    .bind(i64::try_from(limit).unwrap_or(500))
    .bind(offset_i64)
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let items = rows
        .into_iter()
        .map(
            |(
                id,
                camera_id,
                camera_name,
                plate_read_id,
                occurred_at,
                direction,
                vehicle_class,
                detector_confidence,
                bbox,
                plate,
                evidence_path,
                created_at,
            )| TrafficCrossingResponse {
                id,
                camera_id,
                camera_name,
                plate_read_id,
                occurred_at,
                direction,
                vehicle_class,
                detector_confidence,
                bbox,
                plate,
                evidence_path,
                created_at,
            },
        )
        .collect();

    Ok(Json(TrafficCrossingsResponse {
        items,
        total,
        limit,
        offset,
    }))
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
        current_balance, parse_adjustment_kind, parse_query_range, require_admin,
        validate_adjustment_reason,
    };
    use crate::models::User;
    use chrono::{Duration, Utc};
    use sqlx::{sqlite::SqlitePoolOptions, SqlitePool};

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
        assert!(require_admin(&User {
            role: "admin".into(),
            is_admin: true,
            ..user
        })
        .is_ok());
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
}
