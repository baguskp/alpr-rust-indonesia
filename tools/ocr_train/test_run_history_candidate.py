import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

try:
    import run_history_candidate as runner
except ModuleNotFoundError:
    runner = None


class RunHistoryCandidateTests(unittest.TestCase):
    def get_runner(self):
        self.assertIsNotNone(runner, "run_history_candidate module has not been implemented")
        return runner

    def make_workdir(self, root):
        work_dir = root / "trainer work"
        train_script = work_dir / "PaddleOCR" / "tools" / "train.py"
        train_script.parent.mkdir(parents=True)
        train_script.write_text("# mock", encoding="utf-8")
        checkpoint = work_dir / "en_PP-OCRv4_rec_train" / "best_accuracy.pdparams"
        checkpoint.parent.mkdir(parents=True)
        checkpoint.write_bytes(b"mock checkpoint")
        dataset_zip = root / "plate-dataset.zip"
        dataset_zip.write_bytes(b"mock zip")
        return dataset_zip, work_dir

    def mock_successful_stages(self, command, check, cwd):
        script = Path(command[1]).name
        if script == "prepare_history_candidate.py":
            dataset_dir = Path(command[command.index("--out") + 1])
            dataset_dir.mkdir(parents=True)
            (dataset_dir / "charset_nospace.txt").write_text("A\n", encoding="utf-8")
            (dataset_dir / "test.csv").write_text("image,label\n", encoding="utf-8")
            (dataset_dir / "dataset_manifest.json").write_text(json.dumps({"splits": {"test": {"samples": 0}}}), encoding="utf-8")
        elif script == "export_onnx.py":
            Path(command[command.index("--out") + 1]).write_bytes(b"mock model")
        elif script == "finalize_history_candidate.py":
            Path(command[command.index("--out") + 1]).write_bytes(b"mock candidate zip")
        return subprocess.CompletedProcess(command, 0)

    def test_runs_prepare_config_train_export_and_finalize_in_order(self):
        module = self.get_runner()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dataset_zip, work_dir = self.make_workdir(root)
            output_dir = root / "candidate output"
            with patch.object(module.subprocess, "run", side_effect=self.mock_successful_stages) as run:
                candidate = module.run_candidate(dataset_zip, work_dir, output_dir, seed=7)
            stage_names = [Path(call.args[0][1]).name for call in run.call_args_list]
            self.assertEqual(stage_names, [
                "prepare_history_candidate.py", "make_config.py", "train.py", "export_onnx.py", "finalize_history_candidate.py"
            ])
            self.assertTrue(candidate.is_file())
            self.assertEqual(candidate.parent, output_dir.resolve())
            self.assertEqual(len(list((work_dir / "runs").iterdir())), 1)

    def test_training_failure_stops_before_export_and_finalizer(self):
        module = self.get_runner()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dataset_zip, work_dir = self.make_workdir(root)
            calls = []

            def fail_training(command, check, cwd):
                calls.append(command)
                if Path(command[1]).name == "train.py":
                    raise subprocess.CalledProcessError(1, command)
                return self.mock_successful_stages(command, check, cwd)

            with patch.object(module.subprocess, "run", side_effect=fail_training):
                with self.assertRaises(subprocess.CalledProcessError):
                    module.run_candidate(dataset_zip, work_dir, root / "candidates")
            self.assertEqual(len(calls), 3)
            self.assertEqual(Path(calls[-1][1]).name, "train.py")

    def test_resolves_repository_and_extracted_pack_layouts(self):
        module = self.get_runner()
        source_root = Path(__file__).parent.resolve()
        source = module.resolve_tools(source_root)
        self.assertEqual(source["make_config"], source_root / "pack" / "scripts" / "make_config.py")
        self.assertEqual(source["template"], source_root / "rec_ppocrv4_en_plat.yml")

        with tempfile.TemporaryDirectory() as tmp:
            pack_root = Path(tmp)
            (pack_root / "scripts").mkdir()
            for name in ("prepare_history_candidate.py", "finalize_history_candidate.py", "export_onnx.py", "config_ppocrv4_en_plat.yml"):
                (pack_root / name).touch()
            (pack_root / "scripts" / "make_config.py").touch()
            extracted = module.resolve_tools(pack_root)
            self.assertEqual(extracted["make_config"], (pack_root / "scripts" / "make_config.py").resolve())
            self.assertEqual(extracted["template"], (pack_root / "config_ppocrv4_en_plat.yml").resolve())


if __name__ == "__main__":
    unittest.main()
