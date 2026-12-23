use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    fs::File,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use zip::{
    read::ZipArchive,
    write::{SimpleFileOptions, ZipWriter},
    CompressionMethod,
};

pub const PACKAGE_ROOT: &str = "vista-backup-v1";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum BackupKind {
    Configuration,
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupFileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format_version: u32,
    pub package_type: BackupKind,
    pub created_at: String,
    pub app_version: String,
    pub schema_version: String,
    pub included_sections: Vec<String>,
    pub file_count: usize,
    pub total_bytes: u64,
    pub has_env: bool,
    pub files: Vec<BackupFileEntry>,
}

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub path: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ArchiveFile {
    pub path: String,
    pub source: PathBuf,
}

#[derive(Debug, Clone)]
pub struct BackupLimits {
    pub max_archive_bytes: u64,
    pub max_entries: usize,
    pub max_extracted_bytes: u64,
}

impl Default for BackupLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 64 * 1024 * 1024 * 1024,
            max_entries: 100_000,
            max_extracted_bytes: 128 * 1024 * 1024 * 1024,
        }
    }
}

impl BackupLimits {
    #[cfg(test)]
    pub fn test() -> Self {
        Self {
            max_archive_bytes: 16 * 1024 * 1024,
            max_entries: 100,
            max_extracted_bytes: 32 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidatedArchive {
    pub path: PathBuf,
    pub manifest: BackupManifest,
    pub files: Vec<BackupFileEntry>,
}

#[derive(Debug)]
pub enum BackupError {
    Io(std::io::Error),
    Zip(zip::result::ZipError),
    Json(serde_json::Error),
    Sqlx(sqlx::Error),
    Invalid(String),
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Zip(err) => write!(f, "ZIP error: {err}"),
            Self::Json(err) => write!(f, "JSON error: {err}"),
            Self::Sqlx(err) => write!(f, "database error: {err}"),
            Self::Invalid(message) => write!(f, "invalid backup: {message}"),
        }
    }
}

impl std::error::Error for BackupError {}

impl From<std::io::Error> for BackupError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<zip::result::ZipError> for BackupError {
    fn from(value: zip::result::ZipError) -> Self {
        Self::Zip(value)
    }
}

impl From<serde_json::Error> for BackupError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

impl From<sqlx::Error> for BackupError {
    fn from(value: sqlx::Error) -> Self {
        Self::Sqlx(value)
    }
}

pub fn validate_member_name(name: &str) -> Result<(), BackupError> {
    let path = Path::new(name);
    if path.is_absolute() || name.is_empty() || name.ends_with('/') {
        return Err(BackupError::Invalid(format!(
            "unsafe archive member: {name}"
        )));
    }

    let mut components = path.components();
    match components.next() {
        Some(Component::Normal(root)) if root == PACKAGE_ROOT => {}
        _ => {
            return Err(BackupError::Invalid(format!(
                "archive member outside {PACKAGE_ROOT}: {name}"
            )))
        }
    }

    for component in components {
        match component {
            Component::Normal(_) => {}
            _ => {
                return Err(BackupError::Invalid(format!(
                    "unsafe archive member: {name}"
                )))
            }
        }
    }
    Ok(())
}

pub fn validate_member_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(), BackupError> {
    let mut seen = HashSet::new();
    for name in names {
        validate_member_name(name)?;
        if !seen.insert(name.to_string()) {
            return Err(BackupError::Invalid(format!(
                "duplicate archive member: {name}"
            )));
        }
    }
    Ok(())
}

pub fn write_archive(
    path: &Path,
    entries: &[ArchiveEntry],
    manifest: &BackupManifest,
) -> Result<(), BackupError> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    for entry in &sorted {
        let full_path = format!("{PACKAGE_ROOT}/{}", entry.path);
        validate_member_name(&full_path)?;
    }

    let mut manifest = manifest.clone();
    manifest.files = sorted
        .iter()
        .map(|entry| BackupFileEntry {
            path: format!("{PACKAGE_ROOT}/{}", entry.path),
            sha256: sha256_hex(&entry.content),
            bytes: entry.content.len() as u64,
        })
        .collect();
    manifest.file_count = manifest.files.len();
    manifest.total_bytes = manifest.files.iter().map(|file| file.bytes).sum();

    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let mut checksums = String::new();
    for file in &manifest.files {
        checksums.push_str(&file.sha256);
        checksums.push_str("  ");
        checksums.push_str(&file.path);
        checksums.push('\n');
    }

    let output = File::create(path)?;
    let mut zip = ZipWriter::new(output);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for entry in &sorted {
        zip.start_file(format!("{PACKAGE_ROOT}/{}", entry.path), options)?;
        zip.write_all(&entry.content)?;
    }
    zip.start_file(format!("{PACKAGE_ROOT}/manifest.json"), options)?;
    zip.write_all(&manifest_bytes)?;
    zip.start_file(format!("{PACKAGE_ROOT}/checksums.sha256"), options)?;
    zip.write_all(checksums.as_bytes())?;
    zip.finish()?;
    Ok(())
}

pub fn write_archive_files(
    path: &Path,
    files: &[ArchiveFile],
    manifest: &BackupManifest,
) -> Result<(), BackupError> {
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut entries = Vec::with_capacity(sorted.len());
    for file in &sorted {
        let full_path = format!("{PACKAGE_ROOT}/{}", file.path);
        validate_member_name(&full_path)?;
        let metadata = std::fs::metadata(&file.source)?;
        entries.push(BackupFileEntry {
            path: full_path,
            sha256: sha256_file(&file.source)?,
            bytes: metadata.len(),
        });
    }

    let mut manifest = manifest.clone();
    manifest.files = entries;
    manifest.file_count = manifest.files.len();
    manifest.total_bytes = manifest.files.iter().map(|file| file.bytes).sum();
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let checksums = manifest
        .files
        .iter()
        .map(|file| format!("{}  {}\\n", file.sha256, file.path))
        .collect::<String>();

    let output = File::create(path)?;
    let mut zip = ZipWriter::new(output);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut buffer = [0u8; 128 * 1024];
    for (file, _) in sorted.iter().zip(manifest.files.iter()) {
        zip.start_file(format!("{PACKAGE_ROOT}/{}", file.path), options)?;
        let mut source = File::open(&file.source)?;
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            zip.write_all(&buffer[..read])?;
        }
    }
    zip.start_file(format!("{PACKAGE_ROOT}/manifest.json"), options)?;
    zip.write_all(&manifest_bytes)?;
    zip.start_file(format!("{PACKAGE_ROOT}/checksums.sha256"), options)?;
    zip.write_all(checksums.as_bytes())?;
    zip.finish()?;
    Ok(())
}

pub fn read_archive_member(path: &Path, name: &str) -> Result<Vec<u8>, BackupError> {
    validate_member_name(name)?;
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut member = archive
        .by_name(name)
        .map_err(|_| BackupError::Invalid(format!("archive member missing: {name}")))?;
    let mut bytes = Vec::new();
    member.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn sha256_file(path: &Path) -> Result<String, BackupError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(encode_hex(&hasher.finalize()))
}

pub fn validate_archive(
    path: &Path,
    limits: &BackupLimits,
) -> Result<ValidatedArchive, BackupError> {
    let archive_bytes = std::fs::metadata(path)?.len();
    if archive_bytes > limits.max_archive_bytes {
        return Err(BackupError::Invalid("archive exceeds size limit".into()));
    }

    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    if archive.len() > limits.max_entries {
        return Err(BackupError::Invalid(
            "archive contains too many entries".into(),
        ));
    }

    let mut names = Vec::with_capacity(archive.len());
    let mut extracted_bytes = 0u64;
    for index in 0..archive.len() {
        let member = archive.by_index(index)?;
        let name = member.name().to_string();
        validate_member_name(&name)?;
        if member.is_dir()
            || member
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(BackupError::Invalid(format!(
                "archive contains a directory or symlink: {name}"
            )));
        }
        extracted_bytes = extracted_bytes
            .checked_add(member.size())
            .ok_or_else(|| BackupError::Invalid("archive size overflow".into()))?;
        names.push(name);
    }
    validate_member_names(names.iter().map(String::as_str))?;
    if extracted_bytes > limits.max_extracted_bytes {
        return Err(BackupError::Invalid(
            "archive extracted size exceeds limit".into(),
        ));
    }

    let manifest_name = format!("{PACKAGE_ROOT}/manifest.json");
    let checksums_name = format!("{PACKAGE_ROOT}/checksums.sha256");
    let manifest: BackupManifest = read_json_member(&mut archive, &manifest_name)?;
    let checksums = read_text_member(&mut archive, &checksums_name)?;

    if manifest.format_version != 1 {
        return Err(BackupError::Invalid(format!(
            "unsupported package format version {}",
            manifest.format_version
        )));
    }
    if manifest.file_count != manifest.files.len() {
        return Err(BackupError::Invalid("manifest file count mismatch".into()));
    }
    let declared_total = manifest
        .files
        .iter()
        .try_fold(0u64, |total, file| total.checked_add(file.bytes))
        .ok_or_else(|| BackupError::Invalid("manifest byte count overflow".into()))?;
    if declared_total != manifest.total_bytes {
        return Err(BackupError::Invalid("manifest byte count mismatch".into()));
    }

    let expected: HashMap<&str, &str> = checksums
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (hash, name) = line
                .split_once("  ")
                .ok_or_else(|| BackupError::Invalid("invalid checksums.sha256 line".into()))?;
            Ok((name, hash))
        })
        .collect::<Result<_, BackupError>>()?;
    if expected.len() != manifest.files.len() {
        return Err(BackupError::Invalid("checksum entry count mismatch".into()));
    }
    let mut expected_members = manifest
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect::<HashSet<_>>();
    expected_members.insert(manifest_name.as_str());
    expected_members.insert(checksums_name.as_str());
    if names
        .iter()
        .any(|name| !expected_members.contains(name.as_str()))
    {
        return Err(BackupError::Invalid(
            "archive contains an unmanifested member".into(),
        ));
    }

    for file_entry in &manifest.files {
        if !names.iter().any(|name| name == &file_entry.path) {
            return Err(BackupError::Invalid(format!(
                "manifest file missing from ZIP: {}",
                file_entry.path
            )));
        }
        if expected.get(file_entry.path.as_str()) != Some(&file_entry.sha256.as_str()) {
            return Err(BackupError::Invalid(format!(
                "checksum manifest mismatch: {}",
                file_entry.path
            )));
        }
        let mut member = archive.by_name(&file_entry.path)?;
        let mut hasher = Sha256::new();
        let mut bytes = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = member.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            bytes += read as u64;
        }
        if bytes != file_entry.bytes || encode_hex(&hasher.finalize()) != file_entry.sha256 {
            return Err(BackupError::Invalid(format!(
                "file checksum mismatch: {}",
                file_entry.path
            )));
        }
    }

    Ok(ValidatedArchive {
        path: path.to_path_buf(),
        files: manifest.files.clone(),
        manifest,
    })
}

fn read_json_member<T: for<'de> Deserialize<'de>>(
    archive: &mut ZipArchive<File>,
    name: &str,
) -> Result<T, BackupError> {
    let mut member = archive
        .by_name(name)
        .map_err(|_| BackupError::Invalid(format!("required archive member missing: {name}")))?;
    let mut bytes = Vec::new();
    member.read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn read_text_member(archive: &mut ZipArchive<File>, name: &str) -> Result<String, BackupError> {
    let mut member = archive
        .by_name(name)
        .map_err(|_| BackupError::Invalid(format!("required archive member missing: {name}")))?;
    let mut text = String::new();
    member.read_to_string(&mut text)?;
    Ok(text)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    encode_hex(&Sha256::digest(bytes))
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("vista-backup-{name}-{suffix}.zip"))
    }

    fn test_manifest() -> BackupManifest {
        BackupManifest {
            format_version: 1,
            package_type: BackupKind::Configuration,
            created_at: "2026-12-23T00:00:00Z".into(),
            app_version: "test".into(),
            schema_version: "test".into(),
            included_sections: vec!["configuration".into()],
            file_count: 0,
            total_bytes: 0,
            has_env: false,
            files: Vec::new(),
        }
    }

    #[test]
    fn rejects_path_traversal_and_duplicate_members() {
        assert!(validate_member_name("vista-backup-v1/../secret").is_err());
        assert!(validate_member_name("/absolute/file").is_err());
        assert!(validate_member_name("vista-backup-v1/data/key").is_ok());
        assert!(validate_member_names(["vista-backup-v1/a", "vista-backup-v1/a"]).is_err());
    }

    #[test]
    fn writes_manifest_and_verifies_sha256_entries() {
        let path = temp_path("valid");
        write_archive(
            &path,
            &[ArchiveEntry {
                path: "config/config.json".into(),
                content: br#"{"ok":true}"#.to_vec(),
            }],
            &test_manifest(),
        )
        .unwrap();
        let checked = validate_archive(&path, &BackupLimits::test()).unwrap();
        assert_eq!(checked.manifest.format_version, 1);
        assert_eq!(checked.manifest.package_type, BackupKind::Configuration);
        assert!(checked
            .files
            .iter()
            .any(|file| file.path == "vista-backup-v1/config/config.json"));
        let _ = std::fs::remove_file(path);
    }
}
