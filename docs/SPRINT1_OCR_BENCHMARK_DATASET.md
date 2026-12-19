# Sprint 1: OCR benchmark and dataset eligibility

The candidate benchmark now matches the Rust recognizer contract:

- aspect-ratio-preserving resize to height 48
- width capped at 320
- zero padding to `[N, 3, 48, 320]`
- RGB input mapped to BGR channels and normalized with `(x - 0.5) / 0.5`
- OpenCV `INTER_LINEAR`, the triangle-kernel equivalent used for the benchmark

The benchmark validates dictionary uniqueness, input dimensions, output class count, image existence, and complete plate labels. Character error rate is Levenshtein distance divided by the number of reference characters; positional `zip` accuracy is not used.

Dataset exports require a human verification status, a complete valid normalized Indonesian plate without `?`, a safe crop filename, and an image that decodes successfully. Missing or invalid images are skipped. CSV values are escaped. The character dataset builder applies the same label eligibility rule.

Run the dependency-free checks with:

```powershell
python -m unittest tools.ocr_train.test_benchmark_utils
```

The ONNX benchmark additionally requires the existing OpenCV, NumPy, and ONNX Runtime training environment. It does not activate or replace a production model.
