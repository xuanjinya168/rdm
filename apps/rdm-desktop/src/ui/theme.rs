use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::App;

pub fn apply_theme(theme: &str, cx: &mut App) {
    let mode = if theme == "light" {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(mode, None, cx);
}

pub fn is_light(theme: &str) -> bool {
    theme == "light"
}
