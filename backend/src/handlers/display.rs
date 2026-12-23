use axum::{
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::fs;

use crate::{display_groups::resolve_public_group, error::AppError, state::AppState};

#[derive(Debug, Deserialize)]
pub struct DisplayQuery {
    pub token: String,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisplaySecondOpinion {
    pub model: String,
    pub plate: Option<String>,
    pub raw: Option<String>,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisplayEvent {
    pub id: i64,
    pub plate: String,
    pub confidence: f64,
    pub detection_status: String,
    pub camera_id: Option<i64>,
    pub camera_name: Option<String>,
    pub crop_path: Option<String>,
    pub snapshot_path: Option<String>,
    pub second_opinions: Vec<DisplaySecondOpinion>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct DisplayGroupResponse {
    pub name: String,
    pub slug: String,
    pub websocket_path: String,
}

#[cfg(test)]
mod tests {
    use super::display_event_is_visible;

    #[test]
    fn corrected_history_events_are_not_displayable() {
        assert!(!display_event_is_visible(Some("CORRECTED")));
        assert!(!display_event_is_visible(Some("corrected")));
        assert!(display_event_is_visible(None));
        assert!(display_event_is_visible(Some("VERIFIED")));
    }
}

fn display_event_is_visible(verification_status: Option<&str>) -> bool {
    verification_status
        .map(|status| !status.eq_ignore_ascii_case("CORRECTED"))
        .unwrap_or(true)
}

async fn authorize_group(
    state: &AppState,
    slug: &str,
    token: &str,
) -> Result<crate::models::CameraGroup, AppError> {
    resolve_public_group(&state.db, slug, token)
        .await?
        .ok_or_else(|| AppError::unauthorized("Display URL tidak valid"))
}

pub async fn get_display_group(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<DisplayQuery>,
) -> Result<Json<DisplayGroupResponse>, AppError> {
    let group = authorize_group(&state, &slug, &query.token).await?;
    Ok(Json(DisplayGroupResponse {
        name: group.name,
        slug: group.slug.clone(),
        websocket_path: format!("/api/ws?group={}&group_token={}", group.slug, query.token),
    }))
}

pub async fn get_display_image(
    State(state): State<AppState>,
    Path((slug, filename)): Path<(String, String)>,
    Query(query): Query<DisplayQuery>,
) -> Result<Response, AppError> {
    authorize_group(&state, &slug, &query.token).await?;
    let safe =
        crate::validation::validate_snapshot_filename(&filename).map_err(AppError::bad_request)?;
    let bytes = fs::read(std::path::Path::new(&state.snapshot_dir).join(safe))
        .await
        .map_err(|_| AppError::not_found("Gambar tidak ditemukan"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/webp"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

pub async fn get_display_events(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<DisplayQuery>,
) -> Result<Json<Vec<DisplayEvent>>, AppError> {
    let group = authorize_group(&state, &slug, &query.token).await?;
    let limit = i64::from(query.limit.unwrap_or(40).clamp(1, 100));
    let rows: Vec<(i64, Option<i64>, String, f64, String, Option<i64>, Option<String>, Option<String>, Option<String>, Option<String>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT ge.id, ge.plate_read_id, ge.plate, ge.confidence, ge.detection_status, ge.camera_id, c.name, COALESCE(pr.plate_crop_original, ge.crop_path, pr.plate_crop), pr.snapshot_image, pr.verification_status, ge.occurred_at FROM group_display_events ge LEFT JOIN cameras c ON c.id = ge.camera_id LEFT JOIN plate_reads pr ON pr.id = ge.plate_read_id WHERE ge.group_id = ? ORDER BY ge.id DESC LIMIT ?",
    )
    .bind(group.id)
    .bind(limit.saturating_mul(4))
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let mut recent: Vec<(String, DateTime<Utc>)> = Vec::new();
    let mut events = Vec::new();
    for (
        id,
        plate_read_id,
        plate,
        confidence,
        status,
        camera_id,
        camera_name,
        crop_path,
        snapshot_path,
        verification_status,
        timestamp,
    ) in rows
    {
        if !display_event_is_visible(verification_status.as_deref()) {
            continue;
        }
        if recent.iter().any(|(seen, at)| {
            seen == &plate && timestamp.signed_duration_since(*at).abs() <= Duration::seconds(30)
        }) {
            continue;
        }
        recent.push((plate.clone(), timestamp));
        let second_opinions = if let Some(plate_read_id) = plate_read_id {
            sqlx::query_as::<_, (String, Option<String>, Option<String>, Option<f64>)>(
                "SELECT model, plate, raw, confidence FROM plate_model_opinions WHERE plate_read_id = ? ORDER BY confidence DESC",
            )
            .bind(plate_read_id)
            .fetch_all(&state.db)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .into_iter()
            .map(|(model, plate, raw, confidence)| DisplaySecondOpinion { model, plate, raw, confidence })
            .collect()
        } else {
            Vec::new()
        };
        events.push(DisplayEvent {
            id,
            plate,
            confidence,
            detection_status: status,
            camera_id,
            camera_name,
            crop_path,
            snapshot_path,
            second_opinions,
            timestamp,
        });
        if events.len() >= limit as usize {
            break;
        }
    }
    Ok(Json(events))
}
