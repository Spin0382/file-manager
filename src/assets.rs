use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        pub fn icon_bytes(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("icons/", $name, ".svg") => {
                    Some(include_bytes!(concat!("../assets/icons/", $name, ".svg")))
                })*
                _ => None,
            }
        }
    };
}

icons!(
    "add",
    "add_circle",
    "app_generic",
    "archive",
    "arrow_clockwise",
    "arrow_download",
    "arrow_left",
    "arrow_right",
    "arrow_sort",
    "arrow_up",
    "checkmark",
    "checkmark_circle",
    "chevron_down",
    "chevron_right",
    "chevron_up",
    "clipboard_paste",
    "code",
    "copy",
    "cut",
    "delete",
    "desktop",
    "disc",
    "dismiss",
    "document",
    "document_add",
    "document_pdf",
    "eject",
    "error_circle",
    "eye",
    "file_apk",
    "file_appimage",
    "file_archive",
    "file_audio",
    "file_code",
    "file_csv",
    "file_deb",
    "file_doc",
    "file_exe",
    "file_font",
    "file_image",
    "file_iso",
    "file_md",
    "file_pdf",
    "file_ppt",
    "file_terminal",
    "file_txt",
    "file_unknown",
    "file_video",
    "file_xls",
    "file_zip",
    "folder",
    "folder_add",
    "folder_open",
    "grid",
    "hard_drive",
    "home",
    "image",
    "info",
    "maximize",
    "more_horizontal",
    "music_note_2",
    "panel_right",
    "phone",
    "play",
    "rename",
    "search",
    "share",
    "square_multiple",
    "subtract",
    "table",
    "text_description",
    "text_font",
    "video",
    "view_list",
    "warning",
);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(icon_bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
