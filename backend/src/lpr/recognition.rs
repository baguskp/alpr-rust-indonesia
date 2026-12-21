use image::{imageops::FilterType, DynamicImage, GenericImageView};
use ndarray::{Array4, Ix3};
use ort::{
    inputs,
    session::Session,
    value::{Tensor, TensorElementType, ValueType},
};
use std::{
    error::Error,
    fs::File,
    io::{BufRead, BufReader},
};

pub struct PaddleOcr {
    session: Session,
    vocab: Vec<String>,
    provider: &'static str,
}

fn validate_model_shapes(
    input_type: &TensorElementType,
    input_shape: &[i64],
    output_type: &TensorElementType,
    output_shape: &[i64],
    vocab_size: usize,
) -> Result<(), String> {
    let batch_ok = |dimension: i64| dimension == -1 || dimension == 1;
    let width_ok = |dimension: i64| dimension == -1 || dimension == 320;
    if input_type != &TensorElementType::Float32
        || input_shape.len() != 4
        || !batch_ok(input_shape[0])
        || input_shape[1] != 3
        || input_shape[2] != 48
        || !width_ok(input_shape[3])
    {
        return Err(format!(
            "OCR input must be float32 [N,3,48,W] (W dynamic or 320), got {input_type:?} {input_shape:?}"
        ));
    }
    if output_type != &TensorElementType::Float32
        || output_shape.len() != 3
        || !batch_ok(output_shape[0])
        || !(output_shape[1] == -1 || output_shape[1] > 0)
        || output_shape[2] != vocab_size as i64
    {
        return Err(format!(
            "OCR output must be float32 [N,T,{}] CTC, got {output_type:?} {output_shape:?}",
            vocab_size
        ));
    }
    Ok(())
}

fn validate_session_contract(session: &Session, vocab_size: usize) -> Result<(), Box<dyn Error>> {
    if session.inputs().len() != 1 || session.outputs().len() != 1 {
        return Err(std::io::Error::other("OCR must have one input and one output").into());
    }
    let (input_type, input_shape) = match session.inputs()[0].dtype() {
        ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
        _ => return Err(std::io::Error::other("OCR input must be a tensor").into()),
    };
    let (output_type, output_shape) = match session.outputs()[0].dtype() {
        ValueType::Tensor { ty, shape, .. } => (ty, &**shape),
        _ => return Err(std::io::Error::other("OCR output must be a tensor").into()),
    };
    validate_model_shapes(
        input_type,
        input_shape,
        output_type,
        output_shape,
        vocab_size,
    )
    .map_err(std::io::Error::other)?;
    Ok(())
}

impl PaddleOcr {
    pub fn new(model_path: &str, vocab_path: &str) -> Result<Self, Box<dyn Error>> {
        let file = File::open(vocab_path)?;
        let reader = BufReader::new(file);
        let mut vocab = vec!["blank".to_string()]; // Index 0 is reserved for CTC Blank

        for line in reader.lines() {
            vocab.push(line?);
        }
        vocab.push(" ".to_string());

        let (session, provider) = crate::lpr::utils::load_onnx_session(model_path)?;
        validate_session_contract(&session, vocab.len())?;
        Ok(Self {
            session,
            vocab,
            provider,
        })
    }

    pub fn provider(&self) -> &'static str {
        self.provider
    }

    /// Mengembalikan (teks, skor per karakter) — skor selaras 1:1 dengan teks.
    pub fn recognize(&mut self, img: &DynamicImage) -> Result<(String, Vec<f32>), Box<dyn Error>> {
        let target_height = 48;
        let max_width = 320;

        let (orig_width, orig_height) = img.dimensions();

        let ratio = orig_width as f32 / orig_height as f32;
        let mut new_width = (target_height as f32 * ratio).ceil() as u32;

        new_width = new_width.max(1).min(max_width);

        let resized = img.resize_exact(new_width, target_height, FilterType::Triangle);

        let mut input_array =
            Array4::<f32>::zeros((1, 3, target_height as usize, max_width as usize));

        for y in 0..target_height {
            for x in 0..new_width {
                // Only loop up to the actual scaled image width
                let pixel = resized.get_pixel(x, y);

                let r = pixel[0] as f32 / 255.0;
                let g = pixel[1] as f32 / 255.0;
                let b = pixel[2] as f32 / 255.0;

                input_array[[0, 0, y as usize, x as usize]] = (b - 0.5) / 0.5; // Channel 0: Blue
                input_array[[0, 1, y as usize, x as usize]] = (g - 0.5) / 0.5; // Channel 1: Green
                input_array[[0, 2, y as usize, x as usize]] = (r - 0.5) / 0.5; // Channel 2: Red
            }
        }

        let outputs = self
            .session
            .run(inputs![Tensor::from_array(input_array)?])?;

        let output_view = outputs[0]
            .try_extract_array::<f32>()?
            .into_dimensionality::<Ix3>()?;
        let seq_len = output_view.shape()[1];
        let vocab_size = output_view.shape()[2];

        let mut raw_preds = Vec::with_capacity(seq_len);
        for t in 0..seq_len {
            let mut max_val = f32::MIN;
            let mut max_idx = 0;
            for c in 0..vocab_size {
                let val = output_view[[0, t, c]];
                if val > max_val {
                    max_val = val;
                    max_idx = c;
                }
            }
            raw_preds.push((max_idx, max_val));
        }

        let mut decoded_text = String::new();
        let mut confidences = Vec::new();
        let mut last_idx = usize::MAX;

        for (idx, score) in raw_preds {
            // Note: 0 is the CTC blank character.
            if idx != 0 && idx != last_idx {
                if let Some(char_str) = self.vocab.get(idx) {
                    decoded_text.push_str(char_str);
                    confidences.push(score);
                }
            }
            last_idx = idx; // Resets to 0 upon hitting a blank, enabling repeating chars
        }

        Ok((decoded_text, confidences))
    }
}

#[cfg(test)]
mod model_contract_tests {
    use super::validate_model_shapes;
    use ort::value::TensorElementType;

    #[test]
    fn accepts_ppocrv6_ctc_contract_with_blank_and_space_classes() {
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[-1, 3, 48, -1],
            &TensorElementType::Float32,
            &[-1, 40, 18_710],
            18_710,
        )
        .is_ok());
    }

    #[test]
    fn rejects_wrong_height_or_vocabulary_width() {
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[-1, 3, 32, -1],
            &TensorElementType::Float32,
            &[-1, 40, 18_710],
            18_710,
        )
        .is_err());
        assert!(validate_model_shapes(
            &TensorElementType::Float32,
            &[-1, 3, 48, -1],
            &TensorElementType::Float32,
            &[-1, 40, 18_709],
            18_710,
        )
        .is_err());
    }
}
