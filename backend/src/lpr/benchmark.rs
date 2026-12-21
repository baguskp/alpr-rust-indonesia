use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Component, Path, PathBuf},
    time::Instant,
};

use image::GenericImageView;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{
    detection::BoundingBox,
    model_profile::{self, ModelOverrides, ProfileId},
};

#[derive(Debug)]
struct BenchmarkArgs {
    manifest: PathBuf,
    output: PathBuf,
    profile: ProfileId,
    detector_model: Option<String>,
    ocr_model: Option<String>,
    ocr_dict: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BenchmarkSample {
    sample_id: String,
    passage_id: String,
    plate_read_id: i64,
    camera_id: Option<i64>,
    label: String,
    verification: String,
    timestamp: String,
    ocr_model: Option<String>,
    bbox: [f32; 4],
    bbox_provenance: String,
    roi: Option<String>,
    source_frame_filename: String,
    source_crop_filename: Option<String>,
    frame_path: String,
    crop_path: Option<String>,
}

fn parse_args(args: &[String]) -> Result<BenchmarkArgs, String> {
    let mut manifest = None;
    let mut output = None;
    let mut profile = ProfileId::A;
    let mut detector_model = None;
    let mut ocr_model = None;
    let mut ocr_dict = None;
    let mut seen = HashSet::new();
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        if !seen.insert(flag) {
            return Err(format!("duplicate benchmark option {flag}"));
        }
        let value = args
            .get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--manifest" => manifest = Some(PathBuf::from(value)),
            "--out" => output = Some(PathBuf::from(value)),
            "--profile" => profile = model_profile::parse_profile(Some(value))?,
            "--detector-model" => detector_model = Some(value.clone()),
            "--ocr-model" => ocr_model = Some(value.clone()),
            "--ocr-dict" => ocr_dict = Some(value.clone()),
            _ => return Err(format!("unknown benchmark option {flag}")),
        }
        index += 2;
    }
    Ok(BenchmarkArgs {
        manifest: manifest.ok_or_else(|| "--manifest is required".to_string())?,
        output: output.ok_or_else(|| "--out is required".to_string())?,
        profile,
        detector_model,
        ocr_model,
        ocr_dict,
    })
}

fn resolve_input(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    if relative.trim().is_empty()
        || path.is_absolute()
        || relative.contains('\\')
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(format!("unsafe dataset path {relative:?}"));
    }
    let path = root
        .join(path)
        .canonicalize()
        .map_err(|error| format!("dataset file {relative:?} cannot be resolved: {error}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!(
            "dataset path {relative:?} is outside the manifest root or not a file"
        ));
    }
    Ok(path)
}

fn load_manifest(path: &Path) -> Result<Vec<BenchmarkSample>, String> {
    let manifest = path
        .canonicalize()
        .map_err(|error| format!("manifest cannot be opened: {error}"))?;
    let root = manifest
        .parent()
        .ok_or_else(|| "manifest has no parent directory".to_string())?;
    let file = File::open(&manifest).map_err(|error| error.to_string())?;
    let mut sample_ids = HashSet::new();
    let mut passage_ids = HashSet::new();
    let mut samples = Vec::new();

    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|error| format!("manifest line {}: {error}", index + 1))?;
        if line.trim().is_empty() {
            continue;
        }
        let sample: BenchmarkSample = serde_json::from_str(&line)
            .map_err(|error| format!("manifest line {}: {error}", index + 1))?;
        if sample.sample_id.trim().is_empty()
            || sample.passage_id.trim().is_empty()
            || sample.label.trim().is_empty()
            || sample.bbox_provenance.trim().is_empty()
        {
            return Err(format!(
                "manifest line {} has empty required fields",
                index + 1
            ));
        }
        if !sample_ids.insert(sample.sample_id.clone()) {
            return Err(format!("duplicate sample_id {}", sample.sample_id));
        }
        if !passage_ids.insert(sample.passage_id.clone()) {
            return Err(format!(
                "passage_id {} appears more than once",
                sample.passage_id
            ));
        }
        if super::plate::normalize_plate(&sample.label).as_deref() != Some(sample.label.as_str()) {
            return Err(format!(
                "sample {} has invalid RI label {:?}",
                sample.sample_id, sample.label
            ));
        }
        if let Some(roi) = &sample.roi {
            if crate::models::Roi::parse(roi).is_none() {
                return Err(format!(
                    "sample {} has invalid camera ROI {roi:?}",
                    sample.sample_id
                ));
            }
        }
        let frame_path = resolve_input(root, &sample.frame_path)?;
        let frame = image::open(&frame_path).map_err(|error| {
            format!(
                "sample {} frame cannot be decoded: {error}",
                sample.sample_id
            )
        })?;
        let (width, height) = frame.dimensions();
        let [x1, y1, x2, y2] = sample.bbox;
        if !sample.bbox.iter().all(|value| value.is_finite())
            || x1 < 0.0
            || y1 < 0.0
            || x2 <= x1
            || y2 <= y1
            || x2 > width as f32
            || y2 > height as f32
        {
            return Err(format!(
                "sample {} has an invalid frame bbox",
                sample.sample_id
            ));
        }
        if let Some(crop_path) = &sample.crop_path {
            let crop_path = resolve_input(root, crop_path)?;
            image::open(crop_path).map_err(|error| {
                format!(
                    "sample {} crop cannot be decoded: {error}",
                    sample.sample_id
                )
            })?;
        }
        samples.push(sample);
    }
    if samples.is_empty() {
        return Err("manifest contains no benchmark samples".to_string());
    }
    Ok(samples)
}

fn validate_output_path(
    output: &Path,
    manifest: &Path,
    inputs: &[PathBuf],
) -> Result<PathBuf, String> {
    if output.exists() {
        return Err(format!("output already exists: {}", output.display()));
    }
    let absolute = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(output)
    };
    let parent = absolute
        .parent()
        .ok_or_else(|| "output has no parent directory".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let name = absolute
        .file_name()
        .ok_or_else(|| "output must name a file".to_string())?;
    let target = parent
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join(name);
    let manifest = manifest.canonicalize().map_err(|error| error.to_string())?;
    if target == manifest || inputs.iter().any(|input| input == &target) {
        return Err("output path must not replace the manifest or an evidence image".to_string());
    }
    Ok(target)
}

fn read_tuning_overrides(
    root: &Path,
) -> Result<std::collections::HashMap<String, String>, Box<dyn std::error::Error>> {
    let path = root.join("run_config.json");
    if !path.is_file() {
        return Ok(Default::default());
    }
    let value: Value = serde_json::from_reader(File::open(path)?)?;
    let settings = value
        .get("tune_overrides")
        .and_then(Value::as_object)
        .ok_or_else(|| std::io::Error::other("run_config.json lacks tune_overrides object"))?;
    let settings = settings
        .iter()
        .map(|(key, value)| {
            value
                .as_str()
                .map(|value| (key.clone(), value.to_owned()))
                .ok_or_else(|| {
                    std::io::Error::other(format!("tuning override {key} must be a string"))
                })
        })
        .collect::<Result<_, std::io::Error>>()?;
    Ok(settings)
}

fn nonempty(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn model_overrides(
    args: &BenchmarkArgs,
    settings: &std::collections::HashMap<String, String>,
) -> ModelOverrides {
    ModelOverrides {
        detector: nonempty(args.detector_model.clone())
            .or_else(|| nonempty(std::env::var("PLATE_DETECTOR_MODEL").ok())),
        ocr_model: nonempty(args.ocr_model.clone())
            .or_else(|| nonempty(settings.get("PLATE_OCR_MODEL").cloned()))
            .or_else(|| nonempty(std::env::var("PLATE_OCR_MODEL").ok())),
        ocr_dict: nonempty(args.ocr_dict.clone())
            .or_else(|| nonempty(settings.get("PLATE_OCR_DICT").cloned()))
            .or_else(|| nonempty(std::env::var("PLATE_OCR_DICT").ok())),
    }
}

fn sha256(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        use std::io::Read;
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn preprocessing() -> Value {
    json!({
        "detector_input_size": crate::config::u32_var("PLATE_DETECTOR_INPUT", 640).clamp(320, 1280),
        "detector_pad": crate::config::u32_var("PLATE_DETECTOR_PAD", 114).min(255),
        "detector_confidence": crate::config::f32_var("PLATE_DETECTOR_CONF", 0.45).clamp(0.05, 0.95),
        "nms_iou": crate::config::f32_var("PLATE_NMS_IOU", 0.45).clamp(0.1, 0.9),
        "crop_padding": crate::config::u32_var("PLATE_CROP_PADDING", 3),
        "crop_upscale": crate::config::u32_var("PLATE_CROP_UPSCALE", 3).clamp(1, 8),
        "tile_grid": crate::config::u32_var("PLATE_TILE_GRID", 1).clamp(1, 4),
        "tile_overlap": crate::config::f32_var("PLATE_TILE_OVERLAP", 0.15).clamp(0.0, 0.4),
        "ocr_input_height": 48,
        "ocr_max_width": 320,
        "ocr_grayscale": true,
        "plate_format": {
            "min_length": crate::config::usize_var("PLATE_MIN_LEN", 3).clamp(1, 16),
            "max_length": crate::config::usize_var("PLATE_MAX_LEN", 9).clamp(1, 16),
            "prefix_max": crate::config::usize_var("PLATE_PREFIX_MAX", 2).clamp(1, 4),
            "digits_max": crate::config::usize_var("PLATE_DIGITS_MAX", 4).clamp(1, 6),
            "suffix_max": crate::config::usize_var("PLATE_SUFFIX_MAX", 3).clamp(1, 4),
            "max_repairs": crate::config::i64_var("PLATE_MAX_REPAIRS", -1),
            "require_digits": crate::config::bool_var("PLATE_REQUIRE_DIGITS", true),
        },
    })
}

fn bbox_iou(left: &BoundingBox, right: &BoundingBox) -> f32 {
    let x1 = left.x1.max(right.x1);
    let y1 = left.y1.max(right.y1);
    let x2 = left.x2.min(right.x2);
    let y2 = left.y2.min(right.y2);
    let intersection = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let left_area = (left.x2 - left.x1).max(0.0) * (left.y2 - left.y1).max(0.0);
    let right_area = (right.x2 - right.x1).max(0.0) * (right.y2 - right.y1).max(0.0);
    let union = left_area + right_area - intersection;
    if union > 0.0 {
        intersection / union
    } else {
        0.0
    }
}

#[derive(Serialize)]
struct CandidatePrediction {
    bbox: [f32; 4],
    score: f32,
    iou_to_historical_bbox: f32,
    raw: Option<String>,
    normalized: Option<String>,
    confidence: f32,
    latency_ms: u64,
    error: Option<String>,
}

fn confidence(scores: &[f32]) -> f32 {
    if scores.is_empty() {
        0.0
    } else {
        scores.iter().sum::<f32>() / scores.len() as f32
    }
}

pub fn run_from_args(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if args.len() == 1 && args[0] == "--help" {
        println!("Usage: alpr_backend --benchmark --manifest <manifest.jsonl> --out <predictions.jsonl> [--profile A|B|C|D] [--detector-model <path>] [--ocr-model <path>] [--ocr-dict <path>]");
        return Ok(());
    }
    let args = parse_args(args).map_err(std::io::Error::other)?;
    let samples = load_manifest(&args.manifest).map_err(std::io::Error::other)?;
    let root = args
        .manifest
        .canonicalize()?
        .parent()
        .ok_or_else(|| std::io::Error::other("manifest has no parent"))?
        .to_path_buf();
    let input_paths = samples
        .iter()
        .flat_map(|sample| {
            let frame = resolve_input(&root, &sample.frame_path).ok();
            let crop = sample
                .crop_path
                .as_deref()
                .and_then(|path| resolve_input(&root, path).ok());
            frame.into_iter().chain(crop)
        })
        .collect::<Vec<_>>();
    let output_path = validate_output_path(&args.output, &args.manifest, &input_paths)
        .map_err(std::io::Error::other)?;
    let settings = read_tuning_overrides(&root)?;
    for (key, value) in &settings {
        crate::config::set_override(key, Some(value));
    }
    let mut loaded =
        model_profile::load_pipeline_for(args.profile, model_overrides(&args, &settings))?;
    let providers = loaded.pipeline.provider_labels();
    let detector_hash = sha256(&loaded.paths.detector)?;
    let ocr_hash = sha256(&loaded.paths.ocr_model)?;
    let dict_hash = sha256(&loaded.paths.ocr_dict)?;
    let preprocessing = preprocessing();
    let split_report = root.join("split_report.json");
    let split_report = if split_report.is_file() {
        serde_json::from_reader(File::open(split_report)?)?
    } else {
        Value::Null
    };
    let mut writer = BufWriter::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output_path)?,
    );
    let sample_count = samples.len();

    for sample in samples {
        let frame_path = resolve_input(&root, &sample.frame_path).map_err(std::io::Error::other)?;
        let frame = image::open(frame_path)?;
        let (width, height) = (frame.width(), frame.height());
        let rgb_frame = frame.to_rgb8();
        let historical_bbox = BoundingBox {
            x1: sample.bbox[0],
            y1: sample.bbox[1],
            x2: sample.bbox[2],
            y2: sample.bbox[3],
            score: 1.0,
            class_id: 0,
        };

        let ocr_started = Instant::now();
        let ocr_only = match crate::lpr::utils::prepare_ocr_crop(&frame, &historical_bbox) {
            Some(crop) => match loaded.pipeline.recognize_crop_raw(&crop) {
                Ok((raw, scores)) => json!({
                    "raw": raw,
                    "normalized": super::plate::normalize_plate(&raw),
                    "confidence": confidence(&scores),
                    "latency_ms": ocr_started.elapsed().as_millis() as u64,
                    "error": Value::Null,
                }),
                Err(error) => json!({
                    "raw": Value::Null,
                    "normalized": Value::Null,
                    "confidence": 0.0,
                    "latency_ms": ocr_started.elapsed().as_millis() as u64,
                    "error": error.to_string(),
                }),
            },
            None => json!({
                "raw": Value::Null,
                "normalized": Value::Null,
                "confidence": 0.0,
                "latency_ms": ocr_started.elapsed().as_millis() as u64,
                "error": "historical bbox produced an empty crop",
            }),
        };

        let e2e_started = Instant::now();
        let detection_result = loaded.pipeline.detect_plate_crops_from_rgb(
            rgb_frame.as_raw(),
            width,
            height,
            sample.roi.as_deref().and_then(crate::models::Roi::parse),
        );
        let mut candidates = Vec::new();
        let detector_error = match detection_result {
            Ok(detections) => {
                for (bbox, crop) in detections {
                    let ocr_started = Instant::now();
                    let (raw, scores, error) = match loaded.pipeline.recognize_crop_raw(&crop) {
                        Ok((raw, scores)) => (Some(raw), Some(scores), None),
                        Err(error) => (None, None, Some(error.to_string())),
                    };
                    candidates.push(CandidatePrediction {
                        bbox: [bbox.x1, bbox.y1, bbox.x2, bbox.y2],
                        score: bbox.score,
                        iou_to_historical_bbox: bbox_iou(&bbox, &historical_bbox),
                        normalized: raw.as_deref().and_then(super::plate::normalize_plate),
                        raw,
                        confidence: scores.as_deref().map(confidence).unwrap_or(0.0),
                        latency_ms: ocr_started.elapsed().as_millis() as u64,
                        error,
                    });
                }
                None
            }
            Err(error) => Some(error.to_string()),
        };
        let selected = candidates.iter().max_by(|left, right| {
            left.iou_to_historical_bbox
                .partial_cmp(&right.iou_to_historical_bbox)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    left.score
                        .partial_cmp(&right.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        let end_to_end = json!({
            "detection_count": candidates.len(),
            "positive_frame_detected": !candidates.is_empty(),
            "raw": selected.and_then(|candidate| candidate.raw.clone()),
            "normalized": selected.and_then(|candidate| candidate.normalized.clone()),
            "confidence": selected.map(|candidate| candidate.confidence).unwrap_or(0.0),
            "best_historical_bbox_iou": selected.map(|candidate| candidate.iou_to_historical_bbox),
            "latency_ms": e2e_started.elapsed().as_millis() as u64,
            "error": detector_error,
            "candidates": candidates,
        });
        let record = json!({
            "sample_id": sample.sample_id,
            "passage_id": sample.passage_id,
            "plate_read_id": sample.plate_read_id,
            "camera_id": sample.camera_id,
            "timestamp": sample.timestamp,
            "verification": sample.verification,
            "truth": sample.label,
            "source_frame_filename": sample.source_frame_filename,
            "source_crop_filename": sample.source_crop_filename,
            "historical_ocr_model": sample.ocr_model,
            "bbox_provenance": sample.bbox_provenance,
            "roi": sample.roi,
            "requested_profile": loaded.requested_profile.to_string(),
            "effective_profile": loaded.effective_profile.to_string(),
            "fallback_reason": loaded.fallback_reason,
            "models": {
                "detector": {"path": loaded.paths.detector, "sha256": detector_hash, "provider": providers.0},
                "ocr": {"path": loaded.paths.ocr_model, "sha256": ocr_hash, "provider": providers.1},
                "dictionary": {"path": loaded.paths.ocr_dict, "sha256": dict_hash},
            },
            "preprocessing": preprocessing,
            "dataset_split": split_report,
            "ocr_only": ocr_only,
            "end_to_end": end_to_end,
        });
        serde_json::to_writer(&mut writer, &record)?;
        writer.write_all(b"\n")?;
    }
    writer.flush()?;
    tracing::info!(
        "[BENCHMARK] wrote {} predictions to {}",
        sample_count,
        output_path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{load_manifest, parse_args, validate_output_path};
    use serde_json::json;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("alpr-benchmark-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn write_manifest(root: &std::path::Path, values: &[serde_json::Value]) -> PathBuf {
        let frame_dir = root.join("frames");
        fs::create_dir_all(&frame_dir).unwrap();
        image::RgbImage::from_pixel(100, 60, image::Rgb([12, 34, 56]))
            .save(frame_dir.join("frame.png"))
            .unwrap();
        let path = root.join("manifest.jsonl");
        fs::write(
            &path,
            values
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        path
    }

    fn sample(sample_id: &str, passage_id: &str) -> serde_json::Value {
        json!({
            "sample_id": sample_id,
            "passage_id": passage_id,
            "plate_read_id": 17,
            "camera_id": 2,
            "label": "B1234CD",
            "verification": "VERIFIED",
            "timestamp": "2026-12-20T00:00:00Z",
            "ocr_model": "rust:small",
            "bbox": [10.0, 10.0, 60.0, 30.0],
            "bbox_provenance": "historical detector bbox; not independently reviewed",
            "roi": "10,20,90,80",
            "source_frame_filename": "frame.webp",
            "source_crop_filename": null,
            "frame_path": "frames/frame.png",
            "crop_path": null
        })
    }

    #[test]
    fn parses_profile_paths_and_explicit_model_overrides() {
        let parsed = parse_args(&args(&[
            "--manifest",
            "dataset/manifest.jsonl",
            "--out",
            "predictions.jsonl",
            "--profile",
            "C",
            "--ocr-model",
            "/models/medium.onnx",
        ]))
        .unwrap();
        assert_eq!(parsed.profile.to_string(), "C");
        assert_eq!(parsed.manifest, PathBuf::from("dataset/manifest.jsonl"));
        assert_eq!(parsed.ocr_model.as_deref(), Some("/models/medium.onnx"));
    }

    #[test]
    fn rejects_missing_required_args_and_unknown_flags() {
        assert!(parse_args(&args(&["--manifest", "manifest.jsonl"])).is_err());
        assert!(parse_args(&args(&["--manifest", "m", "--out", "o", "--wat", "x"])).is_err());
    }

    #[test]
    fn manifest_requires_unique_passages_and_decodable_contained_frames() {
        let temp = TestDir::new();
        let manifest = write_manifest(&temp.0, &[sample("s1", "p1"), sample("s2", "p2")]);
        let samples = load_manifest(&manifest).unwrap();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].label, "B1234CD");

        let duplicate = write_manifest(&temp.0, &[sample("s1", "p1"), sample("s2", "p1")]);
        assert!(load_manifest(&duplicate).is_err());
    }

    #[test]
    fn manifest_rejects_path_traversal_invalid_bbox_and_invalid_roi() {
        let temp = TestDir::new();
        let mut unsafe_path = sample("s1", "p1");
        unsafe_path["frame_path"] = json!("../frame.png");
        let manifest = write_manifest(&temp.0, &[unsafe_path]);
        assert!(load_manifest(&manifest).is_err());

        let mut invalid_bbox = sample("s1", "p1");
        invalid_bbox["bbox"] = json!([10.0, 10.0, 10.0, 30.0]);
        let manifest = write_manifest(&temp.0, &[invalid_bbox]);
        assert!(load_manifest(&manifest).is_err());

        let mut invalid_roi = sample("s1", "p1");
        invalid_roi["roi"] = json!("90,20,10,80");
        let manifest = write_manifest(&temp.0, &[invalid_roi]);
        assert!(load_manifest(&manifest).is_err());
    }

    #[test]
    fn reports_effective_crop_and_plate_normalization_settings() {
        let settings = super::preprocessing();
        assert_eq!(settings["detector_input_size"], 640);
        assert_eq!(settings["crop_upscale"], 3);
        assert_eq!(settings["plate_format"]["min_length"], 3);
        assert_eq!(settings["plate_format"]["max_length"], 9);
        assert_eq!(settings["plate_format"]["max_repairs"], -1);
    }

    #[test]
    fn output_cannot_replace_manifest_or_an_existing_file() {
        let temp = TestDir::new();
        let manifest = write_manifest(&temp.0, &[sample("s1", "p1")]);
        assert!(validate_output_path(&manifest, &manifest, &[]).is_err());
        assert!(validate_output_path(&temp.0.join("frames/frame.png"), &manifest, &[]).is_err());
        assert!(validate_output_path(&temp.0.join("new.jsonl"), &manifest, &[]).is_ok());
    }
}
