use axum::{extract::State, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    config,
    error::{AppError, AppErrorResponse},
    models::User,
    state::AppState,
};

/// Parameter yang boleh diubah dari panel Setting (bukan env), dengan rentang aman.
struct Knob {
    key: &'static str,
    default: f64,
    min: f64,
    max: f64,
}

const KNOBS: &[Knob] = &[
    Knob {
        key: "PLATE_DETECTOR_INPUT",
        default: 640.0,
        min: 320.0,
        max: 1280.0,
    },
    Knob {
        key: "PLATE_NMS_IOU",
        default: 0.45,
        min: 0.1,
        max: 0.9,
    },
    Knob {
        key: "PLATE_TILE_GRID",
        default: 1.0,
        min: 1.0,
        max: 4.0,
    },
    Knob {
        key: "PLATE_TILE_OVERLAP",
        default: 0.15,
        min: 0.0,
        max: 0.4,
    },
    Knob {
        key: "PLATE_CHAR_MIN_VOTES",
        default: 2.0,
        min: 2.0,
        max: 5.0,
    },
    Knob {
        key: "PLATE_MAX_LEN",
        default: 9.0,
        min: 3.0,
        max: 12.0,
    },
    Knob {
        key: "PLATE_PREFIX_MAX",
        default: 2.0,
        min: 1.0,
        max: 4.0,
    },
    Knob {
        key: "PLATE_DIGITS_MAX",
        default: 4.0,
        min: 1.0,
        max: 6.0,
    },
    Knob {
        key: "PLATE_SUFFIX_MAX",
        default: 3.0,
        min: 1.0,
        max: 4.0,
    },
    Knob {
        key: "PLATE_CROP_PADDING",
        default: 3.0,
        min: 0.0,
        max: 20.0,
    },
    Knob {
        key: "PLATE_CROP_UPSCALE",
        default: 3.0,
        min: 1.0,
        max: 8.0,
    },
    Knob {
        key: "SNAPSHOT_CROP_UPSCALE",
        default: 3.0,
        min: 1.0,
        max: 8.0,
    },
    Knob {
        key: "SNAPSHOT_CROP_QUALITY",
        default: 85.0,
        min: 20.0,
        max: 95.0,
    },
    Knob {
        key: "SNAPSHOT_QUALITY",
        default: 60.0,
        min: 20.0,
        max: 95.0,
    },
    Knob {
        key: "UNCONFIRMED_COOLDOWN_SECS",
        default: 60.0,
        min: 5.0,
        max: 600.0,
    },
    Knob {
        key: "RECTIFY_TIMEOUT_SECS",
        default: 2.0,
        min: 1.0,
        max: 15.0,
    },
    Knob {
        key: "UPSCALE_TIMEOUT_SECS",
        default: 30.0,
        min: 1.0,
        max: 120.0,
    },
    Knob {
        key: "UPSCALE_MIN_CONFIDENCE",
        default: 0.85,
        min: 0.0,
        max: 1.0,
    },
    Knob {
        key: "ENRICHMENT_CONCURRENCY",
        default: 2.0,
        min: 1.0,
        max: 4.0,
    },
    Knob {
        key: "SECOND_OPINION_CONCURRENCY",
        default: 2.0,
        min: 1.0,
        max: 4.0,
    },
    Knob {
        key: "WEBHOOK_TIMEOUT_SECS",
        default: 10.0,
        min: 1.0,
        max: 60.0,
    },
    Knob {
        key: "WEBHOOK_RETRY_MAX",
        default: 2.0,
        min: 0.0,
        max: 5.0,
    },
    Knob {
        key: "GATE_TIMEOUT_SECS",
        default: 3.0,
        min: 1.0,
        max: 15.0,
    },
    Knob {
        key: "NOTIFY_TZ_OFFSET_HOURS",
        default: 7.0,
        min: -12.0,
        max: 14.0,
    },
    Knob {
        key: "SNAPSHOT_CROP_PADDING",
        default: 14.0,
        min: 0.0,
        max: 40.0,
    },
    Knob {
        key: "PLATE_DETECTOR_CONF",
        default: 0.45,
        min: 0.05,
        max: 0.95,
    },
    Knob {
        key: "PLATE_MIN_VOTES",
        default: 2.0,
        min: 1.0,
        max: 5.0,
    },
    Knob {
        key: "PLATE_VOTE_WINDOW_SECS",
        default: 5.0,
        min: 2.0,
        max: 30.0,
    },
    Knob {
        key: "PLATE_DEBOUNCE_SECS",
        default: 30.0,
        min: 5.0,
        max: 300.0,
    },
    Knob {
        key: "PLATE_PASS_WINDOW_SECS",
        default: 12.0,
        min: 3.0,
        max: 60.0,
    },
    Knob {
        key: "PLATE_MIN_LEN",
        default: 3.0,
        min: 3.0,
        max: 8.0,
    },
    Knob {
        key: "PLATE_MIN_WIDTH_PX",
        default: 0.0,
        min: 0.0,
        max: 200.0,
    },
    Knob {
        key: "PLATE_UNCERTAIN_CHAR_SCORE",
        default: 0.7,
        min: 0.0,
        max: 0.95,
    },
    Knob {
        key: "UNCONFIRMED_MIN_CONFIDENCE",
        default: 0.85,
        min: 0.5,
        max: 0.99,
    },
    Knob {
        key: "HISTORY_REFERENCE_WINDOW_MINUTES",
        default: 30.0,
        min: 1.0,
        max: 120.0,
    },
    Knob {
        key: "HISTORY_REFERENCE_MAX_CANDIDATES",
        default: 3.0,
        min: 1.0,
        max: 10.0,
    },
    Knob {
        key: "HISTORY_REFERENCE_MIN_CONFIDENCE",
        default: 0.95,
        min: 0.5,
        max: 1.0,
    },
];

const BOOL_KNOBS: &[&str] = &[
    "STORE_UNCONFIRMED",
    "RECTIFY_ENABLED",
    "WEBHOOK_ALLOW_PRIVATE",
    "PLATE_REQUIRE_DIGITS",
    "SECOND_OPINION_ENABLED",
];

fn current_values() -> Value {
    let mut map = serde_json::Map::new();

    for knob in KNOBS {
        let value = config::f32_var(knob.key, knob.default as f32);
        // Bulatkan supaya tidak muncul 0.449999988 di UI
        let rounded = (value as f64 * 1000.0).round() / 1000.0;
        map.insert(knob.key.to_string(), json!(rounded));
    }
    for key in BOOL_KNOBS {
        let default = matches!(
            *key,
            "PLATE_REQUIRE_DIGITS" | "SECOND_OPINION_ENABLED" | "RECTIFY_ENABLED"
        );
        map.insert(key.to_string(), json!(config::bool_var(key, default)));
    }

    let mut defaults = serde_json::Map::new();
    for knob in KNOBS {
        let rounded = (knob.default * 1000.0).round() / 1000.0;
        defaults.insert(knob.key.to_string(), json!(rounded));
    }
    for key in BOOL_KNOBS {
        let default = matches!(
            *key,
            "PLATE_REQUIRE_DIGITS" | "SECOND_OPINION_ENABLED" | "RECTIFY_ENABLED"
        );
        defaults.insert(key.to_string(), json!(default));
    }
    map.insert("defaults".to_string(), Value::Object(defaults));

    Value::Object(map)
}

#[utoipa::path(
    get,
    path = "/api/settings/tuning",
    responses(
        (status = 200, description = "Nilai pengaturan deteksi saat ini"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Settings"
)]
pub async fn get_tuning(
    State(_state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Json<Value> {
    Json(current_values())
}

#[derive(Debug, Deserialize)]
pub struct TuningPayload(serde_json::Map<String, Value>);

#[utoipa::path(
    put,
    path = "/api/settings/tuning",
    request_body = Object,
    responses(
        (status = 200, description = "Pengaturan disimpan dan langsung berlaku"),
        (status = 400, description = "Nilai di luar rentang", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Settings"
)]
/// Simpan sebagian/seluruh parameter tuning. Berlaku langsung (tanpa restart).
pub async fn update_tuning(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<TuningPayload>,
) -> Result<Json<Value>, AppError> {
    let mut applied = Vec::new();

    for (key, value) in payload.0.iter() {
        let normalized: String = if let Some(knob) = KNOBS.iter().find(|k| k.key == key) {
            let number = value
                .as_f64()
                .ok_or_else(|| AppError::bad_request(format!("{key} harus angka")))?;
            if number < knob.min || number > knob.max {
                return Err(AppError::bad_request(format!(
                    "{key} harus antara {} dan {}",
                    knob.min, knob.max
                )));
            }
            number.to_string()
        } else if BOOL_KNOBS.iter().any(|k| k == key) {
            let flag = value
                .as_bool()
                .ok_or_else(|| AppError::bad_request(format!("{key} harus true/false")))?;
            if flag {
                "1".to_string()
            } else {
                "0".to_string()
            }
        } else {
            return Err(AppError::bad_request(format!(
                "parameter '{key}' tidak boleh diubah dari panel ini"
            )));
        };

        sqlx::query(
            r#"
            INSERT INTO settings (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(format!("tune.{key}"))
        .bind(&normalized)
        .execute(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

        config::set_override(key, Some(&normalized));
        applied.push(key.clone());
    }

    tracing::info!("[SETTING] parameter deteksi diubah: {:?}", applied);

    Ok(Json(current_values()))
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct LprEngineResponse {
    /// "rust" atau "fastalpr" (setelan global, dipakai kamera tanpa pilihan sendiri)
    pub engine: String,
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct LprEnginePayload {
    pub engine: String,
}

#[utoipa::path(
    get,
    path = "/api/settings/lpr-engine",
    responses(
        (status = 200, description = "Mesin LPR global", body = LprEngineResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Settings"
)]
pub async fn get_lpr_engine() -> Json<LprEngineResponse> {
    let raw = config::get("LPR_ENGINE").unwrap_or_else(|| "rust".to_string());
    let engine = match raw.trim().to_ascii_lowercase().as_str() {
        "fastalpr" => "fastalpr",
        "fastalpr-ocr" => "fastalpr-ocr",
        _ => "rust",
    };
    Json(LprEngineResponse {
        engine: engine.to_string(),
    })
}

#[utoipa::path(
    put,
    path = "/api/settings/lpr-engine",
    request_body = LprEnginePayload,
    responses(
        (status = 200, description = "Mesin LPR global diubah (berlaku tanpa restart)", body = LprEngineResponse),
        (status = 400, description = "Nilai tidak valid", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Settings"
)]
pub async fn update_lpr_engine(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Json(payload): Json<LprEnginePayload>,
) -> Result<Json<LprEngineResponse>, AppError> {
    let engine = payload.engine.trim().to_ascii_lowercase();
    if engine != "rust" && engine != "fastalpr" && engine != "fastalpr-ocr" {
        return Err(AppError::bad_request(
            "Mesin LPR harus 'rust', 'fastalpr', atau 'fastalpr-ocr'",
        ));
    }
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('tune.LPR_ENGINE', ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&engine)
    .execute(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    config::set_override("LPR_ENGINE", Some(&engine));
    tracing::info!("[SETTING] mesin LPR global diubah ke '{}'", engine);
    Ok(Json(LprEngineResponse { engine }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn exposes_snapshot_crop_padding_knob() {
        let values = super::current_values();
        assert!(values.get("SNAPSHOT_CROP_PADDING").is_some());
        assert_eq!(values["defaults"]["PLATE_MIN_VOTES"], 2.0);
        assert_eq!(values["defaults"]["RECTIFY_ENABLED"], true);
    }

    #[test]
    fn exposes_history_reference_settings() {
        let values = super::current_values();
        assert_eq!(values["HISTORY_REFERENCE_WINDOW_MINUTES"], 30.0);
        assert_eq!(values["HISTORY_REFERENCE_MAX_CANDIDATES"], 3.0);
        assert_eq!(values["HISTORY_REFERENCE_MIN_CONFIDENCE"], 0.95);
        assert_eq!(values["defaults"]["HISTORY_REFERENCE_MIN_CONFIDENCE"], 0.95);
    }
}
