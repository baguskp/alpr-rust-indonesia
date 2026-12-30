from benchmark_vehicle_detector import summarize_latencies, supported_vehicle_class


def test_vehicle_class_mapping_uses_only_supported_coco_classes():
    assert supported_vehicle_class(2) == "car"
    assert supported_vehicle_class(3) == "motorcycle"
    assert supported_vehicle_class(5) == "bus"
    assert supported_vehicle_class(7) == "truck"
    assert supported_vehicle_class(0) is None


def test_latency_summary_reports_median_and_p95():
    summary = summarize_latencies([10.0, 20.0, 30.0, 40.0, 50.0])
    assert summary["median"] == 30.0
    assert summary["p95"] == 50.0
