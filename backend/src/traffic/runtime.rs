use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};

use image::{DynamicImage, RgbImage};

use crate::models::{CountLine, TrafficDirection, TrafficMode, VideoFrame};

use super::config::TrafficCameraConfig;
use super::detector::{VehicleClass, VehicleDetection, VehicleDetector};
use super::tracker::TrafficTracker;

const INFERENCE_CADENCE: Duration = Duration::from_secs(1);

/// Detector boundary kept injectable so runtime behavior can be tested without
/// loading an ONNX session for every unit test.
pub trait VehicleDetectorBackend {
    fn detect(&mut self, image: &DynamicImage) -> Result<Vec<VehicleDetection>, String>;
}

impl VehicleDetectorBackend for VehicleDetector {
    fn detect(&mut self, image: &DynamicImage) -> Result<Vec<VehicleDetection>, String> {
        VehicleDetector::detect(self, image).map_err(|error| error.to_string())
    }
}

#[derive(Debug)]
pub enum TrafficRuntimeError {
    ModelUnavailable(String),
    Inference(String),
    InvalidConfig(String),
}

impl fmt::Display for TrafficRuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelUnavailable(message) => {
                write!(formatter, "vehicle model unavailable: {message}")
            }
            Self::Inference(message) => write!(formatter, "vehicle inference failed: {message}"),
            Self::InvalidConfig(message) => write!(formatter, "invalid traffic config: {message}"),
        }
    }
}

impl std::error::Error for TrafficRuntimeError {}

pub struct TrafficCrossingDraft {
    pub camera_id: i64,
    pub direction: TrafficDirection,
    pub vehicle_class: VehicleClass,
    pub detector_confidence: f32,
    pub bbox: [f32; 4],
    pub plate: Option<String>,
    pub frame: VideoFrame,
}

struct CameraState {
    line: CountLine,
    tracker: TrafficTracker,
}

pub struct TrafficRuntime {
    model_path: String,
    detector: Option<Box<dyn VehicleDetectorBackend + Send>>,
    last_inference: HashMap<i64, Instant>,
    cameras: HashMap<i64, CameraState>,
}

impl TrafficRuntime {
    pub fn new(model_path: String) -> Self {
        Self {
            model_path,
            detector: None,
            last_inference: HashMap::new(),
            cameras: HashMap::new(),
        }
    }

    #[cfg(test)]
    fn with_detector(detector: Box<dyn VehicleDetectorBackend + Send>) -> Self {
        Self {
            model_path: String::new(),
            detector: Some(detector),
            last_inference: HashMap::new(),
            cameras: HashMap::new(),
        }
    }

    pub fn drop_detector(&mut self) {
        self.detector = None;
        self.last_inference.clear();
        self.cameras.clear();
    }

    pub fn process_frame(
        &mut self,
        camera: &TrafficCameraConfig,
        frame: &VideoFrame,
        rgb: &[u8],
    ) -> Result<Vec<TrafficCrossingDraft>, TrafficRuntimeError> {
        self.process_frame_at(camera, frame, rgb, Instant::now())
    }

    fn process_frame_at(
        &mut self,
        camera: &TrafficCameraConfig,
        frame: &VideoFrame,
        rgb: &[u8],
        now: Instant,
    ) -> Result<Vec<TrafficCrossingDraft>, TrafficRuntimeError> {
        if matches!(camera.mode, TrafficMode::Plate) {
            return Ok(Vec::new());
        }

        let direction = camera.direction.ok_or_else(|| {
            TrafficRuntimeError::InvalidConfig("counting camera needs a direction".into())
        })?;
        let line = camera.line.ok_or_else(|| {
            TrafficRuntimeError::InvalidConfig("counting camera needs a count line".into())
        })?;

        if self
            .last_inference
            .get(&camera.camera_id)
            .is_some_and(|last| now.saturating_duration_since(*last) < INFERENCE_CADENCE)
        {
            return Ok(Vec::new());
        }
        self.last_inference.insert(camera.camera_id, now);

        let image = RgbImage::from_raw(frame.width, frame.height, rgb.to_vec())
            .map(DynamicImage::ImageRgb8)
            .ok_or_else(|| {
                crate::metrics::on_vehicle_detector_error(camera.camera_id);
                TrafficRuntimeError::Inference("frame RGB buffer does not match dimensions".into())
            })?;

        if self.detector.is_none() {
            let detector = VehicleDetector::new(&self.model_path).map_err(|error| {
                crate::metrics::on_vehicle_detector_error(camera.camera_id);
                TrafficRuntimeError::ModelUnavailable(error.to_string())
            })?;
            self.detector = Some(Box::new(detector));
        }

        crate::metrics::on_vehicle_detector_call(camera.camera_id);
        let detections = self
            .detector
            .as_deref_mut()
            .expect("vehicle detector initialized")
            .detect(&image)
            .map_err(|error| {
                crate::metrics::on_vehicle_detector_error(camera.camera_id);
                TrafficRuntimeError::Inference(error)
            })?;
        crate::metrics::on_vehicle_detections(camera.camera_id, detections.len() as u64);

        let state = self
            .cameras
            .entry(camera.camera_id)
            .or_insert_with(|| CameraState {
                line,
                tracker: TrafficTracker::default(),
            });
        if state.line != line {
            state.line = line;
            state.tracker = TrafficTracker::default();
        }
        let crossings = state
            .tracker
            .update(&detections, line, frame.width, frame.height);
        let duplicate_crossings = state.tracker.take_duplicate_crossings();
        if duplicate_crossings > 0 {
            crate::metrics::on_traffic_duplicate_crossings(camera.camera_id, duplicate_crossings);
        }

        Ok(crossings
            .into_iter()
            .map(|crossing| {
                crate::metrics::on_traffic_crossing(camera.camera_id);
                TrafficCrossingDraft {
                    camera_id: camera.camera_id,
                    direction,
                    vehicle_class: crossing.class,
                    detector_confidence: crossing.confidence,
                    bbox: crossing.bbox,
                    plate: None,
                    frame: frame.clone(),
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Camera, CountLine};
    use image::DynamicImage;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[derive(Clone)]
    struct FakeDetector {
        calls: Arc<AtomicUsize>,
        detections: Vec<Vec<VehicleDetection>>,
        error: Option<String>,
    }

    impl VehicleDetectorBackend for FakeDetector {
        fn detect(&mut self, _image: &DynamicImage) -> Result<Vec<VehicleDetection>, String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if let Some(error) = &self.error {
                return Err(error.clone());
            }
            Ok(self.detections.pop().unwrap_or_default())
        }
    }

    fn camera(
        id: i64,
        mode: &str,
        direction: Option<&str>,
        line: Option<&str>,
    ) -> TrafficCameraConfig {
        TrafficCameraConfig::from_camera(&Camera {
            id,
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
            traffic_mode: mode.into(),
            traffic_direction: direction.map(str::to_string),
            count_line: line.map(str::to_string),
        })
        .unwrap()
    }

    fn frame() -> (VideoFrame, Vec<u8>) {
        gstreamer::init().ok();
        let rgb = vec![128u8; 100 * 100 * 3];
        (
            VideoFrame {
                buffer: gstreamer::Buffer::from_mut_slice(rgb.clone()),
                width: 100,
                height: 100,
                enqueued_at: std::time::Instant::now(),
                captured_at: chrono::Utc::now(),
            },
            rgb,
        )
    }

    fn vehicle(x1: f32, x2: f32) -> VehicleDetection {
        VehicleDetection {
            bbox: [x1, 40.0, x2, 60.0],
            confidence: 0.9,
            class: VehicleClass::Car,
        }
    }

    #[test]
    fn plate_mode_never_calls_vehicle_detector() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = FakeDetector {
            calls: calls.clone(),
            detections: vec![vec![vehicle(40.0, 49.0)]],
            error: None,
        };
        let mut runtime = TrafficRuntime::with_detector(Box::new(fake));
        let (frame, rgb) = frame();

        let drafts = runtime
            .process_frame_at(
                &camera(1, "plate", None, None),
                &frame,
                &rgb,
                Instant::now(),
            )
            .unwrap();

        assert!(drafts.is_empty());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn both_mode_emits_crossing_draft_from_vehicle_detector() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = FakeDetector {
            calls: calls.clone(),
            detections: vec![vec![vehicle(45.0, 60.0)], vec![vehicle(40.0, 49.0)]],
            error: None,
        };
        let mut runtime = TrafficRuntime::with_detector(Box::new(fake));
        let (frame, rgb) = frame();
        let camera = camera(2, "both", Some("entry"), Some("50,0,50,100"));
        let first = Instant::now();

        assert!(runtime
            .process_frame_at(&camera, &frame, &rgb, first)
            .unwrap()
            .is_empty());
        let drafts = runtime
            .process_frame_at(&camera, &frame, &rgb, first + Duration::from_secs(1))
            .unwrap();

        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].camera_id, 2);
        assert_eq!(drafts[0].direction, TrafficDirection::Entry);
        assert_eq!(drafts[0].plate, None);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn detector_is_throttled_to_one_call_per_camera_per_second() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = FakeDetector {
            calls: calls.clone(),
            detections: vec![vec![], vec![], vec![]],
            error: None,
        };
        let mut runtime = TrafficRuntime::with_detector(Box::new(fake));
        let (frame, rgb) = frame();
        let camera = camera(3, "count", Some("exit"), Some("0,50,100,50"));
        let first = Instant::now();

        runtime
            .process_frame_at(&camera, &frame, &rgb, first)
            .unwrap();
        runtime
            .process_frame_at(&camera, &frame, &rgb, first + Duration::from_millis(999))
            .unwrap();
        runtime
            .process_frame_at(&camera, &frame, &rgb, first + Duration::from_secs(1))
            .unwrap();

        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn invalid_count_configuration_returns_error_without_event() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = FakeDetector {
            calls: calls.clone(),
            detections: vec![vec![vehicle(40.0, 49.0)]],
            error: None,
        };
        let mut runtime = TrafficRuntime::with_detector(Box::new(fake));
        let (frame, rgb) = frame();
        let camera = TrafficCameraConfig {
            camera_id: 4,
            mode: TrafficMode::Count,
            direction: None,
            line: Some(CountLine::parse("50,0,50,100").unwrap()),
        };

        assert!(matches!(
            runtime.process_frame_at(&camera, &frame, &rgb, Instant::now()),
            Err(TrafficRuntimeError::InvalidConfig(_))
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn detector_error_does_not_fabricate_crossing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = FakeDetector {
            calls: calls.clone(),
            detections: Vec::new(),
            error: Some("detector failed".into()),
        };
        let mut runtime = TrafficRuntime::with_detector(Box::new(fake));
        let (frame, rgb) = frame();
        let camera = camera(5, "count", Some("entry"), Some("50,0,50,100"));

        let result = runtime.process_frame_at(&camera, &frame, &rgb, Instant::now());
        assert!(matches!(result, Err(TrafficRuntimeError::Inference(_))));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
