use axum::{
    extract::{Path, State},
    http::{header, HeaderMap},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde_json::{json, Value};

use crate::{
    error::{AppError, AppErrorResponse},
    models::User,
    state::AppState,
};

fn trainer_url() -> String {
    crate::config::get("OCR_TRAINER_URL")
        .unwrap_or_else(|| "http://host.docker.internal:8890".to_string())
}

fn trainer_token() -> Option<String> {
    crate::config::get("OCR_TRAINER_TOKEN")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

async fn call_trainer(method: reqwest::Method, path: &str) -> Result<Value, AppError> {
    let url = format!("{}{}", trainer_url().trim_end_matches('/'), path);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| AppError::internal(e.to_string()))?;
    let mut req = client.request(method, &url);
    if let Some(t) = trainer_token() {
        req = req.header("X-Trainer-Token", t);
    }
    let resp = req.send().await.map_err(|e| {
        AppError::bad_request(format!(
            "Service trainer host tidak bisa dihubungi ({}): {e}",
            url
        ))
    })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        return Err(AppError::bad_request(format!(
            "Trainer menolak permintaan ({}): {}",
            status,
            body.get("message").and_then(|v| v.as_str()).unwrap_or("")
        )));
    }
    Ok(body)
}

#[utoipa::path(
    get,
    path = "/api/ocr-train/status",
    responses(
        (status = 200, description = "Status pelatihan OCR (available=false bila service host mati)"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
pub async fn ocr_train_status(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Json<Value> {
    let installed: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'tune.PLATE_OCR_MODEL'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

    match call_trainer(reqwest::Method::GET, "/status").await {
        Ok(mut v) => {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("available".into(), json!(true));
                obj.insert("installed".into(), json!(installed.is_some()));
                obj.insert("installed_model".into(), json!(installed));
            }
            Json(v)
        }
        Err(e) => Json(json!({
            "available": false,
            "state": "unavailable",
            "error": e.message,
            "trainer_url": trainer_url(),
        })),
    }
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/start",
    responses(
        (status = 200, description = "Training dimulai/diperiksa"),
        (status = 400, description = "Service trainer host tidak tersedia / menolak", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
pub async fn ocr_train_start(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    Ok(Json(call_trainer(reqwest::Method::POST, "/start").await?))
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/stop",
    responses(
        (status = 200, description = "Training dihentikan"),
        (status = 400, description = "Service trainer host tidak tersedia / menolak", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
pub async fn ocr_train_stop(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    Ok(Json(call_trainer(reqwest::Method::POST, "/stop").await?))
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/export",
    responses(
        (status = 200, description = "Ekspor ONNX dimulai"),
        (status = 400, description = "Service trainer host tidak tersedia / menolak", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
pub async fn ocr_train_export(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    Ok(Json(call_trainer(reqwest::Method::POST, "/export").await?))
}

async fn schedule_restart() {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        tracing::info!("[OCR-TRAIN] restart backend untuk memuat model OCR yang dipasang");
        std::process::exit(0);
    });
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/install",
    responses(
        (status = 200, description = "Model ONNX + dict diunduh dari trainer host, disimpan di data/models, lalu backend restart otomatis"),
        (status = 400, description = "Service trainer host tidak tersedia / gagal unduh model", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Pasang model hasil latihan ke backend tanpa langkah manual (copy + env + restart).
pub async fn ocr_train_install(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    let base = trainer_url();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| AppError::internal(e.to_string()))?;

    let tok = trainer_token();
    let mut req_onnx = client.get(format!("{}/model/onnx", base.trim_end_matches('/')));
    if let Some(t) = tok.clone() {
        req_onnx = req_onnx.header("X-Trainer-Token", t);
    }
    let onnx = req_onnx
        .send()
        .await
        .map_err(|e| AppError::bad_request(format!("Gagal menghubungi trainer host: {e}")))?
        .error_for_status()
        .map_err(|e| AppError::bad_request(format!("Trainer menolak unduh ONNX: {e}")))?
        .bytes()
        .await
        .map_err(|e| AppError::bad_request(format!("Gagal baca ONNX: {e}")))?;

    let mut req_dict = client.get(format!("{}/model/dict", base.trim_end_matches('/')));
    if let Some(t) = tok {
        req_dict = req_dict.header("X-Trainer-Token", t);
    }
    let dict = req_dict
        .send()
        .await
        .map_err(|e| AppError::bad_request(format!("Gagal menghubungi trainer host: {e}")))?
        .error_for_status()
        .map_err(|e| AppError::bad_request(format!("Trainer menolak unduh dict: {e}")))?
        .bytes()
        .await
        .map_err(|e| AppError::bad_request(format!("Gagal baca dict: {e}")))?;

    if onnx.len() < 1_000_000 {
        return Err(AppError::bad_request(format!(
            "File ONNX terlalu kecil/ belum siap ({} bytes). Selesaikan training/ekspor dulu.",
            onnx.len()
        )));
    }

    save_and_activate(&state, &onnx, &dict).await
}

async fn save_and_activate(
    state: &AppState,
    onnx: &[u8],
    dict: &[u8],
) -> Result<Json<Value>, AppError> {
    if onnx.len() < 1_000_000 {
        return Err(AppError::bad_request(format!(
            "File ONNX terlalu kecil ({} bytes) — bukan model yang valid",
            onnx.len()
        )));
    }
    let dict_text = String::from_utf8_lossy(dict);
    let dict_lines: Vec<&str> = dict_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !valid_dict_lines(&dict_lines) {
        return Err(AppError::bad_request(format!(
            "Kamus (dict) tidak valid: harus 30-64 baris, satu karakter alfanumerik per baris (sekarang {} baris)",
            dict_lines.len()
        )));
    }

    let model_dir = std::path::Path::new("/app/data/models");
    tokio::fs::create_dir_all(model_dir)
        .await
        .map_err(|e| AppError::internal(format!("Gagal buat folder model: {e}")))?;
    let onnx_path = model_dir.join("rec_plat.onnx");
    let dict_path = model_dir.join("charset_nospace.txt");
    tokio::fs::write(&onnx_path, onnx)
        .await
        .map_err(|e| AppError::internal(format!("Gagal simpan ONNX: {e}")))?;
    tokio::fs::write(&dict_path, dict)
        .await
        .map_err(|e| AppError::internal(format!("Gagal simpan dict: {e}")))?;

    for (key, value) in [
        (
            "tune.PLATE_OCR_MODEL",
            onnx_path.to_string_lossy().to_string(),
        ),
        (
            "tune.PLATE_OCR_DICT",
            dict_path.to_string_lossy().to_string(),
        ),
    ] {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?)              ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(&value)
        .execute(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    }
    crate::config::set_override("PLATE_OCR_MODEL", Some(&onnx_path.to_string_lossy()));
    crate::config::set_override("PLATE_OCR_DICT", Some(&dict_path.to_string_lossy()));
    tracing::info!(
        "[OCR-TRAIN] model baru dipasang: {} ({} KB) + dict {} baris",
        onnx_path.display(),
        onnx.len() / 1024,
        dict_lines.len()
    );
    schedule_restart().await;
    Ok(Json(json!({
        "ok": true,
        "message": "Model terpasang. Backend restart otomatis (~5-10 detik) untuk memuat model baru.",
        "model_path": onnx_path.to_string_lossy(),
        "dict_path": dict_path.to_string_lossy(),
        "restarting": true
    })))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct UploadModelPayload {
    /// Isi file .onnx di-encode base64 (maks ~25 MB).
    pub onnx_base64: String,
    /// Isi file kamus (charset_nospace.txt): satu karakter per baris.
    pub dict: String,
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/upload-model",
    request_body = UploadModelPayload,
    responses(
        (status = 200, description = "Model ONNX + dict dari komputer pengguna terpasang; backend restart otomatis"),
        (status = 400, description = "File tidak valid (ONNX terlalu kecil / dict salah)", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Pasang model hasil training yang diunggah langsung dari browser (untuk deployment
/// cloud / tanpa service trainer di host).
pub async fn ocr_train_upload_model(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<UploadModelPayload>,
) -> Result<Json<Value>, AppError> {
    use base64::Engine;
    let onnx = base64::engine::general_purpose::STANDARD
        .decode(payload.onnx_base64.trim())
        .map_err(|_| AppError::bad_request("File ONNX (base64) tidak valid"))?;
    save_and_activate(&state, &onnx, payload.dict.as_bytes()).await
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/uninstall",
    responses(
        (status = 200, description = "Kembali ke model default (env/bawaan); backend restart otomatis"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Rollback: hapus override model kustom (tune.PLATE_OCR_*) lalu restart.
pub async fn ocr_train_uninstall(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Value>, AppError> {
    sqlx::query(
        "DELETE FROM settings WHERE key IN ('tune.PLATE_OCR_MODEL', 'tune.PLATE_OCR_DICT')",
    )
    .execute(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    crate::config::set_override("PLATE_OCR_MODEL", None);
    crate::config::set_override("PLATE_OCR_DICT", None);
    tracing::info!("[OCR-TRAIN] rollback ke model OCR default");
    schedule_restart().await;
    Ok(Json(json!({
        "ok": true,
        "message": "Kembali ke model default. Backend restart otomatis (~5-10 detik).",
        "restarting": true
    })))
}

#[derive(Clone)]
struct ModelEntry {
    id: String,
    label: String,
    model: String,
    dict: String,
}

fn valid_dict_lines(lines: &[&str]) -> bool {
    (30..=64).contains(&lines.len())
        && lines.iter().all(|line| {
            line.chars().count() == 1 && line.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

fn candidate_model_entries(root: &std::path::Path) -> Vec<ModelEntry> {
    let Ok(directories) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dir in directories.flatten() {
        if !dir.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Some(folder) = dir.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if folder.is_empty()
            || folder.len() > 64
            || !folder
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            continue;
        }

        let candidate_dir = dir.path();
        let Ok(files) = std::fs::read_dir(&candidate_dir) else {
            continue;
        };
        let mut onnx_files = files.flatten().filter_map(|file| {
            let path = file.path();
            (file.file_type().ok()?.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx")))
            .then_some(path)
        });
        let Some(model) = onnx_files.next() else {
            continue;
        };
        let Some(filename) = model.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if filename.len() > 128
            || !filename
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
            || onnx_files.next().is_some()
            || std::fs::metadata(&model).map_or(true, |metadata| metadata.len() < 1_000_000)
        {
            continue;
        }

        let dict = candidate_dir.join("charset_nospace.txt");
        let Ok(metadata) = std::fs::symlink_metadata(&dict) else {
            continue;
        };
        if !metadata.file_type().is_file() {
            continue;
        }
        let Ok(dict_text) = std::fs::read_to_string(&dict) else {
            continue;
        };
        let dict_lines: Vec<_> = dict_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if !valid_dict_lines(&dict_lines) {
            continue;
        }

        out.push(ModelEntry {
            id: format!("candidate-{folder}"),
            label: format!("Kandidat OCR ({folder})"),
            model: model.to_string_lossy().into_owned(),
            dict: dict.to_string_lossy().into_owned(),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn model_catalog() -> Vec<ModelEntry> {
    let mut out = vec![
        ModelEntry {
            id: "rec_plat".into(),
            label: "Model latihan Indonesia (rec_plat) — dibundel di image".into(),
            model: "models/rec_plat.onnx".into(),
            dict: "models/charset_nospace.txt".into(),
        },
        ModelEntry {
            id: "legacy".into(),
            label: "Model bawaan lama (PP-OCRv6)".into(),
            model: "models/PP-OCRv6_small_rec_onnx.onnx".into(),
            dict: "models/ppocrv6_dict.txt".into(),
        },
    ];
    if std::path::Path::new("/app/data/models/rec_plat.onnx").exists() {
        out.push(ModelEntry {
            id: "custom".into(),
            label: "Model unggahan / hasil trainer (/app/data/models)".into(),
            model: "/app/data/models/rec_plat.onnx".into(),
            dict: "/app/data/models/charset_nospace.txt".into(),
        });
    }
    out.extend(candidate_model_entries(std::path::Path::new(
        "/app/data/models/candidates",
    )));
    out
}

fn active_model_path() -> String {
    crate::lpr::model_profile::active_paths()
        .map(|paths| paths.ocr_model)
        .or_else(|| {
            crate::lpr::model_profile::configured_paths()
                .ok()
                .map(|(_, paths)| paths.ocr_model)
        })
        .unwrap_or_else(|| {
            crate::lpr::model_profile::resolve_paths(
                crate::lpr::model_profile::ProfileId::A,
                Default::default(),
            )
            .ocr_model
        })
}

#[utoipa::path(
    get,
    path = "/api/ocr-train/models",
    responses(
        (status = 200, description = "Daftar model OCR bawaan, unggahan, dan kandidat; beserta model aktif"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Daftar model OCR tersedia + status aktif (bisa diunduh / dipilih dari UI).
pub async fn ocr_train_models(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Json<Value> {
    let active = active_model_path();
    let items: Vec<Value> = model_catalog()
        .into_iter()
        .map(|m| {
            let size = std::fs::metadata(&m.model).map(|x| x.len()).unwrap_or(0);
            let dict_ok = std::path::Path::new(&m.dict).is_file();
            json!({
                "id": m.id,
                "label": m.label,
                "model": m.model,
                "dict_path": m.dict,
                "active": active == m.model || (m.id == "rec_plat" && active.is_empty()),
                "onnx_bytes": size,
                "dict_ok": dict_ok,
            })
        })
        .collect();
    Json(json!({ "active_model": active, "items": items }))
}

#[utoipa::path(
    get,
    path = "/api/ocr-train/models/{id}/{kind}",
    params(
        ("id" = String, Path, description = "rec_plat | legacy | custom | candidate-<folder>"),
        ("kind" = String, Path, description = "onnx | dict")
    ),
    responses(
        (status = 200, description = "Isi file model (onnx) atau kamus (dict) untuk diunduh"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Model tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Unduh file model (.onnx) atau kamus (dict) dari daftar model tersedia.
pub async fn ocr_train_model_download(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
    Path((id, kind)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let entry = model_catalog()
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| AppError::not_found(format!("Model '{id}' tidak ditemukan")))?;
    let path = match kind.as_str() {
        "onnx" => entry.model.as_str(),
        "dict" => entry.dict.as_str(),
        _ => return Err(AppError::bad_request("kind harus 'onnx' atau 'dict'")),
    };
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| AppError::not_found(format!("File {path} tidak bisa dibaca: {e}")))?;
    let filename = std::path::Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "model.bin".to_string());
    let ctype = if kind == "onnx" {
        "application/octet-stream"
    } else {
        "text/plain; charset=utf-8"
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, ctype.parse().unwrap());
    headers.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{filename}\"")
            .parse()
            .unwrap(),
    );
    Ok((headers, bytes).into_response())
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct SelectModelPayload {
    /// id dari GET /api/ocr-train/models (termasuk candidate-<folder>)
    pub id: String,
}

#[utoipa::path(
    post,
    path = "/api/ocr-train/models/select",
    request_body = SelectModelPayload,
    responses(
        (status = 200, description = "Model dipilih; backend restart otomatis untuk memuatnya"),
        (status = 400, description = "Model tidak dikenal / file tidak ada", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Pilih model OCR aktif dari daftar bawaan/unggahan (rollback cukup pilih 'legacy').
pub async fn ocr_train_model_select(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<SelectModelPayload>,
) -> Result<Json<Value>, AppError> {
    let entry = model_catalog()
        .into_iter()
        .find(|m| m.id == payload.id)
        .ok_or_else(|| AppError::bad_request(format!("Model '{}' tidak dikenal", payload.id)))?;
    if !std::path::Path::new(&entry.model).is_file() {
        return Err(AppError::bad_request(format!(
            "File model {} tidak ada",
            entry.model
        )));
    }
    if !std::path::Path::new(&entry.dict).is_file() {
        return Err(AppError::bad_request(format!(
            "File dict {} tidak ada",
            entry.dict
        )));
    }
    for (key, value) in [
        ("tune.PLATE_OCR_MODEL", entry.model.to_string()),
        ("tune.PLATE_OCR_DICT", entry.dict.to_string()),
    ] {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(&value)
        .execute(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    }
    crate::config::set_override("PLATE_OCR_MODEL", Some(&entry.model));
    crate::config::set_override("PLATE_OCR_DICT", Some(&entry.dict));
    tracing::info!("[OCR-TRAIN] model dipilih: {} ({})", entry.id, entry.model);
    schedule_restart().await;
    Ok(Json(json!({
        "ok": true,
        "message": format!("Model '{}' dipilih. Backend restart otomatis (~5-10 detik).", entry.label),
        "model_path": entry.model,
        "restarting": true
    })))
}

#[utoipa::path(
    get,
    path = "/api/ocr-train/trainer-pack",
    responses(
        (status = 200, description = "Unduh paket trainer OCR (.zip) siap pakai di host GPU"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Paket tidak tersedia di image", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "OCR Training"
)]
/// Paket trainer.zip (server trainer, skrip setup, font, dataset contoh) untuk dijalankan di PC ber-GPU.
pub async fn ocr_train_pack(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Response, AppError> {
    let path = "/app/assets/trainer_pack.zip";
    let bytes = tokio::fs::read(path).await.map_err(|_| {
        AppError::not_found("Paket trainer tidak ada di image (/app/assets/trainer_pack.zip)")
    })?;
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "application/zip".parse().unwrap());
    headers.insert(
        header::CONTENT_DISPOSITION,
        "attachment; filename=\"trainer_pack.zip\"".parse().unwrap(),
    );
    Ok((headers, bytes).into_response())
}

#[cfg(test)]
mod model_catalog_tests {
    use super::candidate_model_entries;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn lists_only_complete_candidate_model_pairs() {
        let root = std::env::temp_dir().join(format!(
            "ocr-catalog-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let valid = root.join("history_corrected");
        let missing_dict = root.join("missing_dict");
        let invalid_dict = root.join("invalid_dict");
        let unsafe_id = root.join("not.a.safe-id");
        let unsafe_filename = root.join("unsafe_filename");
        for dir in [
            &valid,
            &missing_dict,
            &invalid_dict,
            &unsafe_id,
            &unsafe_filename,
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        let model = vec![0; 1_000_000];
        let valid_dict = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
            .chars()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(valid.join("candidate.onnx"), &model).unwrap();
        fs::write(valid.join("charset_nospace.txt"), &valid_dict).unwrap();
        fs::write(missing_dict.join("candidate.onnx"), &model).unwrap();
        fs::write(invalid_dict.join("candidate.onnx"), &model).unwrap();
        fs::write(invalid_dict.join("charset_nospace.txt"), "abc\n").unwrap();
        fs::write(unsafe_id.join("candidate.onnx"), &model).unwrap();
        fs::write(unsafe_id.join("charset_nospace.txt"), &valid_dict).unwrap();
        fs::write(unsafe_filename.join("bad\"name.onnx"), &model).unwrap();
        fs::write(unsafe_filename.join("charset_nospace.txt"), &valid_dict).unwrap();

        let entries = candidate_model_entries(&root);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "candidate-history_corrected");
        assert_eq!(
            PathBuf::from(&entries[0].model),
            valid.join("candidate.onnx")
        );
        assert_eq!(
            PathBuf::from(&entries[0].dict),
            valid.join("charset_nospace.txt")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
