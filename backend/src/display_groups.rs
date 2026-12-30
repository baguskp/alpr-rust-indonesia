use sha2::{Digest, Sha256};
use sqlx::{Pool, Sqlite};

use crate::{
    error::AppError,
    models::{CameraGroup, PlateRead},
};

pub fn generate_display_token() -> String {
    let bytes: [u8; 32] = rand::random();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn hash_display_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn display_url(slug: &str, token: &str) -> String {
    format!("/display/group/{slug}?token={token}")
}

pub fn traffic_display_url(slug: &str, token: &str) -> String {
    format!("/traffic-display/group/{slug}?token={token}")
}

pub fn verify_display_token(token: &str, expected_hash: &str) -> bool {
    let actual = hash_display_token(token);
    actual.as_bytes().len() == expected_hash.as_bytes().len()
        && actual
            .as_bytes()
            .iter()
            .zip(expected_hash.as_bytes())
            .fold(0u8, |diff, (left, right)| diff | (left ^ right))
            == 0
}

pub fn validate_group_name(name: &str) -> Result<String, AppError> {
    let value = name.trim();
    if value.is_empty() || value.chars().count() > 80 {
        return Err(AppError::bad_request("Nama grup harus 1-80 karakter"));
    }
    Ok(value.to_string())
}

pub fn display_crop_path(original: Option<&str>, rectified: Option<&str>) -> Option<String> {
    original.or(rectified).map(str::to_owned)
}

pub fn validate_group_slug(slug: &str) -> Result<String, AppError> {
    let value = slug.trim().to_ascii_lowercase();
    if value.is_empty()
        || value.len() > 80
        || !value.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        || value.starts_with('-')
        || value.ends_with('-')
    {
        return Err(AppError::bad_request(
            "Slug grup hanya boleh berisi huruf kecil, angka, dan tanda minus",
        ));
    }
    Ok(value)
}

pub async fn record_group_display_events(
    db: &Pool<Sqlite>,
    read: &PlateRead,
) -> Result<(), AppError> {
    let Some(camera_id) = read.camera_id else {
        return Ok(());
    };
    let groups: Vec<i64> = sqlx::query_scalar(
        "SELECT group_id FROM camera_group_members gm JOIN camera_groups g ON g.id = gm.group_id WHERE gm.camera_id = ? AND g.enabled = 1",
    )
    .bind(camera_id)
    .fetch_all(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    for group_id in groups {
        let duplicate: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM group_display_events WHERE group_id = ? AND dedupe_key = ? AND created_at >= datetime('now', '-30 seconds') LIMIT 1",
        )
        .bind(group_id)
        .bind(&read.plate)
        .fetch_optional(db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        if duplicate.is_some() {
            continue;
        }
        sqlx::query(
            "INSERT INTO group_display_events (group_id, plate_read_id, plate, camera_id, confidence, detection_status, crop_path, occurred_at, dedupe_key) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(group_id)
        .bind(read.id)
        .bind(&read.plate)
        .bind(camera_id)
        .bind(read.confidence)
        .bind(&read.detection_status)
        .bind(display_crop_path(
            read.plate_crop_original.as_deref(),
            read.plate_crop.as_deref(),
        ))
        .bind(read.timestamp.to_rfc3339())
        .bind(&read.plate)
        .execute(db)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}

pub async fn resolve_public_group(
    db: &Pool<Sqlite>,
    slug: &str,
    token: &str,
) -> Result<Option<CameraGroup>, AppError> {
    let group = sqlx::query_as::<_, CameraGroup>(
        "SELECT id, name, slug, display_token_hash, enabled, created_at, updated_at FROM camera_groups WHERE slug = ? AND enabled = 1",
    )
    .bind(slug)
    .fetch_optional(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    Ok(group.filter(|group| verify_display_token(token, &group.display_token_hash)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_hash_verifies_without_accepting_prefixes() {
        let token = generate_display_token();
        let hash = hash_display_token(&token);
        assert!(verify_display_token(&token, &hash));
        assert!(!verify_display_token(&format!("{token}x"), &hash));
        assert!(!verify_display_token(&token, ""));
    }

    #[test]
    fn prefers_original_crop_and_falls_back_to_rectified_crop() {
        assert_eq!(
            display_crop_path(Some("original.webp"), Some("rectified.webp")),
            Some("original.webp".to_string())
        );
        assert_eq!(
            display_crop_path(None, Some("rectified.webp")),
            Some("rectified.webp".to_string())
        );
        assert_eq!(display_crop_path(None, None), None);
    }

    #[test]
    fn validates_safe_group_slugs() {
        assert_eq!(validate_group_slug("Timbangan-1").unwrap(), "timbangan-1");
        assert!(validate_group_slug("../secret").is_err());
        assert!(validate_group_slug("-").is_err());
    }

    #[test]
    fn builds_stable_display_url_from_slug_and_token() {
        assert_eq!(
            display_url("timbangan-1", "token-abc"),
            "/display/group/timbangan-1?token=token-abc"
        );
        assert_eq!(
            traffic_display_url("timbangan-1", "token-abc"),
            "/traffic-display/group/timbangan-1?token=token-abc"
        );
    }
}
