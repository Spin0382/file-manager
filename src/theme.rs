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
    pub bg_address_row: u32,
    pub bg_tab_active: u32,
    pub bg_content: u32,
    pub bg_sidebar: u32,
    pub bg_statusbar: u32,
    pub bg_input: u32,
    pub bg_menu: u32,
    pub bg_menu_hover: u32,
    pub bg_menu_pressed: u32,
    pub bg_sidebar_selected: u32,
    pub bg_sidebar_hover: u32,
    pub bg_sidebar_selected_hover: u32,
    pub bg_row_hover: u32,
    pub bg_selected: u32,
    pub bg_selected_inactive: u32,
    pub bg_button_hover: u32,
    pub bg_button_pressed: u32,
    pub bg_tab_hover: u32,
    pub bg_tab_pressed: u32,
    pub bg_tab_close_hover: u32,
    pub bg_crumb_hover: u32,
    pub bg_caption_hover: u32,
    pub bg_caption_pressed: u32,
    pub border_strong: u32,
    pub border_subtle: u32,
    pub border_input: u32,
    pub border_input_hover: u32,
    pub border_menu: u32,
    pub border_selected: u32,
    pub separator: u32,
    pub bottom_border_line: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub text_tertiary: u32,
    pub text_disabled: u32,
    pub accent: u32,
    pub accent_fill: u32,
    pub accent_fill_hover: u32,
    pub accent_fill_pressed: u32,
    pub accent_text: u32,
    pub icon: u32,
    pub icon_muted: u32,
    pub danger: u32,
    pub close_hover: u32,
    pub folder_back: u32,
    pub folder_front: u32,
    pub scrollbar: u32,
    pub scrollbar_hover: u32,
    pub scrim: u32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                dark: false,
                bg: 0xF3F3F3,
                bg_address_row: 0xF9F9F9,
                bg_tab_active: 0xF9F9F9,
                bg_content: 0xFFFFFF,
                bg_sidebar: 0xFFFFFF,
                bg_statusbar: 0xFFFFFF,
                bg_input: 0xFDFDFD,
                bg_menu: 0xF9F9F9,
                bg_menu_hover: 0xEFEFEF,
                bg_menu_pressed: 0xEAEAEA,
                bg_sidebar_selected: 0xD9D9D9,
                bg_sidebar_hover: 0xF0F0F0,
                bg_sidebar_selected_hover: 0xD0D0D0,
                bg_row_hover: 0xF3F3F3,
                bg_selected: 0xCCE8FF,
                bg_selected_inactive: 0xD9D9D9,
                bg_button_hover: 0xECECEC,
                bg_button_pressed: 0xDFDFDF,
                bg_tab_hover: 0xE2E2E2,
                bg_tab_pressed: 0xD5D5D5,
                bg_tab_close_hover: 0xE2E2E2,
                bg_crumb_hover: 0xECECEC,
                bg_caption_hover: 0xE9E9E9,
                bg_caption_pressed: 0xDCDCDC,
                border_strong: 0xC8C8C8,
                border_subtle: 0xE4E4E4,
                border_input: 0xE5E5E5,
                border_input_hover: 0xD0D0D0,
                border_menu: 0xE5E5E5,
                border_selected: 0x99D1FF,
                separator: 0xE5E5E5,
                bottom_border_line: 0xE5E5E5,
                text: 0x1A1A1A,
                text_secondary: 0x5D5D5D,
                text_tertiary: 0x757575,
                text_disabled: 0xA3A3A3,
                accent: 0x0078D4,
                accent_fill: 0x005A9E,
                accent_fill_hover: 0x196AA7,
                accent_fill_pressed: 0x327AB0,
                accent_text: 0xFFFFFF,
                icon: 0x1A1A1A,
                icon_muted: 0x5D5D5D,
                danger: 0xC42B1C,
                close_hover: 0xC42B1C,
                folder_back: 0xD99A2B,
                folder_front: 0xFFC83D,
                scrollbar: 0x8A8A8A,
                scrollbar_hover: 0x6E6E6E,
                scrim: 0x0000004D,
            },
            ThemeMode::Dark => Self {
                dark: true,
                bg: 0x202020,
                bg_address_row: 0x2C2C2C,
                bg_tab_active: 0x2C2C2C,
                bg_content: 0x191919,
                bg_sidebar: 0x191919,
                bg_statusbar: 0x1C1C1C,
                bg_input: 0x383838,
                bg_menu: 0x2B2B2B,
                bg_menu_hover: 0x333333,
                bg_menu_pressed: 0x2F2F2F,
                bg_sidebar_selected: 0x343434,
                bg_sidebar_hover: 0x2A2A2A,
                bg_sidebar_selected_hover: 0x3A3A3A,
                bg_row_hover: 0x242424,
                bg_selected: 0x2D2D2D,
                bg_selected_inactive: 0x333333,
                bg_button_hover: 0x282828,
                bg_button_pressed: 0x333333,
                bg_tab_hover: 0x2E2E2E,
                bg_tab_pressed: 0x383838,
                bg_tab_close_hover: 0x3E3E3E,
                bg_crumb_hover: 0x454545,
                bg_caption_hover: 0x2F2F2F,
                bg_caption_pressed: 0x383838,
                border_strong: 0x3A3A3A,
                border_subtle: 0x2F2F2F,
                border_input: 0x3A3A3A,
                border_input_hover: 0x4A4A4A,
                border_menu: 0x3B3B3B,
                border_selected: 0x5A5A5A,
                separator: 0x2B2B2B,
                bottom_border_line: 0x2B2B2B,
                text: 0xFFFFFF,
                text_secondary: 0xC5C5C5,
                text_tertiary: 0xA0A0A0,
                text_disabled: 0x6E6E6E,
                accent: 0x60CDFF,
                accent_fill: 0x76B9ED,
                accent_fill_hover: 0x6FABDA,
                accent_fill_pressed: 0x679DC6,
                accent_text: 0x000000,
                icon: 0xFFFFFF,
                icon_muted: 0xC5C5C5,
                danger: 0xFF99A4,
                close_hover: 0xC42B1C,
                folder_back: 0xC98A1E,
                folder_front: 0xF2B33D,
                scrollbar: 0x6E6E6E,
                scrollbar_hover: 0x8A8A8A,
                scrim: 0x0000004D,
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
        assert_eq!(dark.bg_address_row, 0x2C2C2C);
        assert_eq!(dark.bg_tab_active, 0x2C2C2C);
        assert_eq!(dark.bg_content, 0x191919);
        assert_eq!(dark.bg_sidebar, 0x191919);
        assert_eq!(dark.bg_statusbar, 0x1C1C1C);
        assert_eq!(dark.bg_input, 0x383838);
        assert_eq!(dark.bg_menu, 0x2B2B2B);
        assert_eq!(dark.bg_sidebar_selected, 0x343434);
        assert_eq!(dark.bg_selected, 0x2D2D2D);
        assert_eq!(dark.accent, 0x60CDFF);
        assert_eq!(dark.accent_fill, 0x76B9ED);
        assert_eq!(dark.text, 0xFFFFFF);
        assert_eq!(dark.text_secondary, 0xC5C5C5);
        assert_eq!(dark.text_disabled, 0x6E6E6E);
        assert_eq!(light.bg, 0xF3F3F3);
        assert_eq!(light.bg_address_row, 0xF9F9F9);
        assert_eq!(light.bg_content, 0xFFFFFF);
        assert_eq!(light.bg_sidebar, 0xFFFFFF);
        assert_eq!(light.bg_input, 0xFDFDFD);
        assert_eq!(light.bg_menu, 0xF9F9F9);
        assert_eq!(light.bg_sidebar_selected, 0xD9D9D9);
        assert_eq!(light.bg_selected, 0xCCE8FF);
        assert_eq!(light.accent, 0x0078D4);
        assert_eq!(light.accent_fill, 0x005A9E);
        assert_eq!(light.text, 0x1A1A1A);
        assert_eq!(light.text_secondary, 0x5D5D5D);
        assert_eq!(light.text_disabled, 0xA3A3A3);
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
