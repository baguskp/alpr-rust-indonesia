use std::error::Error;

use image::{
    imageops::{resize, FilterType},
    RgbImage,
};
use ndarray::{Array, Array3, Array4, Ix3};
use ort::{
    inputs,
    session::Session,
    value::{Tensor, TensorElementType, ValueType},
};

const INPUT_SIZE: u32 = 416;
const STRIDES: [usize; 3] = [8, 16, 32];
const REG_MAX: usize = 7;
const CLASS_COUNT: usize = 80;
const HEAD_COUNT: usize = 6;
const DEFAULT_CONFIDENCE: f32 = 0.35;
const NMS_IOU: f32 = 0.6;
const MEAN: [f32; 3] = [103.53, 116.28, 123.675];
const STD: [f32; 3] = [57.375, 57.12, 58.395];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleClass {
    Motorcycle,
    Car,
    Bus,
    Truck,
}

impl VehicleClass {
    pub fn from_coco_id(class_id: usize) -> Option<Self> {
        match class_id {
            2 => Some(Self::Car),
            3 => Some(Self::Motorcycle),
            5 => Some(Self::Bus),
            7 => Some(Self::Truck),
            _ => None,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "motorcycle" => Some(Self::Motorcycle),
            "car" => Some(Self::Car),
            "bus" => Some(Self::Bus),
            "truck" => Some(Self::Truck),
            _ => None,
        }
    }

    pub const fn as_db_value(self) -> &'static str {
        match self {
            Self::Motorcycle => "motorcycle",
            Self::Car => "car",
            Self::Bus => "bus",
            Self::Truck => "truck",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VehicleDetection {
    /// x1, y1, x2, y2 in source-frame pixels.
    pub bbox: [f32; 4],
    pub confidence: f32,
    pub class: VehicleClass,
}

#[derive(Clone, Copy, Debug)]
struct LetterboxMetadata {
    width: f32,
    height: f32,
    left: f32,
    top: f32,
    new_width: f32,
    new_height: f32,
}

#[derive(Clone, Copy, Debug)]
struct RawDetection {
    bbox: [f32; 4],
    confidence: f32,
    class_id: usize,
}

pub struct VehicleDetector {
    session: Session,
    output_names: Vec<String>,
}

impl VehicleDetector {
    pub fn new(model_path: &str) -> Result<Self, Box<dyn Error>> {
        let (session, provider) = crate::lpr::utils::load_onnx_session(model_path)?;
        validate_session_contract(&session)?;
        tracing::info!(
            "[TRAFFIC] vehicle detector loaded: {} ({provider})",
            model_path
        );
        let output_names = session
            .outputs()
            .iter()
            .map(|output| output.name().to_string())
            .collect();
        Ok(Self {
            session,
            output_names,
        })
    }

    pub fn detect(&mut self, image: &RgbImage) -> Result<Vec<VehicleDetection>, Box<dyn Error>> {
        let (input, metadata) = preprocess(image)?;
        let outputs = self
            .session
            .run(inputs!["input.1" => Tensor::from_array(input)?])?;
        let mut heads = Vec::with_capacity(HEAD_COUNT);
        for name in &self.output_names {
            heads.push(
                outputs[name.as_str()]
                    .try_extract_array::<f32>()?
                    .into_dimensionality::<Ix3>()?
                    .to_owned(),
            );
        }

        let raw = decode_heads(&heads, DEFAULT_CONFIDENCE, NMS_IOU);
        Ok(raw
            .into_iter()
            .filter_map(|detection| {
                let class = VehicleClass::from_coco_id(detection.class_id)?;
                let bbox = unletterbox(detection.bbox, metadata);
                (bbox[2] > bbox[0] && bbox[3] > bbox[1]).then_some(VehicleDetection {
                    bbox,
                    confidence: detection.confidence,
                    class,
                })
            })
            .collect())
    }
}

fn validate_session_contract(session: &Session) -> Result<(), Box<dyn Error>> {
    if session.inputs().len() != 1 || session.inputs()[0].name() != "input.1" {
        return Err(std::io::Error::other("NanoDet must have one input named 'input.1'").into());
    }
    let (input_type, input_shape) = match session.inputs()[0].dtype() {
        ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
        _ => return Err(std::io::Error::other("NanoDet input must be a tensor").into()),
    };
    if input_type != &TensorElementType::Float32 || input_shape != [1, 3, 416, 416] {
        return Err(std::io::Error::other(format!(
            "NanoDet input must be float32 [1,3,416,416], got {input_type:?} {input_shape:?}"
        ))
        .into());
    }

    let mut shapes = Vec::with_capacity(session.outputs().len());
    for output in session.outputs() {
        let (output_type, shape) = match output.dtype() {
            ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
            _ => return Err(std::io::Error::other("NanoDet output must be a tensor").into()),
        };
        if output_type != &TensorElementType::Float32 || shape.len() != 3 {
            return Err(std::io::Error::other(format!(
                "NanoDet output must be float32 rank-3, got {output_type:?} {shape:?}"
            ))
            .into());
        }
        shapes.push([shape[0], shape[1], shape[2]]);
    }
    validate_nanodet_output_shapes(&shapes).map_err(std::io::Error::other)?;
    Ok(())
}

fn validate_nanodet_output_shapes(shapes: &[[i64; 3]]) -> Result<(), String> {
    let expected = [
        [1, 2704, 80],
        [1, 676, 80],
        [1, 169, 80],
        [1, 2704, 32],
        [1, 676, 32],
        [1, 169, 32],
    ];
    if shapes != expected {
        return Err(format!(
            "expected NanoDet output shapes {expected:?}, got {shapes:?}"
        ));
    }
    Ok(())
}

fn preprocess(image: &RgbImage) -> Result<(Array4<f32>, LetterboxMetadata), Box<dyn Error>> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return Err(std::io::Error::other("vehicle detector received an empty frame").into());
    }

    let scale = (INPUT_SIZE as f32 / width as f32).min(INPUT_SIZE as f32 / height as f32);
    let new_width = ((width as f32 * scale).round() as u32).clamp(1, INPUT_SIZE);
    let new_height = ((height as f32 * scale).round() as u32).clamp(1, INPUT_SIZE);
    let left = (INPUT_SIZE - new_width) / 2;
    let top = (INPUT_SIZE - new_height) / 2;
    let resized = resize(image, new_width, new_height, FilterType::Triangle);

    let plane = (INPUT_SIZE * INPUT_SIZE) as usize;
    let mut values = vec![0.0f32; plane * 3];
    for channel in 0..3 {
        values[channel * plane..(channel + 1) * plane].fill((0.0 - MEAN[channel]) / STD[channel]);
    }
    let source = resized.as_raw();
    for y in 0..new_height {
        for x in 0..new_width {
            let src = ((y * new_width + x) * 3) as usize;
            let dst = ((y + top) * INPUT_SIZE + x + left) as usize;
            for channel in 0..3 {
                values[channel * plane + dst] =
                    (source[src + channel] as f32 - MEAN[channel]) / STD[channel];
            }
        }
    }

    Ok((
        Array::from_shape_vec((1, 3, INPUT_SIZE as usize, INPUT_SIZE as usize), values)?,
        LetterboxMetadata {
            width: width as f32,
            height: height as f32,
            left: left as f32,
            top: top as f32,
            new_width: new_width as f32,
            new_height: new_height as f32,
        },
    ))
}

fn anchors() -> Vec<[f32; 2]> {
    let mut result = Vec::with_capacity(3549);
    for stride in STRIDES {
        let size = INPUT_SIZE as usize / stride;
        for y in 0..size {
            for x in 0..size {
                result.push([
                    x as f32 * stride as f32 + 0.5 * (stride as f32 - 1.0),
                    y as f32 * stride as f32 + 0.5 * (stride as f32 - 1.0),
                ]);
            }
        }
    }
    result
}

fn decode_dfl(logits: &[f32]) -> f32 {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let weights: Vec<f32> = logits.iter().map(|value| (*value - max).exp()).collect();
    let total = weights.iter().sum::<f32>().max(f32::EPSILON);
    weights
        .iter()
        .enumerate()
        .map(|(index, weight)| index as f32 * weight / total)
        .sum()
}

fn decode_heads(
    heads: &[Array3<f32>],
    confidence_threshold: f32,
    nms_threshold: f32,
) -> Vec<RawDetection> {
    if heads.len() != HEAD_COUNT {
        return Vec::new();
    }
    let anchors = anchors();
    let mut offset = 0usize;
    let mut detections = Vec::new();

    for (level, stride) in STRIDES.iter().enumerate() {
        let classes = &heads[level];
        let regressions = &heads[level + 3];
        let count = classes.shape()[1];
        if classes.shape() != [1, count, CLASS_COUNT]
            || regressions.shape() != [1, count, 4 * (REG_MAX + 1)]
        {
            return Vec::new();
        }
        for index in 0..count {
            let mut best_class = 0usize;
            let mut confidence = f32::NEG_INFINITY;
            for class_id in [2usize, 3, 5, 7] {
                let score = classes[[0, index, class_id]];
                if score > confidence {
                    confidence = score;
                    best_class = class_id;
                }
            }
            if confidence < confidence_threshold {
                continue;
            }

            let mut distances = [0.0; 4];
            for edge in 0..4 {
                let start = edge * (REG_MAX + 1);
                let values = (0..=REG_MAX)
                    .map(|bin| regressions[[0, index, start + bin]])
                    .collect::<Vec<_>>();
                distances[edge] = decode_dfl(&values) * *stride as f32;
            }
            let anchor = anchors[offset + index];
            detections.push(RawDetection {
                bbox: [
                    anchor[0] - distances[0],
                    anchor[1] - distances[1],
                    anchor[0] + distances[2],
                    anchor[1] + distances[3],
                ],
                confidence,
                class_id: best_class,
            });
        }
        offset += count;
    }

    nms(detections, nms_threshold)
}

fn nms(mut detections: Vec<RawDetection>, threshold: f32) -> Vec<RawDetection> {
    detections.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut kept = Vec::new();
    for candidate in detections {
        if kept.iter().all(|existing: &RawDetection| {
            existing.class_id != candidate.class_id
                || iou(existing.bbox, candidate.bbox) <= threshold
        }) {
            kept.push(candidate);
        }
    }
    kept
}

fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = a[2].min(b[2]);
    let bottom = a[3].min(b[3]);
    let intersection = (right - left).max(0.0) * (bottom - top).max(0.0);
    let area_a = (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0);
    let area_b = (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let union = area_a + area_b - intersection;
    if union <= 0.0 {
        0.0
    } else {
        intersection / union
    }
}

fn unletterbox(bbox: [f32; 4], metadata: LetterboxMetadata) -> [f32; 4] {
    [
        ((bbox[0] - metadata.left) * metadata.width / metadata.new_width)
            .clamp(0.0, metadata.width),
        ((bbox[1] - metadata.top) * metadata.height / metadata.new_height)
            .clamp(0.0, metadata.height),
        ((bbox[2] - metadata.left) * metadata.width / metadata.new_width)
            .clamp(0.0, metadata.width),
        ((bbox[3] - metadata.top) * metadata.height / metadata.new_height)
            .clamp(0.0, metadata.height),
    ]
}

#[cfg(test)]
mod tests {
    use super::{validate_nanodet_output_shapes, VehicleClass};

    #[test]
    fn vehicle_class_parser_accepts_only_supported_classes() {
        assert_eq!(VehicleClass::parse("car"), Some(VehicleClass::Car));
        assert_eq!(VehicleClass::parse(" TRUCK "), Some(VehicleClass::Truck));
        assert_eq!(VehicleClass::parse("person"), None);
    }

    #[test]
    fn maps_only_required_coco_vehicle_classes() {
        assert_eq!(VehicleClass::from_coco_id(2), Some(VehicleClass::Car));
        assert_eq!(
            VehicleClass::from_coco_id(3),
            Some(VehicleClass::Motorcycle)
        );
        assert_eq!(VehicleClass::from_coco_id(5), Some(VehicleClass::Bus));
        assert_eq!(VehicleClass::from_coco_id(7), Some(VehicleClass::Truck));
        assert_eq!(VehicleClass::from_coco_id(0), None);
    }

    #[test]
    fn accepts_only_the_six_nanodet_heads() {
        assert!(validate_nanodet_output_shapes(&[
            [1, 2704, 80],
            [1, 676, 80],
            [1, 169, 80],
            [1, 2704, 32],
            [1, 676, 32],
            [1, 169, 32],
        ])
        .is_ok());
        assert!(validate_nanodet_output_shapes(&[[1, 8400, 84]; 6]).is_err());
    }

    #[test]
    fn bundled_nanodet_contract_loads_and_runs_once() {
        let mut detector =
            super::VehicleDetector::new("models/object_detection_nanodet_2022nov.onnx")
                .expect("bundled NanoDet should load");
        let detections = detector
            .detect(&image::RgbImage::new(640, 360))
            .expect("bundled NanoDet should run");
        assert!(detections
            .iter()
            .all(|detection| detection.bbox[2] > detection.bbox[0]));
    }
}
