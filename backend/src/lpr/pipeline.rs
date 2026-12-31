use std::error::Error;

use image::{DynamicImage, GenericImageView, ImageBuffer, RgbImage};

use crate::lpr::detection::{self, BoundingBox, YoloDetector};
use crate::lpr::plate::normalize_plate;
use crate::lpr::recognition::PaddleOcr;
use crate::lpr::utils;

/// Satu pembacaan plat: hasil normalisasi + teks mentah OCR + lokasi di frame.
#[derive(Debug, Clone)]
pub struct PlateCandidate {
    pub plate: String,
    pub raw: String,
    /// Probabilitas per karakter pada `raw` (untuk menandai karakter ragu).
    pub raw_scores: Vec<f32>,
    pub confidence: f32,
    /// Quality of the source crop, bounded to 0..1.
    pub quality: f32,
    /// Rectified crop used for OCR, encoded as WebP for persistence reuse.
    pub rectified_crop: Option<Vec<u8>>,
    /// Transient group-display preview identity.
    pub display_preview_id: Option<String>,
    pub bbox: BoundingBox,
}

fn crop_quality(image: &DynamicImage, detection_score: f32) -> f32 {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return 0.0;
    }

    let mut mean = 0.0f32;
    let mut count = 0.0f32;
    let mut contrast = 0.0f32;
    let mut gradients = 0.0f32;
    for y in 0..height {
        for x in 0..width {
            let pixel = image.get_pixel(x, y);
            let gray =
                (0.299 * pixel[0] as f32 + 0.587 * pixel[1] as f32 + 0.114 * pixel[2] as f32)
                    / 255.0;
            mean += gray;
            count += 1.0;
            if x > 0 {
                let previous = image.get_pixel(x - 1, y);
                let previous_gray = (0.299 * previous[0] as f32
                    + 0.587 * previous[1] as f32
                    + 0.114 * previous[2] as f32)
                    / 255.0;
                gradients += (gray - previous_gray).abs();
            }
            if y > 0 {
                let previous = image.get_pixel(x, y - 1);
                let previous_gray = (0.299 * previous[0] as f32
                    + 0.587 * previous[1] as f32
                    + 0.114 * previous[2] as f32)
                    / 255.0;
                gradients += (gray - previous_gray).abs();
            }
        }
    }
    mean /= count;
    for pixel in image.pixels() {
        let gray =
            (0.299 * pixel.2[0] as f32 + 0.587 * pixel.2[1] as f32 + 0.114 * pixel.2[2] as f32)
                / 255.0;
        contrast += (gray - mean).powi(2);
    }
    contrast = (contrast / count).sqrt();
    let exposure = 1.0 - (mean - 0.5).abs() * 2.0;
    let sharpness = (gradients / (count * 2.0) * 4.0).clamp(0.0, 1.0);
    let contrast = (contrast * 3.0).clamp(0.0, 1.0);
    let resolution = ((width * height) as f32 / (80.0 * 30.0))
        .sqrt()
        .clamp(0.0, 1.0);
    (0.30 * sharpness
        + 0.20 * contrast
        + 0.15 * exposure.clamp(0.0, 1.0)
        + 0.20 * resolution
        + 0.15 * detection_score.clamp(0.0, 1.0))
    .clamp(0.0, 1.0)
}

fn rgb_region_image(
    frame: &[u8],
    width: u32,
    height: u32,
    region: Option<(u32, u32, u32, u32)>,
) -> Result<RgbImage, Box<dyn Error>> {
    let expected_len = (width as usize) * (height as usize) * 3;
    if frame.len() != expected_len {
        return Err("buffer length mismatch".into());
    }
    let (x, y, w, h) = region.unwrap_or((0, 0, width, height));
    if w == 0 || h == 0 || x + w > width || y + h > height {
        return Err("failed to construct image buffer from raw frame".into());
    }
    let row_bytes = w as usize * 3;
    let mut data = Vec::with_capacity(row_bytes * h as usize);
    for row in y..y + h {
        let start = ((row * width + x) as usize) * 3;
        data.extend_from_slice(&frame[start..start + row_bytes]);
    }
    ImageBuffer::from_raw(w, h, data)
        .ok_or_else(|| "failed to construct image buffer from raw frame".into())
}

pub struct LprPipeline {
    detector: YoloDetector,
    recognizer: PaddleOcr,
    /// Grid tiling (N×N) di dalam ROI. 1 = deteksi biasa (default).
    tile_grid: u32,
    tile_overlap: f32,
}

fn candidate_from_ocr_result(
    text: String,
    scores: Vec<f32>,
    ocr_crop: &DynamicImage,
    bbox: BoundingBox,
    counters: &mut crate::metrics::EngineCounters,
) -> Option<PlateCandidate> {
    let confidence = if scores.is_empty() {
        0.0
    } else {
        scores.iter().sum::<f32>() / scores.len() as f32
    };
    match normalize_plate(&text) {
        Some(plate) => Some(PlateCandidate {
            plate,
            raw: text,
            raw_scores: scores,
            confidence,
            quality: crop_quality(ocr_crop, bbox.score),
            // Evidence rectification is persisted asynchronously after the original crop exists.
            rectified_crop: None,
            display_preview_id: None,
            bbox,
        }),
        None => {
            counters.normalize_rejected += 1;
            if counters.rejected_samples.len() < 5 {
                counters.rejected_samples.push((text.clone(), confidence));
            }
            tracing::debug!("[LPR] OCR ditolak (bukan pola plat RI): {:?}", text);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{candidate_from_ocr_result, crop_quality, rgb_region_image};
    use crate::lpr::detection::BoundingBox;
    use crate::metrics::EngineCounters;
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn rgb_region_image_copies_exact_rows_without_touching_neighbors() {
        let frame: Vec<u8> = (0..(4 * 3 * 3)).collect();
        let image = rgb_region_image(&frame, 4, 3, Some((1, 1, 2, 2))).expect("crop valid");
        assert_eq!(image.dimensions(), (2, 2));
        assert_eq!(
            image.as_raw(),
            &vec![15, 16, 17, 18, 19, 20, 27, 28, 29, 30, 31, 32]
        );
        assert!(rgb_region_image(&frame[..10], 4, 3, None).is_err());
    }

    #[test]
    fn candidate_does_not_carry_eager_rectified_evidence() {
        let mut counters = EngineCounters::default();
        let candidate = candidate_from_ocr_result(
            "B1234XYZ".to_string(),
            vec![0.9; 8],
            &DynamicImage::new_rgb8(80, 30),
            BoundingBox {
                x1: 10.0,
                y1: 10.0,
                x2: 90.0,
                y2: 40.0,
                score: 0.9,
                class_id: 0,
            },
            &mut counters,
        )
        .expect("valid OCR text should create a candidate");

        assert!(candidate.rectified_crop.is_none());
    }

    #[test]
    fn bundled_baseline_models_pass_contract_validation_and_warm_up() {
        let mut pipeline = super::LprPipeline::new(
            "models/number-plate-yolo26n.onnx",
            "models/PP-OCRv6_small_rec_onnx.onnx",
            "models/ppocrv6_dict.txt",
        )
        .expect("bundled baseline model contracts should load");
        let (raw, scores) = pipeline
            .recognize_crop_raw(&DynamicImage::new_rgb8(320, 48))
            .expect("raw OCR inference should be available to the offline benchmark");
        assert_eq!(raw.chars().count(), scores.len());
        pipeline
            .warm_up()
            .expect("bundled baseline models should run warm-up");
    }

    #[test]
    fn crop_quality_rewards_texture_and_stays_bounded() {
        let flat = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 30, Rgb([128, 128, 128])));
        let textured = DynamicImage::ImageRgb8(RgbImage::from_fn(80, 30, |x, y| {
            if (x + y) % 2 == 0 {
                Rgb([0, 0, 0])
            } else {
                Rgb([255, 255, 255])
            }
        }));

        let flat_score = crop_quality(&flat, 0.9);
        let textured_score = crop_quality(&textured, 0.9);
        assert!(textured_score > flat_score);
        assert!((0.0..=1.0).contains(&textured_score));
    }
}

impl LprPipeline {
    pub fn new(
        yolo_model_path: &str,
        ocr_model_path: &str,
        ocr_dict_path: &str,
    ) -> Result<Self, Box<dyn Error>> {
        let detector_input = crate::config::u32_var("PLATE_DETECTOR_INPUT", 640).clamp(320, 1280);
        let detector = YoloDetector::new(yolo_model_path, detector_input)?;
        let recognizer = PaddleOcr::new(ocr_model_path, ocr_dict_path)?;

        let tile_grid: u32 = crate::config::u32_var("PLATE_TILE_GRID", 1).clamp(1, 4);
        let tile_overlap: f32 = crate::config::f32_var("PLATE_TILE_OVERLAP", 0.15).clamp(0.0, 0.4);

        if tile_grid > 1 {
            tracing::info!(
                "[LPR] ROI tiling aktif: {}x{} (overlap {:.0}%)",
                tile_grid,
                tile_grid,
                tile_overlap * 100.0
            );
        }

        Ok(Self {
            detector,
            recognizer,
            tile_grid,
            tile_overlap,
        })
    }

    pub fn provider_labels(&self) -> (&'static str, &'static str) {
        (self.detector.provider(), self.recognizer.provider())
    }

    pub fn warm_up(&mut self) -> Result<(), Box<dyn Error>> {
        let frame = vec![0; 640 * 360 * 3];
        self.detect_plate_crops_from_rgb(&frame, 640, 360, None)?;
        self.recognizer
            .recognize(&DynamicImage::new_rgb8(320, 48))?;
        Ok(())
    }

    /// Deteksi pada seluruh `img`, atau per-tile (ROI tiling) bila diaktifkan.
    /// Semua bbox dikembalikan dalam koordinat `img`.
    fn detect_any(&mut self, img: &DynamicImage) -> Result<Vec<BoundingBox>, Box<dyn Error>> {
        if self.tile_grid <= 1 {
            return self.detector.detect(img);
        }

        let (width, height) = img.dimensions();
        let rects = detection::tile_rects(width, height, self.tile_grid, self.tile_overlap);

        let mut all = Vec::new();
        for (x1, y1, x2, y2) in rects {
            let tile = img.crop_imm(x1, y1, x2 - x1, y2 - y1);
            for mut bbox in self.detector.detect(&tile)? {
                bbox.x1 += x1 as f32;
                bbox.x2 += x1 as f32;
                bbox.y1 += y1 as f32;
                bbox.y2 += y1 as f32;
                all.push(bbox);
            }
        }

        let nms_iou = crate::config::f32_var("PLATE_NMS_IOU", 0.45).clamp(0.1, 0.9);
        Ok(detection::nms(all, nms_iou))
    }

    /// Deteksi plat dan siapkan crop OCR tanpa menjalankan OCR lokal.
    pub fn detect_plate_crops_from_rgb(
        &mut self,
        frame: &[u8],
        width: u32,
        height: u32,
        roi: Option<crate::models::Roi>,
    ) -> Result<Vec<(BoundingBox, DynamicImage)>, Box<dyn Error>> {
        let (offset_x, offset_y, region) = match roi {
            Some(roi) => {
                let (x, y, w, h) = roi.to_pixels(width, height);
                if w == 0 || h == 0 {
                    (0.0, 0.0, None)
                } else {
                    (x as f32, y as f32, Some((x, y, w, h)))
                }
            }
            None => (0.0, 0.0, None),
        };
        let img = DynamicImage::ImageRgb8(rgb_region_image(frame, width, height, region)?);

        let mut crops = Vec::new();
        for raw_bbox in self.detect_any(&img)? {
            let bbox = BoundingBox {
                x1: raw_bbox.x1 + offset_x,
                y1: raw_bbox.y1 + offset_y,
                x2: raw_bbox.x2 + offset_x,
                y2: raw_bbox.y2 + offset_y,
                score: raw_bbox.score,
                class_id: raw_bbox.class_id,
            };
            if let Some(crop) = utils::prepare_ocr_crop(&img, &raw_bbox) {
                crops.push((bbox, crop));
            }
        }
        Ok(crops)
    }

    pub fn recognize_crop_raw(
        &mut self,
        crop: &DynamicImage,
    ) -> Result<(String, Vec<f32>), Box<dyn Error>> {
        self.recognizer.recognize(crop)
    }

    /// OCR satu crop dan kembalikan kandidat dengan bbox yang sudah diberikan.
    pub fn recognize_crop(
        &mut self,
        crop: &DynamicImage,
        bbox: BoundingBox,
        counters: &mut crate::metrics::EngineCounters,
    ) -> Option<PlateCandidate> {
        self.recognize_crop_with_evidence(crop, crop, bbox, counters)
    }

    pub fn recognize_crop_with_evidence(
        &mut self,
        ocr_crop: &DynamicImage,
        _evidence_crop: &DynamicImage,
        bbox: BoundingBox,
        counters: &mut crate::metrics::EngineCounters,
    ) -> Option<PlateCandidate> {
        counters.ocr_attempted += 1;
        let Ok((text, scores)) = self.recognize_crop_raw(ocr_crop) else {
            return None;
        };
        if text.trim().is_empty() {
            counters.ocr_empty += 1;
            return None;
        }
        counters.ocr_ok += 1;
        candidate_from_ocr_result(text, scores, ocr_crop, bbox, counters)
    }

    /// Deteksi plat lalu OCR, dengan preprocessing crop sebelum OCR.
    pub fn recognize_plate_from_rgb_with_preprocess<F>(
        &mut self,
        frame: &[u8],
        width: u32,
        height: u32,
        roi: Option<crate::models::Roi>,
        mut preprocess: F,
    ) -> Result<(Vec<PlateCandidate>, crate::metrics::EngineCounters), Box<dyn Error>>
    where
        F: FnMut(&DynamicImage) -> Option<DynamicImage>,
    {
        let crops = self.detect_plate_crops_from_rgb(frame, width, height, roi)?;
        let mut counters = crate::metrics::EngineCounters::default();
        let mut results = Vec::new();
        for (bbox, crop) in crops {
            let Some(processed) = preprocess(&crop) else {
                continue;
            };
            if let Some(candidate) = self.recognize_crop(&processed, bbox, &mut counters) {
                results.push(candidate);
            }
        }
        Ok((results, counters))
    }

    /// OCR memakai crop asli, tetapi evidence tetap disimpan dalam bentuk rectified.
    pub fn recognize_plate_from_rgb_with_original_ocr<F>(
        &mut self,
        frame: &[u8],
        width: u32,
        height: u32,
        roi: Option<crate::models::Roi>,
        mut rectify: F,
    ) -> Result<(Vec<PlateCandidate>, crate::metrics::EngineCounters), Box<dyn Error>>
    where
        F: FnMut(&DynamicImage) -> Option<DynamicImage>,
    {
        let crops = self.detect_plate_crops_from_rgb(frame, width, height, roi)?;
        let mut counters = crate::metrics::EngineCounters::default();
        let mut results = Vec::new();
        for (bbox, crop) in crops {
            let evidence_crop = rectify(&crop).unwrap_or_else(|| crop.clone());
            if let Some(candidate) =
                self.recognize_crop_with_evidence(&crop, &evidence_crop, bbox, &mut counters)
            {
                results.push(candidate);
            }
        }
        Ok((results, counters))
    }

    /// Jalur kompatibel tanpa preprocessing tambahan.
    pub fn recognize_plate_from_rgb(
        &mut self,
        frame: &[u8],
        width: u32,
        height: u32,
        roi: Option<crate::models::Roi>,
    ) -> Result<(Vec<PlateCandidate>, crate::metrics::EngineCounters), Box<dyn Error>> {
        self.recognize_plate_from_rgb_with_preprocess(frame, width, height, roi, |crop| {
            Some(crop.clone())
        })
    }
}
