//! FORJEN Desktop: the graphical control center of FORJEN. It reads and acts only through the `forjen`
//! binary's versioned documents; closing it stops nothing.

mod actions;
mod confirm;
mod hub;
mod palette;
mod shell;
mod state;
mod system;
mod ui;
#[cfg(test)]
mod ui_tests;
mod views;

use gpui_kit::*;

fn main() {
    let started = std::time::Instant::now();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        actions::bind_keys(cx);
        cx.on_action(|_: &actions::Quit, cx| cx.quit());
        cx.set_menus([Menu::new("FORJEN").items([MenuItem::action("Quit FORJEN Desktop", actions::Quit)])]);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1320.), px(860.)), cx)),
            titlebar: Some(TitlebarOptions { title: Some("FORJEN".into()), ..Default::default() }),
            window_min_size: Some(size(px(960.), px(600.))),
            app_id: Some("dev.forjen.desktop".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| shell::Shell::new(started, window, cx))).detach_and_log_err(cx);
        cx.activate(true);
    });
}
