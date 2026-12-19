use image::DynamicImage;
use image_hasher::{HashAlg, HasherConfig, ImageHash};

const HASH_SIZE: u32 = 16;

fn hasher() -> image_hasher::Hasher {
    HasherConfig::new()
        .hash_alg(HashAlg::Gradient)
        .hash_size(HASH_SIZE, HASH_SIZE)
        .to_hasher()
}

pub fn hash_image(image: &DynamicImage) -> ImageHash {
    hasher().hash_image(image)
}

pub fn distance(left: &ImageHash, right: &ImageHash) -> u32 {
    left.dist(right)
}

pub fn is_similar(left: &ImageHash, right: &ImageHash) -> bool {
    distance(left, right) <= 24
}

#[cfg(test)]
mod tests {
    use super::{distance, hash_image, is_similar};
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn identical_images_have_zero_distance() {
        let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([20, 30, 40])));
        assert_eq!(distance(&hash_image(&image), &hash_image(&image)), 0);
    }

    #[test]
    fn unrelated_images_are_not_similar() {
        let dark = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([0, 0, 0])));
        let light = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([255, 255, 255])));
        assert!(!is_similar(&hash_image(&dark), &hash_image(&light)));
    }
}
