mod app;
mod archive;
mod assets;
mod bulk_rename;
mod dbus;
mod defaults;
mod file_kind;
mod fs;
mod openwith;
mod ops;
mod path_completion;
mod places;
mod props;
mod search;
mod select_pattern;
mod templates;
mod theme;
mod thumbs;
mod uca;
mod ui;
mod watch;
mod xdnd;
mod zoom;

use gpui::App;
use gpui_platform::application;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "Uso: file-manager [ruta]\n\nAbre el Explorador de archivos en la ruta indicada (o en Inicio).\nSi ya hay una instancia abierta, abre una pestaña nueva en ella."
        );
        return;
    }
    let portal_backend = args.iter().any(|arg| arg == "--portal-backend");
    let initial = if portal_backend {
        None
    } else {
        args.iter()
            .find(|arg| !arg.starts_with('-'))
            .map(|arg| resolve_cli_path(arg))
    };
    let pending: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    if let Some(path) = socket_path() {
        if let Ok(mut stream) = UnixStream::connect(&path) {
            if !portal_backend {
                let line = initial
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                let _ = writeln!(stream, "{line}");
                let _ = stream.flush();
            }
            return;
        }
        let _ = std::fs::remove_file(&path);
        if let Ok(listener) = UnixListener::bind(&path) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            let pending_bg = pending.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    let read = reader.read_line(&mut line);
                    if let Some(path) = pending_path_from_read(read, &line)
                        && let Ok(mut guard) = pending_bg.lock()
                    {
                        guard.push(path);
                    }
                }
            });
        }
    }
    tune_memory();
    let app_builder = application().with_assets(assets::Assets);
    let app_builder = if portal_backend {
        app_builder.with_quit_mode(gpui::QuitMode::Explicit)
    } else {
        app_builder
    };
    app_builder.run(move |cx: &mut App| {
        if portal_backend {
            app::init_portal_service(cx, Some(pending.clone()));
        } else {
            app::init_with_path_and_pending(cx, initial.clone(), Some(pending.clone()));
        }
        schedule_heap_trim(cx);
    });
}

fn pending_path_from_read(read: std::io::Result<usize>, line: &str) -> Option<PathBuf> {
    match read {
        Ok(n) if n > 0 => {
            let text = line.trim();
            Some(if text.is_empty() {
                places::home_dir()
            } else {
                PathBuf::from(text)
            })
        }
        _ => None,
    }
}

fn resolve_cli_path(arg: &str) -> PathBuf {
    if let Some(path) = ops::file_uri_to_path(arg.trim().trim_matches('"')) {
        return std::fs::canonicalize(&path).unwrap_or(path);
    }
    let home = places::home_dir();
    let expanded = if arg == "~" {
        home
    } else if let Some(rest) = arg.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(arg)
    };
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&expanded))
            .unwrap_or(expanded)
    };
    std::fs::canonicalize(&absolute).unwrap_or(absolute)
}

fn socket_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_dir());
    let dir = match base {
        Some(base) => base,
        None => {
            let uid = unsafe { libc::getuid() };
            let dir = std::env::temp_dir().join(format!("file-manager-{uid}"));
            let _ = std::fs::create_dir_all(&dir);
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            dir
        }
    };
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    Some(dir.join(format!("file-manager-{user}.sock")))
}

fn tune_memory() {
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 32 * 1024);
        libc::mallopt(libc::M_TOP_PAD, 0);
    }
    disable_device_select_layer();
    limit_vulkan_drivers();
}

fn schedule_heap_trim(cx: &mut App) {
    let executor = cx.background_executor();
    let timer_executor = executor.clone();
    executor
        .spawn(async move {
            timer_executor.timer(Duration::from_secs(3)).await;
            trim_heap();
            loop {
                timer_executor.timer(Duration::from_secs(30)).await;
                trim_heap();
            }
        })
        .detach();
}

fn trim_heap() {
    unsafe {
        libc::malloc_trim(0);
    }
}

fn disable_device_select_layer() {
    const LAYER: &str = "VK_LAYER_MESA_device_select";
    let current = std::env::var("VK_LOADER_LAYERS_DISABLE").unwrap_or_default();
    if current
        .split(',')
        .any(|name| name == LAYER || name == "~all~" || name == "~implicit~")
    {
        return;
    }
    let value = if current.is_empty() {
        LAYER.to_string()
    } else {
        format!("{current},{LAYER}")
    };
    unsafe {
        std::env::set_var("VK_LOADER_LAYERS_DISABLE", value);
    }
}

fn limit_vulkan_drivers() {
    if std::env::var_os("VK_DRIVER_FILES").is_some()
        || std::env::var_os("VK_ICD_FILENAMES").is_some()
    {
        return;
    }
    let Some(vendor) = boot_gpu_vendor() else {
        return;
    };
    let prefix = match vendor.as_str() {
        "0x1002" => "radeon",
        "0x8086" => "intel",
        "0x10de" => "nvidia",
        _ => return,
    };
    let Ok(entries) = std::fs::read_dir("/usr/share/vulkan/icd.d") else {
        return;
    };
    let mut icds: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "json")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(prefix)
                            && !name.contains("hasvk")
                            && !name.contains("i686")
                            && !name.contains("i386")
                    })
        })
        .collect();
    icds.sort();
    let Some(icd) = icds.first() else {
        return;
    };
    unsafe {
        std::env::set_var("VK_DRIVER_FILES", icd);
        std::env::set_var("VK_ICD_FILENAMES", icd);
    }
}

fn boot_gpu_vendor() -> Option<String> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    let mut cards: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("card") && !name.contains('-'))
        })
        .collect();
    cards.sort();
    let mut fallback = None;
    for card in cards {
        let Ok(vendor) = std::fs::read_to_string(card.join("device/vendor")) else {
            continue;
        };
        let vendor = vendor.trim().to_string();
        let boot = std::fs::read_to_string(card.join("device/boot_vga"))
            .map(|value| value.trim() == "1")
            .unwrap_or(false);
        if boot {
            return Some(vendor);
        }
        fallback.get_or_insert(vendor);
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_cli_path_decodes_file_uris() {
        assert_eq!(
            resolve_cli_path("file:///tmp/carpeta%20con%20espacios/archivo.txt"),
            PathBuf::from("/tmp/carpeta con espacios/archivo.txt")
        );
        assert_eq!(
            resolve_cli_path("file://localhost/tmp/otro%20archivo"),
            PathBuf::from("/tmp/otro archivo")
        );
        assert_eq!(
            resolve_cli_path("\"file:///tmp/%C3%B1.txt\""),
            PathBuf::from("/tmp/ñ.txt")
        );
    }

    #[test]
    fn socket_reads_ignore_probe_disconnects() {
        assert_eq!(pending_path_from_read(Ok(0), ""), None);
        assert_eq!(
            pending_path_from_read(Err(std::io::Error::other("probe")), ""),
            None
        );
        assert_eq!(
            pending_path_from_read(Ok(1), "\n"),
            Some(places::home_dir())
        );
        assert_eq!(
            pending_path_from_read(Ok(8), "/tmp/dir\n"),
            Some(PathBuf::from("/tmp/dir"))
        );
    }
}
