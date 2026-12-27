use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    Home,
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    Trash,
    Mount,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub kind: PlaceKind,
    pub label: String,
    pub path: PathBuf,
    pub icon: &'static str,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn trash_dir() -> PathBuf {
    home_dir().join(".local/share/Trash/files")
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
        Place {
            kind: PlaceKind::Home,
            label: "Inicio".into(),
            path: home.clone(),
            icon: "home",
        },
        Place {
            kind: PlaceKind::Desktop,
            label: "Escritorio".into(),
            path: get("XDG_DESKTOP_DIR", "Escritorio"),
            icon: "desktop",
        },
        Place {
            kind: PlaceKind::Downloads,
            label: "Descargas".into(),
            path: get("XDG_DOWNLOAD_DIR", "Descargas"),
            icon: "arrow_download",
        },
        Place {
            kind: PlaceKind::Documents,
            label: "Documentos".into(),
            path: get("XDG_DOCUMENTS_DIR", "Documentos"),
            icon: "document",
        },
        Place {
            kind: PlaceKind::Pictures,
            label: "Imágenes".into(),
            path: get("XDG_PICTURES_DIR", "Imágenes"),
            icon: "image",
        },
        Place {
            kind: PlaceKind::Music,
            label: "Música".into(),
            path: get("XDG_MUSIC_DIR", "Música"),
            icon: "music_note_2",
        },
        Place {
            kind: PlaceKind::Videos,
            label: "Vídeos".into(),
            path: get("XDG_VIDEOS_DIR", "Vídeos"),
            icon: "video",
        },
        Place {
            kind: PlaceKind::Trash,
            label: "Papelera".into(),
            path: trash_dir(),
            icon: "delete",
        },
    ];
    for (label, path) in mounts(&home) {
        out.push(Place {
            kind: PlaceKind::Mount,
            label,
            path,
            icon: "hard_drive",
        });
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
        let value = value.trim().trim_matches('"');
        let path = if let Some(rest) = value.strip_prefix("$HOME/") {
            home.join(rest)
        } else if value == "$HOME" {
            home.to_path_buf()
        } else if value.starts_with('/') {
            PathBuf::from(value)
        } else {
            continue;
        };
        map.insert(key.trim().to_string(), path);
    }
    map
}

fn mounts(home: &Path) -> Vec<(String, PathBuf)> {
    let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    parse_mounts(&content, home)
}

fn parse_mounts(content: &str, home: &Path) -> Vec<(String, PathBuf)> {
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
        let path = PathBuf::from(mount_point);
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
            "Sistema".to_string()
        } else {
            path.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| device.to_string())
        };
        seen.push(path.clone());
        out.push((label, path));
    }
    out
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
                ("Sistema".to_string(), PathBuf::from("/")),
                ("USB".to_string(), PathBuf::from("/media/spin/USB")),
            ]
        );
    }
}
