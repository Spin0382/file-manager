use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub bg_content: u32,
    pub bg_tab_active: u32,
    pub bg_sidebar: u32,
    pub bg_hover: u32,
    pub bg_selected: u32,
    pub bg_input: u32,
    pub bg_menu: u32,
    pub bg_menu_hover: u32,
    pub border: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub text_disabled: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub icon: u32,
    pub icon_muted: u32,
    pub danger: u32,
    pub close_hover: u32,
    pub folder_back: u32,
    pub folder_front: u32,
    pub scrollbar: u32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                bg: 0xF3F3F3,
                bg_content: 0xFFFFFF,
                bg_tab_active: 0xFFFFFF,
                bg_sidebar: 0xF3F3F3,
                bg_hover: 0xE9E9E9,
                bg_selected: 0xCCE8FF,
                bg_input: 0xFFFFFF,
                bg_menu: 0xF9F9F9,
                bg_menu_hover: 0xEDEDED,
                border: 0xE0E0E0,
                text: 0x1A1A1A,
                text_secondary: 0x5D5D5D,
                text_disabled: 0xA0A0A0,
                accent: 0x0078D4,
                accent_text: 0xFFFFFF,
                icon: 0x1A1A1A,
                icon_muted: 0x5D5D5D,
                danger: 0xC42B1C,
                close_hover: 0xC42B1C,
                folder_back: 0xD99A2B,
                folder_front: 0xFFC83D,
                scrollbar: 0x9A9A9A,
            },
            ThemeMode::Dark => Self {
                bg: 0x202020,
                bg_content: 0x202020,
                bg_tab_active: 0x2D2D2D,
                bg_sidebar: 0x202020,
                bg_hover: 0x2F2F2F,
                bg_selected: 0x1F3A5F,
                bg_input: 0x2D2D2D,
                bg_menu: 0x2C2C2C,
                bg_menu_hover: 0x3A3A3A,
                border: 0x3A3A3A,
                text: 0xFFFFFF,
                text_secondary: 0xC5C5C5,
                text_disabled: 0x7A7A7A,
                accent: 0x60CDFF,
                accent_text: 0x000000,
                icon: 0xFFFFFF,
                icon_muted: 0xC5C5C5,
                danger: 0xFF99A4,
                close_hover: 0xC42B1C,
                folder_back: 0xC98A1E,
                folder_front: 0xF2B33D,
                scrollbar: 0x5A5A5A,
            },
        }
    }
}

fn mode_from_theme_name(name: &str) -> Option<ThemeMode> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    if name.contains("dark") {
        Some(ThemeMode::Dark)
    } else {
        Some(ThemeMode::Light)
    }
}

pub fn detect_mode() -> ThemeMode {
    if let Ok(value) = std::env::var("FILE_MANAGER_THEME")
        && let Some(mode) = mode_from_theme_name(&value)
    {
        return mode;
    }
    if let Ok(output) = Command::new("xfconf-query")
        .args(["-c", "xsettings", "-p", "/Net/ThemeName"])
        .output()
        && let Some(mode) = mode_from_theme_name(&String::from_utf8_lossy(&output.stdout))
    {
        return mode;
    }
    if let Ok(theme) = std::env::var("GTK_THEME")
        && let Some(mode) = mode_from_theme_name(&theme)
    {
        return mode;
    }
    ThemeMode::Light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_differ() {
        let light = Palette::for_mode(ThemeMode::Light);
        let dark = Palette::for_mode(ThemeMode::Dark);
        assert_ne!(light.bg, dark.bg);
        assert_ne!(light.text, dark.text);
        assert_ne!(light.accent, dark.accent);
    }

    #[test]
    fn theme_names_map_to_modes() {
        assert_eq!(
            mode_from_theme_name("Orchis-Orange-Dark"),
            Some(ThemeMode::Dark)
        );
        assert_eq!(mode_from_theme_name("Adwaita"), Some(ThemeMode::Light));
        assert_eq!(mode_from_theme_name("  "), None);
    }
}
