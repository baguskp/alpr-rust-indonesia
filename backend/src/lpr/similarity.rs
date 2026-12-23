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

pub fn group_by_similarity<T: Clone>(items: &[(T, ImageHash)]) -> Vec<Vec<T>> {
    let mut groups: Vec<(ImageHash, Vec<T>)> = Vec::new();
    for (item, hash) in items {
        if let Some((_, members)) = groups
            .iter_mut()
            .find(|(representative, _)| is_similar(representative, hash))
        {
            members.push(item.clone());
        } else {
            groups.push((hash.clone(), vec![item.clone()]));
        }
    }
    groups.into_iter().map(|(_, members)| members).collect()
}

#[cfg(test)]
mod tests {
    use super::{distance, group_by_similarity, hash_image, is_similar};
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn identical_images_have_zero_distance() {
        let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([20, 30, 40])));
        assert_eq!(distance(&hash_image(&image), &hash_image(&image)), 0);
    }

    #[test]
    fn unrelated_images_are_not_similar() {
        let dark = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([0, 0, 0])));
        let unrelated = DynamicImage::ImageRgb8(RgbImage::from_fn(80, 24, |x, y| {
            if (x + y) % 2 == 0 {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        }));
        assert!(!is_similar(&hash_image(&dark), &hash_image(&unrelated)));
    }

    #[test]
    fn groups_similar_hashes_without_time_or_ocr_constraints() {
        let base = DynamicImage::ImageRgb8(RgbImage::from_fn(80, 24, |x, y| {
            let value = ((x * 3 + y * 7) % 255) as u8;
            Rgb([value, value, value])
        }));
        let mut changed = base.clone().to_rgb8();
        changed.put_pixel(10, 10, Rgb([255, 255, 255]));
        let unrelated = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 24, Rgb([0, 0, 0])));
        let groups = group_by_similarity(&[
            (1, hash_image(&base)),
            (2, hash_image(&DynamicImage::ImageRgb8(changed))),
            (3, hash_image(&unrelated)),
        ]);
        assert!(groups
            .iter()
            .any(|group| group.contains(&1) && group.contains(&2)));
        assert!(!groups
            .iter()
            .any(|group| group.contains(&3) && group.len() > 1));
    }
}
