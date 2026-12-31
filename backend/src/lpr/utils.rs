use image::{
    imageops::{resize, FilterType},
    DynamicImage, GenericImageView,
};
use ort::{
    ep::{self, ExecutionProviderDispatch},
    session::{builder::GraphOptimizationLevel, Session},
    sys::OrtLoggingLevel,
};
use std::io::{Error as IoError, ErrorKind};

use crate::lpr::detection::BoundingBox;

/// Crop plat -> grayscale ternormalisasi, siap masuk OCR.
///
/// Polaritas dinormalisasi di sini supaya ketiga skema plat RI masuk ke model OCR
/// sebagai teks gelap di background terang:
///   hitam di atas kuning, hitam di atas putih, putih di atas hitam (di-invert).
pub fn prepare_ocr_crop(img: &DynamicImage, bbox: &BoundingBox) -> Option<DynamicImage> {
    let (orig_width, orig_height) = img.dimensions();
    let rx1 = (bbox.x1.round() as u32).clamp(0, orig_width.saturating_sub(1));
    let ry1 = (bbox.y1.round() as u32).clamp(0, orig_height.saturating_sub(1));
    let rx2 = (bbox.x2.round() as u32).clamp(0, orig_width.saturating_sub(1));
    let ry2 = (bbox.y2.round() as u32).clamp(0, orig_height.saturating_sub(1));

    // Padding kecil saja: plat RI punya border sendiri, padding besar menyeret
    // bemper/jalan masuk crop dan merusak rasio tinggi huruf.
    let padding = crate::config::u32_var("PLATE_CROP_PADDING", 3);
    let pad_x1 = rx1
        .saturating_sub(padding)
        .clamp(0, orig_width.saturating_sub(1));
    let pad_y1 = ry1
        .saturating_sub(padding)
        .clamp(0, orig_height.saturating_sub(1));
    let pad_x2 = (rx2 + padding).clamp(0, orig_width.saturating_sub(1));
    let pad_y2 = (ry2 + padding).clamp(0, orig_height.saturating_sub(1));

    let crop_width = pad_x2.saturating_sub(pad_x1);
    let crop_height = pad_y2.saturating_sub(pad_y1);

    if crop_width == 0 || crop_height == 0 {
        return None;
    }

    let cropped = img
        .crop_imm(pad_x1, pad_y1, crop_width, crop_height)
        .to_rgb8();
    let upscale = crate::config::u32_var("PLATE_CROP_UPSCALE", 3).clamp(1, 8);
    let upscaled = resize(
        &cropped,
        crop_width * upscale,
        crop_height * upscale,
        FilterType::Lanczos3,
    );

    Some(normalize_ocr_image(&DynamicImage::ImageRgb8(upscaled)))
}

/// Grayscale polos (tanpa LUT kontras/unsharp), dipakai crop OCR dan rectify
/// anotasi. Benchmark 349 crop native: raw gray lebih akurat dari LUT+unsharp.
pub fn normalize_ocr_image(image: &DynamicImage) -> DynamicImage {
    let luma = image.to_luma8();
    DynamicImage::ImageRgb8(DynamicImage::ImageLuma8(luma).to_rgb8())
}

fn provider_order(openvino: bool, cuda: bool) -> Vec<&'static str> {
    let mut providers = Vec::new();
    if openvino {
        providers.push("OpenVINO");
    }
    if cuda {
        providers.push("CUDA");
    }
    providers.push("CPU");
    providers
}

fn enabled(name: &str) -> bool {
    std::env::var(name)
        .map(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true"))
        .unwrap_or(false)
}

fn get_onnx_providers() -> Vec<(&'static str, ExecutionProviderDispatch)> {
    provider_order(enabled("ENABLE_OPENVINO"), enabled("ENABLE_CUDA"))
        .into_iter()
        .filter_map(|name| match name {
            "OpenVINO" => Some((name, ep::OpenVINO::default().build())),
            "CUDA" => Some((name, ep::CUDA::default().build())),
            _ => None,
        })
        .collect()
}

fn parse_thread_count(value: Option<&str>, default: usize) -> usize {
    value
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

fn onnx_cpu_thread_counts() -> (usize, usize) {
    (
        parse_thread_count(std::env::var("ORT_INTRA_THREADS").ok().as_deref(), 2),
        parse_thread_count(std::env::var("ORT_INTER_THREADS").ok().as_deref(), 1),
    )
}

fn new_session(
    model_path: &str,
    provider: Option<ExecutionProviderDispatch>,
) -> ort::Result<Session> {
    let is_cpu = provider.is_none();
    let mut builder = Session::builder()?.with_optimization_level(GraphOptimizationLevel::All)?;
    if is_cpu {
        let (intra_threads, inter_threads) = onnx_cpu_thread_counts();
        tracing::info!(
            "[ONNX] CPU session thread policy: intra={intra_threads}, inter={inter_threads}, spinning=false"
        );
        builder = builder
            .with_intra_threads(intra_threads)?
            .with_inter_threads(inter_threads)?
            .with_intra_op_spinning(false)?
            .with_inter_op_spinning(false)?;
    }
    let builder = match provider {
        Some(provider) => builder.with_execution_providers([provider.error_on_failure()])?,
        None => builder,
    };
    builder
        .with_log_verbosity(OrtLoggingLevel::ORT_LOGGING_LEVEL_WARNING as i32)?
        .commit_from_file(model_path)
}

pub fn load_onnx_session(
    model_path: &str,
) -> Result<(Session, &'static str), Box<dyn std::error::Error>> {
    let mut failures = Vec::new();
    for (name, provider) in get_onnx_providers() {
        match new_session(model_path, Some(provider)) {
            Ok(session) => return Ok((session, name)),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    match new_session(model_path, None) {
        Ok(session) => {
            if !failures.is_empty() {
                tracing::warn!(
                    "[ONNX] accelerator registration/load failed; using CPU: {}",
                    failures.join("; ")
                );
            }
            Ok((session, "CPU"))
        }
        Err(error) => Err(IoError::new(
            ErrorKind::Other,
            format!(
                "CPU session failed for {model_path}: {error}; accelerator errors: {}",
                failures.join("; ")
            ),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn plate_image(bg: [u8; 3], fg: [u8; 3]) -> DynamicImage {
        // Plat sintetis 120x40 dengan "karakter" bergaris vertikal.
        let mut img = RgbImage::from_pixel(120, 40, Rgb(bg));
        for x in 20..100u32 {
            for y in 10..30u32 {
                if (x / 8) % 2 == 0 {
                    img.put_pixel(x, y, Rgb(fg));
                }
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    fn bbox() -> BoundingBox {
        BoundingBox {
            x1: 20.0,
            y1: 8.0,
            x2: 100.0,
            y2: 32.0,
            score: 0.9,
            class_id: 0,
        }
    }

    /// Grayscale polos: semua kanal sama, kontras teks vs background tetap ada,
    /// polaritas asli tidak diubah.
    fn assert_grayscale_contrast(bg: [u8; 3], fg: [u8; 3]) {
        let out = prepare_ocr_crop(&plate_image(bg, fg), &bbox()).expect("crop harus jadi");
        let rgb = out.to_rgb8();
        assert!(rgb.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
        let luma = out.to_luma8();
        let darkest = luma.pixels().map(|p| p[0]).min().unwrap();
        let brightest = luma.pixels().map(|p| p[0]).max().unwrap();
        assert!(
            darkest < 80,
            "teks/background gelap hilang (bg={bg:?}, fg={fg:?})"
        );
        assert!(
            brightest > 180,
            "teks/background terang hilang (bg={bg:?}, fg={fg:?})"
        );
    }

    #[test]
    fn keeps_black_plate_white_text_grayscale() {
        assert_grayscale_contrast([18, 18, 18], [240, 240, 240]);
    }

    #[test]
    fn keeps_yellow_plate_black_text_grayscale() {
        assert_grayscale_contrast([250, 200, 0], [10, 10, 10]);
    }

    #[test]
    fn keeps_white_plate_black_text_grayscale() {
        assert_grayscale_contrast([240, 240, 240], [15, 15, 15]);
    }

    #[test]
    fn normalize_ocr_image_flattens_color_to_grayscale() {
        let img = plate_image([250, 200, 0], [10, 10, 10]);
        let out = normalize_ocr_image(&img).to_rgb8();
        assert!(out.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
        let luma = DynamicImage::ImageRgb8(out).to_luma8();
        assert!(luma.pixels().map(|p| p[0]).min().unwrap() < 80);
    }

    #[test]
    fn provider_order_reports_enabled_accelerators_then_cpu() {
        assert_eq!(provider_order(true, true), vec!["OpenVINO", "CUDA", "CPU"]);
        assert_eq!(provider_order(false, true), vec!["CUDA", "CPU"]);
        assert_eq!(provider_order(false, false), vec!["CPU"]);
    }

    #[test]
    fn onnx_thread_count_uses_bounded_positive_values() {
        assert_eq!(parse_thread_count(Some("4"), 2), 4);
        assert_eq!(parse_thread_count(Some("0"), 2), 2);
        assert_eq!(parse_thread_count(Some("bad"), 2), 2);
        assert_eq!(parse_thread_count(None, 2), 2);
    }
}
