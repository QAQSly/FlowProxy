use crate::model::ProxyMode;
use std::sync::mpsc::{self, Receiver};

#[derive(Debug, Clone, Copy)]
pub enum TrayCommand {
    ShowWindow,
    HideWindow,
    ToggleSystemProxy,
    SetMode(ProxyMode),
    Quit,
}

#[cfg(windows)]
pub fn start_system_tray() -> Receiver<TrayCommand> {
    let (tx, rx) = mpsc::channel();

    std::thread::spawn(move || {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, MSG, TranslateMessage,
        };

        let menu = Menu::new();
        let item_show = MenuItem::new("显示主窗口", true, None);
        let item_hide = MenuItem::new("隐藏到托盘", true, None);
        let item_sys = MenuItem::new("开关系统代理", true, None);
        let item_rule = MenuItem::new("规则模式", true, None);
        let item_global = MenuItem::new("全局模式", true, None);
        let item_direct = MenuItem::new("直连模式", true, None);
        let item_quit = MenuItem::new("退出 FlowProxy", true, None);

        let _ = menu.append(&item_show);
        let _ = menu.append(&item_hide);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_sys);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_rule);
        let _ = menu.append(&item_global);
        let _ = menu.append(&item_direct);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_quit);

        let icon = build_tray_icon();
        let _tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("FlowProxy")
            .with_icon(icon)
            .build();

        let id_show = item_show.id().clone();
        let id_hide = item_hide.id().clone();
        let id_sys = item_sys.id().clone();
        let id_rule = item_rule.id().clone();
        let id_global = item_global.id().clone();
        let id_direct = item_direct.id().clone();
        let id_quit = item_quit.id().clone();

        let tx_menu = tx.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            if ev.id == id_show {
                show_main_window();
                let _ = tx_menu.send(TrayCommand::ShowWindow);
            } else if ev.id == id_hide {
                hide_main_window();
                let _ = tx_menu.send(TrayCommand::HideWindow);
            } else if ev.id == id_sys {
                let _ = tx_menu.send(TrayCommand::ToggleSystemProxy);
            } else if ev.id == id_rule {
                let _ = tx_menu.send(TrayCommand::SetMode(ProxyMode::Rule));
            } else if ev.id == id_global {
                let _ = tx_menu.send(TrayCommand::SetMode(ProxyMode::Global));
            } else if ev.id == id_direct {
                let _ = tx_menu.send(TrayCommand::SetMode(ProxyMode::Direct));
            } else if ev.id == id_quit {
                let _ = tx_menu.send(TrayCommand::Quit);
            }
        }));

        let tx_click = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_main_window();
                let _ = tx_click.send(TrayCommand::ShowWindow);
            }
        }));

        // Win32 消息泵（保持系统托盘和菜单响应）
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });

    rx
}

#[cfg(windows)]
fn build_tray_icon() -> tray_icon::Icon {
    // 生成 32x32 Material Design 3 蓝紫圆角盾牌 RGBA 图标（与 app.ico 一致，零外部解码依赖）
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / size as f32;
            let fy = (y as f32 + 0.5) / size as f32;
            let dx = (fx - 0.5).abs();
            let dy = (fy - 0.5).abs();
            // 圆角矩形背景
            let corner_r = 0.22;
            let bound = 0.44 - corner_r;
            let inside_bg = if dx <= bound || dy <= bound {
                dx <= 0.44 && dy <= 0.44
            } else {
                let cx = dx - bound;
                let cy = dy - bound;
                cx * cx + cy * cy <= corner_r * corner_r
            };
            if !inside_bg {
                continue;
            }
            // 白色居中盾牌轮廓
            let in_shield = fy >= 0.22
                && fy <= 0.78
                && dx <= if fy < 0.52 {
                    0.24
                } else {
                    0.24 * (1.0 - (fy - 0.52) / 0.28).max(0.0)
                };

            let idx = (y * size + x) * 4;
            if in_shield {
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = 248;
            } else {
                let t = ((fx + fy) * 0.5).clamp(0.0, 1.0);
                rgba[idx] = (67.0 + t * 36.0) as u8;
                rgba[idx + 1] = (85.0 - t * 5.0) as u8;
                rgba[idx + 2] = (185.0 - t * 21.0) as u8;
                rgba[idx + 3] = 255;
            }
        }
    }
    tray_icon::Icon::from_rgba(rgba, size as u32, size as u32).expect("valid tray icon")
}

#[cfg(windows)]
fn find_main_hwnd() -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let title: Vec<u16> = "FlowProxy\0".encode_utf16().collect();
    unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) }
}

#[cfg(windows)]
pub fn show_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let hwnd = find_main_hwnd();
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(windows)]
pub fn hide_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    let hwnd = find_main_hwnd();
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(not(windows))]
pub fn start_system_tray() -> Receiver<TrayCommand> {
    let (_tx, rx) = mpsc::channel();
    rx
}

#[cfg(not(windows))]
pub fn hide_main_window() {}
