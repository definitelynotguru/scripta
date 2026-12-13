//! Custom folder icons, mirroring massCode's `folderIcons.ts`: picked images
//! decode as PNG/JPEG up to 10 MiB, center-crop to a square, resize to
//! 128px, and persist as `.icon.png` inside the folder's own directory. The
//! folder record carries a content-addressed `custom:<sha256-16>` value, so
//! replacing the image invalidates any cached render. Catalog references
//! (`material:name`, `lucide:name`, bare legacy names) and `emoji:` graphemes
//! round-trip through the same `icon` frontmatter key.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{CoreError, Result};

pub const FOLDER_ICON_FILE_NAME: &str = ".icon.png";
pub const FOLDER_ICON_SIZE: u32 = 128;
pub const FOLDER_ICON_MAX_BYTES: usize = 10 * 1024 * 1024;

/// Decode/crop/resize a picked image into the canonical 128px PNG and write
/// it into the folder directory, returning the content-addressed icon value.
/// The write goes through a temp file renamed over the target, matching
/// upstream's atomic replacement.
pub fn write_custom_folder_icon(folder_dir: &Path, input: &[u8]) -> Result<String> {
    if input.is_empty() || input.len() > FOLDER_ICON_MAX_BYTES {
        return Err(CoreError::InvalidInput("icon image size outside limits".into()));
    }
    if !is_supported_image(input) {
        return Err(CoreError::InvalidInput("icon image must be PNG or JPEG".into()));
    }
    let image = image::load_from_memory(input)
        .map_err(|_| CoreError::InvalidInput("icon image could not be decoded".into()))?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err(CoreError::InvalidInput("icon image has invalid dimensions".into()));
    }
    let side = width.min(height);
    let x = (width - side) / 2;
    let y = (height - side) / 2;
    let square = image.crop_imm(x, y, side, side);
    let resized = square.resize_exact(
        FOLDER_ICON_SIZE,
        FOLDER_ICON_SIZE,
        image::imageops::FilterType::Lanczos3,
    );
    let mut png = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png);
    resized
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|_| CoreError::InvalidInput("icon image could not be encoded".into()))?;

    let digest = format!("{:x}", Sha256::digest(&png));
    let value = format!("custom:{}", &digest[..16]);

    let target = icon_path(folder_dir);
    let temp = folder_dir.join(format!("{FOLDER_ICON_FILE_NAME}.tmp"));
    {
        let mut file = fs::File::create(&temp).map_err(|error| CoreError::io(&temp, error))?;
        file.write_all(&png).map_err(|error| CoreError::io(&temp, error))?;
    }
    fs::rename(&temp, &target).map_err(|error| CoreError::io(&target, error))?;
    Ok(value)
}

pub fn icon_path(folder_dir: &Path) -> PathBuf {
    folder_dir.join(FOLDER_ICON_FILE_NAME)
}

/// Remove the stored image when a custom icon is replaced or cleared;
/// catalog/emoji values carry no file.
pub fn remove_custom_folder_icon(folder_dir: &Path) {
    let _ = fs::remove_file(icon_path(folder_dir));
}

pub fn is_custom_value(value: &str) -> bool {
    value.starts_with("custom:")
}

pub fn is_supported_image(input: &[u8]) -> bool {
    let png = input.len() >= 8 && input[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let jpeg = input.len() >= 3 && input[0] == 0xFF && input[1] == 0xD8 && input[2] == 0xFF;
    png || jpeg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_match_upstream() {
        assert!(is_supported_image(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]));
        assert!(is_supported_image(&[0xFF, 0xD8, 0xFF, 0]));
        assert!(!is_supported_image(b"plain text"));
    }
}
