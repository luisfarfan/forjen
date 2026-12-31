//! FORJEN Desktop: the graphical control center of FORJEN. It reads and acts only through the `forjen`
//! binary's versioned documents; closing it stops nothing.

pub mod actions;
mod appearance;
mod brand;
mod confirm;
pub mod hub;
mod palette;
pub mod shell;
pub mod state;
mod system;
mod ui;
#[cfg(test)]
mod ui_tests;
mod views;

use forjen_desktop_core::i18n::{self, tr};
use gpui_kit::*;

/// The application's menu, in the window's language.
fn set_menu(cx: &mut App) {
    cx.set_menus([Menu::new("FORJEN").items([MenuItem::action(tr("Quit FORJEN Desktop"), actions::Quit)])]);
}

/// Opens the window and runs until it is quit.
pub fn run() {
    let started = std::time::Instant::now();
    // The appearance is applied before the first frame, so the window never flashes another look; a
    // damaged settings file is reported by the hub, and the defaults are used meanwhile.
    let settings = forjen_desktop_core::settings::Settings::load(&forjen_desktop_core::settings::data_dir()).unwrap_or_default();
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        i18n::set(i18n::resolve(settings.language));
        gpui_kit::component::set_locale(i18n::lang().code());
        prism_ui::init(appearance::prism_settings(&settings), cx);
        actions::bind_keys(cx);
        cx.on_action(|_: &actions::Quit, cx| cx.quit());
        set_menu(cx);
        let mut options = prism_ui::window_options("FORJEN", size(1320., 860.), cx);
        options.window_min_size = Some(size(px(960.), px(600.)));
        options.app_id = Some("dev.forjen.desktop".into());
        prism_ui::open_window_with_options(options, cx, move |window, cx| cx.new(|cx| shell::Shell::new(started, window, cx)));
        cx.activate(true);
    });
}
