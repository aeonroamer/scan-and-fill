use std::path::PathBuf;

use image::imageops::FilterType;

use crate::database;

const FOLDER: &str = "pictures";
const MAX_BYTES: usize = 5 * 1024 * 1024;
const PIXELS: u32 = 80;

pub fn cached_picture(url: &str) -> Option<PathBuf> {
    file_for(url).filter(|path| path.exists())
}

pub async fn fetch_picture(url: String) -> Option<PathBuf> {
    if let Some(path) = cached_picture(&url) {
        return Some(path);
    }
    let path = file_for(&url)?;

    let response = reqwest::get(&url).await.ok()?.error_for_status().ok()?;
    let bytes = response.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return None;
    }

    let picture = image::load_from_memory(&bytes).ok()?;
    let side = picture.width().min(picture.height());
    let square = picture.crop_imm(
        (picture.width() - side) / 2,
        (picture.height() - side) / 2,
        side,
        side,
    );
    let small = square.resize_exact(PIXELS, PIXELS, FilterType::Lanczos3);

    let dir = path.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let partial = path.with_extension("part");
    small.save_with_format(&partial, image::ImageFormat::Png).ok()?;
    std::fs::rename(&partial, &path).ok()?;
    Some(path)
}

fn file_for(url: &str) -> Option<PathBuf> {
    let file = format!("{:016x}-{PIXELS}.png", fnv(url));
    Some(database::data_dir()?.join(FOLDER).join(file))
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ byte as u64).wrapping_mul(0x100000001b3)
    })
}
