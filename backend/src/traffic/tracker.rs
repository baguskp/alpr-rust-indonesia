use super::{
    detector::{VehicleClass, VehicleDetection},
    geometry::{crossed_line, line_side, Point},
};
use crate::models::CountLine;

const IOU_THRESHOLD: f32 = 0.2;
const MAX_MISSED_FRAMES: u8 = 3;

#[derive(Clone, Debug)]
pub struct VehicleCrossing {
    pub track_id: u64,
    pub bbox: [f32; 4],
    pub confidence: f32,
    pub class: VehicleClass,
}

#[derive(Clone, Debug)]
struct Track {
    id: u64,
    bbox: [f32; 4],
    class: VehicleClass,
    last_point: Option<Point>,
    counted: bool,
    missed: u8,
}

#[derive(Debug, Default)]
pub struct TrafficTracker {
    tracks: Vec<Track>,
    next_id: u64,
    duplicate_crossings_suppressed: u64,
}

impl TrafficTracker {
    pub fn update(
        &mut self,
        detections: &[VehicleDetection],
        line: CountLine,
        frame_width: u32,
        frame_height: u32,
    ) -> Vec<VehicleCrossing> {
        if frame_width == 0 || frame_height == 0 {
            return Vec::new();
        }

        let mut used_tracks = vec![false; self.tracks.len()];
        let mut matched_detections = vec![None; detections.len()];
        let mut pairs = self
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(track_index, track)| {
                detections
                    .iter()
                    .enumerate()
                    .filter_map(move |(detection_index, detection)| {
                        if track.class != detection.class {
                            return None;
                        }
                        let overlap = iou(&track.bbox, &detection.bbox);
                        (overlap >= IOU_THRESHOLD).then_some((
                            overlap,
                            track_index,
                            detection_index,
                        ))
                    })
            })
            .collect::<Vec<_>>();
        pairs.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        for (_, track_index, detection_index) in pairs {
            if used_tracks[track_index] || matched_detections[detection_index].is_some() {
                continue;
            }
            used_tracks[track_index] = true;
            matched_detections[detection_index] = Some(track_index);
        }

        let mut crossings = Vec::new();
        let mut duplicate_crossings_suppressed = 0;
        for (detection_index, detection) in detections.iter().enumerate() {
            let current_point = bottom_center_percent(
                detection.bbox,
                frame_width as f32,
                frame_height as f32,
            );
            let current_side = line_side(line, current_point);
            if let Some(track_index) = matched_detections[detection_index] {
                let track = &mut self.tracks[track_index];
                if current_side != 0
                    && track
                        .last_point
                        .is_some_and(|previous| crossed_line(line, previous, current_point))
                {
                    if track.counted {
                        duplicate_crossings_suppressed += 1;
                    } else {
                        track.counted = true;
                        crossings.push(VehicleCrossing {
                            track_id: track.id,
                            bbox: detection.bbox,
                            confidence: detection.confidence,
                            class: detection.class,
                        });
                    }
                }
                if current_side != 0 {
                    track.last_point = Some(current_point);
                }
                track.bbox = detection.bbox;
                track.missed = 0;
            } else {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1).max(1);
                self.tracks.push(Track {
                    id,
                    bbox: detection.bbox,
                    class: detection.class,
                    last_point: (current_side != 0).then_some(current_point),
                    counted: false,
                    missed: 0,
                });
                used_tracks.push(true);
            }
        }

        for (index, track) in self.tracks.iter_mut().enumerate() {
            if !used_tracks.get(index).copied().unwrap_or(false) {
                track.missed = track.missed.saturating_add(1);
            }
        }
        self.tracks
            .retain(|track| track.missed <= MAX_MISSED_FRAMES);
        self.duplicate_crossings_suppressed += duplicate_crossings_suppressed;
        crossings
    }

    pub fn take_duplicate_crossings(&mut self) -> u64 {
        std::mem::take(&mut self.duplicate_crossings_suppressed)
    }
}

fn bottom_center_percent(bbox: [f32; 4], width: f32, height: f32) -> Point {
    Point {
        x: ((bbox[0] + bbox[2]) * 0.5 / width * 100.0).clamp(0.0, 100.0),
        y: (bbox[3] / height * 100.0).clamp(0.0, 100.0),
    }
}

fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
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

#[cfg(test)]
mod tests {
    use super::TrafficTracker;
    use crate::models::CountLine;
    use crate::traffic::detector::{VehicleClass, VehicleDetection};

    fn vehicle(x1: f32, y1: f32, x2: f32, y2: f32) -> VehicleDetection {
        VehicleDetection {
            bbox: [x1, y1, x2, y2],
            confidence: 0.9,
            class: VehicleClass::Car,
        }
    }

    #[test]
    fn emits_one_crossing_when_bottom_center_changes_line_side() {
        let mut tracker = TrafficTracker::default();
        let line = CountLine::parse("50,0,50,100").unwrap();
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 55.0, 60.0)], line, 100, 100)
            .is_empty());
        let crossings = tracker.update(&[vehicle(45.0, 40.0, 60.0, 60.0)], line, 100, 100);
        assert_eq!(crossings.len(), 1);
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 55.0, 60.0)], line, 100, 100)
            .is_empty());
    }

    #[test]
    fn a_stationary_vehicle_is_not_counted_twice() {
        let mut tracker = TrafficTracker::default();
        let line = CountLine::parse("50,0,50,100").unwrap();
        let detection = vehicle(45.0, 40.0, 60.0, 60.0);
        assert!(tracker.update(&[detection.clone()], line, 100, 100).is_empty());
        assert!(tracker.update(&[detection.clone()], line, 100, 100).is_empty());
        assert!(tracker.update(&[detection], line, 100, 100).is_empty());
    }

    #[test]
    fn track_expiration_allows_a_new_lifecycle() {
        let mut tracker = TrafficTracker::default();
        let line = CountLine::parse("50,0,50,100").unwrap();
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 55.0, 60.0)], line, 100, 100)
            .is_empty());
        for _ in 0..4 {
            tracker.update(&[], line, 100, 100);
        }
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 55.0, 60.0)], line, 100, 100)
            .is_empty());
        let crossings = tracker.update(&[vehicle(45.0, 40.0, 60.0, 60.0)], line, 100, 100);
        assert_eq!(crossings.len(), 1);
    }

    #[test]
    fn counted_track_records_later_crossing_as_suppressed_duplicate() {
        let mut tracker = TrafficTracker::default();
        let line = CountLine::parse("50,0,50,100").unwrap();
        tracker.update(&[vehicle(40.0, 40.0, 49.0, 60.0)], line, 100, 100);
        tracker.update(&[vehicle(45.0, 40.0, 60.0, 60.0)], line, 100, 100);
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 49.0, 60.0)], line, 100, 100)
            .is_empty());
        assert_eq!(tracker.take_duplicate_crossings(), 1);
        assert_eq!(tracker.take_duplicate_crossings(), 0);
    }

    #[test]
    fn tracker_does_not_depend_on_plate_text() {
        let mut tracker = TrafficTracker::default();
        let line = CountLine::parse("50,0,50,100").unwrap();
        assert!(tracker
            .update(&[vehicle(40.0, 40.0, 55.0, 60.0)], line, 100, 100)
            .is_empty());
        let crossings = tracker.update(&[vehicle(45.0, 40.0, 60.0, 60.0)], line, 100, 100);
        assert_eq!(crossings.len(), 1);
    }
}
