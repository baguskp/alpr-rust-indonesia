use axum::{
    body::Body,
    extract::{Multipart, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use bytes::Bytes;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{fs, io::AsyncReadExt};

use crate::{
    backup::{package::BackupKind, BackupManager},
    error::AppError,
    models::User,
    state::AppState,
};

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BackupExportRequest {
    #[serde(rename = "type")]
    pub package_type: BackupKind,
}

#[derive(Debug, Serialize)]
pub struct BackupSummary {
    package_type: BackupKind,
    created_at: String,
    app_version: String,
    schema_version: String,
    included_sections: Vec<String>,
    file_count: usize,
    total_bytes: u64,
    has_env: bool,
}

fn backup_error(error: crate::backup::package::BackupError) -> AppError {
    AppError::bad_request(error.to_string())
}

fn summary(manager: &BackupManager, path: &std::path::Path) -> Result<BackupSummary, AppError> {
    let checked = crate::backup::package::validate_archive(
        path,
        &crate::backup::package::BackupLimits {
            max_archive_bytes: 128 * 1024 * 1024,
            max_entries: 100_000,
            max_extracted_bytes: 512 * 1024 * 1024,
        },
    )
    .map_err(backup_error)?;
    let _ = manager;
    Ok(BackupSummary {
        package_type: checked.manifest.package_type,
        created_at: checked.manifest.created_at,
        app_version: checked.manifest.app_version,
        schema_version: checked.manifest.schema_version,
        included_sections: checked.manifest.included_sections,
        file_count: checked.manifest.file_count,
        total_bytes: checked.manifest.total_bytes,
        has_env: checked.manifest.has_env,
    })
}

async fn save_upload(
    manager: &BackupManager,
    mut multipart: Multipart,
) -> Result<std::path::PathBuf, AppError> {
    let upload_id = format!(
        "upload-{}-{}",
        Utc::now().format("%Y%m%d-%H%M%S%3f"),
        std::process::id()
    );
    let path = manager.upload_path(&upload_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    let mut found_file = false;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|error| AppError::bad_request(error.to_string()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        found_file = true;
        let mut output = fs::File::create(&path)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|error| AppError::bad_request(error.to_string()))?
        {
            tokio::io::AsyncWriteExt::write_all(&mut output, &chunk)
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
        }
    }
    if !found_file {
        let _ = fs::remove_file(&path).await;
        return Err(AppError::bad_request("multipart field 'file' is required"));
    }
    Ok(path)
}

#[utoipa::path(
    post,
    path = "/api/backup/export",
    request_body = BackupExportRequest,
    responses((status = 202, description = "Backup export started")),
    security(("bearer_auth" = [])),
    tag = "Backup"
)]
pub async fn start_backup_export(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<BackupExportRequest>,
) -> Result<(StatusCode, Json<crate::backup::BackupJob>), AppError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(state.backup.start_export(payload.package_type)),
    ))
}

#[utoipa::path(
    get,
    path = "/api/backup/status",
    responses((status = 200, description = "Backup status")),
    security(("bearer_auth" = [])),
    tag = "Backup"
)]
pub async fn backup_status(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Json<crate::backup::BackupStatus> {
    Json(state.backup.status())
}

#[utoipa::path(
    get,
    path = "/api/backup/download/{id}",
    params(("id" = String, Path, description = "Backup job or artifact ID")),
    responses((status = 200, description = "Backup ZIP", content_type = "application/zip")),
    security(("bearer_auth" = [])),
    tag = "Backup"
)]
pub async fn download_backup(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let path = state
        .backup
        .archive_path(&id)
        .ok_or_else(|| AppError::not_found("Backup tidak ditemukan"))?;
    let file = fs::File::open(&path)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let stream = async_stream::stream! {
        let mut file = file;
        let mut buffer = vec![0u8; 128 * 1024];
        loop {
            match file.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => yield Ok::<Bytes, std::io::Error>(Bytes::copy_from_slice(&buffer[..count])),
                Err(error) => {
                    yield Err(error);
                    break;
                }
            }
        }
    };
    let filename = format!("vista-backup-{id}.zip");
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            ),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

#[utoipa::path(
    post,
    path = "/api/backup/validate",
    request_body(content_type = "multipart/form-data"),
    responses((status = 200, description = "Backup summary")),
    security(("bearer_auth" = [])),
    tag = "Backup"
)]
pub async fn validate_backup(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    multipart: Multipart,
) -> Result<Json<BackupSummary>, AppError> {
    let path = save_upload(&state.backup, multipart).await?;
    let result = summary(&state.backup, &path);
    let _ = fs::remove_file(path).await;
    Ok(Json(result?))
}

#[utoipa::path(
    post,
    path = "/api/backup/restore/configuration",
    request_body(content_type = "multipart/form-data"),
    responses((status = 200, description = "Configuration restore scheduled")),
    security(("bearer_auth" = [])),
    tag = "Backup"
)]
pub async fn restore_configuration(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, AppError> {
    let upload_id = format!(
        "restore-{}-{}",
        Utc::now().format("%Y%m%d-%H%M%S%3f"),
        std::process::id()
    );
    let path = state.backup.upload_path(&upload_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    let mut confirmation = String::new();
    let mut found_file = false;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|error| AppError::bad_request(error.to_string()))?
    {
        match field.name() {
            Some("confirmation") => {
                confirmation = field
                    .text()
                    .await
                    .map_err(|error| AppError::bad_request(error.to_string()))?;
            }
            Some("file") => {
                found_file = true;
                let mut output = fs::File::create(&path)
                    .await
                    .map_err(|error| AppError::internal(error.to_string()))?;
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|error| AppError::bad_request(error.to_string()))?
                {
                    tokio::io::AsyncWriteExt::write_all(&mut output, &chunk)
                        .await
                        .map_err(|error| AppError::internal(error.to_string()))?;
                }
            }
            _ => {}
        }
    }
    if confirmation != "RESTORE" {
        let _ = fs::remove_file(&path).await;
        return Err(AppError::bad_request("ketik RESTORE untuk mengonfirmasi"));
    }
    if !found_file {
        let _ = fs::remove_file(&path).await;
        return Err(AppError::bad_request("multipart field 'file' is required"));
    }

    let checked = crate::backup::package::validate_archive(
        &path,
        &crate::backup::package::BackupLimits {
            max_archive_bytes: 128 * 1024 * 1024,
            max_entries: 100_000,
            max_extracted_bytes: 512 * 1024 * 1024,
        },
    )
    .map_err(backup_error)?;
    if checked.manifest.package_type != BackupKind::Configuration {
        let _ = fs::remove_file(&path).await;
        return Err(AppError::bad_request(
            "full backup harus dipulihkan melalui CLI host",
        ));
    }

    let safety = state
        .backup
        .create_safety_backup()
        .await
        .map_err(backup_error)?;
    let camera_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM cameras")
        .fetch_all(&state.db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    for camera_id in camera_ids {
        state.cameras.stop(camera_id).await;
    }
    state
        .backup
        .restore_configuration_archive(&path)
        .await
        .map_err(backup_error)?;
    let _ = fs::remove_file(path).await;
    schedule_backend_restart();
    Ok(Json(json!({
        "status": "restart_required",
        "safety_backup": safety,
    })))
}

fn schedule_backend_restart() {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        tracing::info!("[BACKUP] restart backend untuk memuat konfigurasi hasil restore");
        std::process::exit(0);
    });
}
