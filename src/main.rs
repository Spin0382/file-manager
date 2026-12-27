mod app;
mod assets;
mod fs;
mod ops;
mod places;
mod theme;
mod ui;

use gpui::App;
use gpui_platform::application;

fn main() {
    application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            app::init(cx);
        });
}
