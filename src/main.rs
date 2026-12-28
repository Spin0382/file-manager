mod app;
mod assets;
mod fs;
mod ops;
mod places;
mod theme;
mod ui;

use gpui::App;
use gpui_platform::application;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    tune_memory();
    application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            app::init(cx);
            schedule_heap_trim(cx);
        });
}

fn tune_memory() {
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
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
                    .is_some_and(|name| name.starts_with(prefix) && !name.contains("hasvk"))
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
