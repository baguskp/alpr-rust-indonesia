use crate::models::{validate_traffic_config, Camera, CountLine, TrafficDirection, TrafficMode};

#[derive(Clone, Debug)]
pub struct TrafficCameraConfig {
    pub camera_id: i64,
    pub mode: TrafficMode,
    pub direction: Option<TrafficDirection>,
    pub line: Option<CountLine>,
}

impl TrafficCameraConfig {
    pub fn from_camera(camera: &Camera) -> Result<Self, String> {
        Self::from_fields(
            camera.id,
            &camera.traffic_mode,
            camera.traffic_direction.as_deref(),
            camera.count_line.as_deref(),
        )
    }

    pub fn from_fields(
        camera_id: i64,
        mode: &str,
        direction: Option<&str>,
        line: Option<&str>,
    ) -> Result<Self, String> {
        validate_traffic_config(mode, direction, line)?;
        Ok(Self {
            camera_id,
            mode: TrafficMode::parse(Some(mode)),
            direction: TrafficDirection::parse(direction),
            line: line.and_then(|value| CountLine::parse(value.trim())),
        })
    }

    pub fn counts_vehicles(&self) -> bool {
        self.mode.counts_vehicles()
    }
}

#[cfg(test)]
mod tests {
    use super::TrafficCameraConfig;
    use crate::models::Camera;

    fn camera(mode: &str, direction: Option<&str>, line: Option<&str>) -> Camera {
        Camera {
            id: 1,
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
        }
    }

    #[test]
    fn plate_camera_needs_no_count_configuration() {
        let config = TrafficCameraConfig::from_camera(&camera("plate", None, None)).unwrap();
        assert!(!config.counts_vehicles());
        assert!(config.line.is_none());
    }

    #[test]
    fn counting_camera_has_typed_direction_and_line() {
        let config = TrafficCameraConfig::from_camera(&camera(
            "both",
            Some("entry"),
            Some("10,20,90,80"),
        ))
        .unwrap();
        assert!(config.counts_vehicles());
        assert!(config.direction.is_some());
        assert!(config.line.is_some());
    }

    #[test]
    fn invalid_count_configuration_is_not_silently_plate_only() {
        assert!(TrafficCameraConfig::from_camera(&camera("count", None, None)).is_err());
    }
}
