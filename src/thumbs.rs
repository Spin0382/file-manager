use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;

pub const THUMB_SIZE: u32 = 128;
pub const PREVIEW_SIZE: u32 = 320;

const MAGIC: &[u8; 4] = b"FMTH";
const SOURCE_MAGIC: &[u8; 4] = b"FMSR";
const HEADER_LEN: usize = 4 + 8 + 4 + 8 + 4 + 4;
const SOURCE_HEADER_LEN: usize = 4 + 8 + 4 + 8;
const SQUASHFS_HEADER_LEN: usize = 96;
const APPIMAGE_ICON_SIZE: u32 = 512;
const MAX_APPIMAGE_SVG_BYTES: usize = 2 * 1024 * 1024;
const MAX_APPIMAGE_PNG_CANDIDATES: usize = 8;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static CACHE_WRITES: AtomicU64 = AtomicU64::new(0);
const MAX_CACHE_FILES: usize = 512;
const MAX_CACHE_BYTES: u64 = 32 * 1024 * 1024;

pub fn is_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"]
        .iter()
        .any(|image_ext| ext.eq_ignore_ascii_case(image_ext))
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub fn is_appimage(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
}

pub fn is_previewable(path: &Path) -> bool {
    is_image(path) || is_pdf(path) || is_appimage(path)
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

fn source_cache_file_name(path: &Path) -> String {
    format!("{:016x}-source.bin", hash_path(path))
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
    if fs::metadata(path).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut bytes = fs::read(path).ok()?;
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
    bytes.drain(..HEADER_LEN);
    RgbaImage::from_raw(header.width, header.height, bytes)
}

fn prune_cache(dir: &Path) {
    let Ok(reader) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total: u64 = 0;
    for item in reader.flatten() {
        let path = item.path();
        let Ok(meta) = item.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        total = total.saturating_add(meta.len());
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        entries.push((modified, meta.len(), path));
    }
    if entries.len() <= MAX_CACHE_FILES && total <= MAX_CACHE_BYTES {
        return;
    }
    entries.sort_by_key(|(modified, _, _)| *modified);
    for (_, len, path) in entries {
        if entries_len_ok(dir) && total <= MAX_CACHE_BYTES {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn entries_len_ok(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|reader| reader.count() <= MAX_CACHE_FILES)
        .unwrap_or(true)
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
        } else {
            let writes = CACHE_WRITES.fetch_add(1, Ordering::Relaxed);
            if writes == 0 || writes.is_multiple_of(32) {
                prune_cache(parent);
            }
        }
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

fn encode_source_header(stamp: (i64, u32, u64)) -> [u8; SOURCE_HEADER_LEN] {
    let mut out = [0u8; SOURCE_HEADER_LEN];
    out[..4].copy_from_slice(SOURCE_MAGIC);
    out[4..12].copy_from_slice(&stamp.0.to_le_bytes());
    out[12..16].copy_from_slice(&stamp.1.to_le_bytes());
    out[16..24].copy_from_slice(&stamp.2.to_le_bytes());
    out
}

fn read_source_cache(path: &Path, stamp: (i64, u32, u64)) -> Option<Vec<u8>> {
    let mut bytes = fs::read(path).ok()?;
    if bytes.len() <= SOURCE_HEADER_LEN || &bytes[..4] != SOURCE_MAGIC {
        return None;
    }
    let mtime_secs = i64::from_le_bytes(bytes[4..12].try_into().ok()?);
    let mtime_nanos = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let size = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    if (mtime_secs, mtime_nanos, size) != stamp {
        return None;
    }
    bytes.drain(..SOURCE_HEADER_LEN);
    Some(bytes)
}

fn write_source_cache(path: &Path, stamp: (i64, u32, u64), data: &[u8]) {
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
    let mut out = Vec::with_capacity(SOURCE_HEADER_LEN + data.len());
    out.extend_from_slice(&encode_source_header(stamp));
    out.extend_from_slice(data);
    if fs::write(&tmp, &out).is_ok() {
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

fn resize_decoded(decoded: image::DynamicImage, max_side: u32) -> RgbaImage {
    let (width, height) = (decoded.width(), decoded.height());
    let (new_width, new_height) = fit_dims(width, height, max_side);
    if (new_width, new_height) == (width, height) {
        decoded.into_rgba8()
    } else {
        decoded.thumbnail_exact(new_width, new_height).into_rgba8()
    }
}

pub fn load_thumb(path: &Path, max_side: u32) -> Option<RgbaImage> {
    load_thumb_with_cache(path, max_side, &cache_dir())
}

pub fn load_cached_thumb(path: &Path, max_side: u32) -> Option<RgbaImage> {
    load_cached_thumb_with_cache(path, max_side, &cache_dir())
}

fn load_cached_thumb_with_cache(
    path: &Path,
    max_side: u32,
    cache_root: &Path,
) -> Option<RgbaImage> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = file_stamp(&meta);
    let cache_path = cache_root.join(cache_file_name(path, max_side));
    read_cache(&cache_path, stamp)
}

fn decode_image_limited(path: &Path) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits);
    reader.decode().ok()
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
    let decoded = if is_image(path) {
        decode_image_limited(path)?
    } else if is_pdf(path) {
        image::DynamicImage::ImageRgba8(load_pdf_image(path, stamp, cache_root)?)
    } else if is_appimage(path) {
        image::DynamicImage::ImageRgba8(load_appimage_image(path, stamp, cache_root)?)
    } else {
        return None;
    };
    let resized = resize_decoded(decoded, max_side);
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
fn tool_exists(name: &str) -> bool {
    let available = Command::new(name).arg("--version").output().is_ok();
    if !available && std::env::var_os("CI").is_some() {
        panic!("herramienta requerida no instalada en CI: {name}");
    }
    available
}

fn read_rendered_png(path: &Path) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    if image::load_from_memory(&bytes).is_err() {
        return None;
    }
    Some(bytes)
}

fn render_pdf_png(path: &Path, cache_root: &Path) -> Option<Vec<u8>> {
    fs::create_dir_all(cache_root).ok()?;
    let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base = format!("fm-pdf-{}-{counter}", std::process::id());
    let prefix = cache_root.join(&base);
    let prefix_text = prefix.to_string_lossy().into_owned();
    let path_text = path.to_string_lossy().into_owned();

    let pdftoppm_out = cache_root.join(format!("{base}.png"));
    let status = Command::new("pdftoppm")
        .args([
            "-png",
            "-f",
            "1",
            "-singlefile",
            "-scale-to",
            &PREVIEW_SIZE.to_string(),
            &path_text,
            &prefix_text,
        ])
        .output();
    if let Ok(output) = status
        && output.status.success()
        && let Some(bytes) = read_rendered_png(&pdftoppm_out)
    {
        let _ = fs::remove_file(&pdftoppm_out);
        return Some(bytes);
    }
    let _ = fs::remove_file(&pdftoppm_out);

    let gs_out = cache_root.join(format!("{base}-gs.png"));
    let gs_out_text = gs_out.to_string_lossy().into_owned();
    let status = Command::new("gs")
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-sDEVICE=png16m",
            "-dFirstPage=1",
            "-dLastPage=1",
            "-r72",
            &format!("-sOutputFile={gs_out_text}"),
            &path_text,
        ])
        .output();
    if let Ok(output) = status
        && output.status.success()
        && let Some(bytes) = read_rendered_png(&gs_out)
    {
        let _ = fs::remove_file(&gs_out);
        return Some(bytes);
    }
    let _ = fs::remove_file(&gs_out);

    let convert_out = cache_root.join(format!("{base}-convert.png"));
    let convert_out_text = convert_out.to_string_lossy().into_owned();
    let mut source_arg = path.as_os_str().to_os_string();
    source_arg.push("[0]");
    let status = Command::new("convert")
        .arg(&source_arg)
        .args([
            "-thumbnail",
            &format!("{PREVIEW_SIZE}x{PREVIEW_SIZE}"),
            &convert_out_text,
        ])
        .output();
    if let Ok(output) = status
        && output.status.success()
        && let Some(bytes) = read_rendered_png(&convert_out)
    {
        let _ = fs::remove_file(&convert_out);
        return Some(bytes);
    }
    let _ = fs::remove_file(&convert_out);
    None
}

fn load_pdf_image(path: &Path, stamp: (i64, u32, u64), cache_root: &Path) -> Option<RgbaImage> {
    let source_path = cache_root.join(source_cache_file_name(path));
    if let Some(bytes) = read_source_cache(&source_path, stamp)
        && let Ok(image) = image::load_from_memory(&bytes)
    {
        return Some(image.to_rgba8());
    }
    let bytes = render_pdf_png(path, cache_root)?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    write_source_cache(&source_path, stamp, &bytes);
    Some(image)
}

fn valid_squashfs_header(header: &[u8], offset: u64, file_len: u64) -> bool {
    if header.len() < SQUASHFS_HEADER_LEN || &header[..4] != b"hsqs" {
        return false;
    }
    let block_size = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let block_log = u16::from_le_bytes(header[22..24].try_into().unwrap());
    let major = u16::from_le_bytes(header[28..30].try_into().unwrap());
    let minor = u16::from_le_bytes(header[30..32].try_into().unwrap());
    let bytes_used = u64::from_le_bytes(header[40..48].try_into().unwrap());
    if major != 4 || minor != 0 {
        return false;
    }
    if !(4096..=1_048_576).contains(&block_size) || !block_size.is_power_of_two() {
        return false;
    }
    if (1u32 << block_log) != block_size {
        return false;
    }
    if bytes_used == 0 || offset.saturating_add(bytes_used) > file_len {
        return false;
    }
    true
}

fn find_squashfs_offset(path: &Path) -> Option<u64> {
    let file_len = fs::metadata(path).ok()?.len();
    let mut file = fs::File::open(path).ok()?;
    let mut probe = fs::File::open(path).ok()?;
    let mut offset = 0u64;
    let mut carry: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buf).ok()?;
        if read == 0 {
            break;
        }
        let mut data = Vec::with_capacity(carry.len() + read);
        data.extend_from_slice(&carry);
        data.extend_from_slice(&buf[..read]);
        let base = offset - carry.len() as u64;
        let mut search = 0usize;
        while let Some(pos) = data[search..]
            .windows(4)
            .position(|window| window == b"hsqs")
        {
            let index = search + pos;
            let absolute = base + index as u64;
            let mut header = [0u8; SQUASHFS_HEADER_LEN];
            if probe.seek(SeekFrom::Start(absolute)).is_ok()
                && probe.read_exact(&mut header).is_ok()
                && valid_squashfs_header(&header, absolute, file_len)
            {
                return Some(absolute);
            }
            search = index + 1;
        }
        let keep = data.len().min(3);
        carry = data[data.len() - keep..].to_vec();
        offset += read as u64;
    }
    None
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head)
        .trim_start()
        .to_ascii_lowercase();
    text.starts_with("<svg")
        || text.starts_with("<?xml")
        || text.starts_with("<!doctype svg")
        || text.contains("<svg")
}

fn unsquashfs_cat(path: &Path, offset: u64, entry: &str) -> Option<Vec<u8>> {
    let output = Command::new("unsquashfs")
        .arg("-o")
        .arg(offset.to_string())
        .arg("-cat")
        .arg(path)
        .arg(entry)
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    Some(output.stdout)
}

fn extract_appimage_icon(path: &Path, offset: u64) -> Option<Vec<u8>> {
    unsquashfs_cat(path, offset, ".DirIcon")
}

fn appimage_png_rank(path: &str) -> u32 {
    let resolution = path
        .split('/')
        .filter_map(|segment| {
            let (width, height) = segment.split_once('x')?;
            if width != height {
                return None;
            }
            let size = width.parse::<u32>().ok()?;
            Some(size.min(APPIMAGE_ICON_SIZE))
        })
        .max()
        .unwrap_or(0);
    let source: u32 = if path.starts_with("usr/share/icons/") {
        2
    } else {
        1
    };
    let apps = u32::from(path.contains("/apps/"));
    resolution * 4 + source * 16 + apps * 8
}

fn appimage_png_candidates(listing: &str) -> Vec<String> {
    let mut candidates: Vec<(u32, String)> = Vec::new();
    for line in listing.lines() {
        let line = line.trim();
        let path = line.strip_prefix("squashfs-root/").unwrap_or(line);
        if !path.starts_with("usr/share/icons/") && !path.starts_with("usr/share/pixmaps/") {
            continue;
        }
        let Some((_, extension)) = path.rsplit_once('.') else {
            continue;
        };
        if !extension.eq_ignore_ascii_case("png") {
            continue;
        }
        if path.contains(" -> ")
            || path.chars().any(|ch| ch.is_control())
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            continue;
        }
        candidates.push((appimage_png_rank(path), path.to_string()));
    }
    candidates.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    candidates.dedup_by(|left, right| left.1 == right.1);
    candidates.into_iter().map(|(_, path)| path).collect()
}

fn extract_appimage_png(path: &Path, offset: u64) -> Option<Vec<u8>> {
    let output = Command::new("unsquashfs")
        .arg("-o")
        .arg(offset.to_string())
        .arg("-l")
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    for candidate in appimage_png_candidates(&listing)
        .into_iter()
        .take(MAX_APPIMAGE_PNG_CANDIDATES)
    {
        if let Some(bytes) = unsquashfs_cat(path, offset, &candidate)
            && image::load_from_memory(&bytes).is_ok()
        {
            return Some(bytes);
        }
    }
    None
}

fn rasterize_svg(svg: &[u8], cache_root: &Path) -> Option<Vec<u8>> {
    if svg.is_empty() || svg.len() > MAX_APPIMAGE_SVG_BYTES {
        return None;
    }
    fs::create_dir_all(cache_root).ok()?;
    let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base = format!("fm-svg-{}-{counter}", std::process::id());
    let svg_path = cache_root.join(format!("{base}.svg"));
    let png_path = cache_root.join(format!("{base}.png"));
    if fs::write(&svg_path, svg).is_err() {
        let _ = fs::remove_file(&svg_path);
        return None;
    }
    let svg_text = svg_path.to_string_lossy().into_owned();
    let png_text = png_path.to_string_lossy().into_owned();
    let size = APPIMAGE_ICON_SIZE.to_string();
    let box_size = format!("{APPIMAGE_ICON_SIZE}x{APPIMAGE_ICON_SIZE}");
    let try_tool = |command: &str, args: &[&str]| -> Option<Vec<u8>> {
        let _ = fs::remove_file(&png_path);
        let output = Command::new(command).args(args).output().ok()?;
        if !output.status.success() {
            return None;
        }
        read_rendered_png(&png_path)
    };
    let mut rendered = try_tool(
        "rsvg-convert",
        &[
            "-w",
            size.as_str(),
            "-f",
            "png",
            "-o",
            png_text.as_str(),
            svg_text.as_str(),
        ],
    );
    if rendered.is_none() {
        let args = [
            "-background",
            "none",
            svg_text.as_str(),
            "-thumbnail",
            box_size.as_str(),
            png_text.as_str(),
        ];
        rendered = try_tool("magick", &args);
        if rendered.is_none() {
            rendered = try_tool("convert", &args);
        }
    }
    if rendered.is_none() {
        let export_arg = format!("--export-filename={png_text}");
        let width_arg = format!("--export-width={APPIMAGE_ICON_SIZE}");
        rendered = try_tool(
            "inkscape",
            &[
                svg_text.as_str(),
                "--export-type=png",
                width_arg.as_str(),
                export_arg.as_str(),
            ],
        );
        if rendered.is_none() {
            rendered = try_tool(
                "inkscape",
                &[
                    "-z",
                    "-e",
                    png_text.as_str(),
                    "-w",
                    size.as_str(),
                    svg_text.as_str(),
                ],
            );
        }
    }
    let _ = fs::remove_file(&svg_path);
    let _ = fs::remove_file(&png_path);
    rendered
}

fn load_appimage_image(
    path: &Path,
    stamp: (i64, u32, u64),
    cache_root: &Path,
) -> Option<RgbaImage> {
    let source_path = cache_root.join(source_cache_file_name(path));
    if let Some(bytes) = read_source_cache(&source_path, stamp)
        && let Ok(image) = image::load_from_memory(&bytes)
    {
        return Some(image.to_rgba8());
    }
    let offset = find_squashfs_offset(path)?;
    let dir_icon = extract_appimage_icon(path, offset);
    let dir_icon_is_svg = dir_icon.as_deref().is_some_and(looks_like_svg);
    let mut chosen: Option<(Vec<u8>, RgbaImage)> = None;
    if let Some(icon) = dir_icon.as_deref()
        && !dir_icon_is_svg
        && let Ok(image) = image::load_from_memory(icon)
    {
        chosen = Some((icon.to_vec(), image.to_rgba8()));
    }
    if chosen.is_none()
        && let Some(png) = extract_appimage_png(path, offset)
        && let Ok(image) = image::load_from_memory(&png)
    {
        chosen = Some((png, image.to_rgba8()));
    }
    if chosen.is_none()
        && dir_icon_is_svg
        && let Some(svg) = dir_icon.as_deref()
        && let Some(png) = rasterize_svg(svg, cache_root)
        && let Ok(image) = image::load_from_memory(&png)
    {
        chosen = Some((png, image.to_rgba8()));
    }
    let (bytes, image) = chosen?;
    write_source_cache(&source_path, stamp, &bytes);
    Some(image)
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

    fn squashfs_header(
        major: u16,
        minor: u16,
        block_size: u32,
        block_log: u16,
        bytes_used: u64,
    ) -> [u8; SQUASHFS_HEADER_LEN] {
        let mut header = [0u8; SQUASHFS_HEADER_LEN];
        header[..4].copy_from_slice(b"hsqs");
        header[12..16].copy_from_slice(&block_size.to_le_bytes());
        header[22..24].copy_from_slice(&block_log.to_le_bytes());
        header[28..30].copy_from_slice(&major.to_le_bytes());
        header[30..32].copy_from_slice(&minor.to_le_bytes());
        header[40..48].copy_from_slice(&bytes_used.to_le_bytes());
        header
    }

    const MINIMAL_PDF: &[u8] = b"%PDF-1.4
1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
2 0 obj
<< /Type /Pages /Kids [3 0 R] /Count 1 >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << >> >>
endobj
4 0 obj
<< /Length 0 >>
stream

endstream
endobj
xref
0 5
0000000000 65535 f\x20
0000000009 00000 n\x20
0000000058 00000 n\x20
0000000115 00000 n\x20
0000000206 00000 n\x20
trailer
<< /Size 5 /Root 1 0 R >>
startxref
256
%%EOF
";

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
    fn previewable_extensions_include_pdf_and_appimage() {
        assert!(is_previewable(Path::new("/tmp/foto.png")));
        assert!(is_previewable(Path::new("/tmp/doc.PDF")));
        assert!(is_previewable(Path::new("/tmp/app.AppImage")));
        assert!(is_pdf(Path::new("/tmp/doc.pdf")));
        assert!(is_appimage(Path::new("/tmp/app.appimage")));
        assert!(!is_previewable(Path::new("/tmp/nota.txt")));
        assert!(!is_previewable(Path::new("/tmp/carpeta")));
        assert!(!is_image(Path::new("/tmp/icono.svg")));
    }

    #[test]
    fn appimage_png_candidates_rank_valid_icons() {
        let listing = "\
squashfs-root
squashfs-root/.DirIcon
squashfs-root/usr/share/icons/hicolor/16x16/apps/demo.png
squashfs-root/usr/share/icons/hicolor/256x256/apps/demo.png
squashfs-root/usr/share/icons/hicolor/512x512/apps/other.PNG
squashfs-root/usr/share/icons/hicolor/scalable/apps/demo.svg
squashfs-root/usr/share/pixmaps/demo.png
squashfs-root/usr/share/icons/hicolor/128x128/apps/../evil.png
";
        let candidates = appimage_png_candidates(listing);
        assert_eq!(
            candidates.first().map(String::as_str),
            Some("usr/share/icons/hicolor/512x512/apps/other.PNG")
        );
        assert!(candidates.contains(&"usr/share/icons/hicolor/256x256/apps/demo.png".to_string()));
        assert!(candidates.contains(&"usr/share/pixmaps/demo.png".to_string()));
        assert!(!candidates.iter().any(|path| path.ends_with(".svg")));
        assert!(!candidates.iter().any(|path| path.contains("..")));
    }

    #[test]
    fn looks_like_svg_detects_svg_text_only() {
        assert!(looks_like_svg(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
        ));
        assert!(looks_like_svg(
            b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        ));
        assert!(looks_like_svg(b"  <svg></svg>"));
        assert!(!looks_like_svg(b"\x89PNG\r\n\x1a\nrest"));
        assert!(!looks_like_svg(b"hola"));
    }

    #[test]
    fn rasterize_svg_rejects_empty_or_oversized_input() {
        let dir = temp_dir("svg-bounds");
        let cache = dir.join("cache");
        assert!(rasterize_svg(&[], &cache).is_none());
        let oversized = vec![b' '; MAX_APPIMAGE_SVG_BYTES + 1];
        assert!(rasterize_svg(&oversized, &cache).is_none());
        let _ = fs::remove_dir_all(&dir);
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
    fn cached_thumb_reads_disk_without_decoding_source() {
        let dir = temp_dir("cached");
        let cache = dir.join("cache");
        let src = dir.join("foto.png");
        RgbaImage::from_pixel(40, 20, Rgba([255, 0, 0, 255]))
            .save(&src)
            .unwrap();
        assert!(load_cached_thumb_with_cache(&src, 16, &cache).is_none());
        let thumb = load_thumb_with_cache(&src, 16, &cache).unwrap();
        assert_eq!(thumb.dimensions(), (16, 8));
        let cached = load_cached_thumb_with_cache(&src, 16, &cache).unwrap();
        assert_eq!(cached.dimensions(), (16, 8));
        fs::remove_file(&src).unwrap();
        assert!(load_cached_thumb_with_cache(&src, 16, &cache).is_none());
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

    #[test]
    fn squashfs_offset_skips_invalid_headers() {
        let dir = temp_dir("squashfs");
        let file = dir.join("fake.AppImage");
        let mut data = vec![0u8; 8192];
        data[100..196].copy_from_slice(&squashfs_header(1, 0, 131072, 17, 1000));
        data[200..296].copy_from_slice(&squashfs_header(4, 0, 3000, 11, 1000));
        data[4096..4192].copy_from_slice(&squashfs_header(4, 0, 131072, 17, 1000));
        fs::write(&file, &data).unwrap();
        assert_eq!(find_squashfs_offset(&file), Some(4096));

        let empty = dir.join("empty.AppImage");
        fs::write(&empty, vec![0u8; 4096]).unwrap();
        assert_eq!(find_squashfs_offset(&empty), None);

        let truncated = dir.join("truncated.AppImage");
        let mut bad = vec![0u8; 4096];
        bad[0..96].copy_from_slice(&squashfs_header(4, 0, 131072, 17, 9000));
        fs::write(&truncated, &bad).unwrap();
        assert_eq!(find_squashfs_offset(&truncated), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_thumbnail_when_tools_available() {
        if !["pdftoppm", "gs"].iter().any(|tool| tool_exists(tool)) {
            return;
        }
        let dir = temp_dir("pdf");
        let cache = dir.join("cache");
        let pdf = dir.join("doc.pdf");
        fs::write(&pdf, MINIMAL_PDF).unwrap();
        let thumb = load_thumb_with_cache(&pdf, 64, &cache).unwrap();
        let (width, height) = thumb.dimensions();
        assert!(width > 0 && height > 0);
        assert!(width.max(height) <= 64);
        assert!(cache.join(cache_file_name(&pdf, 64)).exists());
        assert!(cache.join(source_cache_file_name(&pdf)).exists());
        let cached = load_thumb_with_cache(&pdf, 64, &cache).unwrap();
        assert_eq!(cached.dimensions(), (width, height));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appimage_thumbnail_when_tools_available() {
        if !(tool_exists("mksquashfs") && tool_exists("unsquashfs")) {
            return;
        }
        let dir = temp_dir("appimage");
        let cache = dir.join("cache");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        let icon_png = root.join("icon.png");
        RgbaImage::from_pixel(64, 64, Rgba([0, 128, 255, 255]))
            .save(&icon_png)
            .unwrap();
        fs::rename(&icon_png, root.join(".DirIcon")).unwrap();
        let squashfs = dir.join("fs.sqsh");
        let output = Command::new("mksquashfs")
            .arg(&root)
            .arg(&squashfs)
            .args(["-noappend", "-quiet"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let squashfs_bytes = fs::read(&squashfs).unwrap();
        let appimage = dir.join("app.AppImage");
        let mut data = vec![0u8; 4096];
        data.extend_from_slice(&squashfs_bytes);
        fs::write(&appimage, &data).unwrap();
        let thumb = load_thumb_with_cache(&appimage, 32, &cache).unwrap();
        assert_eq!(thumb.dimensions(), (32, 32));
        assert!(cache.join(cache_file_name(&appimage, 32)).exists());
        assert!(cache.join(source_cache_file_name(&appimage)).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appimage_svg_icon_uses_rasterizer_when_available() {
        if !(tool_exists("mksquashfs") && tool_exists("unsquashfs")) {
            return;
        }
        let dir = temp_dir("appimage-svg");
        let cache = dir.join("cache");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#0080ff"/></svg>"##;
        fs::write(root.join(".DirIcon"), svg).unwrap();
        let squashfs = dir.join("fs.sqsh");
        let output = Command::new("mksquashfs")
            .arg(&root)
            .arg(&squashfs)
            .args(["-noappend", "-quiet"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let squashfs_bytes = fs::read(&squashfs).unwrap();
        let appimage = dir.join("svg.AppImage");
        let mut data = vec![0u8; 4096];
        data.extend_from_slice(&squashfs_bytes);
        fs::write(&appimage, &data).unwrap();
        let rasterizable = rasterize_svg(svg, &dir.join("probe-cache")).is_some();
        let result = load_thumb_with_cache(&appimage, 32, &cache);
        if rasterizable {
            let thumb = result.unwrap();
            assert_eq!(thumb.dimensions(), (32, 32));
            assert!(cache.join(cache_file_name(&appimage, 32)).exists());
            assert!(cache.join(source_cache_file_name(&appimage)).exists());
        } else {
            assert!(result.is_none());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appimage_svg_diricon_uses_png_fallback() {
        if !(tool_exists("mksquashfs") && tool_exists("unsquashfs")) {
            return;
        }
        let dir = temp_dir("appimage-svg-png");
        let cache = dir.join("cache");
        let root = dir.join("root");
        let app_icons = root.join("usr/share/icons/hicolor/256x256/apps");
        fs::create_dir_all(&app_icons).unwrap();
        fs::write(
            root.join(".DirIcon"),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();
        RgbaImage::from_pixel(64, 64, Rgba([10, 200, 30, 255]))
            .save(app_icons.join("app.png"))
            .unwrap();
        let pixmaps = root.join("usr/share/pixmaps");
        fs::create_dir_all(&pixmaps).unwrap();
        RgbaImage::from_pixel(16, 16, Rgba([220, 10, 10, 255]))
            .save(pixmaps.join("app.png"))
            .unwrap();
        let squashfs = dir.join("fs.sqsh");
        let output = Command::new("mksquashfs")
            .arg(&root)
            .arg(&squashfs)
            .args(["-noappend", "-quiet"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let squashfs_bytes = fs::read(&squashfs).unwrap();
        let appimage = dir.join("svg-png.AppImage");
        let mut data = vec![0u8; 4096];
        data.extend_from_slice(&squashfs_bytes);
        fs::write(&appimage, &data).unwrap();
        let thumb = load_thumb_with_cache(&appimage, 32, &cache).unwrap();
        assert_eq!(thumb.dimensions(), (32, 32));
        let pixel = thumb.get_pixel(16, 16).0;
        assert!(pixel[1] > pixel[0], "expected green icon, got {pixel:?}");
        assert!(cache.join(cache_file_name(&appimage, 32)).exists());
        assert!(cache.join(source_cache_file_name(&appimage)).exists());
        let cached = load_thumb_with_cache(&appimage, 32, &cache).unwrap();
        assert_eq!(cached.dimensions(), (32, 32));
        let _ = fs::remove_dir_all(&dir);
    }
}
