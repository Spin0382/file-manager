use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceKind {
    Home,
    UserDir,
    Trash,
    Root,
    Mount,
    Device,
    Network,
    Pinned,
    Favorite,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub label: String,
    pub path: PathBuf,
    pub icon: &'static str,
    pub kind: PlaceKind,
    #[allow(dead_code)]
    pub free_space: Option<u64>,
    #[allow(dead_code)]
    pub total_space: Option<u64>,
    pub device: Option<String>,
    pub activation_root: Option<String>,
    pub mounted: bool,
    pub can_mount: bool,
    pub can_unmount: bool,
    pub can_eject: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountInfo {
    pub label: String,
    pub path: PathBuf,
    pub device: String,
    #[allow(dead_code)]
    pub fs_type: String,
    pub can_unmount: bool,
    pub can_eject: bool,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn trash_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home_dir().join(".local/share"));
    data.join("Trash/files")
}

pub fn free_space(path: &Path) -> Option<(u64, u64)> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let code = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if code != 0 {
        return None;
    }
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    };
    let total = stat.f_blocks.saturating_mul(block_size);
    let free = stat.f_bavail.saturating_mul(block_size);
    Some((free, total))
}

fn make_place(
    label: &str,
    path: PathBuf,
    icon: &'static str,
    kind: PlaceKind,
    device: Option<String>,
    can_unmount: bool,
    can_eject: bool,
) -> Place {
    let (free, total) = match free_space(&path) {
        Some((free, total)) => (Some(free), Some(total)),
        None => (None, None),
    };
    Place {
        label: label.to_string(),
        path,
        icon,
        kind,
        free_space: free,
        total_space: total,
        device,
        activation_root: None,
        mounted: true,
        can_mount: false,
        can_unmount,
        can_eject,
    }
}

pub fn custom_place(label: &str, path: PathBuf, icon: &'static str, kind: PlaceKind) -> Place {
    make_place(label, path, icon, kind, None, false, false)
}

pub fn is_mount_point(path: &Path) -> bool {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    content.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let _device = fields.next();
        let Some(mount_point) = fields.next() else {
            return false;
        };
        Path::new(&unescape_mount_field(mount_point)) == path
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GioVolume {
    pub label: String,
    pub device: Option<String>,
    pub activation_root: Option<String>,
    pub can_mount: bool,
    pub can_eject: bool,
    pub icon: &'static str,
    pub kind: PlaceKind,
    pub mounted_path: Option<PathBuf>,
}

fn trim_quotes(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or(value)
        .to_string()
}

fn parse_flag(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "yes")
}

fn gvfs_root() -> PathBuf {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        && runtime.is_absolute()
    {
        return runtime.join("gvfs");
    }
    PathBuf::from(format!("/run/user/{}/gvfs", unsafe { libc::getuid() }))
}

fn gvfs_mount_point(activation_root: &str, gvfs_dir: Option<&Path>) -> Option<PathBuf> {
    let (scheme, rest) = activation_root.split_once("://")?;
    let host = rest.split('/').next().unwrap_or("");
    if scheme.is_empty() || host.is_empty() {
        return None;
    }
    let dir = gvfs_dir.map(Path::to_path_buf).unwrap_or_else(gvfs_root);
    let entries = std::fs::read_dir(&dir).ok()?;
    let prefix = format!("{scheme}:");
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.contains(host) {
            let path = entry.path();
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    None
}

fn find_mount_point_by_device(content: &str, device: &str) -> Option<PathBuf> {
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(entry_device) = fields.next() else {
            continue;
        };
        let Some(mount_point) = fields.next() else {
            continue;
        };
        if unescape_mount_field(entry_device) == device {
            return Some(PathBuf::from(unescape_mount_field(mount_point)));
        }
    }
    None
}

fn gio_icon(monitor: &str, themed: &str) -> &'static str {
    if monitor.contains("Network") || monitor.contains("SMB") || monitor.contains("NFS") {
        return "share";
    }
    if themed.contains("multimedia-player") || themed.contains("phone") || themed.contains("mtp") {
        return "phone";
    }
    if themed.contains("optical") || themed.contains("cd") || themed.contains("dvd") {
        return "disc";
    }
    "hard_drive"
}

fn gio_kind(monitor: &str) -> PlaceKind {
    if monitor.contains("Network") || monitor.contains("SMB") || monitor.contains("NFS") {
        PlaceKind::Network
    } else {
        PlaceKind::Device
    }
}

pub fn parse_gio_mounts(
    content: &str,
    mounts_content: &str,
    gvfs_dir: Option<&Path>,
) -> Vec<GioVolume> {
    struct Block {
        is_volume: bool,
        label: String,
        monitor: String,
        device: Option<String>,
        activation_root: Option<String>,
        can_mount: bool,
        can_eject: bool,
        themed: String,
    }
    let mut blocks: Vec<Block> = Vec::new();
    let mut current: Option<Block> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_drive = trimmed.starts_with("Drive(");
        let is_volume = trimmed.starts_with("Volume(");
        if is_drive || is_volume {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            let label = trimmed
                .split_once("): ")
                .map(|(_, label)| label.trim().to_string())
                .unwrap_or_default();
            current = Some(Block {
                is_volume,
                label,
                monitor: String::new(),
                device: None,
                activation_root: None,
                can_mount: false,
                can_eject: false,
                themed: String::new(),
            });
            continue;
        }
        let Some(block) = current.as_mut() else {
            continue;
        };
        if let Some(value) = trimmed.strip_prefix("Type:") {
            block.monitor = value.trim().to_string();
        } else if let Some(value) = trimmed.strip_prefix("unix-device:") {
            block.device = Some(trim_quotes(value));
        } else if let Some(value) = trimmed.strip_prefix("activation_root=") {
            block.activation_root = Some(value.trim().to_string());
        } else if let Some(value) = trimmed.strip_prefix("can_mount=") {
            block.can_mount = parse_flag(value);
        } else if let Some(value) = trimmed.strip_prefix("can_eject=") {
            block.can_eject = parse_flag(value);
        } else if let Some(value) = trimmed.strip_prefix("themed icons:")
            && block.themed.is_empty()
        {
            block.themed = value.to_string();
        }
    }
    if let Some(block) = current.take() {
        blocks.push(block);
    }
    let mut out = Vec::new();
    for block in blocks {
        if !block.is_volume {
            continue;
        }
        let mounted_path = if let Some(root) = block.activation_root.as_deref() {
            gvfs_mount_point(root, gvfs_dir)
        } else if let Some(device) = block.device.as_deref() {
            find_mount_point_by_device(mounts_content, device)
        } else {
            None
        };
        let icon = gio_icon(&block.monitor, &block.themed);
        let kind = gio_kind(&block.monitor);
        out.push(GioVolume {
            label: block.label,
            device: block.device,
            activation_root: block.activation_root,
            can_mount: block.can_mount,
            can_eject: block.can_eject,
            icon,
            kind,
            mounted_path,
        });
    }
    out
}

fn load_gio_volumes() -> Vec<GioVolume> {
    let Ok(output) = Command::new("gio").arg("mount").arg("-li").output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let content = String::from_utf8_lossy(&output.stdout);
    let mounts_content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let gvfs = gvfs_root();
    parse_gio_mounts(&content, &mounts_content, Some(&gvfs))
}

static GIO_CACHE: std::sync::Mutex<Option<(std::time::Instant, Vec<GioVolume>)>> =
    std::sync::Mutex::new(None);
const GIO_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

fn gio_volumes() -> Vec<GioVolume> {
    if let Ok(cache) = GIO_CACHE.lock()
        && let Some((at, volumes)) = cache.as_ref()
        && at.elapsed() < GIO_CACHE_TTL
    {
        return volumes.clone();
    }
    let volumes = load_gio_volumes();
    if let Ok(mut cache) = GIO_CACHE.lock() {
        *cache = Some((std::time::Instant::now(), volumes.clone()));
    }
    volumes
}

pub fn invalidate_gio_cache() {
    if let Ok(mut cache) = GIO_CACHE.lock() {
        *cache = None;
    }
}

pub fn mount(target: &str) -> Result<PathBuf, String> {
    let mut command = Command::new("gio");
    command.arg("mount");
    if target.starts_with("/dev/") {
        command.arg("-d");
    }
    let output = command
        .arg(target)
        .output()
        .map_err(|error| format!("No se pudo ejecutar gio: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            "No se pudo montar la unidad".into()
        } else {
            format!("No se pudo montar la unidad: {detail}")
        });
    }
    if target.contains("://") {
        if let Some(path) = gvfs_mount_point(target, None) {
            return Ok(path);
        }
        return Err("No se encontró el punto de montaje".into());
    }
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    find_mount_point_by_device(&content, target)
        .ok_or_else(|| "No se encontró el punto de montaje".into())
}

pub fn places() -> Vec<Place> {
    build_places(true)
}

pub fn places_fast() -> Vec<Place> {
    build_places(false)
}

fn cached_gio_volumes() -> Vec<GioVolume> {
    if let Ok(cache) = GIO_CACHE.lock()
        && let Some((_, volumes)) = cache.as_ref()
    {
        return volumes.clone();
    }
    Vec::new()
}

fn build_places(include_gio: bool) -> Vec<Place> {
    let home = home_dir();
    let user_dirs = user_dirs(&home);
    let get = |key: &str, fallback: &str| -> PathBuf {
        user_dirs
            .get(key)
            .cloned()
            .unwrap_or_else(|| home.join(fallback))
    };
    let mut out = vec![
        make_place(
            "Inicio",
            home.clone(),
            "home",
            PlaceKind::Home,
            None,
            false,
            false,
        ),
        make_place(
            "Escritorio",
            get("XDG_DESKTOP_DIR", "Escritorio"),
            "desktop",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Descargas",
            get("XDG_DOWNLOAD_DIR", "Descargas"),
            "arrow_download",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Documentos",
            get("XDG_DOCUMENTS_DIR", "Documentos"),
            "document",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Imágenes",
            get("XDG_PICTURES_DIR", "Imágenes"),
            "image",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Música",
            get("XDG_MUSIC_DIR", "Música"),
            "music_note_2",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Vídeos",
            get("XDG_VIDEOS_DIR", "Vídeos"),
            "video",
            PlaceKind::UserDir,
            None,
            false,
            false,
        ),
        make_place(
            "Papelera de reciclaje",
            trash_dir(),
            "delete",
            PlaceKind::Trash,
            None,
            false,
            false,
        ),
        make_place(
            "Este equipo",
            PathBuf::from("/"),
            "hard_drive",
            PlaceKind::Root,
            None,
            false,
            false,
        ),
    ];
    let mut seen_paths: Vec<PathBuf> = out.iter().map(|place| place.path.clone()).collect();
    let mut seen_devices: Vec<String> = out
        .iter()
        .filter_map(|place| place.device.clone())
        .collect();
    let gio = if include_gio {
        gio_volumes()
    } else {
        cached_gio_volumes()
    };
    for volume in gio {
        if let Some(path) = &volume.mounted_path
            && (path == Path::new("/") || seen_paths.contains(path))
        {
            continue;
        }
        if let Some(device) = &volume.device
            && seen_devices.contains(device)
        {
            continue;
        }
        let mounted = volume.mounted_path.is_some();
        let path = volume.mounted_path.clone().unwrap_or_default();
        let (free, total) = if mounted {
            match free_space(&path) {
                Some((free, total)) => (Some(free), Some(total)),
                None => (None, None),
            }
        } else {
            (None, None)
        };
        let can_unmount = mounted
            && (volume
                .device
                .as_deref()
                .is_some_and(|device| device.starts_with("/dev/"))
                || volume.activation_root.is_some());
        let can_eject =
            mounted && (volume.can_eject || volume.device.as_deref().is_some_and(removable_block));
        out.push(Place {
            label: volume.label,
            path: path.clone(),
            icon: volume.icon,
            kind: volume.kind,
            free_space: free,
            total_space: total,
            device: volume.device.clone(),
            activation_root: volume.activation_root.clone(),
            mounted,
            can_mount: volume.can_mount && !mounted,
            can_unmount,
            can_eject,
        });
        if mounted {
            seen_paths.push(path);
        }
        if let Some(device) = volume.device {
            seen_devices.push(device);
        }
    }
    for mount in mounts(&home) {
        if mount.path == Path::new("/") {
            continue;
        }
        if seen_paths.contains(&mount.path) || seen_devices.contains(&mount.device) {
            continue;
        }
        out.push(make_place(
            &mount.label,
            mount.path,
            "hard_drive",
            PlaceKind::Mount,
            Some(mount.device),
            mount.can_unmount,
            mount.can_eject,
        ));
    }
    out
}

fn user_dirs(home: &Path) -> HashMap<String, PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let content = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    parse_user_dirs(&content, home)
}

fn unescape_user_dir(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('$') => out.push('$'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_user_dirs(content: &str, home: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(value);
        let value = unescape_user_dir(value);
        let path = if let Some(rest) = value.strip_prefix("$HOME/") {
            home.join(rest)
        } else if value == "$HOME" {
            home.to_path_buf()
        } else if value.starts_with('/') {
            PathBuf::from(&value)
        } else if value.is_empty() {
            continue;
        } else {
            home.join(&value)
        };
        map.insert(key.trim().to_string(), path);
    }
    map
}

fn unescape_mount_field(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let digits = &bytes[i + 1..i + 4];
            if digits.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let value = (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0');
                out.push(value);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parent_block_name(name: &str) -> String {
    if ["loop", "ram", "zram", "sr", "fd", "nbd", "md", "dm-"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return name.to_string();
    }
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if let Some(base) = trimmed.strip_suffix('p')
        && base.chars().last().is_some_and(|c| c.is_ascii_digit())
    {
        return base.to_string();
    }
    if trimmed.is_empty() {
        name.to_string()
    } else {
        trimmed.to_string()
    }
}

fn removable_block(device: &str) -> bool {
    let Some(name) = Path::new(device).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let parent = parent_block_name(name);
    for candidate in [name, parent.as_str()] {
        let path = format!("/sys/class/block/{candidate}/removable");
        if let Ok(value) = std::fs::read_to_string(path) {
            return value.trim() == "1";
        }
    }
    false
}

fn parse_mount_entries(content: &str, home: &Path) -> Vec<MountInfo> {
    const FS_TYPES: &[&str] = &[
        "ext2", "ext3", "ext4", "btrfs", "xfs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk",
        "iso9660", "udf", "f2fs", "hfsplus",
    ];
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(device) = fields.next() else {
            continue;
        };
        let Some(mount_point) = fields.next() else {
            continue;
        };
        let Some(fs_type) = fields.next() else {
            continue;
        };
        if !FS_TYPES.contains(&fs_type) {
            continue;
        }
        let device = unescape_mount_field(device);
        let mount_point = unescape_mount_field(mount_point);
        let path = PathBuf::from(&mount_point);
        if path == home || seen.contains(&path) {
            continue;
        }
        if path != Path::new("/")
            && !mount_point.starts_with("/media/")
            && !mount_point.starts_with("/mnt/")
            && !mount_point.starts_with("/run/media/")
        {
            continue;
        }
        let label = if path == Path::new("/") {
            "Este equipo".to_string()
        } else {
            path.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| device.clone())
        };
        let can_unmount = path != Path::new("/") && device.starts_with("/dev/");
        let can_eject = can_unmount
            && (removable_block(&device)
                || mount_point.starts_with("/media/")
                || mount_point.starts_with("/run/media/")
                || mount_point.starts_with("/mnt/"));
        seen.push(path.clone());
        out.push(MountInfo {
            label,
            path,
            device,
            fs_type: fs_type.to_string(),
            can_unmount,
            can_eject,
        });
    }
    out
}

fn mounts(home: &Path) -> Vec<MountInfo> {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    parse_mount_entries(&content, home)
}

#[cfg(test)]
fn parse_mounts(content: &str, home: &Path) -> Vec<(String, PathBuf)> {
    parse_mount_entries(content, home)
        .into_iter()
        .map(|mount| (mount.label, mount.path))
        .collect()
}

fn find_mount_device(content: &str, path: &Path) -> Option<String> {
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let Some(device) = fields.next() else {
            continue;
        };
        let Some(mount_point) = fields.next() else {
            continue;
        };
        let mount_point = unescape_mount_field(mount_point);
        if Path::new(&mount_point) == path {
            return Some(unescape_mount_field(device));
        }
    }
    None
}

fn gvfs_activation_from_path(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let (scheme, rest) = name.split_once(':')?;
    let host = rest.strip_prefix("host=").unwrap_or(rest);
    if scheme.is_empty() || host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}/"))
}

pub fn unmount(path: &Path) -> Result<(), String> {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let Some(device) = find_mount_device(&content, path) else {
        let mut detail = String::new();
        let mut targets = vec![path.display().to_string()];
        if let Some(activation) = gvfs_activation_from_path(path) {
            targets.push(activation);
        }
        for target in targets {
            let gio = Command::new("gio")
                .arg("mount")
                .arg("-u")
                .arg(&target)
                .output();
            if let Ok(output) = &gio
                && output.status.success()
            {
                return Ok(());
            }
            if let Ok(output) = &gio {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if !stderr.is_empty() {
                    detail = stderr;
                }
            }
        }
        return Err(if detail.is_empty() {
            "No se encontró el punto de montaje".into()
        } else {
            format!("No se pudo desmontar la unidad: {detail}")
        });
    };
    let udisks = Command::new("udisksctl")
        .arg("unmount")
        .arg("-b")
        .arg(&device)
        .output();
    if let Ok(output) = &udisks
        && output.status.success()
    {
        return Ok(());
    }
    let fallback = Command::new("umount").arg(path).output();
    if let Ok(output) = &fallback
        && output.status.success()
    {
        return Ok(());
    }
    let mut detail = String::new();
    if let Ok(output) = &udisks {
        detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
    }
    if detail.is_empty()
        && let Ok(output) = &fallback
    {
        detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
    }
    if detail.is_empty() {
        Err("No se pudo desmontar la unidad".into())
    } else {
        Err(format!("No se pudo desmontar la unidad: {detail}"))
    }
}

pub fn eject(path: &Path) -> Result<(), String> {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let Some(device) = find_mount_device(&content, path) else {
        return unmount(path);
    };
    unmount(path)?;
    if let Some(name) = Path::new(&device).file_name().and_then(|n| n.to_str()) {
        let parent = parent_block_name(name);
        let parent_device = format!("/dev/{parent}");
        let _ = Command::new("udisksctl")
            .arg("power-off")
            .arg("-b")
            .arg(parent_device)
            .output();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xdg_user_dirs() {
        let home = Path::new("/home/spin");
        let content = r#"
# comment
XDG_DESKTOP_DIR="$HOME/Escritorio"
XDG_DOWNLOAD_DIR="$HOME/Descargas"
XDG_DOCUMENTS_DIR="/data/docs"
"#;
        let dirs = parse_user_dirs(content, home);
        assert_eq!(dirs.get("XDG_DESKTOP_DIR"), Some(&home.join("Escritorio")));
        assert_eq!(dirs.get("XDG_DOWNLOAD_DIR"), Some(&home.join("Descargas")));
        assert_eq!(
            dirs.get("XDG_DOCUMENTS_DIR"),
            Some(&PathBuf::from("/data/docs"))
        );
        assert_eq!(dirs.len(), 3);
    }

    #[test]
    fn user_dirs_handle_escapes_and_relative_paths() {
        let home = Path::new("/home/spin");
        let content = r#"
XDG_DESKTOP_DIR="$HOME/Mis \"Cosas\""
XDG_DOCUMENTS_DIR="Documentos"
XDG_MUSIC_DIR="/mnt/música"
"#;
        let dirs = parse_user_dirs(content, home);
        assert_eq!(
            dirs.get("XDG_DESKTOP_DIR"),
            Some(&home.join("Mis \"Cosas\""))
        );
        assert_eq!(
            dirs.get("XDG_DOCUMENTS_DIR"),
            Some(&home.join("Documentos"))
        );
        assert_eq!(
            dirs.get("XDG_MUSIC_DIR"),
            Some(&PathBuf::from("/mnt/música"))
        );
    }

    #[test]
    fn parses_mounts_and_skips_noise() {
        let home = Path::new("/home/spin");
        let content = r#"
/dev/sda1 / ext4 rw,relatime 0 0
proc /proc proc rw 0 0
/dev/sdb1 /media/spin/USB vfat rw 0 0
/dev/sdc1 /boot ext4 rw 0 0
/dev/sda2 /home/spin ext4 rw 0 0
/dev/sdb1 /media/spin/USB vfat rw 0 0
"#;
        let mounts = parse_mounts(content, home);
        assert_eq!(
            mounts,
            vec![
                ("Este equipo".to_string(), PathBuf::from("/")),
                ("USB".to_string(), PathBuf::from("/media/spin/USB")),
            ]
        );
    }

    #[test]
    fn mount_entries_carry_device_and_actions() {
        let home = Path::new("/home/spin");
        let content = r#"
/dev/sda1 / ext4 rw 0 0
/dev/sdb1 /media/spin/My\040USB vfat rw 0 0
/dev/sda2 /home/spin ext4 rw 0 0
/dev/sdc1 /mnt/datos ntfs3 rw 0 0
"#;
        let entries = parse_mount_entries(content, home);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].label, "Este equipo");
        assert!(!entries[0].can_unmount);
        assert!(!entries[0].can_eject);
        assert_eq!(entries[1].path, PathBuf::from("/media/spin/My USB"));
        assert_eq!(entries[1].device, "/dev/sdb1");
        assert!(entries[1].can_unmount);
        assert!(entries[1].can_eject);
        assert_eq!(entries[2].label, "datos");
        assert!(entries[2].can_unmount);
        assert!(entries[2].can_eject);
        assert_eq!(unescape_mount_field(r"/a\040b\134c"), "/a b\\c");
    }

    #[test]
    fn derives_parent_block_devices() {
        assert_eq!(parent_block_name("sda5"), "sda");
        assert_eq!(parent_block_name("sdb"), "sdb");
        assert_eq!(parent_block_name("nvme0n1p1"), "nvme0n1");
        assert_eq!(parent_block_name("mmcblk0p2"), "mmcblk0");
        assert_eq!(parent_block_name("sr0"), "sr0");
        assert_eq!(parent_block_name("loop0"), "loop0");
    }

    const GIO_SAMPLE: &str = r#"Drive(0): WDC WD5000AAKX-60U6AA0
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  ids:
   unix-device: '/dev/sda'
  themed icons:  [drive-harddisk]  [drive]
  can_eject=0
  Volume(0): Volumen de 435 GB
    Type: GProxyVolume (GProxyVolumeMonitorUDisks2)
    ids:
     class: 'device'
     unix-device: '/dev/sda4'
     uuid: '24022D98022D6FCA'
    themed icons:  [drive-harddisk]  [drive]
    can_mount=1
    can_eject=0
  Volume(1): Reservado para el sistema
    Type: GProxyVolume (GProxyVolumeMonitorUDisks2)
    ids:
     class: 'device'
     unix-device: '/dev/sda3'
     label: 'Reservado para el sistema'
    themed icons:  [drive-harddisk]  [drive]
    can_mount=1
    can_eject=0
Drive(1): hp      DVD A  DH16AESH
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  ids:
   unix-device: '/dev/sr0'
  themed icons:  [drive-optical]  [drive]
  can_eject=1
Volume(0): SAMSUNG Android
  Type: GProxyVolume (GProxyVolumeMonitorMTP)
  ids:
   unix-device: '/dev/bus/usb/004/004'
  activation_root=mtp://SAMSUNG_SAMSUNG_Android_R5CXA3JJWAP/
  themed icons:  [multimedia-player]
  can_mount=1
  can_eject=0
"#;

    #[test]
    fn parses_gio_volumes_and_unmounted_devices() {
        let volumes = parse_gio_mounts(GIO_SAMPLE, "", None);
        assert_eq!(volumes.len(), 3);
        assert_eq!(volumes[0].label, "Volumen de 435 GB");
        assert_eq!(volumes[0].device.as_deref(), Some("/dev/sda4"));
        assert_eq!(volumes[0].kind, PlaceKind::Device);
        assert!(volumes[0].can_mount);
        assert!(!volumes[0].can_eject);
        assert_eq!(volumes[0].mounted_path, None);
        assert_eq!(volumes[1].label, "Reservado para el sistema");
        assert_eq!(volumes[1].device.as_deref(), Some("/dev/sda3"));
        assert_eq!(volumes[2].label, "SAMSUNG Android");
        assert_eq!(
            volumes[2].activation_root.as_deref(),
            Some("mtp://SAMSUNG_SAMSUNG_Android_R5CXA3JJWAP/")
        );
        assert_eq!(volumes[2].kind, PlaceKind::Device);
        assert!(volumes[2].can_mount);
        assert_eq!(volumes[2].mounted_path, None);
    }

    #[test]
    fn gio_volumes_detect_block_and_gvfs_mount_points() {
        let mounts = "/dev/sda4 /media/spin/Volumen ext4 rw 0 0\n";
        let volumes = parse_gio_mounts(GIO_SAMPLE, mounts, None);
        assert_eq!(
            volumes[0].mounted_path,
            Some(PathBuf::from("/media/spin/Volumen"))
        );

        let dir = std::env::temp_dir().join(format!("fm-places-gvfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mtp = dir.join("mtp:host=SAMSUNG_SAMSUNG_Android_R5CXA3JJWAP");
        std::fs::create_dir_all(&mtp).unwrap();
        let volumes = parse_gio_mounts(GIO_SAMPLE, "", Some(&dir));
        assert_eq!(volumes[2].mounted_path, Some(mtp));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gio_parser_handles_network_volumes_and_empty_output() {
        let content = r#"Volume(0): Servidor
  Type: GProxyVolume (GProxyVolumeMonitorNetwork)
  ids:
   unix-device: 'smb://servidor/share'
  activation_root=smb://servidor/share/
  themed icons:  [folder-remote]
  can_mount=1
  can_eject=0
"#;
        let volumes = parse_gio_mounts(content, "", None);
        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].kind, PlaceKind::Network);
        assert_eq!(volumes[0].icon, "share");
        assert!(parse_gio_mounts("", "", None).is_empty());
    }

    #[test]
    fn places_include_root_and_no_duplicate_paths() {
        let list = places();
        assert!(list.iter().any(|place| {
            place.kind == PlaceKind::Root
                && place.label == "Este equipo"
                && place.path == Path::new("/")
        }));
        let mut paths: Vec<&PathBuf> = list
            .iter()
            .filter(|place| !place.path.as_os_str().is_empty())
            .map(|place| &place.path)
            .collect();
        let total = paths.len();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), total);
    }

    #[test]
    fn derives_gvfs_activation_roots_from_mount_paths() {
        assert_eq!(
            gvfs_activation_from_path(Path::new(
                "/run/user/1000/gvfs/mtp:host=SAMSUNG_SAMSUNG_Android_R5CXA3JJWAP"
            )),
            Some("mtp://SAMSUNG_SAMSUNG_Android_R5CXA3JJWAP/".into())
        );
        assert_eq!(
            gvfs_activation_from_path(Path::new("/run/user/1000/gvfs/smb:host=server")),
            Some("smb://server/".into())
        );
        assert_eq!(
            gvfs_activation_from_path(Path::new("/media/spin/USB")),
            None
        );
    }

    #[test]
    fn reports_free_space_and_finds_mount_device() {
        let dir = std::env::temp_dir();
        let (free, total) = free_space(&dir).unwrap();
        assert!(total > 0);
        assert!(free <= total);
        assert!(free_space(Path::new("/ruta/que/no/existe")).is_none());

        let content = "/dev/sda1 / ext4 rw 0 0\n/dev/sdb1 /media/spin/USB vfat rw 0 0\n";
        assert_eq!(
            find_mount_device(content, Path::new("/media/spin/USB")),
            Some("/dev/sdb1".to_string())
        );
        assert_eq!(find_mount_device(content, Path::new("/nope")), None);
    }
}
