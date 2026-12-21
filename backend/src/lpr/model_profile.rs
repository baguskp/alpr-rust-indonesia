use std::{
    fmt,
    path::Path,
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileId {
    A,
    B,
    C,
    D,
}

impl fmt::Display for ProfileId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelPaths {
    pub detector: String,
    pub ocr_model: String,
    pub ocr_dict: String,
}

static ACTIVE_PATHS: OnceLock<RwLock<Option<ModelPaths>>> = OnceLock::new();

pub fn active_paths() -> Option<ModelPaths> {
    ACTIVE_PATHS
        .get_or_init(|| RwLock::new(None))
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[derive(Clone, Default)]
pub struct ModelOverrides {
    pub detector: Option<String>,
    pub ocr_model: Option<String>,
    pub ocr_dict: Option<String>,
}

impl ModelOverrides {
    fn path(value: Option<String>) -> Option<String> {
        value
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    }

    fn prefer_nonempty(primary: Option<String>, fallback: Option<String>) -> Option<String> {
        Self::path(primary).or_else(|| Self::path(fallback))
    }

    pub fn configured() -> Self {
        Self {
            detector: Self::path(std::env::var("PLATE_DETECTOR_MODEL").ok()),
            ocr_model: Self::prefer_nonempty(
                crate::config::get("PLATE_OCR_MODEL"),
                std::env::var("PLATE_OCR_MODEL").ok(),
            ),
            ocr_dict: Self::prefer_nonempty(
                crate::config::get("PLATE_OCR_DICT"),
                std::env::var("PLATE_OCR_DICT").ok(),
            ),
        }
    }
}

pub fn parse_profile(value: Option<&str>) -> Result<ProfileId, String> {
    match value.unwrap_or("A").trim().to_ascii_uppercase().as_str() {
        "A" => Ok(ProfileId::A),
        "B" => Ok(ProfileId::B),
        "C" => Ok(ProfileId::C),
        "D" => Ok(ProfileId::D),
        other => Err(format!(
            "unknown ALPR_MODEL_PROFILE '{other}'; expected A, B, C, or D"
        )),
    }
}

pub fn resolve_paths(profile: ProfileId, overrides: ModelOverrides) -> ModelPaths {
    let (detector, ocr_model) = match profile {
        ProfileId::A => (
            "models/number-plate-yolo26n.onnx",
            "models/PP-OCRv6_small_rec_onnx.onnx",
        ),
        ProfileId::B => (
            "data/models/number-plate-yolo26s.onnx",
            "models/PP-OCRv6_small_rec_onnx.onnx",
        ),
        ProfileId::C => (
            "models/number-plate-yolo26n.onnx",
            "data/models/PP-OCRv6_medium_rec.onnx",
        ),
        ProfileId::D => (
            "data/models/number-plate-yolo26s.onnx",
            "data/models/PP-OCRv6_medium_rec.onnx",
        ),
    };
    let default_dict = "models/ppocrv6_dict.txt";
    ModelPaths {
        detector: ModelOverrides::path(overrides.detector).unwrap_or_else(|| detector.to_string()),
        ocr_model: ModelOverrides::path(overrides.ocr_model)
            .unwrap_or_else(|| ocr_model.to_string()),
        ocr_dict: ModelOverrides::path(overrides.ocr_dict)
            .unwrap_or_else(|| default_dict.to_string()),
    }
}

pub fn configured_paths() -> Result<(ProfileId, ModelPaths), String> {
    let profile = parse_profile(std::env::var("ALPR_MODEL_PROFILE").ok().as_deref())?;
    Ok((
        profile,
        resolve_paths(profile, ModelOverrides::configured()),
    ))
}

pub struct LoadedPipeline {
    pub pipeline: super::pipeline::LprPipeline,
    pub requested_profile: ProfileId,
    pub effective_profile: ProfileId,
    pub paths: ModelPaths,
    pub fallback_reason: Option<String>,
}

pub fn load_pipeline() -> Result<LoadedPipeline, Box<dyn std::error::Error>> {
    let profile = parse_profile(std::env::var("ALPR_MODEL_PROFILE").ok().as_deref())
        .map_err(std::io::Error::other)?;
    load_pipeline_for(profile, ModelOverrides::configured())
}

pub fn load_pipeline_for(
    requested_profile: ProfileId,
    overrides: ModelOverrides,
) -> Result<LoadedPipeline, Box<dyn std::error::Error>> {
    let override_flags = (
        overrides.detector.is_some(),
        overrides.ocr_model.is_some(),
        overrides.ocr_dict.is_some(),
    );
    let attempts = fallback_attempts(requested_profile, overrides);
    let (effective_profile, paths, pipeline, fallback_reason) =
        load_with_fallback(attempts, |paths| {
            let mut pipeline = super::pipeline::LprPipeline::new(
                &paths.detector,
                &paths.ocr_model,
                &paths.ocr_dict,
            )
            .map_err(|error| error.to_string())?;
            pipeline.warm_up().map_err(|error| error.to_string())?;
            Ok(pipeline)
        })
        .map_err(std::io::Error::other)?;
    let providers = pipeline.provider_labels();
    *ACTIVE_PATHS
        .get_or_init(|| RwLock::new(None))
        .write()
        .unwrap_or_else(|error| error.into_inner()) = Some(paths.clone());
    if let Some(reason) = &fallback_reason {
        tracing::warn!(
            "[LPR] profile fallback requested={} effective={} detector={} OCR={} providers={}/{} overrides(detector/ocr/dict)={}/{}/{} reason={}",
            requested_profile,
            effective_profile,
            model_file_name(&paths.detector),
            model_file_name(&paths.ocr_model),
            providers.0,
            providers.1,
            override_flags.0,
            override_flags.1,
            override_flags.2,
            reason
        );
    } else {
        tracing::info!(
            "[LPR] profile loaded={} detector={} OCR={} providers={}/{} overrides(detector/ocr/dict)={}/{}/{}",
            effective_profile,
            model_file_name(&paths.detector),
            model_file_name(&paths.ocr_model),
            providers.0,
            providers.1,
            override_flags.0,
            override_flags.1,
            override_flags.2
        );
    }
    Ok(LoadedPipeline {
        pipeline,
        requested_profile,
        effective_profile,
        paths,
        fallback_reason,
    })
}

pub fn fallback_attempts(
    requested: ProfileId,
    overrides: ModelOverrides,
) -> Vec<(ProfileId, ModelPaths)> {
    let baseline = ProfileId::A;
    let mut attempts = Vec::new();
    for (profile, paths) in [
        (requested, resolve_paths(requested, overrides.clone())),
        (baseline, resolve_paths(baseline, overrides)),
        (baseline, resolve_paths(baseline, ModelOverrides::default())),
    ] {
        if !attempts.contains(&(profile, paths.clone())) {
            attempts.push((profile, paths));
        }
    }
    attempts
}

pub fn load_with_fallback<T>(
    attempts: Vec<(ProfileId, ModelPaths)>,
    mut load: impl FnMut(&ModelPaths) -> Result<T, String>,
) -> Result<(ProfileId, ModelPaths, T, Option<String>), String> {
    let mut failures = Vec::new();
    for (profile, paths) in attempts {
        match load(&paths) {
            Ok(value) => {
                let fallback_reason = (!failures.is_empty()).then(|| failures.join("; "));
                return Ok((profile, paths, value, fallback_reason));
            }
            Err(error) => failures.push(format!(
                "profile {profile} detector={} OCR={}: {error}",
                model_file_name(&paths.detector),
                model_file_name(&paths.ocr_model),
            )),
        }
    }
    Err(format!(
        "all ALPR model profiles failed: {}",
        failures.join("; ")
    ))
}

pub fn model_file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{parse_profile, resolve_paths, ModelOverrides, ModelPaths, ProfileId};

    #[test]
    fn defaults_to_profile_a() {
        assert_eq!(parse_profile(None).unwrap(), ProfileId::A);
    }

    #[test]
    fn accepts_profiles_case_insensitively_and_rejects_unknown_names() {
        for value in ["a", "B", "c", "D"] {
            assert!(parse_profile(Some(value)).is_ok(), "{value}");
        }
        assert!(parse_profile(Some("E")).is_err());
    }

    #[test]
    fn profile_a_is_bundled_yolo26n_and_ppocrv6_small() {
        assert_eq!(
            resolve_paths(ProfileId::A, ModelOverrides::default()),
            ModelPaths {
                detector: "models/number-plate-yolo26n.onnx".into(),
                ocr_model: "models/PP-OCRv6_small_rec_onnx.onnx".into(),
                ocr_dict: "models/ppocrv6_dict.txt".into(),
            }
        );
    }

    #[test]
    fn candidate_profiles_select_the_expected_detector_and_ocr_pair() {
        let expected = [
            (
                ProfileId::B,
                "data/models/number-plate-yolo26s.onnx",
                "models/PP-OCRv6_small_rec_onnx.onnx",
            ),
            (
                ProfileId::C,
                "models/number-plate-yolo26n.onnx",
                "data/models/PP-OCRv6_medium_rec.onnx",
            ),
            (
                ProfileId::D,
                "data/models/number-plate-yolo26s.onnx",
                "data/models/PP-OCRv6_medium_rec.onnx",
            ),
        ];
        for (profile, detector, ocr_model) in expected {
            let paths = resolve_paths(profile, ModelOverrides::default());
            assert_eq!(paths.detector, detector);
            assert_eq!(paths.ocr_model, ocr_model);
            assert_eq!(paths.ocr_dict, "models/ppocrv6_dict.txt");
        }
    }

    #[test]
    fn non_empty_overrides_replace_only_their_matching_profile_path() {
        let paths = resolve_paths(
            ProfileId::D,
            ModelOverrides {
                detector: Some("custom-detector.onnx".into()),
                ocr_model: Some("custom-ocr.onnx".into()),
                ocr_dict: Some("custom-dict.txt".into()),
            },
        );
        assert_eq!(paths.detector, "custom-detector.onnx");
        assert_eq!(paths.ocr_model, "custom-ocr.onnx");
        assert_eq!(paths.ocr_dict, "custom-dict.txt");
    }

    #[test]
    fn candidate_fallback_keeps_overrides_then_tries_the_baseline_pair() {
        let attempts = super::fallback_attempts(
            ProfileId::D,
            ModelOverrides {
                detector: Some("custom-detector.onnx".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            attempts,
            vec![
                (
                    ProfileId::D,
                    ModelPaths {
                        detector: "custom-detector.onnx".into(),
                        ocr_model: "data/models/PP-OCRv6_medium_rec.onnx".into(),
                        ocr_dict: "models/ppocrv6_dict.txt".into(),
                    }
                ),
                (
                    ProfileId::A,
                    ModelPaths {
                        detector: "custom-detector.onnx".into(),
                        ocr_model: "models/PP-OCRv6_small_rec_onnx.onnx".into(),
                        ocr_dict: "models/ppocrv6_dict.txt".into(),
                    }
                ),
                (
                    ProfileId::A,
                    ModelPaths {
                        detector: "models/number-plate-yolo26n.onnx".into(),
                        ocr_model: "models/PP-OCRv6_small_rec_onnx.onnx".into(),
                        ocr_dict: "models/ppocrv6_dict.txt".into(),
                    }
                ),
            ]
        );
    }

    #[test]
    fn initialization_or_warmup_failure_falls_back_to_profile_a() {
        let result = super::load_with_fallback(
            super::fallback_attempts(ProfileId::B, ModelOverrides::default()),
            |paths| {
                if paths.detector.contains("yolo26s") {
                    Err("warm-up failed".to_string())
                } else {
                    Ok("baseline pipeline")
                }
            },
        )
        .unwrap();
        assert_eq!(result.0, ProfileId::A);
        assert_eq!(result.2, "baseline pipeline");
        assert!(result.3.unwrap().contains("warm-up failed"));
    }

    #[test]
    fn missing_candidate_model_falls_back_to_warmed_bundled_baseline() {
        let loaded = super::load_pipeline_for(
            ProfileId::B,
            ModelOverrides {
                detector: Some("data/models/__missing_candidate_for_test__.onnx".into()),
                ..Default::default()
            },
        )
        .expect("bundled baseline should be available after candidate failure");
        assert_eq!(loaded.requested_profile, ProfileId::B);
        assert_eq!(loaded.effective_profile, ProfileId::A);
        assert_eq!(loaded.paths.detector, "models/number-plate-yolo26n.onnx");
        assert!(loaded
            .fallback_reason
            .unwrap()
            .contains("__missing_candidate_for_test__.onnx"));
    }

    #[test]
    fn baseline_initialization_failure_returns_an_error() {
        let result = super::load_with_fallback(
            super::fallback_attempts(ProfileId::A, ModelOverrides::default()),
            |_| Err::<(), _>("baseline failed".to_string()),
        );
        assert!(result.unwrap_err().contains("baseline failed"));
    }

    #[test]
    fn profile_a_falls_back_from_overrides_to_bundled_defaults() {
        let attempts = super::fallback_attempts(
            ProfileId::A,
            ModelOverrides {
                ocr_model: Some("bad-custom.onnx".into()),
                ..Default::default()
            },
        );
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].1.ocr_model, "bad-custom.onnx");
        assert_eq!(
            attempts[1].1.ocr_model,
            "models/PP-OCRv6_small_rec_onnx.onnx"
        );
    }

    #[test]
    fn empty_saved_override_does_not_hide_environment_override() {
        assert_eq!(
            super::ModelOverrides::prefer_nonempty(Some(" ".into()), Some("env.onnx".into())),
            Some("env.onnx".into())
        );
        assert_eq!(
            super::ModelOverrides::prefer_nonempty(
                Some("saved.onnx".into()),
                Some("env.onnx".into())
            ),
            Some("saved.onnx".into())
        );
    }

    #[test]
    fn blank_overrides_are_ignored() {
        let paths = resolve_paths(
            ProfileId::A,
            ModelOverrides {
                detector: Some("  ".into()),
                ocr_model: Some(String::new()),
                ocr_dict: None,
            },
        );
        assert_eq!(paths.detector, "models/number-plate-yolo26n.onnx");
        assert_eq!(paths.ocr_model, "models/PP-OCRv6_small_rec_onnx.onnx");
        assert_eq!(paths.ocr_dict, "models/ppocrv6_dict.txt");
    }
}
