use std::fmt;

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

#[derive(Default)]
pub struct ModelOverrides {
    pub detector: Option<String>,
    pub ocr_model: Option<String>,
    pub ocr_dict: Option<String>,
}

impl ModelOverrides {
    fn path(value: Option<String>) -> Option<String> {
        value.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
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
        other => Err(format!("unknown ALPR_MODEL_PROFILE '{other}'; expected A, B, C, or D")),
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
        detector: ModelOverrides::path(overrides.detector)
            .unwrap_or_else(|| detector.to_string()),
        ocr_model: ModelOverrides::path(overrides.ocr_model)
            .unwrap_or_else(|| ocr_model.to_string()),
        ocr_dict: ModelOverrides::path(overrides.ocr_dict)
            .unwrap_or_else(|| default_dict.to_string()),
    }
}

pub fn configured_paths() -> Result<(ProfileId, ModelPaths), String> {
    let profile = parse_profile(std::env::var("ALPR_MODEL_PROFILE").ok().as_deref())?;
    Ok((profile, resolve_paths(profile, ModelOverrides::configured())))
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
            (ProfileId::B, "data/models/number-plate-yolo26s.onnx", "models/PP-OCRv6_small_rec_onnx.onnx"),
            (ProfileId::C, "models/number-plate-yolo26n.onnx", "data/models/PP-OCRv6_medium_rec.onnx"),
            (ProfileId::D, "data/models/number-plate-yolo26s.onnx", "data/models/PP-OCRv6_medium_rec.onnx"),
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
    fn empty_saved_override_does_not_hide_environment_override() {
        assert_eq!(
            super::ModelOverrides::prefer_nonempty(Some(" ".into()), Some("env.onnx".into())),
            Some("env.onnx".into())
        );
        assert_eq!(
            super::ModelOverrides::prefer_nonempty(Some("saved.onnx".into()), Some("env.onnx".into())),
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
