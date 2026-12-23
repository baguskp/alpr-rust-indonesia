#!/usr/bin/env python3
"""Portable VISTA backup/restore CLI.

Configuration restore uses the admin API. Full restore is deliberately host-side:
it stops Compose, replaces the two named volumes, applies .env, and verifies health.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterable

PACKAGE_ROOT = "vista-backup-v1"
DEFAULT_API_URL = "http://localhost:8888"


class BackupError(RuntimeError):
    pass


@dataclass(frozen=True)
class RestorePlan:
    stop: tuple[str, ...]
    copy: tuple[str, ...]
    start: tuple[str, ...]


def _safe_member(name: str) -> None:
    path = Path(name)
    if not name or path.is_absolute() or name.endswith("/"):
        raise BackupError(f"unsafe ZIP member: {name}")
    parts = name.replace("\\", "/").split("/")
    if parts[0] != PACKAGE_ROOT or any(part in ("", ".", "..") for part in parts):
        raise BackupError(f"ZIP member outside {PACKAGE_ROOT}: {name}")


def _sha256_stream(source: Any) -> str:
    digest = hashlib.sha256()
    while True:
        chunk = source.read(128 * 1024)
        if not chunk:
            return digest.hexdigest()
        digest.update(chunk)


def _read_manifest(archive: zipfile.ZipFile) -> dict[str, Any]:
    try:
        return json.loads(archive.read(f"{PACKAGE_ROOT}/manifest.json"))
    except (KeyError, json.JSONDecodeError) as error:
        raise BackupError("manifest.json is missing or invalid") from error


def validate_archive(path: Path, *, max_entries: int = 100_000, max_extracted_bytes: int = 128 * 1024**3) -> dict[str, Any]:
    if not path.is_file():
        raise BackupError(f"backup file does not exist: {path}")
    if path.stat().st_size > 64 * 1024**3:
        raise BackupError("archive exceeds size limit")
    with zipfile.ZipFile(path) as archive:
        infos = archive.infolist()
        if len(infos) > max_entries:
            raise BackupError("archive contains too many entries")
        names: set[str] = set()
        member_sizes: dict[str, int] = {}
        total_size = 0
        for info in infos:
            _safe_member(info.filename)
            if info.filename in names:
                raise BackupError(f"duplicate ZIP member: {info.filename}")
            names.add(info.filename)
            member_sizes[info.filename] = info.file_size
            mode = (info.external_attr >> 16) & 0o170000
            if info.is_dir() or mode == 0o120000:
                raise BackupError(f"directories/symlinks are not allowed: {info.filename}")
            total_size += info.file_size
        if total_size > max_extracted_bytes:
            raise BackupError("archive extracted size exceeds limit")

        manifest = _read_manifest(archive)
        if manifest.get("format_version") != 1:
            raise BackupError("unsupported backup format version")
        package_type = manifest.get("package_type")
        if package_type not in ("configuration", "full"):
            raise BackupError("package_type must be configuration or full")
        included_sections = manifest.get("included_sections")
        if not isinstance(included_sections, list) or not all(isinstance(item, str) for item in included_sections):
            raise BackupError("invalid included_sections")
        entries = manifest.get("files")
        if not isinstance(entries, list) or manifest.get("file_count") != len(entries):
            raise BackupError("manifest file count mismatch")
        try:
            checksum_lines = archive.read(f"{PACKAGE_ROOT}/checksums.sha256").decode("utf-8").splitlines()
        except (KeyError, UnicodeDecodeError) as error:
            raise BackupError("checksums.sha256 is missing or invalid") from error
        checksums: dict[str, str] = {}
        for line in checksum_lines:
            if not line.strip():
                continue
            try:
                digest, member = line.split("  ", 1)
            except ValueError as error:
                raise BackupError("invalid checksums.sha256 line") from error
            checksums[member] = digest
        if len(checksums) != len(entries):
            raise BackupError("checksum entry count mismatch")
        normalized_entries: list[tuple[str, str, int]] = []
        for entry in entries:
            if not isinstance(entry, dict):
                raise BackupError("invalid manifest file entry")
            member = entry.get("path")
            expected = entry.get("sha256")
            declared_bytes = entry.get("bytes")
            if not isinstance(member, str) or not isinstance(expected, str) or not isinstance(declared_bytes, int):
                raise BackupError("invalid manifest file entry")
            _safe_member(member)
            normalized_entries.append((member, expected, declared_bytes))
        if sum(item[2] for item in normalized_entries) != manifest.get("total_bytes"):
            raise BackupError("manifest byte count mismatch")
        expected_names = {item[0] for item in normalized_entries}
        expected_names.update({f"{PACKAGE_ROOT}/manifest.json", f"{PACKAGE_ROOT}/checksums.sha256"})
        if names - expected_names:
            raise BackupError("archive contains an unmanifested member")

        for member, expected, declared_bytes in normalized_entries:
            if member not in names or member_sizes[member] != declared_bytes or checksums.get(member) != expected:
                raise BackupError(f"manifest/checksum mismatch: {member}")
            with archive.open(member, "r") as source:
                actual = _sha256_stream(source)
            if actual != expected:
                raise BackupError(f"file checksum mismatch: {member}")

        if package_type == "full":
            required = f"{PACKAGE_ROOT}/data/anpr.db"
            if required not in names or "snapshots" not in included_sections:
                raise BackupError("full package is missing database or snapshots section")
        if f"{PACKAGE_ROOT}/.env" not in names or not manifest.get("has_env"):
            raise BackupError("backup package must contain .env")
        return manifest


def _api_request(api_url: str, token: str, method: str, path: str, body: bytes | None = None, content_type: str | None = None) -> bytes:
    request = urllib.request.Request(f"{api_url.rstrip('/')}{path}", data=body, method=method)
    request.add_header("Authorization", f"Bearer {token}")
    if content_type:
        request.add_header("Content-Type", content_type)
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        error.close()
        raise BackupError(f"API {method} {path} failed ({error.code})") from error
    except urllib.error.URLError as error:
        raise BackupError(f"API tidak dapat dihubungi: {error.reason}") from error


def _api_json(api_url: str, token: str, method: str, path: str, payload: dict[str, Any] | None = None) -> dict[str, Any]:
    body = json.dumps(payload).encode("utf-8") if payload is not None else None
    raw = _api_request(api_url, token, method, path, body, "application/json" if body else None)
    try:
        return json.loads(raw)
    except json.JSONDecodeError as error:
        raise BackupError("API returned invalid JSON") from error


def _multipart(file_path: Path, fields: dict[str, str]) -> tuple[bytes, str]:
    boundary = f"----vista-backup-{os.getpid()}-{time.time_ns()}"
    chunks: list[bytes] = []
    for name, value in fields.items():
        chunks.extend([
            f"--{boundary}\r\n".encode(),
            f'Content-Disposition: form-data; name="{name}"\r\n\r\n'.encode(),
            value.encode(),
            b"\r\n",
        ])
    chunks.extend([
        f"--{boundary}\r\n".encode(),
        f'Content-Disposition: form-data; name="file"; filename="{file_path.name}"\r\n'.encode(),
        b"Content-Type: application/zip\r\n\r\n",
        file_path.read_bytes(),
        b"\r\n",
        f"--{boundary}--\r\n".encode(),
    ])
    return b"".join(chunks), f"multipart/form-data; boundary={boundary}"


def _wait_for_job(api_url: str, token: str, job_id: str) -> dict[str, Any]:
    deadline = time.time() + 24 * 60 * 60
    while time.time() < deadline:
        status = _api_json(api_url, token, "GET", "/api/backup/status")
        job = next((item for item in status.get("jobs", []) if item.get("id") == job_id), None)
        if job and job.get("status") == "completed":
            return job
        if job and job.get("status") == "failed":
            raise BackupError(job.get("error") or "backup export failed")
        time.sleep(1)
    raise BackupError("backup export timed out")


def export_archive(api_url: str, token: str, package_type: str, output: Path) -> Path:
    job = _api_json(api_url, token, "POST", "/api/backup/export", {"type": package_type})
    job_id = job.get("id")
    if not isinstance(job_id, str):
        raise BackupError("backup API did not return a job id")
    _wait_for_job(api_url, token, job_id)
    output.parent.mkdir(parents=True, exist_ok=True)
    temporary = output.with_suffix(output.suffix + ".part")
    temporary.write_bytes(_api_request(api_url, token, "GET", f"/api/backup/download/{job_id}"))
    validate_archive(temporary)
    temporary.replace(output)
    return output


def _run(command: Iterable[str], project_dir: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(tuple(command), cwd=project_dir, text=True, capture_output=True, check=True)


def restore_plan() -> RestorePlan:
    return RestorePlan(
        stop=("docker", "compose", "stop", "backend", "frontend"),
        copy=("docker", "compose", "run", "--rm", "--no-deps", "backend"),
        start=("docker", "compose", "up", "-d", "backend", "frontend"),
    )


def _compose_volume(project_dir: Path, destination: str) -> str:
    container = _run(("docker", "compose", "ps", "-q", "backend"), project_dir).stdout.strip()
    if not container:
        raise BackupError("backend container is not available to inspect volumes")
    inspected = subprocess.run(
        ("docker", "inspect", "--format", "{{range .Mounts}}{{if eq .Destination \"" + destination + "\"}}{{.Name}}{{end}}{{end}}", container),
        text=True,
        capture_output=True,
        check=True,
    ).stdout.strip()
    if not inspected:
        raise BackupError(f"Docker volume for {destination} was not found")
    return inspected


def _integrity_check(project_dir: Path) -> None:
    volume = _compose_volume(project_dir, "/app/data")
    result = subprocess.run(
        (
            "docker", "run", "--rm", "-v", f"{volume}:/data:ro", "alpine:3",
            "sh", "-c", "apk add -q sqlite >/dev/null && sqlite3 /data/anpr.db 'PRAGMA integrity_check;'",
        ),
        text=True,
        capture_output=True,
        check=True,
    )
    if result.stdout.strip() != "ok":
        raise BackupError(f"SQLite integrity_check failed: {result.stdout.strip()}")


def _env_port(env_path: Path) -> str:
    for line in env_path.read_text(encoding="utf-8").splitlines():
        if line.startswith("FRONTEND_PORT="):
            return line.split("=", 1)[1].strip() or "8080"
    return "8080"


def _wait_http(url: str, timeout: int = 180) -> None:
    deadline = time.time() + timeout
    last_error = ""
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=5) as response:
                if response.status == 200:
                    return
        except (urllib.error.URLError, TimeoutError) as error:
            last_error = str(error)
        time.sleep(2)
    raise BackupError(f"health check timed out: {url} ({last_error})")


def _extract_verified(archive_path: Path, destination: Path) -> Path:
    validate_archive(archive_path)
    root = destination / PACKAGE_ROOT
    with zipfile.ZipFile(archive_path) as archive:
        archive.extractall(destination)
    return root


def _copy_full_to_volumes(project_dir: Path, stage: Path) -> None:
    # The temporary stage is mounted read-only; the backend service already mounts
    # the named data/snapshot volumes at the destination paths.
    _run(
        (
            "docker", "compose", "run", "--rm", "--no-deps",
            "-v", f"{stage.resolve()}:/restore:ro", "backend", "sh", "-c",
            "find /app/data -mindepth 1 -maxdepth 1 -exec rm -rf -- {} + && "
            "find /app/snapshots -mindepth 1 -maxdepth 1 -exec rm -rf -- {} + && "
            "cp -a /restore/vista-backup-v1/data/. /app/data/ && "
            "cp -a /restore/vista-backup-v1/snapshots/. /app/snapshots/",
        ),
        project_dir,
    )


def full_restore(
    archive_path: Path,
    project_dir: Path,
    api_url: str,
    token: str,
    rollback_from: Path | None = None,
) -> None:
    manifest = validate_archive(archive_path)
    if manifest.get("package_type") != "full":
        raise BackupError("full restore requires a full package")
    safety_dir = project_dir / ".vista-backup-safety"
    safety_dir.mkdir(exist_ok=True)
    safety_path = safety_dir / f"pre-restore-{time.strftime('%Y%m%d-%H%M%S')}.zip"
    if rollback_from is None:
        export_archive(api_url, token, "full", safety_path)
    else:
        rollback_manifest = validate_archive(rollback_from)
        if rollback_manifest.get("package_type") != "full":
            raise BackupError("--rollback-from harus menunjuk full package")
        safety_path = rollback_from
    current_env = project_dir / ".env"
    saved_env = safety_dir / f"{safety_path.stem}.env"
    if current_env.is_file():
        shutil.copy2(current_env, saved_env)

    stage = Path(tempfile.mkdtemp(prefix="vista-full-restore-"))
    try:
        root = _extract_verified(archive_path, stage)
        _run(restore_plan().stop, project_dir)
        _copy_full_to_volumes(project_dir, stage)
        package_env = root / ".env"
        if not package_env.is_file():
            raise BackupError("full package .env is missing")
        package_env.replace(current_env)
        _run(restore_plan().start, project_dir)
        _run(("docker", "compose", "restart", "frontend"), project_dir)
        port = _env_port(current_env)
        _wait_http(f"http://localhost:{port}/api/health")
        _wait_http(f"http://localhost:{port}/api/ready")
        _integrity_check(project_dir)
    except Exception:
        rollback_full(safety_path, project_dir, saved_env)
        raise
    finally:
        shutil.rmtree(stage, ignore_errors=True)


def rollback_full(safety_path: Path, project_dir: Path, saved_env: Path) -> None:
    stage = Path(tempfile.mkdtemp(prefix="vista-rollback-"))
    try:
        _run(restore_plan().stop, project_dir)
        _extract_verified(safety_path, stage)
        _copy_full_to_volumes(project_dir, stage)
        if saved_env.is_file():
            shutil.copy2(saved_env, project_dir / ".env")
        else:
            (project_dir / ".env").unlink(missing_ok=True)
        _run(restore_plan().start, project_dir)
        _run(("docker", "compose", "restart", "frontend"), project_dir)
    finally:
        shutil.rmtree(stage, ignore_errors=True)


def configuration_restore(archive_path: Path, api_url: str, token: str) -> None:
    manifest = validate_archive(archive_path, max_extracted_bytes=512 * 1024**2)
    if manifest.get("package_type") != "configuration":
        raise BackupError("configuration restore requires a configuration package")
    body, content_type = _multipart(archive_path, {"confirmation": "RESTORE"})
    _api_request(api_url, token, "POST", "/api/backup/restore/configuration", body, content_type)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="VISTA portable backup and restore")
    sub = parser.add_subparsers(dest="command", required=True)
    export = sub.add_parser("export")
    export.add_argument("--type", choices=("configuration", "full"), required=True)
    export.add_argument("--api-url", default=DEFAULT_API_URL)
    export.add_argument("--token", default=os.environ.get("VISTA_API_TOKEN", ""))
    export.add_argument("--output", type=Path, required=True)
    validate = sub.add_parser("validate")
    validate.add_argument("archive", type=Path)
    restore = sub.add_parser("restore")
    restore.add_argument("archive", type=Path)
    restore.add_argument("--project-dir", type=Path, default=Path.cwd())
    restore.add_argument("--confirm", required=True, help="must be exactly RESTORE")
    restore.add_argument("--rollback-from", type=Path, help="validated full package to use for automatic rollback")
    restore.add_argument("--api-url", default=DEFAULT_API_URL)
    restore.add_argument("--token", default=os.environ.get("VISTA_API_TOKEN", ""))
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "validate":
            manifest = validate_archive(args.archive)
            print(json.dumps({
                "package_type": manifest["package_type"],
                "created_at": manifest.get("created_at"),
                "app_version": manifest.get("app_version"),
                "schema_version": manifest.get("schema_version"),
                "file_count": manifest.get("file_count"),
                "total_bytes": manifest.get("total_bytes"),
                "included_sections": manifest.get("included_sections", []),
                "has_env": manifest.get("has_env", False),
            }, indent=2))
            return 0
        if not args.token:
            raise BackupError("set --token atau VISTA_API_TOKEN untuk operasi API")
        if args.command == "export":
            export_archive(args.api_url, args.token, args.type, args.output)
            print(f"Backup dibuat: {args.output}")
            return 0
        if args.confirm != "RESTORE":
            raise BackupError("--confirm harus persis RESTORE")
        manifest = validate_archive(args.archive)
        if manifest["package_type"] == "configuration":
            configuration_restore(args.archive, args.api_url, args.token)
            print("Configuration restore diterima; backend akan restart.")
        else:
            full_restore(args.archive, args.project_dir, args.api_url, args.token, args.rollback_from)
            print("Full restore selesai dan integrity check lulus.")
        return 0
    except BackupError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    except subprocess.CalledProcessError as error:
        detail = (error.stderr or error.stdout or "").strip()
        print(f"error: command failed ({error.returncode}): {detail[-500:]}", file=sys.stderr)
        return 3


if __name__ == "__main__":
    raise SystemExit(main())
