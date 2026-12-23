import hashlib
import json
import tempfile
import unittest
import zipfile
from pathlib import Path

try:
    from .vista_backup import PACKAGE_ROOT, BackupError, restore_plan, validate_archive
except ImportError:
    from vista_backup import PACKAGE_ROOT, BackupError, restore_plan, validate_archive


class VistaBackupTests(unittest.TestCase):
    def make_archive(self, *, package_type="configuration", extra=None, symlink=False):
        files = {
            f"{PACKAGE_ROOT}/.env": b"SECRET=do-not-print\n",
            f"{PACKAGE_ROOT}/config/config.json": b"{\"cameras\": []}",
        }
        if package_type == "full":
            files[f"{PACKAGE_ROOT}/data/anpr.db"] = b"SQLite format 3\x00"
            files[f"{PACKAGE_ROOT}/snapshots/event.webp"] = b"image"
        if extra:
            files.update(extra)
        entries = [
            {"path": name, "sha256": hashlib.sha256(content).hexdigest(), "bytes": len(content)}
            for name, content in files.items()
        ]
        manifest = {
            "format_version": 1,
            "package_type": package_type,
            "created_at": "2026-12-23T00:00:00Z",
            "app_version": "0.1.0",
            "schema_version": "1",
            "included_sections": ["env", "configuration"] if package_type == "configuration" else ["env", "database", "snapshots"],
            "file_count": len(entries),
            "total_bytes": sum(item["bytes"] for item in entries),
            "has_env": True,
            "files": entries,
        }
        handle = tempfile.NamedTemporaryFile(suffix=".zip", delete=False)
        handle.close()
        with zipfile.ZipFile(handle.name, "w", zipfile.ZIP_DEFLATED) as archive:
            for name, content in files.items():
                info = zipfile.ZipInfo(name)
                if symlink and name.endswith(".env"):
                    info.external_attr = 0o120777 << 16
                archive.writestr(info, content)
            archive.writestr(f"{PACKAGE_ROOT}/manifest.json", json.dumps(manifest))
            archive.writestr(
                f"{PACKAGE_ROOT}/checksums.sha256",
                "".join(f"{item['sha256']}  {item['path']}\n" for item in entries),
            )
        return Path(handle.name)

    def test_validates_configuration_and_full_packages(self):
        configuration = self.make_archive()
        full = self.make_archive(package_type="full")
        try:
            self.assertEqual(validate_archive(configuration)["package_type"], "configuration")
            self.assertEqual(validate_archive(full)["package_type"], "full")
        finally:
            configuration.unlink()
            full.unlink()

    def test_rejects_unmanifested_member_and_symlink(self):
        extra = self.make_archive()
        with zipfile.ZipFile(extra, "a", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(f"{PACKAGE_ROOT}/secret.txt", b"not listed")
        symlink = self.make_archive(symlink=True)
        try:
            with self.assertRaises(BackupError):
                validate_archive(extra)
            with self.assertRaises(BackupError):
                validate_archive(symlink)
        finally:
            extra.unlink()
            symlink.unlink()

    def test_restore_plan_stops_and_restarts_both_services(self):
        plan = restore_plan()
        self.assertEqual(plan.stop[-3:], ("stop", "backend", "frontend"))
        self.assertEqual(plan.start[-4:], ("up", "-d", "backend", "frontend"))


if __name__ == "__main__":
    unittest.main()
