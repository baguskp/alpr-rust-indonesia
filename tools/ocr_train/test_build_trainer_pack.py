import tempfile
import unittest
import zipfile
from pathlib import Path

import build_trainer_pack as builder


class BuildTrainerPackTests(unittest.TestCase):
    def test_dataset_is_opt_in_and_default_pack_has_runtime_helpers(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "trainer_pack.zip"
            args = builder.parse_args(["--out", str(output)])
            self.assertIsNone(args.dataset_zip)
            builder.build_pack(output)
            with zipfile.ZipFile(output) as archive:
                self.assertIsNone(archive.testzip())
                names = set(archive.namelist())
            expected = {
                "trainer_pack/prepare_history_candidate.py",
                "trainer_pack/run_history_candidate.py",
                "trainer_pack/finalize_history_candidate.py",
                "trainer_pack/benchmark_ocr_candidates.py",
                "trainer_pack/benchmark_utils.py",
                "trainer_pack/split_dataset.py",
                "trainer_pack/scripts/run_history_candidate.ps1",
            }
            self.assertTrue(expected.issubset(names))
            self.assertNotIn("trainer_pack/dataset_ocr.zip", names)

    def test_explicit_dataset_is_included_and_missing_dataset_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dataset = root / "tiny.zip"
            with zipfile.ZipFile(dataset, "w") as archive:
                archive.writestr("fixture.txt", "not History data")
            output = root / "with-dataset.zip"
            builder.build_pack(output, dataset)
            with zipfile.ZipFile(output) as archive:
                self.assertEqual(archive.read("trainer_pack/dataset_ocr.zip"), dataset.read_bytes())
            with self.assertRaisesRegex(FileNotFoundError, "dataset ZIP not found"):
                builder.build_pack(root / "missing.zip", root / "missing-dataset.zip")


if __name__ == "__main__":
    unittest.main()
