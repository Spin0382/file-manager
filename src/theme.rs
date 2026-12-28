use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: u32,
    pub bg_content: u32,
    pub bg_sidebar: u32,
    pub bg_tab_active: u32,
    pub bg_hover: u32,
    pub bg_pressed: u32,
    pub bg_row_hover: u32,
    pub bg_selected: u32,
    pub bg_selected_hover: u32,
    pub bg_sidebar_selected: u32,
    pub bg_input: u32,
    pub bg_input_hover: u32,
    pub bg_menu: u32,
    pub bg_menu_hover: u32,
    pub border: u32,
    pub border_strong: u32,
    pub border_input: u32,
    pub border_selected: u32,
    pub separator: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub text_tertiary: u32,
    pub text_disabled: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_text: u32,
    pub icon: u32,
    pub icon_muted: u32,
    pub danger: u32,
    pub close_hover: u32,
    pub folder_back: u32,
    pub folder_front: u32,
    pub scrollbar: u32,
    pub scrollbar_hover: u32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                dark: false,
                bg: 0xF3F3F3,
                bg_content: 0xFFFFFF,
                bg_sidebar: 0xF9F9F9,
                bg_tab_active: 0xFFFFFF,
                bg_hover: 0xE9E9E9,
                bg_pressed: 0xDCDCDC,
                bg_row_hover: 0xF0F0F0,
                bg_selected: 0xCCE8FF,
                bg_selected_hover: 0xBFE0FC,
                bg_sidebar_selected: 0xE5E5E5,
                bg_input: 0xFFFFFF,
                bg_input_hover: 0xF9F9F9,
                bg_menu: 0xF9F9F9,
                bg_menu_hover: 0xEDEDED,
                border: 0xE0E0E0,
                border_strong: 0xCCCCCC,
                border_input: 0xDDDDDD,
                border_selected: 0x99D1FF,
                separator: 0xE5E5E5,
                text: 0x1A1A1A,
                text_secondary: 0x5C5C5C,
                text_tertiary: 0x8A8A8A,
                text_disabled: 0xA0A0A0,
                accent: 0x0078D4,
                accent_hover: 0x106EBE,
                accent_text: 0xFFFFFF,
                icon: 0x1A1A1A,
                icon_muted: 0x5C5C5C,
                danger: 0xC42B1C,
                close_hover: 0xC42B1C,
                folder_back: 0xD99A2B,
                folder_front: 0xFFC83D,
                scrollbar: 0x9A9A9A,
                scrollbar_hover: 0x7A7A7A,
            },
            ThemeMode::Dark => Self {
                dark: true,
                bg: 0x202020,
                bg_content: 0x202020,
                bg_sidebar: 0x202020,
                bg_tab_active: 0x2D2D2D,
                bg_hover: 0x2D2D2D,
                bg_pressed: 0x383838,
                bg_row_hover: 0x2B2B2B,
                bg_selected: 0x2D2D2D,
                bg_selected_hover: 0x333333,
                bg_sidebar_selected: 0x2D2D2D,
                bg_input: 0x2D2D2D,
                bg_input_hover: 0x333333,
                bg_menu: 0x2C2C2C,
                bg_menu_hover: 0x3A3A3A,
                border: 0x3A3A3A,
                border_strong: 0x4A4A4A,
                border_input: 0x3A3A3A,
                border_selected: 0x5A5A5A,
                separator: 0x3A3A3A,
                text: 0xFFFFFF,
                text_secondary: 0xC5C5C5,
                text_tertiary: 0x8B8B8B,
                text_disabled: 0x6E6E6E,
                accent: 0x60CDFF,
                accent_hover: 0x4CC2FF,
                accent_text: 0x000000,
                icon: 0xFFFFFF,
                icon_muted: 0xC5C5C5,
                danger: 0xFF99A4,
                close_hover: 0xC42B1C,
                folder_back: 0xC98A1E,
                folder_front: 0xF2B33D,
                scrollbar: 0x5A5A5A,
                scrollbar_hover: 0x7A7A7A,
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
    fn palettes_use_windows_11_tokens() {
        let light = Palette::for_mode(ThemeMode::Light);
        let dark = Palette::for_mode(ThemeMode::Dark);
        assert_eq!(dark.bg, 0x202020);
        assert_eq!(dark.bg_tab_active, 0x2D2D2D);
        assert_eq!(dark.bg_menu, 0x2C2C2C);
        assert_eq!(dark.accent, 0x60CDFF);
        assert_eq!(dark.text, 0xFFFFFF);
        assert_eq!(dark.text_secondary, 0xC5C5C5);
        assert_eq!(light.bg, 0xF3F3F3);
        assert_eq!(light.bg_content, 0xFFFFFF);
        assert_eq!(light.accent, 0x0078D4);
        assert_eq!(light.text, 0x1A1A1A);
        assert_eq!(light.text_secondary, 0x5C5C5C);
        assert!(dark.dark && !light.dark);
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
