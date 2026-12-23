use axum::{
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
    Extension,
};
use std::path::PathBuf;
use tokio::fs;

use crate::{
    error::{AppError, AppErrorResponse},
    models::User,
    state::AppState,
};

/// Evidence memakai timestamp (immutable) → boleh di-cache; preview turunan bisa ditimpa.
fn snapshot_cache_control(filename: &str) -> &'static str {
    if filename.ends_with("_gray.webp") || filename.ends_with("_rectify_preview.webp") {
        "private, no-store"
    } else {
        "private, max-age=86400"
    }
}

#[utoipa::path(
    get,
    path = "/api/snapshot/{id}",
    params(
        ("id" = String, Path, description = "Snapshot file ID or filename")
    ),
    responses(
        (status = 200, description = "Snapshot image", content_type = "image/png"),
        (status = 400, description = "Invalid image ID", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Snapshot not found", body = AppErrorResponse),
        (status = 500, description = "Failed to read file", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "History"
)]
pub async fn get_snapshot(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let safe_filename =
        crate::validation::validate_snapshot_filename(&id).map_err(AppError::bad_request)?;
    let filepath = PathBuf::from(&state.snapshot_dir).join(safe_filename);

    if !filepath.exists() {
        return Err(AppError::not_found("File not found"));
    }

    let image_bytes = fs::read(&filepath).await.map_err(|_| {
        AppError::internal(format!("Failed to read file at {}", filepath.display()))
    })?;

    let content_type = "image/webp";
    let cache_control = snapshot_cache_control(safe_filename);

    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache_control),
        ],
        image_bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::snapshot_cache_control;

    #[test]
    fn caches_immutable_evidence_but_not_overwritable_previews() {
        assert_eq!(
            snapshot_cache_control("S8982US_1797804354852.webp"),
            "private, max-age=86400"
        );
        assert_eq!(
            snapshot_cache_control("S8982US_1797804354852_crop_rectified.webp"),
            "private, max-age=86400"
        );
        assert_eq!(
            snapshot_cache_control("S8982US_1797804354852_gray.webp"),
            "private, no-store"
        );
        assert_eq!(
            snapshot_cache_control("S8982US_1797804354852_rectify_preview.webp"),
            "private, no-store"
        );
    }
}
