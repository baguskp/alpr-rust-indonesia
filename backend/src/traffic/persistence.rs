use chrono::{DateTime, Utc};
use sqlx::{Pool, Sqlite};
use tokio::sync::{broadcast, mpsc};

use super::runtime::TrafficCrossingDraft;
use crate::lpr::services::{db, snapshot};
use crate::models::TrafficWsEvent;

const ASSOCIATION_WINDOW_SECS: i64 = 3;

pub fn enqueue_crossing(
    tx: &mpsc::Sender<TrafficCrossingDraft>,
    draft: TrafficCrossingDraft,
) -> bool {
    // shortcut: queue saturation drops a draft; use durable backpressure if exact counts under overload are required.
    tx.try_send(draft).is_ok()
}

/// Match a plate box to its containing vehicle box. The low IoU fallback handles
/// the expected size difference between a full vehicle and a small plate crop.
pub(crate) fn boxes_match(vehicle: [f32; 4], plate: [f32; 4]) -> bool {
    let left = vehicle[0].max(plate[0]);
    let top = vehicle[1].max(plate[1]);
    let right = vehicle[2].min(plate[2]);
    let bottom = vehicle[3].min(plate[3]);
    let intersection = (right - left).max(0.0) * (bottom - top).max(0.0);
    let vehicle_area = (vehicle[2] - vehicle[0]).max(0.0) * (vehicle[3] - vehicle[1]).max(0.0);
    let plate_area = (plate[2] - plate[0]).max(0.0) * (plate[3] - plate[1]).max(0.0);
    if intersection <= 0.0 || vehicle_area <= 0.0 || plate_area <= 0.0 {
        return false;
    }
    let plate_contained = intersection / plate_area >= 0.6;
    let union = vehicle_area + plate_area - intersection;
    let overlap = intersection / union.max(f32::EPSILON);
    plate_contained || overlap >= 0.05
}

pub fn spawn_writer(
    mut rx: mpsc::Receiver<TrafficCrossingDraft>,
    db_pool: Pool<Sqlite>,
    snapshot_dir: String,
    traffic_tx: broadcast::Sender<TrafficWsEvent>,
    mut shutdown_rx: broadcast::Receiver<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(draft) = rx.recv() => {
                    let camera_id = draft.camera_id;
                    let occurred_at = draft.frame.captured_at;
                    if let Some(id) = persist_crossing(draft, &db_pool, &snapshot_dir).await {
                        let _ = traffic_tx.send(TrafficWsEvent::Crossing {
                            id,
                            camera_id,
                            occurred_at,
                        });
                    }
                }
                _ = shutdown_rx.recv() => break,
                else => break,
            }
        }
    })
}

pub async fn persist_crossing(
    draft: TrafficCrossingDraft,
    db_pool: &Pool<Sqlite>,
    snapshot_dir: &str,
) -> Option<i64> {
    let evidence_path = if crate::config::bool_var("TRAFFIC_EVIDENCE_ENABLED", true) {
        let label = format!(
            "traffic_{}_{}_{}_{}",
            draft.camera_id,
            draft.vehicle_class.as_db_value(),
            draft.frame.captured_at.timestamp_millis(),
            rand::random::<u32>()
        );
        snapshot::save(&draft.frame, &label, snapshot_dir).await
    } else {
        None
    };
    let bbox = format!(
        "{},{},{},{}",
        draft.bbox[0], draft.bbox[1], draft.bbox[2], draft.bbox[3]
    );
    let occurred_at = draft.frame.captured_at.to_rfc3339();
    let result = sqlx::query_as::<_, (i64,)>(
        "INSERT INTO traffic_crossings (camera_id, occurred_at, direction, vehicle_class, detector_confidence, bbox, plate, evidence_path) VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(draft.camera_id)
    .bind(&occurred_at)
    .bind(draft.direction.as_db_value())
    .bind(draft.vehicle_class.as_db_value())
    .bind(draft.detector_confidence as f64)
    .bind(&bbox)
    .bind(&draft.plate)
    .bind(evidence_path.as_deref())
    .fetch_one(db_pool)
    .await;

    let Ok((crossing_id,)) = result else {
        tracing::error!(
            camera_id = draft.camera_id,
            "[TRAFFIC] gagal menyimpan crossing"
        );
        return None;
    };

    db::associate_crossing_plate(
        crossing_id,
        draft.camera_id,
        &occurred_at,
        draft.plate.as_deref(),
        &bbox,
        db_pool,
    )
    .await;
    Some(crossing_id)
}

pub(crate) fn association_bounds(at: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let center = DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Utc);
    Some((
        center - chrono::Duration::seconds(ASSOCIATION_WINDOW_SECS),
        center + chrono::Duration::seconds(ASSOCIATION_WINDOW_SECS),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TrafficDirection;
    use crate::models::VideoFrame;
    use crate::traffic::detector::VehicleClass;
    use chrono::Utc;

    fn draft() -> TrafficCrossingDraft {
        gstreamer::init().ok();
        TrafficCrossingDraft {
            camera_id: 1,
            direction: TrafficDirection::Entry,
            vehicle_class: VehicleClass::Car,
            detector_confidence: 0.9,
            bbox: [10.0, 10.0, 90.0, 90.0],
            plate: None,
            frame: VideoFrame {
                buffer: gstreamer::Buffer::from_mut_slice(vec![0; 12]),
                width: 2,
                height: 2,
                enqueued_at: std::time::Instant::now(),
                captured_at: Utc::now(),
            },
        }
    }

    #[test]
    fn crossing_queue_is_bounded_and_non_blocking() {
        let (tx, mut rx) = mpsc::channel(1);
        assert!(enqueue_crossing(&tx, draft()));
        assert!(!enqueue_crossing(&tx, draft()));
        assert_eq!(rx.try_recv().unwrap().camera_id, 1);
    }

    #[test]
    fn vehicle_box_matches_a_plate_box_inside_it() {
        assert!(boxes_match(
            [10.0, 10.0, 90.0, 90.0],
            [30.0, 30.0, 40.0, 40.0]
        ));
        assert!(!boxes_match(
            [10.0, 10.0, 20.0, 20.0],
            [80.0, 80.0, 90.0, 90.0]
        ));
    }

    #[test]
    fn association_window_is_bounded_to_three_seconds() {
        let at = "2026-12-30T10:00:00+00:00";
        let (from, to) = association_bounds(at).unwrap();
        assert_eq!(to - from, chrono::Duration::seconds(6));
    }
}
