use axum::{extract::{Path, State}, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    display_groups::{generate_display_token, hash_display_token, validate_group_name, validate_group_slug},
    error::AppError,
    models::{CameraGroup, CameraGroupInput},
    state::AppState,
};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GroupCamera {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct CameraGroupPatch {
    pub name: Option<String>,
    pub enabled: Option<bool>,
}

async fn get_group(state: &AppState, id: i64) -> Result<CameraGroup, AppError> {
    sqlx::query_as::<_, CameraGroup>(
        "SELECT id, name, slug, display_token_hash, enabled, created_at, updated_at FROM camera_groups WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("Grup kamera tidak ditemukan"))
}

pub async fn list_camera_groups(State(state): State<AppState>) -> Result<Json<Vec<CameraGroup>>, AppError> {
    let groups = sqlx::query_as::<_, CameraGroup>(
        "SELECT id, name, slug, display_token_hash, enabled, created_at, updated_at FROM camera_groups ORDER BY name",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(Json(groups))
}

pub async fn create_camera_group(
    State(state): State<AppState>,
    Json(input): Json<CameraGroupInput>,
) -> Result<impl IntoResponse, AppError> {
    let name = validate_group_name(&input.name)?;
    let slug = validate_group_slug(&input.slug)?;
    let token = generate_display_token();
    let hash = hash_display_token(&token);
    let result = sqlx::query(
        "INSERT INTO camera_groups (name, slug, display_token_hash, enabled) VALUES (?, ?, ?, ?)",
    )
    .bind(&name)
    .bind(&slug)
    .bind(&hash)
    .bind(input.enabled)
    .execute(&state.db)
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE") {
            AppError::bad_request("Nama slug grup sudah digunakan")
        } else {
            AppError::internal(error.to_string())
        }
    })?;
    let group = get_group(&state, result.last_insert_rowid()).await?;
    Ok((StatusCode::CREATED, Json(json!({
        "group": group,
        "display_token": token,
        "display_url": format!("/display/group/{slug}?token={token}"),
    }))))
}

pub async fn update_camera_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CameraGroupPatch>,
) -> Result<Json<CameraGroup>, AppError> {
    let current = get_group(&state, id).await?;
    let name = input.name.map(|value| validate_group_name(&value)).transpose()?;
    let enabled = input.enabled.unwrap_or(current.enabled);
    sqlx::query("UPDATE camera_groups SET name = COALESCE(?, name), enabled = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(name)
        .bind(enabled)
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(Json(get_group(&state, id).await?))
}

pub async fn regenerate_camera_group_token(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, AppError> {
    let group = get_group(&state, id).await?;
    let token = generate_display_token();
    sqlx::query("UPDATE camera_groups SET display_token_hash = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(hash_display_token(&token))
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(Json(json!({
        "group": group,
        "display_token": token,
        "display_url": format!("/display/group/{}?token={token}", group.slug),
    })))
}

pub async fn delete_camera_group(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let result = sqlx::query("DELETE FROM camera_groups WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if result.rows_affected() == 0 {
        return Err(AppError::not_found("Grup kamera tidak ditemukan"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_group_cameras(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<GroupCamera>>, AppError> {
    get_group(&state, id).await?;
    let cameras = sqlx::query_as::<_, GroupCamera>(
        "SELECT c.id, c.name FROM cameras c JOIN camera_group_members gm ON gm.camera_id = c.id WHERE gm.group_id = ? ORDER BY c.name",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(Json(cameras))
}

pub async fn add_camera_to_group(
    State(state): State<AppState>,
    Path((id, camera_id)): Path<(i64, i64)>,
) -> Result<StatusCode, AppError> {
    get_group(&state, id).await?;
    let result = sqlx::query("INSERT OR IGNORE INTO camera_group_members (group_id, camera_id) SELECT ?, id FROM cameras WHERE id = ?")
        .bind(id)
        .bind(camera_id)
        .execute(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if result.rows_affected() == 0 {
        return Err(AppError::not_found("Kamera tidak ditemukan atau sudah terdaftar"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_camera_from_group(
    State(state): State<AppState>,
    Path((id, camera_id)): Path<(i64, i64)>,
) -> Result<StatusCode, AppError> {
    let result = sqlx::query("DELETE FROM camera_group_members WHERE group_id = ? AND camera_id = ?")
        .bind(id)
        .bind(camera_id)
        .execute(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if result.rows_affected() == 0 {
        return Err(AppError::not_found("Keanggotaan kamera tidak ditemukan"));
    }
    Ok(StatusCode::NO_CONTENT)
}
