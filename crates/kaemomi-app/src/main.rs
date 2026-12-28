#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod file_list;
mod folder_tree;
mod main_window;
mod strings;
mod text;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_component::{Root, Theme};
use main_window::MainWindow;

fn main() {
    let path = std::env::args_os()
        .nth(1)
        .map(|arg| std::path::absolute(&arg).unwrap_or_else(|_| arg.into()));

    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            gpui_component::set_locale("ja");
            Theme::sync_system_appearance(None, cx);
            Theme::update(cx, |theme| theme.font_family = "Yu Gothic UI".into());
            folder_tree::init(cx);
            main_window::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1260.), px(720.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.), px(320.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(strings::APP_NAME.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(options, |window, cx| {
                window
                    .observe_window_appearance(|window, cx| {
                        Theme::sync_system_appearance(Some(window), cx);
                    })
                    .detach();
                let view = cx.new(|cx| {
                    let mut view = MainWindow::new(window, cx);
                    if let Some(path) = path {
                        view.open(path, window, cx);
                    }
                    view
                });
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
