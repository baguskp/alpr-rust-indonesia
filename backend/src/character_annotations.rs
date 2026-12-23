use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CHARACTER_CLASSES: [&str; 36] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "A", "B", "C", "D", "E", "F", "G", "H", "I",
    "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CharacterBox {
    pub class_id: u8,
    pub character: String,
    pub cx: f32,
    pub cy: f32,
    pub width: f32,
    pub height: f32,
    pub reviewed: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AnnotationVersion {
    pub plate_read_id: i64,
    pub image_variant: String,
    pub source_filename: String,
    pub source_sha256: String,
    pub version: i64,
    pub status: String,
    pub boxes: Vec<CharacterBox>,
    pub reviewer_id: Option<i64>,
    pub rejection_reason: Option<String>,
}

pub fn normalize_complete_label(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_uppercase().replace(' ', "");
    if normalized.contains('?') {
        return None;
    }
    let valid = crate::lpr::plate::normalize_plate(&normalized)?;
    (valid == normalized).then_some(valid)
}

pub fn canonical_crop<'a>(
    plate_crop: Option<&'a str>,
    plate_crop_original: Option<&'a str>,
) -> Option<(&'a str, &'static str)> {
    plate_crop
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| (value, "rectified"))
        .or_else(|| {
            plate_crop_original
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| (value, "native"))
        })
}

pub fn equal_width_proposal(label: &str) -> Vec<CharacterBox> {
    let normalized = label.trim().to_ascii_uppercase().replace(' ', "");
    let count = normalized.chars().count();
    if count == 0 {
        return Vec::new();
    }
    let horizontal_margin = 0.04;
    let width = (1.0 - horizontal_margin * 2.0) / count as f32;
    normalized
        .chars()
        .enumerate()
        .filter_map(|(index, character)| {
            let class_id = CHARACTER_CLASSES
                .iter()
                .position(|value| value.starts_with(character))? as u8;
            Some(CharacterBox {
                class_id,
                character: character.to_string(),
                cx: horizontal_margin + (index as f32 + 0.5) * width,
                cy: 0.5,
                width,
                height: 0.8,
                reviewed: false,
                source: "proposal".to_string(),
            })
        })
        .collect()
}

pub fn geometry_text(boxes: &[CharacterBox]) -> String {
    if boxes.is_empty() {
        return String::new();
    }
    let mut heights: Vec<f32> = boxes.iter().map(|item| item.height).collect();
    heights.sort_by(f32::total_cmp);
    let median_height = heights[heights.len() / 2];
    let tolerance = (median_height * 0.55).max(0.02);
    let mut ordered: Vec<&CharacterBox> = boxes.iter().collect();
    ordered.sort_by(|left, right| left.cy.total_cmp(&right.cy));
    let mut rows: Vec<Vec<&CharacterBox>> = Vec::new();
    let mut centers: Vec<f32> = Vec::new();
    for item in ordered {
        let nearest = centers
            .iter()
            .enumerate()
            .min_by(|(_, left), (_, right)| {
                (item.cy - **left)
                    .abs()
                    .total_cmp(&(item.cy - **right).abs())
            })
            .map(|(index, _)| index);
        if let Some(index) = nearest {
            if (item.cy - centers[index]).abs() <= tolerance {
                rows[index].push(item);
                centers[index] = rows[index].iter().map(|value| value.cy).sum::<f32>()
                    / rows[index].len() as f32;
                continue;
            }
        }
        rows.push(vec![item]);
        centers.push(item.cy);
    }
    let mut row_order: Vec<usize> = (0..rows.len()).collect();
    row_order.sort_by(|left, right| centers[*left].total_cmp(&centers[*right]));
    let mut result = String::new();
    for row_index in row_order {
        rows[row_index].sort_by(|left, right| left.cx.total_cmp(&right.cx));
        for item in rows[row_index].iter() {
            result.push_str(&item.character);
        }
    }
    result
}

pub fn validate_boxes(
    boxes: &[CharacterBox],
    label: &str,
    require_reviewed: bool,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let normalized_label = label.trim().to_ascii_uppercase().replace(' ', "");
    if require_reviewed && boxes.len() != normalized_label.chars().count() {
        errors.push(format!(
            "expected {} boxes for label {}, got {}",
            normalized_label.chars().count(),
            normalized_label,
            boxes.len()
        ));
    }
    for (index, item) in boxes.iter().enumerate() {
        let prefix = format!("box {}", index + 1);
        let values = [item.cx, item.cy, item.width, item.height];
        if values.iter().any(|value| !value.is_finite()) {
            errors.push(format!("{prefix}: coordinates must be finite"));
            continue;
        }
        if item.class_id as usize >= CHARACTER_CLASSES.len() {
            errors.push(format!("{prefix}: class_id is outside 0..35"));
        } else if item.character != CHARACTER_CLASSES[item.class_id as usize] {
            errors.push(format!("{prefix}: character does not match class_id"));
        }
        if !(0.0..=1.0).contains(&item.cx) || !(0.0..=1.0).contains(&item.cy) {
            errors.push(format!("{prefix}: center must be normalized to [0,1]"));
        }
        if item.width <= 0.0 || item.height <= 0.0 {
            errors.push(format!("{prefix}: width and height must be positive"));
        }
        if item.width > 1.0 || item.height > 1.0 {
            errors.push(format!("{prefix}: width and height must be at most 1"));
        }
        if item.cx - item.width / 2.0 < 0.0
            || item.cy - item.height / 2.0 < 0.0
            || item.cx + item.width / 2.0 > 1.0
            || item.cy + item.height / 2.0 > 1.0
        {
            errors.push(format!("{prefix}: bounds must remain inside [0,1]"));
        }
        if require_reviewed && !item.reviewed {
            errors.push(format!("{prefix}: box has not been reviewed"));
        }
    }
    if require_reviewed && errors.is_empty() && geometry_text(boxes) != normalized_label {
        errors.push(format!(
            "geometry order {} does not match label {}",
            geometry_text(boxes),
            normalized_label
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|value| format!("{value:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_map_is_digits_then_letters() {
        assert_eq!(CHARACTER_CLASSES.len(), 36);
        assert_eq!(
            &CHARACTER_CLASSES[..10],
            &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
        );
        assert_eq!(
            &CHARACTER_CLASSES[10..],
            &[
                "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
                "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z"
            ]
        );
    }

    #[test]
    fn canonical_crop_prefers_rectified_and_falls_back_to_native() {
        assert_eq!(
            canonical_crop(Some("rect.webp"), Some("native.webp")),
            Some(("rect.webp", "rectified"))
        );
        assert_eq!(
            canonical_crop(None, Some("native.webp")),
            Some(("native.webp", "native"))
        );
        assert_eq!(canonical_crop(None, None), None);
    }

    #[test]
    fn proposal_boxes_are_unreviewed_and_normalized() {
        let boxes = equal_width_proposal("B1234CD");
        assert_eq!(boxes.len(), 7);
        assert!(boxes
            .iter()
            .all(|item| !item.reviewed && item.source == "proposal"));
        assert!(boxes
            .iter()
            .all(|item| item.cx >= 0.0 && item.cx <= 1.0 && item.width > 0.0));
        assert_eq!(geometry_text(&boxes), "B1234CD");
    }

    #[test]
    fn proposal_boxes_leave_margin_for_character_strokes() {
        let boxes = equal_width_proposal("B1234CD");
        assert!(boxes.first().unwrap().cx - boxes.first().unwrap().width / 2.0 > 0.0);
        assert!(boxes.last().unwrap().cx + boxes.last().unwrap().width / 2.0 < 1.0);
    }

    #[test]
    fn final_validation_rejects_unreviewed_or_mismatched_boxes() {
        let mut boxes = equal_width_proposal("B1234CD");
        assert!(validate_boxes(&boxes, "B1234CD", true).is_err());
        for item in &mut boxes {
            item.reviewed = true;
        }
        boxes[0].character = "A".to_string();
        assert!(validate_boxes(&boxes, "B1234CD", true).is_err());
    }

    #[test]
    fn final_validation_accepts_geometry_order_matching_label() {
        let mut boxes = equal_width_proposal("B1234CD");
        for item in &mut boxes {
            item.reviewed = true;
            item.source = "manual".to_string();
        }
        assert!(validate_boxes(&boxes, "B1234CD", true).is_ok());
    }

    #[test]
    fn invalid_class_bounds_nan_zero_size_and_out_of_bounds_are_rejected() {
        let invalid = CharacterBox {
            class_id: 36,
            character: "?".to_string(),
            cx: f32::NAN,
            cy: 0.5,
            width: 0.0,
            height: 1.2,
            reviewed: true,
            source: "manual".to_string(),
        };
        let errors = validate_boxes(&[invalid], "A", true).unwrap_err();
        assert!(errors.iter().any(|error| error.contains("finite")));

        let invalid = CharacterBox {
            class_id: 36,
            character: "?".to_string(),
            cx: 1.2,
            cy: 0.5,
            width: 0.0,
            height: 1.2,
            reviewed: true,
            source: "manual".to_string(),
        };
        let errors = validate_boxes(&[invalid], "A", true).unwrap_err();
        assert!(errors.iter().any(|error| error.contains("class_id")));
        assert!(errors.iter().any(|error| error.contains("positive")));
        assert!(errors.iter().any(|error| error.contains("bounds")));
    }
}
