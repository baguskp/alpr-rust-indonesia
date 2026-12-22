#!/usr/bin/env python3
"""Buat config_gpu.yml dari template sesuai folder kerja."""

import argparse
from pathlib import Path

import yaml

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("workdir")
parser.add_argument("template")
parser.add_argument("out")
parser.add_argument("--dataset-dir")
parser.add_argument("--save-model-dir")
args = parser.parse_args()

workdir = Path(args.workdir).resolve()
dataset_dir = Path(args.dataset_dir).resolve() if args.dataset_dir else workdir / "dataset_ocr"
save_model_dir = Path(args.save_model_dir).resolve() if args.save_model_dir else workdir / "out_ocr"
wd = workdir.as_posix()
dataset = dataset_dir.as_posix()
model_dir = save_model_dir.as_posix()
cfg = yaml.safe_load(Path(args.template).read_text(encoding="utf-8"))
g = cfg["Global"]
g.update({
    "use_gpu": True,
    "epoch_num": 20,
    "print_batch_step": 20,
    "save_model_dir": model_dir,
    "save_epoch_step": 5,
    "eval_batch_step": [0, 100],
    "pretrained_model": f"{wd}/en_PP-OCRv4_rec_train/best_accuracy",
    "character_dict_path": f"{dataset}/charset_nospace.txt",
    "max_text_length": 12,
    "distributed": False,
    "use_visualdl": False,
    "save_res_path": f"{model_dir}/predicts.txt",
})
cfg["Architecture"]["Head"]["head_list"][1]["NRTRHead"]["max_text_length"] = 12
cfg["Train"]["dataset"]["data_dir"] = dataset
cfg["Train"]["dataset"]["label_file_list"] = [f"{dataset}/rec_gt_train.txt"]
cfg["Train"]["dataset"]["transforms"][1]["RecConAug"]["max_text_length"] = 12
cfg["Train"]["sampler"]["first_bs"] = 24
cfg["Train"]["loader"]["batch_size_per_card"] = 24
cfg["Train"]["loader"]["num_workers"] = 2
cfg["Eval"]["dataset"]["data_dir"] = dataset
cfg["Eval"]["dataset"]["label_file_list"] = [f"{dataset}/rec_gt_val.txt"]
cfg["Eval"]["loader"]["batch_size_per_card"] = 50
cfg["Eval"]["loader"]["num_workers"] = 2
Path(args.out).write_text(yaml.safe_dump(cfg, sort_keys=False, default_flow_style=False), encoding="utf-8")
print("config ditulis:", args.out)
