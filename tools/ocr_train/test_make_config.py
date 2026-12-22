import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import yaml


SCRIPT = Path(__file__).with_name("pack") / "scripts" / "make_config.py"


class MakeConfigTests(unittest.TestCase):
    def setUp(self):
        self.temp_dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp_dir.cleanup)
        self.root = Path(self.temp_dir.name).resolve()
        self.work_dir = self.root / "trainer work"
        self.template = self.root / "template.yml"
        self.template.write_text(
            yaml.safe_dump(
                {
                    "Global": {},
                    "Architecture": {"Head": {"head_list": [{}, {"NRTRHead": {}}]}},
                    "Train": {"dataset": {"transforms": [{}, {"RecConAug": {}}]}, "sampler": {}, "loader": {}},
                    "Eval": {"dataset": {}, "loader": {}},
                }
            ),
            encoding="utf-8",
        )

    def generate(self, output, *extra):
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.work_dir), str(self.template), str(output), *map(str, extra)],
            check=True,
            capture_output=True,
            text=True,
        )

    def test_explicit_dataset_and_model_paths_are_used(self):
        dataset_dir = self.root / "runs" / "run-7" / "dataset_ocr"
        model_dir = self.root / "runs" / "run-7" / "out_ocr"
        output = self.root / "config.yml"
        self.generate(output, "--dataset-dir", dataset_dir, "--save-model-dir", model_dir)
        config = yaml.safe_load(output.read_text(encoding="utf-8"))
        self.assertEqual(config["Global"]["save_model_dir"], model_dir.as_posix())
        self.assertEqual(config["Global"]["save_res_path"], f"{model_dir.as_posix()}/predicts.txt")
        self.assertEqual(config["Global"]["character_dict_path"], f"{dataset_dir.as_posix()}/charset_nospace.txt")
        self.assertEqual(config["Train"]["dataset"]["data_dir"], dataset_dir.as_posix())
        self.assertEqual(config["Train"]["dataset"]["label_file_list"], [f"{dataset_dir.as_posix()}/rec_gt_train.txt"])
        self.assertEqual(config["Eval"]["dataset"]["data_dir"], dataset_dir.as_posix())
        self.assertEqual(config["Eval"]["dataset"]["label_file_list"], [f"{dataset_dir.as_posix()}/rec_gt_val.txt"])

    def test_legacy_three_argument_invocation_keeps_workdir_defaults(self):
        output = self.root / "legacy.yml"
        self.generate(output)
        config = yaml.safe_load(output.read_text(encoding="utf-8"))
        dataset_dir = (self.work_dir / "dataset_ocr").as_posix()
        model_dir = (self.work_dir / "out_ocr").as_posix()
        self.assertEqual(config["Global"]["save_model_dir"], model_dir)
        self.assertEqual(config["Global"]["character_dict_path"], f"{dataset_dir}/charset_nospace.txt")
        self.assertEqual(config["Train"]["dataset"]["data_dir"], dataset_dir)
        self.assertEqual(config["Eval"]["dataset"]["data_dir"], dataset_dir)


if __name__ == "__main__":
    unittest.main()
