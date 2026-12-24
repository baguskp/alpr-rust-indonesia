use crate::models::VideoFrame;
use image::{DynamicImage, ImageBuffer, Rgb};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};
use webp::Encoder;

pub async fn save(frame: &VideoFrame, plate: &str, snapshot_dir: &str) -> Option<String> {
    let width = frame.width;
    let height = frame.height;
    let buffer = frame.buffer.clone();
    let plate_string = plate.to_string();
    let snapshot_dir = snapshot_dir.to_string();

    tokio::task::spawn_blocking(move || {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();

        let filepath = format!("{snapshot_dir}/{}_{}.webp", plate_string, timestamp);

        let map = buffer.map_readable().ok()?;
        let img_buf =
            ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(width, height, map.as_slice().to_vec())?;
        let dynamic_img = DynamicImage::ImageRgb8(img_buf);

        // Evidence harus cukup jelas untuk investigasi; default 70 (bisa diatur).
        // Live preview tetap memakai JPEG quality rendah di pipeline GStreamer.
        let quality = std::env::var("SNAPSHOT_QUALITY")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(60.0)
            .clamp(20.0, 95.0);

        let encoder = Encoder::from_image(&dynamic_img).ok()?;
        let encoded_webp = encoder.encode(quality);

        if let Err(e) = fs::write(&filepath, &*encoded_webp) {
            tracing::error!("[SNAPSHOT] gagal menulis {}: {}", filepath, e);
            return None;
        }

        Some(format!("{}_{}.webp", plate_string, timestamp))
    })
    .await
    .ok()
    .flatten()
}

/// Simpan crop plat (warna asli, upscale 3x, WebP kualitas tinggi) untuk verifikasi
/// manusia dan bahan dataset latih. Terpisah dari snapshot full-frame yang q5.
pub async fn save_crop(
    frame: &VideoFrame,
    bbox: (f32, f32, f32, f32),
    plate: &str,
    snapshot_dir: &str,
) -> Option<String> {
    let width = frame.width;
    let height = frame.height;
    let buffer = frame.buffer.clone();
    let plate_string = plate.to_string();
    let snapshot_dir = snapshot_dir.to_string();

    tokio::task::spawn_blocking(move || {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();

        let (x1, y1, x2, y2) = bbox;
        let pad = crate::config::f32_var("SNAPSHOT_CROP_PADDING", 14.0);
        let cx1 = (x1 - pad).max(0.0).min(width.saturating_sub(1) as f32) as u32;
        let cy1 = (y1 - pad).max(0.0).min(height.saturating_sub(1) as f32) as u32;
        let cx2 = (x2 + pad).max(0.0).min(width.saturating_sub(1) as f32) as u32;
        let cy2 = (y2 + pad).max(0.0).min(height.saturating_sub(1) as f32) as u32;
        let cw = cx2.saturating_sub(cx1);
        let ch = cy2.saturating_sub(cy1);
        if cw == 0 || ch == 0 {
            return None;
        }

        let map = buffer.map_readable().ok()?;
        let img_buf =
            ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(width, height, map.as_slice().to_vec())?;
        let dynamic_img = DynamicImage::ImageRgb8(img_buf);

        let crop = dynamic_img.crop_imm(cx1, cy1, cw, ch).resize(
            cw * crate::config::u32_var("SNAPSHOT_CROP_UPSCALE", 3).clamp(1, 8),
            ch * crate::config::u32_var("SNAPSHOT_CROP_UPSCALE", 3).clamp(1, 8),
            image::imageops::FilterType::Lanczos3,
        );

        let encoder = Encoder::from_image(&crop).ok()?;
        let crop_quality = crate::config::f32_var("SNAPSHOT_CROP_QUALITY", 85.0).clamp(20.0, 95.0);
        let encoded_webp = encoder.encode(crop_quality);

        let filename = format!("{}_{}_crop.webp", plate_string, timestamp);
        fs::write(format!("{snapshot_dir}/{filename}"), &*encoded_webp).ok()?;

        Some(filename)
    })
    .await
    .ok()
    .flatten()
}

fn expanded_crop_bounds(
    bbox: (f32, f32, f32, f32),
    frame_width: u32,
    frame_height: u32,
    padding: f32,
) -> Option<(u32, u32, u32, u32)> {
    if frame_width == 0 || frame_height == 0 || !padding.is_finite() || padding < 0.0 {
        return None;
    }
    let (x1, y1, x2, y2) = bbox;
    if ![x1, y1, x2, y2].iter().all(|value| value.is_finite()) {
        return None;
    }
    let left = x1.min(x2) - padding;
    let top = y1.min(y2) - padding;
    let right = x1.max(x2) + padding;
    let bottom = y1.max(y2) + padding;
    let left = left.floor().max(0.0).min(frame_width as f32) as u32;
    let top = top.floor().max(0.0).min(frame_height as f32) as u32;
    let right = right.ceil().max(0.0).min(frame_width as f32) as u32;
    let bottom = bottom.ceil().max(0.0).min(frame_height as f32) as u32;
    (right > left && bottom > top).then_some((left, top, right, bottom))
}

fn encode_expanded_crop(
    frame: &VideoFrame,
    bbox: (f32, f32, f32, f32),
    padding: f32,
) -> Result<Vec<u8>, String> {
    let (x1, y1, x2, y2) = expanded_crop_bounds(bbox, frame.width, frame.height, padding)
        .ok_or_else(|| "ukuran recrop tidak valid".to_string())?;
    let map = frame
        .buffer
        .map_readable()
        .map_err(|error| format!("gagal membaca frame: {error}"))?;
    let image_buffer = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(
        frame.width,
        frame.height,
        map.as_slice().to_vec(),
    )
    .ok_or_else(|| "buffer frame tidak sesuai dimensinya".to_string())?;
    let crop_width = x2 - x1;
    let crop_height = y2 - y1;
    let upscale = crate::config::u32_var("SNAPSHOT_CROP_UPSCALE", 3).clamp(1, 8);
    let crop = DynamicImage::ImageRgb8(image_buffer)
        .crop_imm(x1, y1, crop_width, crop_height)
        .resize(
            crop_width * upscale,
            crop_height * upscale,
            image::imageops::FilterType::Lanczos3,
        );
    let encoder = Encoder::from_image(&crop).map_err(|error| error.to_string())?;
    let quality = crate::config::f32_var("SNAPSHOT_CROP_QUALITY", 85.0).clamp(20.0, 95.0);
    Ok(encoder.encode(quality).to_vec())
}

/// Buat crop turunan Real-ESRGAN untuk review visual.
///
/// File crop asli tidak pernah ditimpa dan kegagalan sidecar tidak menggagalkan
/// penyimpanan event utama.
pub async fn upscale_crop(crop_path: Option<&str>, snapshot_dir: &str) -> Option<String> {
    if !crate::config::bool_var("UPSCALE_ENABLED", false) {
        return None;
    }
    upscale_crop_inner(crop_path, snapshot_dir).await
}

/// Buat ESRGAN atas permintaan operator, tanpa bergantung pada toggle otomatis.
pub async fn upscale_crop_on_demand(crop_path: Option<&str>, snapshot_dir: &str) -> Option<String> {
    upscale_crop_inner(crop_path, snapshot_dir).await
}

async fn upscale_crop_inner(crop_path: Option<&str>, snapshot_dir: &str) -> Option<String> {
    let crop_name = crop_path?;
    let source_name = Path::new(crop_name).file_name()?.to_str()?;
    let input = tokio::fs::read(Path::new(snapshot_dir).join(source_name))
        .await
        .ok()?;
    if input.is_empty() || input.len() > 8 * 1024 * 1024 {
        tracing::warn!("[UPSCALE] crop diabaikan karena ukuran tidak valid");
        return None;
    }

    let url =
        std::env::var("UPSCALE_URL").unwrap_or_else(|_| "http://alpr-ocr:8000/upscale".to_string());
    let timeout_secs = crate::config::u64_var("UPSCALE_TIMEOUT_SECS", 30).clamp(1, 120);
    let response = tokio::time::timeout(
        Duration::from_secs(timeout_secs),
        reqwest::Client::new()
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "image/webp")
            .body(input)
            .send(),
    )
    .await
    .ok()?
    .ok()?;

    if !response.status().is_success() {
        tracing::debug!("[UPSCALE] sidecar mengembalikan {}", response.status());
        return None;
    }
    if response.content_length().unwrap_or(0) > 12 * 1024 * 1024 {
        tracing::warn!("[UPSCALE] respons sidecar terlalu besar");
        return None;
    }
    let output = response.bytes().await.ok()?;
    if output.is_empty() || output.len() > 12 * 1024 * 1024 {
        return None;
    }

    let stem = Path::new(source_name).file_stem()?.to_str()?;
    let enhanced_name = format!("{stem}_esrgan.webp");
    tokio::fs::write(Path::new(snapshot_dir).join(&enhanced_name), &output)
        .await
        .ok()?;
    Some(enhanced_name)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RectifyResult {
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<[[i32; 2]; 4]>,
}

#[derive(Debug)]
pub enum RectifyFailure {
    Geometry(String),
    Service(String),
}

impl std::fmt::Display for RectifyFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Geometry(message) | Self::Service(message) => formatter.write_str(message),
        }
    }
}

/// Simpan hasil rectification yang sudah dipakai OCR tanpa memanggil sidecar lagi.
pub async fn save_rectified_bytes(
    crop_path: Option<&str>,
    bytes: &[u8],
    snapshot_dir: &str,
) -> Option<String> {
    let source_name = Path::new(crop_path?).file_name()?.to_str()?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let stem = Path::new(source_name).file_stem()?.to_str()?;
    let filename = format!("{stem}_rectified.webp");
    tokio::fs::write(Path::new(snapshot_dir).join(&filename), bytes)
        .await
        .ok()?;
    Some(filename)
}

#[derive(Debug)]
pub struct RectifyBytesResult {
    pub bytes: Vec<u8>,
    pub method: Option<String>,
    pub score: Option<f32>,
    pub points: Option<[[i32; 2]; 4]>,
    pub source_width: Option<i64>,
    pub source_height: Option<i64>,
}

async fn rectify_bytes_on_demand(
    input: Vec<u8>,
    points: Option<&[[f32; 2]; 4]>,
) -> Result<RectifyBytesResult, RectifyFailure> {
    if input.is_empty() || input.len() > 8 * 1024 * 1024 {
        return Err(RectifyFailure::Service(
            "ukuran crop tidak valid".to_string(),
        ));
    }

    let url =
        std::env::var("RECTIFY_URL").unwrap_or_else(|_| "http://alpr-ocr:8000/rectify".to_string());
    let client = reqwest::Client::new();
    let mut request = client
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "image/webp")
        .body(input);
    if let Some(points) = points {
        request = request.header(
            "x-rectify-points",
            serde_json::to_string(points)
                .map_err(|error| RectifyFailure::Service(error.to_string()))?,
        );
    }
    let timeout_secs = crate::config::u64_var("RECTIFY_TIMEOUT_SECS", 2).clamp(1, 15);
    let response = tokio::time::timeout(Duration::from_secs(timeout_secs), request.send())
        .await
        .map_err(|_| RectifyFailure::Service("timeout sidecar rectify".to_string()))?
        .map_err(|error| RectifyFailure::Service(error.to_string()))?;
    if response.status() == reqwest::StatusCode::UNPROCESSABLE_ENTITY {
        return Err(RectifyFailure::Geometry(
            "Sudut plat belum terdeteksi dengan yakin".to_string(),
        ));
    }
    if !response.status().is_success() {
        return Err(RectifyFailure::Service(format!(
            "sidecar rectify {}",
            response.status()
        )));
    }
    let method = response
        .headers()
        .get("x-rectify-method")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let score = response
        .headers()
        .get("x-rectify-score")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<f32>().ok());
    let points = response
        .headers()
        .get("x-rectify-points")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| serde_json::from_str::<[[i32; 2]; 4]>(value).ok());
    let source_width = response
        .headers()
        .get("x-rectify-source-width")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    let source_height = response
        .headers()
        .get("x-rectify-source-height")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    let bytes = response
        .bytes()
        .await
        .map_err(|error| RectifyFailure::Service(error.to_string()))?
        .to_vec();
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err(RectifyFailure::Service(
            "respons rectify tidak valid".to_string(),
        ));
    }
    Ok(RectifyBytesResult {
        bytes,
        method,
        score,
        points,
        source_width,
        source_height,
    })
}

/// Buat hasil perspective correction di memori agar caller dapat memilih nama file turunan.
pub async fn rectify_crop_bytes_on_demand(
    crop_path: Option<&str>,
    snapshot_dir: &str,
    points: Option<&[[f32; 2]; 4]>,
) -> Result<RectifyBytesResult, RectifyFailure> {
    let crop_name =
        crop_path.ok_or_else(|| RectifyFailure::Service("crop tidak tersedia".to_string()))?;
    let source_name = Path::new(crop_name)
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| RectifyFailure::Service("nama crop tidak valid".to_string()))?;
    let input = tokio::fs::read(Path::new(snapshot_dir).join(source_name))
        .await
        .map_err(|error| RectifyFailure::Service(error.to_string()))?;
    rectify_bytes_on_demand(input, points).await
}

/// Buat crop turunan dengan perspective correction untuk review operator.
pub async fn rectify_crop_on_demand(
    crop_path: Option<&str>,
    snapshot_dir: &str,
    points: Option<&[[f32; 2]; 4]>,
) -> Result<RectifyResult, RectifyFailure> {
    let crop_name =
        crop_path.ok_or_else(|| RectifyFailure::Service("crop tidak tersedia".to_string()))?;
    let source_name = Path::new(crop_name)
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| RectifyFailure::Service("nama crop tidak valid".to_string()))?;
    let result = rectify_crop_bytes_on_demand(Some(source_name), snapshot_dir, points).await?;
    let stem = Path::new(source_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| RectifyFailure::Service("nama crop tidak valid".to_string()))?;
    let filename = format!("{stem}_rectified.webp");
    tokio::fs::write(Path::new(snapshot_dir).join(&filename), &result.bytes)
        .await
        .map_err(|error| RectifyFailure::Service(error.to_string()))?;
    Ok(RectifyResult {
        filename,
        method: result.method,
        score: result.score,
        points: result.points,
    })
}

/// Retry rectification from a larger crop made directly from the source frame.
/// This recovers context lost by the small evidence crop without changing OCR input.
pub async fn rectify_frame_region_on_demand(
    frame: &VideoFrame,
    bbox: (f32, f32, f32, f32),
    crop_path: Option<&str>,
    snapshot_dir: &str,
) -> Result<RectifyResult, RectifyFailure> {
    let crop_name =
        crop_path.ok_or_else(|| RectifyFailure::Service("crop tidak tersedia".to_string()))?;
    let source_name = Path::new(crop_name)
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| RectifyFailure::Service("nama crop tidak valid".to_string()))?;
    let bbox_width = (bbox.2 - bbox.0).abs();
    let bbox_height = (bbox.3 - bbox.1).abs();
    let padding = (bbox_width.max(bbox_height) * 0.35).clamp(24.0, 96.0);
    let frame = frame.clone();
    let input = tokio::task::spawn_blocking(move || encode_expanded_crop(&frame, bbox, padding))
        .await
        .map_err(|error| RectifyFailure::Service(error.to_string()))?
        .map_err(RectifyFailure::Service)?;
    let result = rectify_bytes_on_demand(input, None).await?;
    let stem = Path::new(source_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| RectifyFailure::Service("nama crop tidak valid".to_string()))?;
    let filename = format!("{stem}_rectified.webp");
    tokio::fs::write(Path::new(snapshot_dir).join(&filename), &result.bytes)
        .await
        .map_err(|error| RectifyFailure::Service(error.to_string()))?;
    Ok(RectifyResult {
        filename,
        method: result.method,
        score: result.score,
        points: result.points,
    })
}

#[cfg(test)]
mod tests {
    use super::{expanded_crop_bounds, RectifyResult};

    #[test]
    fn expanded_recrop_grows_bbox_and_clamps_to_frame() {
        assert_eq!(
            expanded_crop_bounds((5.0, 8.0, 40.0, 30.0), 100, 80, 20.0),
            Some((0, 0, 60, 50))
        );
    }

    #[test]
    fn rectify_metadata_keeps_filename_compatible_and_allows_optional_fields() {
        let legacy = serde_json::to_value(RectifyResult {
            filename: "crop_rectified.webp".to_string(),
            method: None,
            score: None,
            points: None,
        })
        .unwrap();
        assert_eq!(legacy["filename"], "crop_rectified.webp");
        assert!(legacy.get("method").is_none());

        let current = serde_json::to_value(RectifyResult {
            filename: "crop_rectified.webp".to_string(),
            method: Some("perspective".to_string()),
            score: Some(0.8),
            points: Some([[1, 2], [3, 4], [5, 6], [7, 8]]),
        })
        .unwrap();
        assert_eq!(current["method"], "perspective");
        assert_eq!(current["points"][0][0], 1);
    }
}

/// Hapus file tertua sampai batas ukuran terpenuhi, kecuali `protected`
/// (snapshot/crop milik deteksi terverifikasi yang masih dibutuhkan untuk dataset).
pub async fn trim_protecting(snapshot_dir: &str, max_mb: u64, protected: Vec<String>) {
    if max_mb == 0 {
        return; // Guard to avoid wiping out the whole directory if set to 0.
    }

    let snapshot_dir = snapshot_dir.to_string();

    tokio::task::spawn_blocking(move || {
        let limit_bytes = max_mb * 1024 * 1024;
        let Ok(entries) = fs::read_dir(&snapshot_dir) else {
            return;
        };

        let mut files = Vec::new();
        let mut total_size = 0;

        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let size = meta.len();
                    total_size += size;

                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    files.push((entry.path(), size, modified));
                }
            }
        }

        if total_size <= limit_bytes {
            return;
        }

        files.sort_unstable_by_key(|&(_, _, modified)| modified);

        for (path, size, _) in files {
            if total_size <= limit_bytes {
                break;
            }
            let keep = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| protected.iter().any(|p| p == name))
                .unwrap_or(false);
            if keep {
                continue;
            }
            if fs::remove_file(&path).is_ok() {
                total_size = total_size.saturating_sub(size);
            }
        }
    })
    .await
    .ok();
}
