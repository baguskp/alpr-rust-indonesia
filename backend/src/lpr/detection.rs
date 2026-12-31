use fast_image_resize as fr;
use image::DynamicImage;
use ndarray::{Array, Ix3};
use ort::{
    inputs,
    session::Session,
    value::{Tensor, TensorElementType, ValueType},
};
use std::error::Error;

#[derive(Debug, Clone)]
pub struct BoundingBox {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub score: f32,
    pub class_id: usize,
}

/// Kotak (x, y, w, h) untuk tiap tile pada grid N×N dengan overlap (fraksi).
/// Dipakai oleh pipeline Rust maupun jalur FastALPR.
pub fn tile_rects(width: u32, height: u32, grid: u32, overlap: f32) -> Vec<(u32, u32, u32, u32)> {
    if grid <= 1 || width < 64 || height < 64 {
        return vec![(0, 0, width, height)];
    }

    let grid = grid.min(4);
    let tw = width as f32 / grid as f32;
    let th = height as f32 / grid as f32;
    let ov_x = tw * overlap.clamp(0.0, 0.4);
    let ov_y = th * overlap.clamp(0.0, 0.4);

    let mut rects = Vec::with_capacity((grid * grid) as usize);
    for gy in 0..grid {
        for gx in 0..grid {
            let x1 = ((gx as f32 * tw) - ov_x).max(0.0) as u32;
            let y1 = ((gy as f32 * th) - ov_y).max(0.0) as u32;
            let x2 = (((gx + 1) as f32 * tw) + ov_x).min(width as f32) as u32;
            let y2 = (((gy + 1) as f32 * th) + ov_y).min(height as f32) as u32;
            if x2 > x1 && y2 > y1 {
                rects.push((x1, y1, x2, y2));
            }
        }
    }
    rects
}

pub fn iou(a: &BoundingBox, b: &BoundingBox) -> f32 {
    let x1 = a.x1.max(b.x1);
    let y1 = a.y1.max(b.y1);
    let x2 = a.x2.min(b.x2);
    let y2 = a.y2.min(b.y2);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let area_a = (a.x2 - a.x1).max(0.0) * (a.y2 - a.y1).max(0.0);
    let area_b = (b.x2 - b.x1).max(0.0) * (b.y2 - b.y1).max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// Non-maximum suppression untuk menggabungkan hasil dari beberapa tile.
pub fn nms(mut boxes: Vec<BoundingBox>, threshold: f32) -> Vec<BoundingBox> {
    boxes.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut keep: Vec<BoundingBox> = Vec::new();
    for candidate in boxes {
        if keep
            .iter()
            .all(|k| k.class_id != candidate.class_id || iou(&candidate, k) <= threshold)
        {
            keep.push(candidate);
        }
    }
    keep
}

pub struct YoloDetector {
    session: Session,
    input_size: u32,
    dynamic_spatial: bool,
    provider: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LetterboxPlan {
    scale: f32,
    new_w: u32,
    new_h: u32,
    input_w: u32,
    input_h: u32,
    pad_w: u32,
    pad_h: u32,
}

fn aligned_input_dim(content: u32, square_pad: u32, max: u32) -> u32 {
    let mut padded = content.div_ceil(32) * 32;
    if padded > max {
        return max;
    }
    if (padded - content) / 2 % 32 != square_pad % 32 {
        padded += 32;
    }
    if padded > max {
        max
    } else {
        padded
    }
}

fn letterbox_plan(width: u32, height: u32, max_side: u32) -> LetterboxPlan {
    let scale = (max_side as f32 / width as f32).min(max_side as f32 / height as f32);
    let new_w = (width as f32 * scale).round().clamp(1.0, max_side as f32) as u32;
    let new_h = (height as f32 * scale).round().clamp(1.0, max_side as f32) as u32;
    let square_pad_w = (max_side - new_w) / 2;
    let square_pad_h = (max_side - new_h) / 2;
    let input_w = aligned_input_dim(new_w, square_pad_w, max_side);
    let input_h = aligned_input_dim(new_h, square_pad_h, max_side);
    // Very wide/tall crops lose too much context when the unused side is removed.
    if input_w.min(input_h) < max_side / 2 {
        return LetterboxPlan {
            scale,
            new_w,
            new_h,
            input_w: max_side,
            input_h: max_side,
            pad_w: (max_side - new_w) / 2,
            pad_h: (max_side - new_h) / 2,
        };
    }
    LetterboxPlan {
        scale,
        new_w,
        new_h,
        input_w,
        input_h,
        pad_w: (input_w - new_w) / 2,
        pad_h: (input_h - new_h) / 2,
    }
}

impl YoloDetector {
    fn detect_rgb(
        &mut self,
        rgb_img: &image::RgbImage,
    ) -> Result<Vec<BoundingBox>, Box<dyn Error>> {
        let (orig_width, orig_height) = rgb_img.dimensions();
        let mut plan = letterbox_plan(orig_width, orig_height, self.input_size);
        if !self.dynamic_spatial {
            plan.input_w = self.input_size;
            plan.input_h = self.input_size;
            plan.pad_w = (self.input_size - plan.new_w) / 2;
            plan.pad_h = (self.input_size - plan.new_h) / 2;
        }
        let src_image = fr::images::ImageRef::new(
            orig_width,
            orig_height,
            rgb_img.as_raw(),
            fr::PixelType::U8x3,
        )
        .map_err(|_| "Failed to create source image")?;

        let mut dst_image = fr::images::Image::new(plan.new_w, plan.new_h, fr::PixelType::U8x3);
        let mut resizer = fr::Resizer::new();
        resizer
            .resize(&src_image, &mut dst_image, &fr::ResizeOptions::default())
            .map_err(|_| "Resize failed")?;

        let pad_value = crate::config::u32_var("PLATE_DETECTOR_PAD", 114).min(255) as u8;
        let plane = (plan.input_w * plan.input_h) as usize;
        let mut input_values = vec![pad_value as f32 / 255.0; plane * 3];
        let resized = dst_image.buffer();
        for y in 0..plan.new_h {
            for x in 0..plan.new_w {
                let src = ((y * plan.new_w + x) * 3) as usize;
                let dst = ((y + plan.pad_h) * plan.input_w + x + plan.pad_w) as usize;
                for channel in 0..3 {
                    input_values[channel * plane + dst] = resized[src + channel] as f32 / 255.0;
                }
            }
        }
        let input_tensor = Array::from_shape_vec(
            (1, 3, plan.input_h as usize, plan.input_w as usize),
            input_values,
        )?;

        let mut raw_boxes = Vec::new();
        // Default 0.45: plat RI (terutama truk, kecil di frame) sering < 0.8, tapi
        // masih terverifikasi validasi format setelah OCR. Bisa diturunkan lewat env
        // untuk kamera dengan plat kecil (risiko false positive naik — pakai ROI ketat).
        let confidence_threshold: f32 =
            crate::config::f32_var("PLATE_DETECTOR_CONF", 0.45).clamp(0.05, 0.95);
        let iou_threshold = crate::config::f32_var("PLATE_NMS_IOU", 0.45).clamp(0.1, 0.9);

        {
            let outputs = self
                .session
                .run(inputs!["images" => Tensor::from_array(input_tensor)?])?;
            let output_view = outputs["output0"]
                .try_extract_array::<f32>()?
                .into_dimensionality::<Ix3>()?;

            let max_det = output_view.shape()[1];
            let num_elements = output_view.shape()[2];

            for i in 0..max_det {
                if num_elements < 6 {
                    continue;
                }

                let score = output_view[[0, i, 4]];
                let class_id = output_view[[0, i, 5]] as usize;

                if score > confidence_threshold && class_id == 0 {
                    let x1 = output_view[[0, i, 0]];
                    let y1 = output_view[[0, i, 1]];
                    let x2 = output_view[[0, i, 2]];
                    let y2 = output_view[[0, i, 3]];

                    let orig_x1 = ((x1 - plan.pad_w as f32) / plan.scale)
                        .max(0.0)
                        .min(orig_width as f32);
                    let orig_y1 = ((y1 - plan.pad_h as f32) / plan.scale)
                        .max(0.0)
                        .min(orig_height as f32);
                    let orig_x2 = ((x2 - plan.pad_w as f32) / plan.scale)
                        .max(0.0)
                        .min(orig_width as f32);
                    let orig_y2 = ((y2 - plan.pad_h as f32) / plan.scale)
                        .max(0.0)
                        .min(orig_height as f32);

                    raw_boxes.push(BoundingBox {
                        x1: orig_x1,
                        y1: orig_y1,
                        x2: orig_x2,
                        y2: orig_y2,
                        score,
                        class_id,
                    });
                }
            }
        }

        Ok(self.apply_nms(raw_boxes, iou_threshold))
    }
}

fn validate_model_shapes(
    input_type: &TensorElementType,
    input_shape: &[i64],
    output_type: &TensorElementType,
    output_shape: &[i64],
    input_size: u32,
) -> Result<(), String> {
    let compatible = |actual: i64, expected: i64| actual == -1 || actual == expected;
    if input_type != &TensorElementType::Float32
        || input_shape.len() != 4
        || !compatible(input_shape[0], 1)
        || input_shape[1] != 3
        || !compatible(input_shape[2], input_size as i64)
        || !compatible(input_shape[3], input_size as i64)
    {
        return Err(format!(
            "detector input must be float32 [N,3,{input_size},{input_size}], got {input_type:?} {input_shape:?}"
        ));
    }
    if output_type != &TensorElementType::Float32
        || output_shape.len() != 3
        || !compatible(output_shape[0], 1)
        || !(output_shape[1] == -1 || output_shape[1] > 0)
        || output_shape[2] != 6
    {
        return Err(format!(
            "detector output must be float32 [N,K,6] end-to-end, got {output_type:?} {output_shape:?}"
        ));
    }
    Ok(())
}

fn validate_session_contract(session: &Session, input_size: u32) -> Result<bool, Box<dyn Error>> {
    if session.inputs().len() != 1 || session.inputs()[0].name() != "images" {
        return Err(std::io::Error::other("detector must have one input named 'images'").into());
    }
    let output = session
        .outputs()
        .iter()
        .find(|output| output.name() == "output0")
        .ok_or_else(|| std::io::Error::other("detector must expose output 'output0'"))?;
    let (input_type, input_shape) = match session.inputs()[0].dtype() {
        ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
        _ => return Err(std::io::Error::other("detector input must be a tensor").into()),
    };
    let dynamic_spatial = input_shape.len() == 4 && input_shape[2] == -1 && input_shape[3] == -1;
    let (output_type, output_shape) = match output.dtype() {
        ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
        _ => return Err(std::io::Error::other("detector output must be a tensor").into()),
    };
    validate_model_shapes(
        input_type,
        input_shape,
        output_type,
        output_shape,
        input_size,
    )
    .map_err(std::io::Error::other)?;
    Ok(dynamic_spatial)
}

impl YoloDetector {
    pub fn new(model_path: &str, input_size: u32) -> Result<Self, Box<dyn Error>> {
        let (session, provider) = crate::lpr::utils::load_onnx_session(model_path)?;
        let dynamic_spatial = validate_session_contract(&session, input_size)?;
        Ok(Self {
            session,
            input_size,
            dynamic_spatial,
            provider,
        })
    }

    pub fn provider(&self) -> &'static str {
        self.provider
    }

    pub fn detect(&mut self, img: &DynamicImage) -> Result<Vec<BoundingBox>, Box<dyn Error>> {
        let owned;
        let rgb_img = match img.as_rgb8() {
            Some(rgb) => rgb,
            None => {
                owned = img.to_rgb8();
                &owned
            }
        };
        self.detect_rgb(rgb_img)
    }

    fn apply_nms(&self, mut boxes: Vec<BoundingBox>, iou_threshold: f32) -> Vec<BoundingBox> {
        boxes.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
        let mut keep: Vec<BoundingBox> = Vec::new();

        for current_box in boxes {
            let mut discard = false;
            for kept_box in &keep {
                if kept_box.class_id == current_box.class_id
                    && self.calculate_iou(&current_box, kept_box) > iou_threshold
                {
                    discard = true;
                    break;
                }
            }
            if !discard {
                keep.push(current_box);
            }
        }
        keep
    }

    fn calculate_iou(&self, box1: &BoundingBox, box2: &BoundingBox) -> f32 {
        let x1 = box1.x1.max(box2.x1);
        let y1 = box1.y1.max(box2.y1);
        let x2 = box1.x2.min(box2.x2);
        let y2 = box1.y2.min(box2.y2);

        let intersection = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
        let area1 = (box1.x2 - box1.x1) * (box1.y2 - box1.y1);
        let area2 = (box2.x2 - box2.x1) * (box2.y2 - box2.y1);

        if area1 + area2 - intersection == 0.0 {
            return 0.0;
        }
        intersection / (area1 + area2 - intersection)
    }
}

#[cfg(test)]
mod tiling_tests {
    use super::*;

    fn bbox(x1: f32, y1: f32, x2: f32, y2: f32, score: f32) -> BoundingBox {
        BoundingBox {
            x1,
            y1,
            x2,
            y2,
            score,
            class_id: 0,
        }
    }

    #[test]
    fn grid_1_returns_full_frame() {
        assert_eq!(tile_rects(1920, 1080, 1, 0.15), vec![(0, 0, 1920, 1080)]);
    }

    #[test]
    fn grid_2_covers_whole_area_with_overlap() {
        let rects = tile_rects(1920, 1080, 2, 0.15);
        assert_eq!(rects.len(), 4);
        // tile pertama & terakhir tetap dalam batas frame
        assert_eq!(rects[0].0, 0);
        assert_eq!(rects[0].1, 0);
        assert_eq!(rects.last().unwrap().2, 1920);
        assert_eq!(rects.last().unwrap().3, 1080);
        // ukuran tile lebih besar dari setengah karena overlap
        assert!(rects[0].2 > 960);
    }

    #[test]
    fn letterbox_plan_removes_unused_padding_at_same_scale() {
        let plan = super::letterbox_plan(1075, 497, 640);
        assert_eq!((plan.new_w, plan.new_h), (640, 296));
        assert_eq!((plan.input_w, plan.input_h), (640, 320));
        assert_eq!((plan.pad_w, plan.pad_h), (0, 12));
        assert!((plan.scale - 640.0 / 1075.0).abs() < 1e-6);
    }

    #[test]
    fn letterbox_plan_preserves_square_padding_modulo_stride() {
        let plan = super::letterbox_plan(1344, 583, 640);
        assert_eq!((plan.new_w, plan.new_h), (640, 278));
        assert_eq!((plan.input_w, plan.input_h), (640, 320));
        assert_eq!(plan.pad_h % 32, ((640 - 278) / 2) % 32);
    }

    #[test]
    fn letterbox_plan_keeps_square_for_extreme_roi() {
        let plan = super::letterbox_plan(1325, 389, 640);
        assert_eq!((plan.new_w, plan.new_h), (640, 188));
        assert_eq!((plan.input_w, plan.input_h), (640, 640));
        assert_eq!((plan.pad_w, plan.pad_h), (0, 226));
    }

    #[test]
    fn nms_merges_duplicate_detections_from_adjacent_tiles() {
        let boxes = vec![
            bbox(100.0, 100.0, 180.0, 120.0, 0.8),
            bbox(104.0, 101.0, 182.0, 121.0, 0.7), // duplikat tile sebelah
            bbox(500.0, 300.0, 580.0, 320.0, 0.6), // objek lain
        ];
        let merged = nms(boxes, 0.45);
        assert_eq!(merged.len(), 2);
        assert!((merged[0].score - 0.8).abs() < 1e-6);
    }
}

#[cfg(test)]
mod model_contract_tests {
    use super::validate_model_shapes;
    use ort::value::TensorElementType;

    #[test]
    fn accepts_end_to_end_detector_shape_at_640() {
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[1, 3, 640, 640],
            &TensorElementType::Float32,
            &[1, 300, 6],
            640,
        )
        .is_ok());
    }

    #[test]
    fn rejects_detector_output_that_is_not_xyxy_score_class() {
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[1, 3, 640, 640],
            &TensorElementType::Float32,
            &[1, 84, 8400],
            640,
        )
        .is_err());
    }

    #[test]
    fn accepts_dynamic_batch_and_spatial_detector_dimensions() {
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[-1, 3, -1, -1],
            &TensorElementType::Float32,
            &[-1, -1, 6],
            640,
        )
        .is_ok());
    }
}
