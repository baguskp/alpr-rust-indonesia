pub mod config;
pub mod package;

use chrono::Utc;
use serde::Serialize;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

use self::{
    config::export_configuration,
    package::{
        read_archive_member, validate_archive, write_archive_files, ArchiveFile, BackupError,
        BackupKind, BackupLimits, BackupManifest, PACKAGE_ROOT,
    },
};

#[derive(Debug, Clone, Serialize)]
pub struct BackupArtifact {
    pub id: String,
    pub package_type: BackupKind,
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupJob {
    pub id: String,
    pub package_type: BackupKind,
    pub status: String,
    pub artifact: Option<BackupArtifact>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupStatus {
    pub jobs: Vec<BackupJob>,
    pub safety_backups: Vec<BackupArtifact>,
}

#[derive(Clone)]
pub struct BackupManager {
    db: SqlitePool,
    data_dir: PathBuf,
    snapshot_dir: PathBuf,
    env_path: PathBuf,
    backup_dir: PathBuf,
    jobs: Arc<Mutex<HashMap<String, BackupJob>>>,
    wake: Arc<Notify>,
}

impl BackupManager {
    pub fn new(db: SqlitePool, snapshot_dir: String) -> Self {
        let database_path = database_path();
        let data_dir = database_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("data"));
        Self {
            db,
            data_dir,
            snapshot_dir: PathBuf::from(snapshot_dir),
            env_path: std::env::var("HOST_ENV_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("/app/host.env")),
            backup_dir: std::env::var("BACKUP_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("data/backups")),
            jobs: Arc::new(Mutex::new(HashMap::new())),
            wake: Arc::new(Notify::new()),
        }
    }

    pub fn start_export(&self, package_type: BackupKind) -> BackupJob {
        let id = format!(
            "{}-{}",
            Utc::now().format("%Y%m%d-%H%M%S%3f"),
            std::process::id()
        );
        let job = BackupJob {
            id: id.clone(),
            package_type,
            status: "queued".into(),
            artifact: None,
            error: None,
        };
        self.jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.clone(), job.clone());

        let manager = self.clone();
        tokio::spawn(async move {
            manager.set_job_status(&id, "running", None, None);
            let result = manager.build_archive(package_type, &id, false).await;
            match result {
                Ok(artifact) => manager.set_job_status(&id, "completed", Some(artifact), None),
                Err(error) => manager.set_job_status(&id, "failed", None, Some(error.to_string())),
            }
            manager.wake.notify_waiters();
        });
        job
    }

    pub fn status(&self) -> BackupStatus {
        let jobs = self
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let safety_backups = list_artifacts(&self.backup_dir.join("safety"));
        BackupStatus {
            jobs,
            safety_backups,
        }
    }

    pub fn upload_path(&self, id: &str) -> PathBuf {
        self.backup_dir
            .join("staging")
            .join("uploads")
            .join(format!("{id}.zip"))
    }

    pub fn archive_path(&self, id: &str) -> Option<PathBuf> {
        let job_path = self
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(id)
            .and_then(|job| job.artifact.as_ref())
            .map(|artifact| PathBuf::from(&artifact.path));
        job_path.filter(|path| path.is_file()).or_else(|| {
            let path = self.backup_dir.join("portable").join(format!("{id}.zip"));
            path.is_file().then_some(path)
        })
    }

    pub async fn restore_configuration_archive(
        &self,
        archive_path: &Path,
    ) -> Result<(), BackupError> {
        let checked = validate_archive(archive_path, &BackupLimits::default())?;
        if checked.manifest.package_type != BackupKind::Configuration {
            return Err(BackupError::Invalid(
                "only configuration packages can be restored through the API".into(),
            ));
        }
        config::assert_clean_target(&self.db).await?;
        let snapshot: config::ConfigurationSnapshot = serde_json::from_slice(
            &read_archive_member(archive_path, &format!("{PACKAGE_ROOT}/config/config.json"))?,
        )?;
        let staging = self.backup_dir.join("staging").join(format!(
            "restore-{}-{}",
            Utc::now().format("%Y%m%d-%H%M%S%3f"),
            std::process::id()
        ));
        let staged_data = staging.join("data");
        fs::create_dir_all(&staged_data)?;
        extract_directory_members(
            archive_path,
            &checked,
            "data/keys",
            &staged_data.join("keys"),
        )?;
        extract_directory_members(
            archive_path,
            &checked,
            "data/models",
            &staged_data.join("models"),
        )?;
        extract_directory_members(
            archive_path,
            &checked,
            "data/branding",
            &staged_data.join("branding"),
        )?;

        let mut tx = self.db.begin().await?;
        config::restore_configuration(&mut tx, &snapshot).await?;
        tx.commit().await?;
        replace_directory(&staged_data.join("keys"), &self.data_dir.join("keys"))?;
        replace_directory(&staged_data.join("models"), &self.data_dir.join("models"))?;
        replace_directory(
            &staged_data.join("branding"),
            &self.data_dir.join("branding"),
        )?;
        let _ = fs::remove_dir_all(staging);
        Ok(())
    }

    pub async fn create_safety_backup(&self) -> Result<BackupArtifact, BackupError> {
        let id = format!("pre-restore-{}", Utc::now().format("%Y%m%d-%H%M%S"));
        self.build_archive(BackupKind::Full, &id, true).await
    }

    pub async fn build_archive(
        &self,
        package_type: BackupKind,
        id: &str,
        safety: bool,
    ) -> Result<BackupArtifact, BackupError> {
        let staging = self.backup_dir.join("staging").join(id);
        let package_root = staging.join(PACKAGE_ROOT);
        let output_dir = if safety {
            self.backup_dir.join("safety")
        } else {
            self.backup_dir.join("portable")
        };
        let output = output_dir.join(format!("{id}.zip"));
        if staging.exists() {
            fs::remove_dir_all(&staging)?;
        }
        fs::create_dir_all(&package_root)?;
        fs::create_dir_all(&output_dir)?;

        let result = self
            .build_archive_inner(package_type, &package_root, &output)
            .await;
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        let artifact = result?;
        let _ = fs::remove_dir_all(&staging);
        Ok(artifact)
    }

    async fn build_archive_inner(
        &self,
        package_type: BackupKind,
        package_root: &Path,
        output: &Path,
    ) -> Result<BackupArtifact, BackupError> {
        let env_source = &self.env_path;
        if !env_source.is_file() {
            return Err(BackupError::Invalid(format!(
                "HOST_ENV_PATH does not exist: {}",
                env_source.display()
            )));
        }
        copy_file(env_source, &package_root.join(".env"))?;
        copy_tree_required(&self.data_dir.join("keys"), &package_root.join("data/keys"))?;
        copy_tree_optional(
            &self.data_dir.join("models"),
            &package_root.join("data/models"),
        )?;
        copy_tree_optional(
            &self.data_dir.join("branding"),
            &package_root.join("data/branding"),
        )?;

        let mut included_sections = vec![
            "env".into(),
            "keys".into(),
            "models".into(),
            "branding".into(),
        ];
        if package_type == BackupKind::Configuration {
            let snapshot = export_configuration(&self.db).await?;
            let config_path = package_root.join("config/config.json");
            if let Some(parent) = config_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&config_path, serde_json::to_vec_pretty(&snapshot)?)?;
            included_sections.push("configuration".into());
        } else {
            let database_path = package_root.join("data/anpr.db");
            if let Some(parent) = database_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let _ = fs::remove_file(&database_path);
            sqlx::query("VACUUM INTO ?1")
                .bind(database_path.to_string_lossy().to_string())
                .execute(&self.db)
                .await?;
            copy_tree_required(&self.snapshot_dir, &package_root.join("snapshots"))?;
            included_sections.push("database".into());
            included_sections.push("snapshots".into());
        }

        let files = collect_files(package_root, package_root)?;
        let manifest = BackupManifest {
            format_version: 1,
            package_type,
            created_at: Utc::now().to_rfc3339(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            schema_version: config::current_schema_version(&self.db).await?,
            included_sections,
            file_count: 0,
            total_bytes: 0,
            has_env: true,
            files: Vec::new(),
        };
        write_archive_files(output, &files, &manifest)?;
        let checked = validate_archive(output, &BackupLimits::default())?;
        let bytes = fs::metadata(output)?.len();
        Ok(BackupArtifact {
            id: output
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_string(),
            package_type: checked.manifest.package_type,
            path: output.to_string_lossy().to_string(),
            bytes,
        })
    }

    fn set_job_status(
        &self,
        id: &str,
        status: &str,
        artifact: Option<BackupArtifact>,
        error: Option<String>,
    ) {
        if let Some(job) = self
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(id)
        {
            job.status = status.to_string();
            job.artifact = artifact;
            job.error = error;
        }
    }
}

fn database_path() -> PathBuf {
    std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://data/anpr.db?mode=rwc".into())
        .trim_start_matches("sqlite://")
        .split('?')
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data/anpr.db"))
}

fn copy_file(source: &Path, destination: &Path) -> Result<(), BackupError> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)?;
    Ok(())
}

fn copy_tree_required(source: &Path, destination: &Path) -> Result<(), BackupError> {
    if !source.is_dir() {
        return Err(BackupError::Invalid(format!(
            "required backup directory does not exist: {}",
            source.display()
        )));
    }
    copy_tree_optional(source, destination)
}

fn copy_tree_optional(source: &Path, destination: &Path) -> Result<(), BackupError> {
    if !source.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            copy_tree_optional(&source_path, &destination_path)?;
        } else if source_path.is_file() {
            copy_file(&source_path, &destination_path)?;
        }
    }
    Ok(())
}

fn collect_files(root: &Path, current: &Path) -> Result<Vec<ArchiveFile>, BackupError> {
    let mut files = Vec::new();
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            files.extend(collect_files(root, &path)?);
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|error| BackupError::Invalid(error.to_string()))?
                .to_string_lossy()
                .replace('\\', "/");
            files.push(ArchiveFile {
                path: relative,
                source: path,
            });
        }
    }
    Ok(files)
}

fn extract_directory_members(
    archive_path: &Path,
    checked: &package::ValidatedArchive,
    prefix: &str,
    destination: &Path,
) -> Result<(), BackupError> {
    for file in &checked.files {
        let relative = file
            .path
            .strip_prefix(&format!("{PACKAGE_ROOT}/{prefix}/"))
            .ok_or_else(|| BackupError::Invalid("invalid archive directory member".into()));
        let Ok(relative) = relative else { continue };
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, read_archive_member(archive_path, &file.path)?)?;
    }
    Ok(())
}

fn replace_directory(source: &Path, destination: &Path) -> Result<(), BackupError> {
    if destination.exists() {
        fs::remove_dir_all(destination)?;
    }
    if source.is_dir() {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(source, destination)?;
    }
    Ok(())
}

fn list_artifacts(directory: &Path) -> Vec<BackupArtifact> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("zip") {
                return None;
            }
            let bytes = fs::metadata(&path).ok()?.len();
            let id = path.file_stem()?.to_str()?.to_string();
            Some(BackupArtifact {
                id,
                package_type: if path.file_stem()?.to_str()?.starts_with("pre-restore-") {
                    BackupKind::Full
                } else {
                    BackupKind::Configuration
                },
                path: path.to_string_lossy().to_string(),
                bytes,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_files_returns_relative_forward_slash_paths() {
        let root = std::env::temp_dir().join(format!("vista-backup-files-{}", std::process::id()));
        let nested = root.join("data/models");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("model.onnx"), b"model").unwrap();
        let files = collect_files(&root, &root).unwrap();
        assert_eq!(files[0].path, "data/models/model.onnx");
        let _ = fs::remove_dir_all(root);
    }
}
