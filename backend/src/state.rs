use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use jsonwebtoken::{DecodingKey, EncodingKey, Header};
use sqlx::SqlitePool;
use tokio::sync::{broadcast, watch};

use crate::models::{
    DetectionUpdate, GroupDisplayUpdate, PipelineConfig, PlateRead, TrafficWsEvent,
};
use crate::{backup::BackupManager, cameras::CameraSupervisor};

#[derive(Clone)]
pub struct JWT {
    pub encoding_key: EncodingKey,
    pub decoding_key: DecodingKey,
    pub header: Header,
}

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub plate_tx: broadcast::Sender<PlateRead>,
    pub detection_tx: broadcast::Sender<DetectionUpdate>,
    pub display_tx: broadcast::Sender<GroupDisplayUpdate>,
    pub traffic_tx: broadcast::Sender<TrafficWsEvent>,
    pub pipeline_config_tx: watch::Sender<PipelineConfig>,
    pub cameras: Arc<CameraSupervisor>,
    /// Throttle login: username -> (jumlah percobaan gagal, waktu percobaan pertama).
    pub login_attempts: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    pub jwt: JWT,
    pub encryption_key: Vec<u8>,
    pub snapshot_dir: String,
    pub backup: Arc<BackupManager>,
}
