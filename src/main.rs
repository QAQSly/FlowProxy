#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod mihomo;
mod model;
mod platform;
mod tray;
mod ui;
mod updater;

use gpui_kit::{AppContext, Bounds, TaskExt, WindowBounds, WindowOptions, px, size};
use ui::app::FlowProxyApp;

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);

            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(820.), px(560.))),
                ..WindowOptions::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("FlowProxy");
                cx.new(|cx| FlowProxyApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
