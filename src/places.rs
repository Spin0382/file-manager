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
    #[allow(dead_code)]
    pub device: Option<String>,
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

pub fn places() -> Vec<Place> {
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
    for mount in mounts(&home) {
        if mount.path == Path::new("/") {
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

pub fn unmount(path: &Path) -> Result<(), String> {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let device = find_mount_device(&content, path)
        .ok_or_else(|| "No se encontró el punto de montaje".to_string())?;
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
    let device = find_mount_device(&content, path)
        .ok_or_else(|| "No se encontró el punto de montaje".to_string())?;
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
        assert_eq!(parent_block_name("sr0"), "sr");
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
