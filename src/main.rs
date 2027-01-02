#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod data;
mod dev_git;
mod dev_shell;
mod diagnostics;
mod store_access;
mod routing;
mod mcp;
mod mihomo;
mod model;
mod platform;
mod sync;
mod tray;
mod ui;
mod updater;

use gpui_kit::{
    AppContext, AssetSource, Bounds, Result, SharedString, TaskExt, WindowBounds, WindowOptions,
    px, size,
};
use std::borrow::Cow;
use ui::app::FlowProxyApp;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Activity,
        Check,
        Cpu,
        Download,
        File,
        Folder,
        Globe,
        Layers,
        LayoutDashboard,
        Minimize2,
        Moon,
        Plus,
        Power,
        RefreshCw,
        Settings,
        Shield,
        ShieldCheck,
        SlidersHorizontal,
        Sun,
        Trash,
        Zap
    ]
);

/// 按需图标源：仅打包应用用到的图标 + gpui-component 默认内部图标（比 AllAssets 减少 95%+ 无用 SVG）
struct FlowAssets;

impl AssetSource for FlowAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Ok(Some(data)) = ExtraIcons.load(path) {
            return Ok(Some(data));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = ExtraIcons.list(path).unwrap_or_default();
        if let Ok(defaults) = gpui_kit::assets::Assets.list(path) {
            for item in defaults {
                if !items.contains(&item) {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }
}

fn main() {
    // Allow the previous instance to close its controller and save traffic totals.
    if std::env::args().any(|a| a == "--updated") {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    // 支持 `FlowProxy-windows-x64.exe --mcp` 作为标准 MCP (stdio) 服务端运行，供 AI 客户端调用
    if std::env::args().any(|a| a == "--mcp") {
        mcp::run_stdio_server();
        return;
    }

    gpui_kit::application()
        .with_assets(FlowAssets)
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
