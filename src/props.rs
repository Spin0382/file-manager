use crate::file_kind;
use crate::fs;
use std::fs as stdfs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

#[derive(Clone, Debug, Default)]
pub struct DirStats {
    pub size: u64,
    pub files: u64,
    pub folders: u64,
    pub cancelled: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PropertyInfo {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    pub location: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub link_target: Option<PathBuf>,
    pub link_valid: bool,
    pub link_target_is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub permissions: String,
    pub permissions_octal: String,
    pub mode: u32,
    pub icon: &'static str,
    pub owner: String,
    pub owner_id: u32,
    pub group: String,
    pub group_id: u32,
    pub items: Option<u64>,
    pub files: Option<u64>,
    pub folders: Option<u64>,
}

pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    let meta = stdfs::symlink_metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            "No se pudieron cambiar los permisos: permiso denegado".to_string()
        } else {
            format!("No se pudieron cambiar los permisos: {error}")
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err("No se pueden cambiar los permisos de un acceso directo".to_string());
    }
    let permissions = stdfs::Permissions::from_mode(mode & 0o7777);
    stdfs::set_permissions(path, permissions).map_err(|error| {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            "No se pudieron cambiar los permisos: permiso denegado".to_string()
        } else {
            format!("No se pudieron cambiar los permisos: {error}")
        }
    })
}

pub fn format_permissions(mode: u32) -> String {
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut chars: Vec<char> = bits
        .iter()
        .map(|(bit, ch)| if mode & *bit != 0 { *ch } else { '-' })
        .collect();
    if mode & 0o4000 != 0 {
        chars[2] = if mode & 0o100 != 0 { 's' } else { 'S' };
    }
    if mode & 0o2000 != 0 {
        chars[5] = if mode & 0o010 != 0 { 's' } else { 'S' };
    }
    if mode & 0o1000 != 0 {
        chars[8] = if mode & 0o001 != 0 { 't' } else { 'T' };
    }
    chars.into_iter().collect()
}

fn user_name(uid: u32) -> Option<String> {
    let mut buffer = vec![0u8; 16 * 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let code = unsafe {
        libc::getpwuid_r(
            uid,
            &mut entry,
            buffer.as_mut_ptr().cast::<libc::c_char>(),
            buffer.len(),
            &mut result,
        )
    };
    if code != 0 || result.is_null() {
        return None;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

fn group_name(gid: u32) -> Option<String> {
    let mut buffer = vec![0u8; 16 * 1024];
    let mut entry: libc::group = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::group = std::ptr::null_mut();
    let code = unsafe {
        libc::getgrgid_r(
            gid,
            &mut entry,
            buffer.as_mut_ptr().cast::<libc::c_char>(),
            buffer.len(),
            &mut result,
        )
    };
    if code != 0 || result.is_null() {
        return None;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(entry.gr_name) };
    Some(name.to_string_lossy().into_owned())
}

pub fn collect(path: &Path) -> Result<PropertyInfo, String> {
    let link_meta = stdfs::symlink_metadata(path)
        .map_err(|error| format!("No se pudo leer la información: {error}"))?;
    let is_symlink = link_meta.file_type().is_symlink();
    let target_meta = if is_symlink {
        stdfs::metadata(path).ok()
    } else {
        None
    };
    let is_dir = !is_symlink && link_meta.is_dir();
    let link_valid = is_symlink && target_meta.is_some();
    let link_target_is_dir = target_meta.as_ref().is_some_and(|target| target.is_dir());
    let link_target = if is_symlink {
        stdfs::read_link(path).ok()
    } else {
        None
    };
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string());
    let location = path
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();
    let mode = link_meta.permissions().mode();
    let uid = link_meta.uid();
    let gid = link_meta.gid();
    let kind = file_kind::describe_props(
        path,
        &name,
        is_dir,
        is_symlink,
        link_valid,
        link_target.as_deref(),
        &ext,
        mode,
    );
    Ok(PropertyInfo {
        path: path.to_path_buf(),
        name,
        kind,
        location,
        is_dir,
        is_symlink,
        link_target,
        link_valid,
        link_target_is_dir,
        size: if is_dir { None } else { Some(link_meta.len()) },
        modified: link_meta.modified().ok(),
        created: link_meta.created().ok(),
        accessed: link_meta.accessed().ok(),
        permissions: format_permissions(mode),
        permissions_octal: format!("{:04o}", mode & 0o7777),
        mode: mode & 0o7777,
        icon: fs::file_icon_name(is_dir, is_symlink, &ext),
        owner: user_name(uid).unwrap_or_else(|| uid.to_string()),
        owner_id: uid,
        group: group_name(gid).unwrap_or_else(|| gid.to_string()),
        group_id: gid,
        items: None,
        files: None,
        folders: None,
    })
}

pub fn dir_stats(path: &Path, cancel: &AtomicBool) -> DirStats {
    let mut stats = DirStats::default();
    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    let mut checked: u32 = 0;
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            stats.cancelled = true;
            return stats;
        }
        let Ok(reader) = stdfs::read_dir(&dir) else {
            continue;
        };
        for item in reader.flatten() {
            checked = checked.wrapping_add(1);
            if checked.is_multiple_of(64) && cancel.load(Ordering::Relaxed) {
                stats.cancelled = true;
                return stats;
            }
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                stats.files += 1;
            } else if file_type.is_dir() {
                stats.folders += 1;
                stack.push(item.path());
            } else {
                stats.files += 1;
                if let Ok(meta) = item.metadata() {
                    stats.size = stats.size.saturating_add(meta.len());
                }
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-props-{tag}-{}", std::process::id()));
        let _ = stdfs::remove_dir_all(&dir);
        stdfs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn formats_unix_permissions() {
        assert_eq!(format_permissions(0o755), "rwxr-xr-x");
        assert_eq!(format_permissions(0o644), "rw-r--r--");
        assert_eq!(format_permissions(0o000), "---------");
        assert_eq!(format_permissions(0o4755), "rwsr-xr-x");
        assert_eq!(format_permissions(0o4644), "rwSr--r--");
        assert_eq!(format_permissions(0o2755), "rwxr-sr-x");
        assert_eq!(format_permissions(0o1777), "rwxrwxrwt");
        assert_eq!(format_permissions(0o1666), "rw-rw-rwT");
    }

    #[test]
    fn changes_permissions_with_chmod_bits() {
        let dir = temp_dir("chmod");
        let file = dir.join("script.sh");
        stdfs::write(&file, b"#!/bin/sh\n").unwrap();
        stdfs::set_permissions(&file, stdfs::Permissions::from_mode(0o664)).unwrap();
        let info = collect(&file).unwrap();
        assert_eq!(info.mode, 0o664);
        assert_eq!(info.permissions, "rw-rw-r--");
        assert_eq!(info.permissions_octal, "0664");
        assert_eq!(info.icon, "file_terminal");

        set_mode(&file, info.mode | 0o111).unwrap();
        let info = collect(&file).unwrap();
        assert_eq!(info.mode, 0o775);
        assert_eq!(info.permissions, "rwxrwxr-x");
        assert_eq!(info.permissions_octal, "0775");

        set_mode(&file, info.mode & !0o111).unwrap();
        let info = collect(&file).unwrap();
        assert_eq!(info.mode, 0o664);
        assert_eq!(info.permissions_octal, "0664");

        set_mode(&file, 0o4755).unwrap();
        let info = collect(&file).unwrap();
        assert_eq!(info.mode, 0o4755);
        assert_eq!(info.permissions, "rwsr-xr-x");

        assert!(set_mode(&dir.join("missing"), 0o644).is_err());
        let _ = stdfs::remove_dir_all(&dir);
    }

    #[test]
    fn collects_file_and_folder_properties() {
        let dir = temp_dir("collect");
        let file = dir.join("nota.txt");
        stdfs::write(&file, b"hola").unwrap();
        let info = collect(&file).unwrap();
        assert_eq!(info.name, "nota.txt");
        assert_eq!(info.kind, "documento de texto sin formato");
        assert_eq!(info.location, dir.display().to_string());
        assert!(!info.is_dir);
        assert_eq!(info.size, Some(4));
        assert_eq!(info.permissions.len(), 9);
        assert_eq!(info.permissions_octal.len(), 4);
        assert_eq!(info.mode & !0o7777, 0);
        assert_eq!(info.icon, "file_txt");
        assert!(!info.owner.is_empty());
        assert!(!info.group.is_empty());
        assert!(info.modified.is_some());

        let folder = collect(&dir).unwrap();
        assert!(folder.is_dir);
        assert_eq!(folder.size, None);
        assert_eq!(folder.kind, "carpeta");
        let _ = stdfs::remove_dir_all(&dir);
    }

    #[test]
    fn symlink_properties_report_link_and_refuse_chmod() {
        let dir = temp_dir("symlink");
        let target = dir.join("destino.txt");
        stdfs::write(&target, b"hola").unwrap();
        stdfs::set_permissions(&target, stdfs::Permissions::from_mode(0o644)).unwrap();
        let link = dir.join("enlace");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let info = collect(&link).unwrap();
        assert!(info.is_symlink);
        assert!(!info.is_dir);
        assert_eq!(info.kind, format!("enlace a {}", target.display()));
        assert_eq!(info.link_target.as_deref(), Some(target.as_path()));
        assert!(info.link_valid);
        assert!(!info.link_target_is_dir);
        assert!(set_mode(&link, 0o777).is_err());
        let target_mode = stdfs::symlink_metadata(&target)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(target_mode, 0o644);

        let broken = dir.join("enlace_roto");
        std::os::unix::fs::symlink(dir.join("no-existe"), &broken).unwrap();
        let broken_info = collect(&broken).unwrap();
        assert!(broken_info.is_symlink);
        assert_eq!(broken_info.kind, "enlace roto");
        assert!(!broken_info.link_valid);
        assert!(broken_info.link_target.is_some());
        assert!(set_mode(&broken, 0o777).is_err());

        let folder = dir.join("carpeta");
        stdfs::create_dir_all(&folder).unwrap();
        let folder_link = dir.join("enlace_carpeta");
        std::os::unix::fs::symlink(&folder, &folder_link).unwrap();
        let folder_info = collect(&folder_link).unwrap();
        assert!(folder_info.is_symlink);
        assert!(!folder_info.is_dir);
        assert_eq!(folder_info.kind, format!("enlace a {}", folder.display()));
        assert!(folder_info.link_target_is_dir);
        assert!(folder_info.link_valid);
        let _ = stdfs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_stats_counts_recursively_without_following_symlinks() {
        let dir = temp_dir("stats");
        stdfs::create_dir_all(dir.join("sub")).unwrap();
        stdfs::write(dir.join("a.txt"), b"abc").unwrap();
        stdfs::write(dir.join("sub/b.txt"), b"defg").unwrap();
        stdfs::write(dir.join("sub/c.txt"), b"12345").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("a.txt"), dir.join("link")).unwrap();
        let cancel = AtomicBool::new(false);
        let stats = dir_stats(&dir, &cancel);
        assert!(!stats.cancelled);
        assert_eq!(stats.size, 12);
        assert_eq!(stats.files, 4);
        assert_eq!(stats.folders, 1);

        let cancelled = AtomicBool::new(true);
        let stats = dir_stats(&dir, &cancelled);
        assert!(stats.cancelled);
        let _ = stdfs::remove_dir_all(&dir);
    }
}
