use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use image::{RgbaImage, imageops};

pub const THUMB_SIZE: u32 = 128;
pub const PREVIEW_SIZE: u32 = 640;

const MAGIC: &[u8; 4] = b"FMTH";
const HEADER_LEN: usize = 4 + 8 + 4 + 8 + 4 + 4;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn is_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| crate::places::home_dir().join(".cache"));
    base.join("file-manager").join("thumbs")
}

fn hash_path(path: &Path) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cache_file_name(path: &Path, max_side: u32) -> String {
    format!("{:016x}-{max_side}.bin", hash_path(path))
}

#[derive(Clone, Copy)]
struct Header {
    mtime_secs: i64,
    mtime_nanos: u32,
    size: u64,
    width: u32,
    height: u32,
}

fn encode_header(header: &Header) -> [u8; HEADER_LEN] {
    let mut out = [0u8; HEADER_LEN];
    out[..4].copy_from_slice(MAGIC);
    out[4..12].copy_from_slice(&header.mtime_secs.to_le_bytes());
    out[12..16].copy_from_slice(&header.mtime_nanos.to_le_bytes());
    out[16..24].copy_from_slice(&header.size.to_le_bytes());
    out[24..28].copy_from_slice(&header.width.to_le_bytes());
    out[28..32].copy_from_slice(&header.height.to_le_bytes());
    out
}

fn decode_header(bytes: &[u8]) -> Option<Header> {
    if bytes.len() < HEADER_LEN || &bytes[..4] != MAGIC {
        return None;
    }
    Some(Header {
        mtime_secs: i64::from_le_bytes(bytes[4..12].try_into().ok()?),
        mtime_nanos: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
        size: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
        width: u32::from_le_bytes(bytes[24..28].try_into().ok()?),
        height: u32::from_le_bytes(bytes[28..32].try_into().ok()?),
    })
}

fn file_stamp(meta: &fs::Metadata) -> (i64, u32, u64) {
    let (secs, nanos) = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| (duration.as_secs() as i64, duration.subsec_nanos()))
        .unwrap_or((0, 0));
    (secs, nanos, meta.len())
}

fn read_cache(path: &Path, stamp: (i64, u32, u64)) -> Option<RgbaImage> {
    let bytes = fs::read(path).ok()?;
    let header = decode_header(&bytes)?;
    if header.mtime_secs != stamp.0 || header.mtime_nanos != stamp.1 || header.size != stamp.2 {
        return None;
    }
    let expected = (header.width as usize)
        .checked_mul(header.height as usize)?
        .checked_mul(4)?;
    if bytes.len() - HEADER_LEN != expected {
        return None;
    }
    RgbaImage::from_raw(header.width, header.height, bytes[HEADER_LEN..].to_vec())
}

fn write_cache(path: &Path, header: &Header, rgba: &RgbaImage) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let tmp = parent.join(format!(
        "{name}.tmp-{}-{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut data = Vec::with_capacity(HEADER_LEN + rgba.as_raw().len());
    data.extend_from_slice(&encode_header(header));
    data.extend_from_slice(rgba.as_raw());
    if fs::write(&tmp, &data).is_ok() {
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

fn fit_dims(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    if width == 0 || height == 0 || max_side == 0 {
        return (width, height);
    }
    if width.max(height) <= max_side {
        return (width, height);
    }
    if width >= height {
        let scaled =
            (u64::from(height) * u64::from(max_side) + u64::from(width) / 2) / u64::from(width);
        (max_side, (scaled as u32).max(1))
    } else {
        let scaled =
            (u64::from(width) * u64::from(max_side) + u64::from(height) / 2) / u64::from(height);
        ((scaled as u32).max(1), max_side)
    }
}

fn resize_rgba(rgba: RgbaImage, max_side: u32) -> RgbaImage {
    let (width, height) = rgba.dimensions();
    let (new_width, new_height) = fit_dims(width, height, max_side);
    if (new_width, new_height) == (width, height) {
        rgba
    } else {
        imageops::thumbnail(&rgba, new_width, new_height)
    }
}

pub fn load_thumb(path: &Path, max_side: u32) -> Option<RgbaImage> {
    load_thumb_with_cache(path, max_side, &cache_dir())
}

fn load_thumb_with_cache(path: &Path, max_side: u32, cache_root: &Path) -> Option<RgbaImage> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = file_stamp(&meta);
    let cache_path = cache_root.join(cache_file_name(path, max_side));
    if let Some(image) = read_cache(&cache_path, stamp) {
        return Some(image);
    }
    let decoded = image::open(path).ok()?.to_rgba8();
    let resized = resize_rgba(decoded, max_side);
    let (width, height) = resized.dimensions();
    let header = Header {
        mtime_secs: stamp.0,
        mtime_nanos: stamp.1,
        size: stamp.2,
        width,
        height,
    };
    write_cache(&cache_path, &header, &resized);
    Some(resized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-thumbs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn image_extensions_are_recognized() {
        assert!(is_image(Path::new("/tmp/foto.PNG")));
        assert!(is_image(Path::new("/tmp/foto.jpeg")));
        assert!(is_image(Path::new("/tmp/foto.webp")));
        assert!(is_image(Path::new("/tmp/foto.ico")));
        assert!(!is_image(Path::new("/tmp/foto.txt")));
        assert!(!is_image(Path::new("/tmp/foto")));
    }

    #[test]
    fn fit_dims_preserves_aspect_ratio() {
        assert_eq!(fit_dims(400, 200, 100), (100, 50));
        assert_eq!(fit_dims(200, 400, 100), (50, 100));
        assert_eq!(fit_dims(50, 40, 100), (50, 40));
        assert_eq!(fit_dims(1000, 1, 100), (100, 1));
        assert_eq!(fit_dims(0, 10, 100), (0, 10));
    }

    #[test]
    fn load_thumb_resizes_and_caches() {
        let dir = temp_dir("cache");
        let cache = dir.join("cache");
        let src = dir.join("foto.png");
        RgbaImage::from_pixel(40, 20, Rgba([255, 0, 0, 255]))
            .save(&src)
            .unwrap();
        let thumb = load_thumb_with_cache(&src, 16, &cache).unwrap();
        assert_eq!(thumb.dimensions(), (16, 8));
        let cache_file = cache.join(cache_file_name(&src, 16));
        assert!(cache_file.exists());
        let cached = load_thumb_with_cache(&src, 16, &cache).unwrap();
        assert_eq!(cached.dimensions(), (16, 8));
        let other = load_thumb_with_cache(&src, 32, &cache).unwrap();
        assert_eq!(other.dimensions(), (32, 16));
        assert!(cache.join(cache_file_name(&src, 32)).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_thumb_invalidates_when_file_changes() {
        let dir = temp_dir("invalidate");
        let cache = dir.join("cache");
        let src = dir.join("foto.png");
        RgbaImage::from_pixel(40, 20, Rgba([255, 0, 0, 255]))
            .save(&src)
            .unwrap();
        assert_eq!(
            load_thumb_with_cache(&src, 16, &cache)
                .unwrap()
                .dimensions(),
            (16, 8)
        );
        RgbaImage::from_pixel(30, 30, Rgba([0, 255, 0, 255]))
            .save(&src)
            .unwrap();
        assert_eq!(
            load_thumb_with_cache(&src, 16, &cache)
                .unwrap()
                .dimensions(),
            (16, 16)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_cache_is_rebuilt() {
        let dir = temp_dir("corrupt");
        let cache = dir.join("cache");
        let src = dir.join("foto.png");
        RgbaImage::from_pixel(20, 10, Rgba([0, 0, 255, 255]))
            .save(&src)
            .unwrap();
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(cache_file_name(&src, 16)), b"basura").unwrap();
        assert_eq!(
            load_thumb_with_cache(&src, 16, &cache)
                .unwrap()
                .dimensions(),
            (16, 8)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_non_image_returns_none() {
        let dir = temp_dir("missing");
        let cache = dir.join("cache");
        assert!(load_thumb_with_cache(&dir.join("no-existe.png"), 16, &cache).is_none());
        let txt = dir.join("nota.txt");
        fs::write(&txt, b"hola").unwrap();
        assert!(load_thumb_with_cache(&txt, 16, &cache).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
