use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::auth::UserRole;
use super::package::BackupError;

fn default_active() -> bool {
    true
}

fn default_traffic_mode() -> String {
    "plate".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigUser {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
    pub is_admin: bool,
    #[serde(default)]
    pub must_change_password: bool,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default = "default_active")]
    pub active: bool,
    #[serde(default)]
    pub session_version: i64,
}

impl ConfigUser {
    fn canonical_role(&self) -> &'static str {
        match self.role.as_deref() {
            Some(role) => UserRole::parse(role).unwrap_or(UserRole::Viewer),
            None => {
                if self.is_admin {
                    UserRole::Admin
                } else {
                    UserRole::Operator
                }
            }
        }
        .as_str()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigSetting {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigCamera {
    pub id: i64,
    pub name: String,
    pub rtsp_url: String,
    pub fps: i64,
    pub enabled: bool,
    pub roi: Option<String>,
    pub exclude_zones: Option<String>,
    pub exclude_polygons: Option<String>,
    pub lpr_engine: Option<String>,
    pub rtsp_auth_enc: Option<String>,
    pub display_zoom: bool,
    pub batch_enabled: bool,
    pub batch_idle_secs: i64,
    #[serde(default = "default_traffic_mode")]
    pub traffic_mode: String,
    #[serde(default)]
    pub traffic_direction: Option<String>,
    #[serde(default)]
    pub count_line: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigTrafficAdjustment {
    pub id: i64,
    pub amount: f64,
    pub kind: String,
    pub reason: String,
    pub effective_at: String,
    pub actor_user_id: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigAllowList {
    pub plate: String,
    pub expiry_date: Option<String>,
    pub name: Option<String>,
    pub metadata: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigAction {
    pub id: i64,
    pub name: String,
    pub method: String,
    pub url: String,
    pub auth_type: String,
    pub auth_data: Option<String>,
    pub headers: Option<String>,
    pub body_template: Option<String>,
    pub created_at: Option<String>,
    pub delay_seconds: Option<i64>,
    pub camera_id: Option<i64>,
    pub kind: String,
    pub enabled: bool,
    pub last_status: Option<i64>,
    pub last_ok: Option<bool>,
    pub last_error: Option<String>,
    pub last_response: Option<String>,
    pub last_run_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigCorrection {
    pub raw: String,
    pub corrected: String,
    pub hits: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub confirmations: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigAnomalyCategory {
    pub id: i64,
    pub name: String,
    pub is_active: bool,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigCameraGroup {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub display_token_hash: String,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub display_token_enc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
pub struct ConfigGroupMember {
    pub group_id: i64,
    pub camera_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigurationSnapshot {
    pub format_version: u32,
    pub schema_version: String,
    pub users: Vec<ConfigUser>,
    pub settings: Vec<ConfigSetting>,
    pub cameras: Vec<ConfigCamera>,
    pub allow_list: Vec<ConfigAllowList>,
    pub custom_actions: Vec<ConfigAction>,
    pub plate_corrections: Vec<ConfigCorrection>,
    pub history_anomaly_categories: Vec<ConfigAnomalyCategory>,
    pub camera_groups: Vec<ConfigCameraGroup>,
    pub camera_group_members: Vec<ConfigGroupMember>,
    #[serde(default)]
    pub traffic_adjustments: Vec<ConfigTrafficAdjustment>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoreMapping {
    pub camera_ids: std::collections::HashMap<i64, i64>,
    pub group_ids: std::collections::HashMap<i64, i64>,
}

pub async fn export_configuration(pool: &SqlitePool) -> Result<ConfigurationSnapshot, BackupError> {
    Ok(ConfigurationSnapshot {
        format_version: 3,
        schema_version: current_schema_version(pool).await?,
        users: sqlx::query_as("SELECT id, username, password_hash, is_admin, must_change_password, role, active, session_version FROM users ORDER BY id")
            .fetch_all(pool)
            .await?,
        settings: sqlx::query_as("SELECT key, value FROM settings ORDER BY key")
            .fetch_all(pool)
            .await?,
        cameras: sqlx::query_as("SELECT id, name, rtsp_url, fps, enabled, roi, exclude_zones, exclude_polygons, lpr_engine, rtsp_auth_enc, display_zoom, batch_enabled, batch_idle_secs, traffic_mode, traffic_direction, count_line FROM cameras ORDER BY id")
            .fetch_all(pool)
            .await?,
        allow_list: sqlx::query_as("SELECT plate, expiry_date, name, metadata, enabled FROM allow_list ORDER BY plate")
            .fetch_all(pool)
            .await?,
        custom_actions: sqlx::query_as("SELECT id, name, method, url, auth_type, auth_data, headers, body_template, created_at, delay_seconds, camera_id, kind, enabled, last_status, last_ok, last_error, last_response, last_run_at FROM custom_actions ORDER BY id")
            .fetch_all(pool)
            .await?,
        plate_corrections: sqlx::query_as("SELECT raw, corrected, hits, created_at, updated_at, confirmations FROM plate_corrections ORDER BY raw")
            .fetch_all(pool)
            .await?,
        history_anomaly_categories: sqlx::query_as("SELECT id, name, is_active, created_at FROM history_anomaly_categories ORDER BY id")
            .fetch_all(pool)
            .await?,
        camera_groups: sqlx::query_as("SELECT id, name, slug, display_token_hash, enabled, created_at, updated_at, display_token_enc FROM camera_groups ORDER BY id")
            .fetch_all(pool)
            .await?,
        camera_group_members: sqlx::query_as("SELECT group_id, camera_id FROM camera_group_members ORDER BY group_id, camera_id")
            .fetch_all(pool)
            .await?,
        traffic_adjustments: sqlx::query_as("SELECT id, amount, kind, reason, effective_at, actor_user_id, created_at FROM traffic_balance_adjustments ORDER BY effective_at, id")
            .fetch_all(pool)
            .await?,
    })
}

pub async fn current_schema_version(pool: &SqlitePool) -> Result<String, BackupError> {
    let version: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await?;
    Ok(version.unwrap_or_default().to_string())
}

pub async fn assert_clean_target(pool: &SqlitePool) -> Result<(), BackupError> {
    let reads: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plate_reads")
        .fetch_one(pool)
        .await?;
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM group_display_events")
        .fetch_one(pool)
        .await?;
    let crossings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM traffic_crossings")
        .fetch_one(pool)
        .await?;
    if reads > 0 || events > 0 || crossings > 0 {
        return Err(BackupError::Invalid(
            "configuration restore requires a target with no history or display events".into(),
        ));
    }
    Ok(())
}

pub async fn restore_configuration(
    tx: &mut Transaction<'_, Sqlite>,
    snapshot: &ConfigurationSnapshot,
) -> Result<RestoreMapping, BackupError> {
    if !matches!(snapshot.format_version, 1 | 2 | 3) {
        return Err(BackupError::Invalid(
            "unsupported configuration format".into(),
        ));
    }

    sqlx::query("DELETE FROM camera_group_members")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM traffic_balance_adjustments")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM custom_actions")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM camera_groups")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM cameras")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM allow_list")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM plate_corrections")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM history_anomaly_categories")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM settings")
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM users").execute(&mut **tx).await?;

    let mut mapping = RestoreMapping::default();
    for camera in &snapshot.cameras {
        sqlx::query("INSERT INTO cameras (id, name, rtsp_url, fps, enabled, roi, exclude_zones, exclude_polygons, lpr_engine, rtsp_auth_enc, display_zoom, batch_enabled, batch_idle_secs, traffic_mode, traffic_direction, count_line) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(camera.id)
            .bind(&camera.name)
            .bind(&camera.rtsp_url)
            .bind(camera.fps)
            .bind(camera.enabled)
            .bind(&camera.roi)
            .bind(&camera.exclude_zones)
            .bind(&camera.exclude_polygons)
            .bind(&camera.lpr_engine)
            .bind(&camera.rtsp_auth_enc)
            .bind(camera.display_zoom)
            .bind(camera.batch_enabled)
            .bind(camera.batch_idle_secs)
            .bind(&camera.traffic_mode)
            .bind(&camera.traffic_direction)
            .bind(&camera.count_line)
            .execute(&mut **tx)
            .await?;
        mapping.camera_ids.insert(camera.id, camera.id);
    }

    for group in &snapshot.camera_groups {
        sqlx::query("INSERT INTO camera_groups (id, name, slug, display_token_hash, enabled, created_at, updated_at, display_token_enc) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(group.id)
            .bind(&group.name)
            .bind(&group.slug)
            .bind(&group.display_token_hash)
            .bind(group.enabled)
            .bind(&group.created_at)
            .bind(&group.updated_at)
            .bind(&group.display_token_enc)
            .execute(&mut **tx)
            .await?;
        mapping.group_ids.insert(group.id, group.id);
    }

    for setting in &snapshot.settings {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?)")
            .bind(&setting.key)
            .bind(&setting.value)
            .execute(&mut **tx)
            .await?;
    }
    for user in &snapshot.users {
        sqlx::query("INSERT INTO users (id, username, password_hash, is_admin, must_change_password, role, active, session_version) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(user.id)
            .bind(&user.username)
            .bind(&user.password_hash)
            .bind(user.is_admin)
            .bind(user.must_change_password)
            .bind(user.canonical_role())
            .bind(user.active)
            .bind(user.session_version)
            .execute(&mut **tx)
            .await?;
    }
    for adjustment in &snapshot.traffic_adjustments {
        sqlx::query("INSERT INTO traffic_balance_adjustments (id, amount, kind, reason, effective_at, actor_user_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(adjustment.id)
            .bind(adjustment.amount)
            .bind(&adjustment.kind)
            .bind(&adjustment.reason)
            .bind(&adjustment.effective_at)
            .bind(adjustment.actor_user_id)
            .bind(&adjustment.created_at)
            .execute(&mut **tx)
            .await?;
    }
    for entry in &snapshot.allow_list {
        sqlx::query("INSERT INTO allow_list (plate, expiry_date, name, metadata, enabled) VALUES (?, ?, ?, ?, ?)")
            .bind(&entry.plate)
            .bind(&entry.expiry_date)
            .bind(&entry.name)
            .bind(&entry.metadata)
            .bind(entry.enabled)
            .execute(&mut **tx)
            .await?;
    }
    for category in &snapshot.history_anomaly_categories {
        sqlx::query("INSERT INTO history_anomaly_categories (id, name, is_active, created_at) VALUES (?, ?, ?, ?)")
            .bind(category.id)
            .bind(&category.name)
            .bind(category.is_active)
            .bind(&category.created_at)
            .execute(&mut **tx)
            .await?;
    }
    for correction in &snapshot.plate_corrections {
        sqlx::query("INSERT INTO plate_corrections (raw, corrected, hits, created_at, updated_at, confirmations) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&correction.raw)
            .bind(&correction.corrected)
            .bind(correction.hits)
            .bind(&correction.created_at)
            .bind(&correction.updated_at)
            .bind(correction.confirmations)
            .execute(&mut **tx)
            .await?;
    }
    for action in &snapshot.custom_actions {
        let camera_id = action
            .camera_id
            .and_then(|id| mapping.camera_ids.get(&id).copied());
        sqlx::query("INSERT INTO custom_actions (id, name, method, url, auth_type, auth_data, headers, body_template, created_at, delay_seconds, camera_id, kind, enabled, last_status, last_ok, last_error, last_response, last_run_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(action.id)
            .bind(&action.name)
            .bind(&action.method)
            .bind(&action.url)
            .bind(&action.auth_type)
            .bind(&action.auth_data)
            .bind(&action.headers)
            .bind(&action.body_template)
            .bind(&action.created_at)
            .bind(action.delay_seconds)
            .bind(camera_id)
            .bind(&action.kind)
            .bind(action.enabled)
            .bind(action.last_status)
            .bind(action.last_ok)
            .bind(&action.last_error)
            .bind(&action.last_response)
            .bind(&action.last_run_at)
            .execute(&mut **tx)
            .await?;
    }
    for member in &snapshot.camera_group_members {
        let group_id = mapping
            .group_ids
            .get(&member.group_id)
            .copied()
            .ok_or_else(|| {
                BackupError::Invalid(format!(
                    "camera group {} missing from snapshot",
                    member.group_id
                ))
            })?;
        let camera_id = mapping
            .camera_ids
            .get(&member.camera_id)
            .copied()
            .ok_or_else(|| {
                BackupError::Invalid(format!("camera {} missing from snapshot", member.camera_id))
            })?;
        sqlx::query("INSERT INTO camera_group_members (group_id, camera_id) VALUES (?, ?)")
            .bind(group_id)
            .bind(camera_id)
            .execute(&mut **tx)
            .await?;
    }

    Ok(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_snapshot_serializes_only_configuration_sections() {
        let snapshot = ConfigurationSnapshot {
            format_version: 1,
            schema_version: "test".into(),
            users: Vec::new(),
            settings: vec![ConfigSetting {
                key: "gate_enabled".into(),
                value: "true".into(),
            }],
            cameras: Vec::new(),
            allow_list: Vec::new(),
            custom_actions: Vec::new(),
            plate_corrections: Vec::new(),
            history_anomaly_categories: Vec::new(),
            camera_groups: Vec::new(),
            camera_group_members: Vec::new(),
            traffic_adjustments: Vec::new(),
        };
        let json = serde_json::to_value(snapshot).unwrap();
        assert!(json.get("settings").is_some());
        assert!(json.get("plate_reads").is_none());
        assert!(json.get("snapshots").is_none());
    }

    #[test]
    fn legacy_user_backup_derives_role_and_safe_defaults() {
        let user: ConfigUser = serde_json::from_value(serde_json::json!({
            "id": 7,
            "username": "legacy-admin",
            "password_hash": "hash",
            "is_admin": true
        }))
        .unwrap();

        assert_eq!(user.canonical_role(), "admin");
        assert!(user.active);
        assert!(!user.must_change_password);
        assert_eq!(user.session_version, 0);
    }

    #[test]
    fn unknown_user_backup_role_is_safe() {
        let user = ConfigUser {
            id: 9,
            username: "unknown-role".into(),
            password_hash: "hash".into(),
            is_admin: true,
            must_change_password: false,
            role: Some("future-role".into()),
            active: true,
            session_version: 0,
        };

        assert_eq!(user.canonical_role(), "viewer");
    }

    #[test]
    fn version_two_user_backup_round_trips_account_state() {
        let user = ConfigUser {
            id: 8,
            username: "disabled-viewer".into(),
            password_hash: "hash".into(),
            is_admin: false,
            must_change_password: true,
            role: Some("viewer".into()),
            active: false,
            session_version: 4,
        };
        let decoded: ConfigUser = serde_json::from_value(serde_json::to_value(user).unwrap()).unwrap();

        assert_eq!(decoded.canonical_role(), "viewer");
        assert!(!decoded.active);
        assert!(decoded.must_change_password);
        assert_eq!(decoded.session_version, 4);
    }

    #[test]
    fn version_three_snapshot_round_trips_traffic_configuration() {
        let snapshot = ConfigurationSnapshot {
            format_version: 3,
            schema_version: "test".into(),
            users: Vec::new(),
            settings: Vec::new(),
            cameras: vec![ConfigCamera {
                id: 4,
                name: "Gate".into(),
                rtsp_url: "rtsp://camera".into(),
                fps: 1,
                enabled: true,
                roi: None,
                exclude_zones: None,
                exclude_polygons: None,
                lpr_engine: None,
                rtsp_auth_enc: None,
                display_zoom: false,
                batch_enabled: false,
                batch_idle_secs: 20,
                traffic_mode: "both".into(),
                traffic_direction: Some("entry".into()),
                count_line: Some("10,20,90,80".into()),
            }],
            allow_list: Vec::new(),
            custom_actions: Vec::new(),
            plate_corrections: Vec::new(),
            history_anomaly_categories: Vec::new(),
            camera_groups: Vec::new(),
            camera_group_members: Vec::new(),
            traffic_adjustments: vec![ConfigTrafficAdjustment {
                id: 8,
                amount: 12.0,
                kind: "opening_balance".into(),
                reason: "Morning opening".into(),
                effective_at: "2026-12-30T00:00:00Z".into(),
                actor_user_id: Some(1),
                created_at: "2026-12-30T00:00:00Z".into(),
            }],
        };
        let decoded: ConfigurationSnapshot =
            serde_json::from_value(serde_json::to_value(snapshot).unwrap()).unwrap();

        assert_eq!(decoded.format_version, 3);
        assert_eq!(decoded.cameras[0].traffic_mode, "both");
        assert_eq!(decoded.cameras[0].traffic_direction.as_deref(), Some("entry"));
        assert_eq!(decoded.cameras[0].count_line.as_deref(), Some("10,20,90,80"));
        assert_eq!(decoded.traffic_adjustments[0].amount, 12.0);
    }
}
