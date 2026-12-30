use crate::config::{
    app_data_dir, download_subscription, generate_runtime_config, load_settings,
    refresh_subscription, save_settings,
};
use crate::mihomo::MihomoManager;
use crate::model::{
    AppExclusionRule, AppRuleKind, AppSettings, ConnectionsSnapshot, DomainExclusionRule,
    DomainRuleKind, ExclusionMode, ExitIpInfo, LogEntry, ProxyMode, RunningProcess,
    RuntimeSnapshot, SeedColor, SiteStatus, UpdateInfo, format_bytes,
};
use crate::platform::{
    is_elevated, list_running_processes, pick_directory, pick_executable_file, pick_mihomo_binary,
    set_auto_start, set_system_proxy,
};
use crate::tray::{TrayCommand, hide_main_window, start_system_tray};
use crate::updater::{CURRENT_VERSION, check_for_updates, download_and_schedule_replace};
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{M3ButtonStyle, delay_colors, m3_badge, m3_button, m3_card, m3_switch, m3_tonal_card, nav_rail_item};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NavPage {
    Dashboard,
    Proxies,
    Connections,
    AppRules,
    Profiles,
    Logs,
    Settings,
}

pub struct FlowProxyApp {
    page: NavPage,
    settings: AppSettings,
    mihomo: MihomoManager,
    snapshot: RuntimeSnapshot,
    connections: ConnectionsSnapshot,
    auto_refresh_conns: bool,
    expanded_conn_id: Option<String>,
    conn_route_filter: u8, // 0 = 全部, 1 = 仅代理, 2 = 仅直连
    // 仪表盘实时速率与波形历史（最近 24 个采样点，单位 B/s）
    last_total_down: u64,
    last_total_up: u64,
    down_speed_bps: u64,
    up_speed_bps: u64,
    speed_history: Vec<u64>,
    // 常用网站服务状态 & 出口 IP & 版本更新
    sites: Vec<SiteStatus>,
    exit_ip: Option<ExitIpInfo>,
    available_update: Option<UpdateInfo>,
    // 日志页状态
    logs: Vec<LogEntry>,
    log_level_filter: u8, // 0=全部, 1=INFO, 2=WARN, 3=ERROR
    // 节点页搜索与排序
    sort_nodes_by_delay: bool,
    selected_group: Option<String>,
    exclusion_tab: u8, // 0 = 应用排除, 1 = 域名排除
    new_domain_kind: DomainRuleKind,
    running_processes: Vec<RunningProcess>,
    show_process_picker: bool,
    is_admin: bool,
    resolved_core: Option<std::path::PathBuf>,
    status_toast: Option<(String, bool)>, // (message, is_error)
    busy_text: Option<String>,

    // gpui-kit Input entities
    sub_name_input: Entity<InputState>,
    sub_url_input: Entity<InputState>,
    manual_app_input: Entity<InputState>,
    manual_domain_input: Entity<InputState>,
    proc_search_input: Entity<InputState>,
    conn_search_input: Entity<InputState>,
    proxy_search_input: Entity<InputState>,
    log_search_input: Entity<InputState>,
    mixed_port_input: Entity<InputState>,
    controller_port_input: Entity<InputState>,
    user_agent_input: Entity<InputState>,
}

impl FlowProxyApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = MihomoManager::ensure_embedded_core();
        let settings = load_settings();
        let mihomo = MihomoManager::new();
        let is_admin = is_elevated();

        // 同步 gpui-component 的明暗主题，保证 Input 光标与文字对比度正确
        Self::sync_kit_theme(settings.dark_mode, window, cx);

        let sub_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("订阅名称（可选，如：主用机场）"));
        let sub_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("粘贴 Clash / mihomo 订阅链接 https://..."));
        let manual_app_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入进程名（如 WeChat.exe 或 steam.exe）"));
        let manual_domain_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入域名或关键词（如 baidu.com、internal.corp）")
        });
        let proc_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索正在运行的应用或路径..."));
        let conn_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索域名、IP、进程名、规则或出站节点..."));
        let proxy_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索节点名称或地区（如 香港 / 日本 / 0.1）..."));
        let log_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索内核日志关键词..."));
        let mixed_port_str = settings.mixed_port.to_string();
        let ctrl_port_str = settings.controller_port.to_string();
        let mixed_port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("如 7897");
            s.set_value(mixed_port_str, window, cx);
            s
        });
        let controller_port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("如 9097");
            s.set_value(ctrl_port_str, window, cx);
            s
        });
        let ua_init = settings.user_agent.clone();
        let user_agent_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("默认 (clash-verge/v2.0.0 mihomo/1.19)");
            if !ua_init.is_empty() {
                s.set_value(ua_init, window, cx);
            }
            s
        });

        let resolved_core = MihomoManager::resolve_binary(&settings);

        let mut app = Self {
            page: NavPage::Dashboard,
            settings,
            mihomo,
            snapshot: RuntimeSnapshot::default(),
            connections: ConnectionsSnapshot::default(),
            auto_refresh_conns: true,
            expanded_conn_id: None,
            conn_route_filter: 0,
            last_total_down: 0,
            last_total_up: 0,
            down_speed_bps: 0,
            up_speed_bps: 0,
            speed_history: vec![0; 24],
            sites: SiteStatus::default_sites(),
            exit_ip: None,
            available_update: None,
            logs: Vec::new(),
            log_level_filter: 0,
            sort_nodes_by_delay: false,
            selected_group: None,
            exclusion_tab: 0,
            new_domain_kind: DomainRuleKind::DomainSuffix,
            running_processes: Vec::new(),
            show_process_picker: false,
            is_admin,
            resolved_core,
            status_toast: None,
            busy_text: None,
            sub_name_input,
            sub_url_input,
            manual_app_input,
            manual_domain_input,
            proc_search_input,
            conn_search_input,
            proxy_search_input,
            log_search_input,
            mixed_port_input,
            controller_port_input,
            user_agent_input,
        };

        // 如果系统里已有正在运行的 mihomo 控制器，启动时自动读取一次快照
        app.refresh_snapshot_async(cx);
        // 后台轻量化定时轮询：仅在「仪表盘/请求/日志」页按需刷新
        app.start_connections_poller(cx);
        // 启动 Windows 系统托盘并监听菜单指令
        app.start_tray_listener(cx);
        // 启动后延迟静默检查更新与订阅定时自动更新
        app.start_background_maintenance(cx);
        app
    }

    fn sync_kit_theme(dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
    }

    fn palette(&self) -> M3Palette {
        M3Palette::from_seed(self.settings.seed_color, self.settings.dark_mode)
    }

    fn persist(&mut self) {
        if let Err(e) = save_settings(&self.settings) {
            self.set_toast(format!("保存配置失败: {}", e), true);
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_toast = Some((msg.into(), is_error));
    }

    fn start_tray_listener(&mut self, cx: &mut Context<Self>) {
        let rx = start_system_tray();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(150)).await;
                while let Ok(cmd) = rx.try_recv() {
                    let _ = this.update(cx, |app, cx| match cmd {
                        TrayCommand::ShowWindow | TrayCommand::HideWindow => {}
                        TrayCommand::ToggleSystemProxy => app.toggle_system_proxy(cx),
                        TrayCommand::SetMode(m) => app.switch_proxy_mode(m, cx),
                        TrayCommand::Quit => {
                            if app.settings.system_proxy {
                                let _ = set_system_proxy(
                                    false,
                                    app.settings.mixed_port,
                                    &app.settings.bypass_domains,
                                );
                            }
                            app.mihomo.stop();
                            std::process::exit(0);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn start_background_maintenance(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            // 启动 5 秒后静默检查一次新版本
            bg.timer(std::time::Duration::from_secs(5)).await;
            let info = this
                .update(cx, |app, _| (app.settings.mixed_port, app.snapshot.core_running))
                .ok();
            if let Some((port, running)) = info {
                if let Ok(Some(upd)) = bg
                    .spawn(async move { check_for_updates(port, running) })
                    .await
                {
                    let _ = this.update(cx, |app, cx| {
                        app.available_update = Some(upd);
                        cx.notify();
                    });
                }
            }

            // 每 10 分钟检查一次是否需要自动静默更新当前订阅
            loop {
                bg.timer(std::time::Duration::from_secs(600)).await;
                let task = this
                    .update(cx, |app, _| {
                        let hours = app.settings.sub_auto_update_hours;
                        if hours == 0 {
                            return None;
                        }
                        let active_id = app.settings.active_profile_id.as_ref()?;
                        let prof = app.settings.profiles.iter().find(|p| &p.id == active_id)?;
                        let now_ts = chrono::Local::now().timestamp();
                        if now_ts - prof.updated_timestamp >= (hours as i64) * 3600 {
                            Some((
                                prof.clone(),
                                app.settings.user_agent.clone(),
                                app.settings.verify_tls,
                            ))
                        } else {
                            None
                        }
                    })
                    .ok()
                    .flatten();

                if let Some((prof, ua, verify_tls)) = task {
                    let res = bg
                        .spawn(async move { refresh_subscription(&prof, &ua, verify_tls) })
                        .await;
                    if let Ok(updated) = res {
                        let _ = this.update(cx, |app, cx| {
                            if let Some(slot) = app
                                .settings
                                .profiles
                                .iter_mut()
                                .find(|x| x.id == updated.id)
                            {
                                *slot = updated;
                            }
                            app.reload_or_save_runtime("已自动更新当前订阅", cx);
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn check_updates_manual(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.mixed_port;
        let running = self.snapshot.core_running;
        self.busy_text = Some("正在检查 GitHub 最新版本...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { check_for_updates(port, running) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok(Some(upd)) => {
                        let ver = upd.latest_version.clone();
                        app.available_update = Some(upd);
                        app.set_toast(format!("发现新版本 {}，可一键自动更新", ver), false);
                    }
                    Ok(None) => {
                        app.available_update = None;
                        app.set_toast(format!("当前 v{} 已是最新版本", CURRENT_VERSION), false);
                    }
                    Err(e) => app.set_toast(format!("{}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn trigger_self_update(&mut self, download_url: String, cx: &mut Context<Self>) {
        let port = self.settings.mixed_port;
        let running = self.snapshot.core_running;
        self.busy_text = Some("正在下载新版本并准备原地更新重启...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { download_and_schedule_replace(&download_url, port, running) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok(()) => {
                        if app.settings.system_proxy {
                            let _ = set_system_proxy(
                                false,
                                app.settings.mixed_port,
                                &app.settings.bypass_domains,
                            );
                        }
                        app.mihomo.stop();
                        std::process::exit(0);
                    }
                    Err(e) => {
                        app.set_toast(format!("自动更新失败: {}", e), true);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn start_connections_poller(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(1200)).await;
                let poll_info = this
                    .update(cx, |app, _| {
                        let need_conns = app.snapshot.core_running
                            && (app.page == NavPage::Dashboard
                                || (app.page == NavPage::Connections && app.auto_refresh_conns));
                        let need_logs = app.page == NavPage::Logs;
                        (
                            need_conns.then_some(app.settings.controller_port),
                            need_logs,
                        )
                    })
                    .ok();

                let Some((port_opt, need_logs)) = poll_info else {
                    continue;
                };

                if let Some(port) = port_opt {
                    let res = bg
                        .spawn(async move { MihomoManager::fetch_connections(port) })
                        .await;
                    if let Ok(conns) = res {
                        let _ = this.update(cx, |app, cx| {
                            let down_delta = conns.download_total.saturating_sub(app.last_total_down);
                            let up_delta = conns.upload_total.saturating_sub(app.last_total_up);
                            if app.last_total_down > 0 || app.last_total_up > 0 {
                                app.down_speed_bps = (down_delta * 1000) / 1200;
                                app.up_speed_bps = (up_delta * 1000) / 1200;
                            } else {
                                app.down_speed_bps = 0;
                                app.up_speed_bps = 0;
                            }
                            app.last_total_down = conns.download_total;
                            app.last_total_up = conns.upload_total;
                            if app.speed_history.len() >= 24 {
                                app.speed_history.remove(0);
                            }
                            app.speed_history.push(app.down_speed_bps + app.up_speed_bps);
                            app.connections = conns;
                            cx.notify();
                        });
                    }
                }

                if need_logs {
                    let logs = bg
                        .spawn(async move { MihomoManager::read_recent_logs(200) })
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        app.logs = logs;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn check_all_sites(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.mixed_port;
        let use_proxy = self.snapshot.core_running;
        let sites = SiteStatus::default_sites();
        self.busy_text = Some("正在并发检测常用网站服务状态...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let results = bg
                .spawn(async move {
                    MihomoManager::check_sites_connectivity(port, use_proxy, sites)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                let ok_cnt = results.iter().filter(|s| s.ok == Some(true)).count();
                app.sites = results;
                app.set_toast(
                    format!("常用网站检测完成：{}/{} 可正常访问", ok_cnt, app.sites.len()),
                    false,
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn check_exit_ip(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.mixed_port;
        let use_proxy = self.snapshot.core_running;
        self.busy_text = Some("正在查询当前出口 IP...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { MihomoManager::fetch_exit_ip(port, use_proxy) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok(info) => {
                        app.exit_ip = Some(info);
                        app.set_toast("出口 IP 检测完成", false);
                    }
                    Err(e) => app.set_toast(format!("出口 IP 检测失败: {}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_logs_async(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let logs = bg
                .spawn(async move { MihomoManager::read_recent_logs(200) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.logs = logs;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_connections_async(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { MihomoManager::fetch_connections(port) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(conns) => app.connections = conns,
                    Err(_) => app.connections = ConnectionsSnapshot::default(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_single_connection(&mut self, id: String, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    MihomoManager::close_connection(port, &id)?;
                    MihomoManager::fetch_connections(port)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(conns) => {
                        app.connections = conns;
                        app.set_toast("已断开该条连接", false);
                    }
                    Err(e) => app.set_toast(format!("{}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_all_connections(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    MihomoManager::close_all_connections(port)?;
                    MihomoManager::fetch_connections(port)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(conns) => {
                        app.connections = conns;
                        app.set_toast("已断开全部活跃连接", false);
                    }
                    Err(e) => app.set_toast(format!("{}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_snapshot_async(&mut self, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let snap = bg
                .spawn(async move { MihomoManager::fetch_snapshot(port) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.selected_group.is_none() {
                    app.selected_group = snap.groups.first().map(|g| g.name.clone());
                } else if let Some(sel) = &app.selected_group {
                    if !snap.groups.iter().any(|g| &g.name == sel) {
                        app.selected_group = snap.groups.first().map(|g| g.name.clone());
                    }
                }
                app.snapshot = snap;
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_core(&mut self, cx: &mut Context<Self>) {
        if self.snapshot.core_running || self.mihomo.is_child_running() {
            // 停止内核时自动关闭系统代理，防止断网
            if self.settings.system_proxy {
                let _ = set_system_proxy(false, self.settings.mixed_port, &self.settings.bypass_domains);
                self.settings.system_proxy = false;
                self.persist();
            }
            self.mihomo.stop();
            self.snapshot = RuntimeSnapshot::default();
            self.set_toast("代理内核已停止，系统代理已安全关闭", false);
            cx.notify();
        } else {
            let settings = self.settings.clone();
            let mihomo = self.mihomo.clone();
            let bg = cx.background_executor().clone();
            self.busy_text = Some("正在启动 mihomo 内核...".to_string());
            cx.notify();

            cx.spawn(async move |this, cx| {
                let res = bg
                    .spawn(async move {
                        mihomo.start(&settings)?;
                        // 最多等待 15 秒（首次启动 mihomo 可能需要下载 country.mmdb），每 300ms 轮询一次
                        for _ in 0..50 {
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
                            if snap.core_running {
                                return Ok::<RuntimeSnapshot, anyhow::Error>(snap);
                            }
                            if !mihomo.is_child_running() {
                                let detail = MihomoManager::read_last_log_line()
                                    .unwrap_or_else(|| "内核进程已提前退出".to_string());
                                return Err(anyhow::anyhow!("内核启动失败: {}", detail));
                            }
                        }
                        let detail = MihomoManager::read_last_log_line().unwrap_or_else(|| {
                            "控制端口响应超时（可能仍在下载 GeoIP 数据）".to_string()
                        });
                        Err(anyhow::anyhow!("等待超时: {}", detail))
                    })
                    .await;

                let _ = this.update(cx, |app, cx| {
                    app.busy_text = None;
                    match res {
                        Ok(snap) => {
                            if app.selected_group.is_none() {
                                app.selected_group = snap.groups.first().map(|g| g.name.clone());
                            }
                            app.snapshot = snap;
                            if app.snapshot.core_running {
                                app.set_toast("mihomo 内核启动成功", false);
                            } else {
                                app.set_toast(
                                    "内核进程已拉起，但尚未响应控制端口，请检查订阅配置或端口占用",
                                    true,
                                );
                            }
                        }
                        Err(e) => {
                            app.set_toast(format!("{}", e), true);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn reload_or_save_runtime(&mut self, toast_msg: &'static str, cx: &mut Context<Self>) {
        self.persist();
        let settings = self.settings.clone();
        let mihomo = self.mihomo.clone();
        let running = self.snapshot.core_running;
        let bg = cx.background_executor().clone();

        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    if running {
                        mihomo.reload_config(&settings)?;
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        Ok::<Option<RuntimeSnapshot>, anyhow::Error>(Some(
                            MihomoManager::fetch_snapshot(settings.controller_port),
                        ))
                    } else {
                        generate_runtime_config(&settings)?;
                        Ok(None)
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(Some(snap)) => {
                        app.snapshot = snap;
                        app.set_toast(format!("{}（已热重载生效）", toast_msg), false);
                    }
                    Ok(None) => {
                        app.set_toast(format!("{}（启动内核后自动生效）", toast_msg), false);
                    }
                    Err(e) => {
                        app.set_toast(format!("规则应用失败: {}", e), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_system_proxy(&mut self, cx: &mut Context<Self>) {
        let next = !self.settings.system_proxy;
        match set_system_proxy(next, self.settings.mixed_port, &self.settings.bypass_domains) {
            Ok(()) => {
                self.settings.system_proxy = next;
                self.persist();
                self.set_toast(
                    if next {
                        format!("系统代理已开启 (127.0.0.1:{})", self.settings.mixed_port)
                    } else {
                        "系统代理已关闭".to_string()
                    },
                    false,
                );
            }
            Err(e) => {
                self.set_toast(format!("设置系统代理失败: {}", e), true);
            }
        }
        cx.notify();
    }

    fn toggle_tun_mode(&mut self, cx: &mut Context<Self>) {
        let next = !self.settings.tun_enabled;
        if next && !self.is_admin {
            self.set_toast(
                "TUN 虚拟网卡需要管理员权限，请以「管理员身份运行」本程序后再开启",
                true,
            );
            cx.notify();
            return;
        }
        self.settings.tun_enabled = next;
        self.reload_or_save_runtime(
            if next {
                "TUN 虚拟网卡模式已开启"
            } else {
                "TUN 虚拟网卡模式已关闭"
            },
            cx,
        );
    }

    fn switch_proxy_mode(&mut self, mode: ProxyMode, cx: &mut Context<Self>) {
        self.settings.proxy_mode = mode;
        self.persist();
        let port = self.settings.controller_port;
        let running = self.snapshot.core_running;

        if running {
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let res = bg
                    .spawn(async move { MihomoManager::set_mode(port, mode) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    match res {
                        Ok(()) => app.set_toast(format!("已切换至{}", mode.label()), false),
                        Err(e) => app.set_toast(format!("{}", e), true),
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            self.set_toast(format!("已设为{}", mode.label()), false);
            cx.notify();
        }
    }

    fn select_node(&mut self, group: String, node: String, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    MihomoManager::select_proxy(port, &group, &node)?;
                    Ok::<RuntimeSnapshot, anyhow::Error>(MihomoManager::fetch_snapshot(port))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(snap) => {
                        app.snapshot = snap;
                        app.set_toast("已切换节点", false);
                    }
                    Err(e) => app.set_toast(format!("{}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn test_group_delays(&mut self, group_name: String, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let node_names: Vec<String> = self
            .snapshot
            .groups
            .iter()
            .find(|g| g.name == group_name)
            .map(|g| g.all.clone())
            .unwrap_or_default();

        if node_names.is_empty() {
            return;
        }

        self.busy_text = Some(format!("正在测速 ({} 个节点)...", node_names.len()));
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let snap = bg
                .spawn(async move {
                    // 并发测速（最多 8 个线程）
                    let chunks = node_names.chunks(8);
                    for chunk in chunks {
                        let mut handles = Vec::new();
                        for name in chunk {
                            let n = name.clone();
                            handles.push(std::thread::spawn(move || {
                                let _ = MihomoManager::test_node_delay(port, &n);
                            }));
                        }
                        for h in handles {
                            let _ = h.join();
                        }
                    }
                    MihomoManager::fetch_snapshot(port)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                app.snapshot = snap;
                app.set_toast("延迟测速完成", false);
                cx.notify();
            });
        })
        .detach();
    }

    fn import_subscription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.sub_name_input.read(cx).value().to_string();
        let url = self.sub_url_input.read(cx).value().to_string();
        if url.trim().is_empty() {
            self.set_toast("请先粘贴订阅链接", true);
            cx.notify();
            return;
        }

        self.busy_text = Some("正在拉取订阅链接...".to_string());
        self.sub_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.sub_url_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();

        let ua = self.settings.user_agent.clone();
        let verify_tls = self.settings.verify_tls;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { download_subscription(&name, &url, &ua, verify_tls) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok(item) => {
                        let id = item.id.clone();
                        let count = item.node_count;
                        app.settings.profiles.insert(0, item);
                        app.settings.active_profile_id = Some(id);
                        app.reload_or_save_runtime("订阅导入成功", cx);
                        app.set_toast(format!("订阅导入成功，共解析 {} 个节点", count), false);
                    }
                    Err(e) => {
                        app.set_toast(format!("{}", e), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_app_rule(&mut self, name: String, pattern: String, kind: AppRuleKind, note: String, cx: &mut Context<Self>) {
        let normalized = pattern.trim().to_lowercase();
        if normalized.is_empty() {
            return;
        }
        if self
            .settings
            .app_exclusions
            .iter()
            .any(|r| r.pattern.to_lowercase() == normalized && r.kind == kind)
        {
            self.set_toast(format!("{} 已在排除列表中", pattern), false);
            cx.notify();
            return;
        }

        self.settings.app_exclusions.insert(
            0,
            AppExclusionRule {
                id: Uuid::new_v4().to_string(),
                name,
                pattern: pattern.trim().to_string(),
                kind,
                enabled: true,
                note,
            },
        );
        self.reload_or_save_runtime("已添加应用排除规则", cx);
    }

    fn add_domain_rule(
        &mut self,
        pattern: String,
        kind: DomainRuleKind,
        note: String,
        cx: &mut Context<Self>,
    ) {
        let cleaned = pattern
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if cleaned.is_empty() {
            return;
        }
        if self
            .settings
            .domain_exclusions
            .iter()
            .any(|r| r.pattern.to_lowercase() == cleaned && r.kind == kind)
        {
            self.set_toast(format!("{} 已在域名排除列表中", cleaned), false);
            cx.notify();
            return;
        }

        self.settings.domain_exclusions.insert(
            0,
            DomainExclusionRule {
                id: Uuid::new_v4().to_string(),
                pattern: cleaned,
                kind,
                enabled: true,
                note,
            },
        );
        self.reload_or_save_runtime("已添加域名排除规则", cx);
    }

    fn scan_running_processes(&mut self, cx: &mut Context<Self>) {
        self.show_process_picker = true;
        self.busy_text = Some("正在扫描运行中的应用程序...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let procs = bg.spawn(async move { list_running_processes() }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                app.running_processes = procs;
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_exe_and_add(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let picked = bg.spawn(async move { pick_executable_file() }).await;
            if let Some(path) = picked {
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "自定义应用".to_string());
                let full_path = path.to_string_lossy().to_string();
                let _ = this.update(cx, |app, cx| {
                    app.add_app_rule(
                        name,
                        full_path,
                        AppRuleKind::ProcessPath,
                        "通过文件选择添加".to_string(),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn pick_dir_and_add(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let picked = bg.spawn(async move { pick_directory() }).await;
            if let Some(path) = picked {
                let name = path
                    .file_name()
                    .map(|s| format!("目录: {}", s.to_string_lossy()))
                    .unwrap_or_else(|| "自定义目录".to_string());
                let full_path = path.to_string_lossy().to_string();
                let _ = this.update(cx, |app, cx| {
                    app.add_app_rule(
                        name,
                        full_path,
                        AppRuleKind::Directory,
                        "排除该目录下所有可执行程序".to_string(),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn pick_mihomo_path(&mut self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let picked = bg.spawn(async move { pick_mihomo_binary() }).await;
            if let Some(path) = picked {
                let path_str = path.to_string_lossy().to_string();
                let _ = this.update(cx, |app, cx| {
                    app.settings.mihomo_path = path_str;
                    app.resolved_core = MihomoManager::resolve_binary(&app.settings);
                    app.persist();
                    app.set_toast("已更新 mihomo 内核路径", false);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_port_settings(&mut self, cx: &mut Context<Self>) {
        let mixed_raw = self.mixed_port_input.read(cx).value().trim().to_string();
        let ctrl_raw = self
            .controller_port_input
            .read(cx)
            .value()
            .trim()
            .to_string();

        let mixed_port: u16 = match mixed_raw.parse() {
            Ok(p) if p >= 1024 => p,
            _ => {
                self.set_toast("混合代理端口必须是 1024~65535 之间的数字", true);
                cx.notify();
                return;
            }
        };
        let controller_port: u16 = match ctrl_raw.parse() {
            Ok(p) if p >= 1024 => p,
            _ => {
                self.set_toast("控制 API 端口必须是 1024~65535 之间的数字", true);
                cx.notify();
                return;
            }
        };
        if mixed_port == controller_port {
            self.set_toast("混合代理端口和控制 API 端口不能相同", true);
            cx.notify();
            return;
        }

        self.settings.mixed_port = mixed_port;
        self.settings.controller_port = controller_port;
        self.persist();

        // 如果系统代理处于开启状态，同步更新 Windows 注册表端口
        if self.settings.system_proxy {
            let _ = set_system_proxy(true, mixed_port, &self.settings.bypass_domains);
        }

        if self.snapshot.core_running {
            self.set_toast("端口已保存，请停止并重新启动内核以应用新端口", false);
        } else {
            self.set_toast(
                format!("端口已保存（代理 {} / 控制 {}）", mixed_port, controller_port),
                false,
            );
        }
        cx.notify();
    }

    fn download_mihomo_core(&mut self, cx: &mut Context<Self>) {
        self.busy_text = Some("正在从 GitHub 下载最新 mihomo 内核...".to_string());
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move { MihomoManager::download_latest_core() })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok((path, tag)) => {
                        app.settings.mihomo_path = path.to_string_lossy().to_string();
                        app.resolved_core = MihomoManager::resolve_binary(&app.settings);
                        app.persist();
                        app.set_toast(format!("mihomo {} 下载并安装成功", tag), false);
                    }
                    Err(e) => {
                        app.set_toast(format!("下载内核失败: {}", e), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ==================== 页面渲染 ====================

    fn render_nav_rail(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled_exclusions = self
            .settings
            .app_exclusions
            .iter()
            .filter(|r| r.enabled)
            .count()
            + self
                .settings
                .domain_exclusions
                .iter()
                .filter(|r| r.enabled)
                .count();
        let is_running = self.snapshot.core_running;

        div()
            .w(px(88.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface_container_low)
            .border_r_1()
            .border_color(p.outline_variant.opacity(0.35))
            .py(px(14.))
            .px(px(6.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            // 顶部品牌标识（固定不滚动）
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(44.))
                    .rounded(px(14.))
                    .bg(p.primary_container)
                    .text_color(p.on_primary_container)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(20.))
                    .child(IconName::Shield),
            )
            // 中间导航菜单列表（支持窗口变矮时丝滑上下滚动）
            .child(
                div()
                    .id("nav-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        nav_rail_item(
                            "nav-dashboard",
                            "仪表盘",
                            IconName::LayoutDashboard,
                            self.page == NavPage::Dashboard,
                            None,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Dashboard;
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-proxies",
                            "节点",
                            IconName::Globe,
                            self.page == NavPage::Proxies,
                            None,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Proxies;
                            this.refresh_snapshot_async(cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-connections",
                            "请求",
                            IconName::Activity,
                            self.page == NavPage::Connections,
                            if self.snapshot.core_running && !self.connections.connections.is_empty()
                            {
                                Some(self.connections.connections.len())
                            } else {
                                None
                            },
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Connections;
                            this.refresh_connections_async(cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-apprules",
                            "排除规则",
                            IconName::ShieldCheck,
                            self.page == NavPage::AppRules,
                            Some(enabled_exclusions),
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::AppRules;
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-profiles",
                            "订阅",
                            IconName::Layers,
                            self.page == NavPage::Profiles,
                            None,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Profiles;
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-logs",
                            "日志",
                            IconName::File,
                            self.page == NavPage::Logs,
                            None,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Logs;
                            this.refresh_logs_async(cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        nav_rail_item(
                            "nav-settings",
                            "设置",
                            IconName::Settings,
                            self.page == NavPage::Settings,
                            None,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = NavPage::Settings;
                            cx.notify();
                        })),
                    ),
            )
            // 底部快捷控制：隐藏到托盘 + 明暗主题 + 内核电源按钮（固定不滚动）
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(p.outline_variant.opacity(0.3))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("quick-hide-tray")
                            .cursor_pointer()
                            .size(px(36.))
                            .rounded_full()
                            .bg(p.surface_container_high)
                            .text_color(p.on_surface_variant)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(15.))
                            .child(IconName::Minimize2)
                            .on_click(cx.listener(|_, _, _, _| {
                                hide_main_window();
                            })),
                    )
                    .child(
                        div()
                            .id("quick-theme-toggle")
                            .cursor_pointer()
                            .size(px(36.))
                            .rounded_full()
                            .bg(p.surface_container_high)
                            .text_color(p.on_surface_variant)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(15.))
                            .child(if self.settings.dark_mode {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.settings.dark_mode = !this.settings.dark_mode;
                                Self::sync_kit_theme(this.settings.dark_mode, window, cx);
                                this.persist();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("quick-power-btn")
                            .cursor_pointer()
                            .size(px(44.))
                            .rounded(px(14.))
                            .bg(if is_running { p.success_container } else { p.primary })
                            .text_color(if is_running { p.success } else { p.on_primary })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(18.))
                            .child(IconName::Power)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_core(cx);
                            })),
                    ),
            )
    }

    fn render_dashboard(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = self.snapshot.core_running;
        let active_profile_name = self
            .settings
            .active_profile_id
            .as_ref()
            .and_then(|id| self.settings.profiles.iter().find(|pr| &pr.id == id))
            .map(|pr| pr.name.clone())
            .unwrap_or_else(|| "未选择订阅（请前往「订阅」页导入）".to_string());

        let enabled_rules: Vec<&AppExclusionRule> = self
            .settings
            .app_exclusions
            .iter()
            .filter(|r| r.enabled)
            .collect();

        let core_found = self.resolved_core.is_some();

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            // 顶部 Hero 运行状态卡
            .child(
                div()
                    .rounded(px(24.))
                    .bg(if is_running {
                        p.primary_container
                    } else {
                        p.surface_container_low
                    })
                    .p(px(24.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .size(px(10.))
                                            .rounded_full()
                                            .bg(if is_running { p.success } else { p.outline }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(22.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(if is_running {
                                                p.on_primary_container
                                            } else {
                                                p.on_surface
                                            })
                                            .child(if is_running {
                                                "代理服务运行中"
                                            } else {
                                                "代理服务未启动"
                                            }),
                                    )
                                    .when(is_running, |el| {
                                        el.child(m3_badge(
                                            self.snapshot.core_version.clone(),
                                            p.surface_container_lowest.opacity(0.85),
                                            p.on_surface,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(if is_running {
                                        p.on_primary_container.opacity(0.85)
                                    } else {
                                        p.on_surface_variant
                                    })
                                    .child(format!("当前订阅：{}", active_profile_name)),
                            )
                            .when(!core_found, |el| {
                                el.child(
                                    div()
                                        .mt(px(4.))
                                        .text_size(px(12.))
                                        .text_color(p.error)
                                        .child("提示：尚未检测到 mihomo.exe，请先前往「设置」指定内核路径"),
                                )
                            }),
                    )
                    .child(
                        m3_button(
                            "dash-toggle-core",
                            if is_running { "停止服务" } else { "启动服务" },
                            Some(IconName::Power),
                            if is_running {
                                M3ButtonStyle::Danger
                            } else {
                                M3ButtonStyle::Filled
                            },
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_core(cx);
                        })),
                    ),
            )
            // 实时速率波形图 + 出口 IP 检测（仪表盘核心双列卡片）
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    // 左卡：实时网速 + 24 秒波形柱状图
                    .child({
                        let max_val = self
                            .speed_history
                            .iter()
                            .copied()
                            .max()
                            .unwrap_or(1)
                            .max(1024);
                        m3_card(p)
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("实时流量与速率"),
                                    )
                                    .child(m3_badge(
                                        format!("{} 活跃连接", self.connections.connections.len()),
                                        p.surface_container_low,
                                        p.on_surface_variant,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(16.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.primary)
                                            .child(format!("↓ {}/s", format_bytes(self.down_speed_bps))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(p.on_surface_variant)
                                            .child(format!("↑ {}/s", format_bytes(self.up_speed_bps))),
                                    ),
                            )
                            // 24 根 M3 圆角波形柱
                            .child(
                                div()
                                    .h(px(48.))
                                    .w_full()
                                    .flex()
                                    .items_end()
                                    .gap(px(4.))
                                    .children(self.speed_history.iter().map(|&v| {
                                        let ratio = (v as f32 / max_val as f32).clamp(0.08, 1.0);
                                        let bar_h = 44.0 * ratio;
                                        div()
                                            .flex_1()
                                            .h(px(bar_h))
                                            .rounded(px(4.))
                                            .bg(if v > 0 {
                                                p.primary.opacity(0.75)
                                            } else {
                                                p.surface_container_high
                                            })
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.on_surface_variant)
                                    .child(format!(
                                        "累计下载 {}  ·  累计上传 {}",
                                        format_bytes(self.connections.download_total),
                                        format_bytes(self.connections.upload_total)
                                    )),
                            )
                    })
                    // 右卡：出口 IP 与节点归属地检测
                    .child(
                        m3_card(p)
                            .w(px(320.))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("出口 IP 检测"),
                                    )
                                    .child(
                                        m3_button(
                                            "btn-check-ip",
                                            "检测",
                                            Some(IconName::RefreshCw),
                                            M3ButtonStyle::Tonal,
                                            p,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_exit_ip(cx);
                                        })),
                                    ),
                            )
                            .child(match &self.exit_ip {
                                Some(info) => div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child(info.ip.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.primary)
                                            .child(info.location.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .truncate()
                                            .child(info.isp.clone()),
                                    )
                                    .into_any_element(),
                                None => div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("点击「检测」通过当前代理通道查询真实出口 IP 与归属地")
                                    .into_any_element(),
                            }),
                    ),
            )
            // 常用网站服务状态检测卡片
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("常用网站服务状态"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("通过当前代理端口并发探测主流网站连通性与响应延迟"),
                                    ),
                            )
                            .child(
                                m3_button(
                                    "btn-check-sites",
                                    "一键检测",
                                    Some(IconName::Zap),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.check_all_sites(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.))
                            .children(self.sites.iter().map(|site| {
                                let (dot_color, badge_txt, badge_bg, badge_fg) = match site.ok {
                                    Some(true) => {
                                        let ms = site.latency_ms.unwrap_or(0);
                                        (
                                            p.success,
                                            format!("{} ms", ms),
                                            p.success_container,
                                            p.success,
                                        )
                                    }
                                    Some(false) => (
                                        p.error,
                                        "不可达".to_string(),
                                        p.error_container,
                                        p.error,
                                    ),
                                    None => (
                                        p.outline,
                                        "未检测".to_string(),
                                        p.surface_container_high,
                                        p.on_surface_variant,
                                    ),
                                };
                                div()
                                    .w(px(176.))
                                    .px(px(12.))
                                    .py(px(10.))
                                    .rounded(px(14.))
                                    .bg(p.surface_container_low)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(div().size(px(8.)).rounded_full().bg(dot_color))
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(p.on_surface)
                                                    .child(site.name.clone()),
                                            ),
                                    )
                                    .child(m3_badge(badge_txt, badge_bg, badge_fg))
                            })),
                    ),
            )
            // 系统代理 & TUN 双模式控制卡（两列网格）
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .child(
                        m3_card(p)
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .size(px(36.))
                                                    .rounded(px(12.))
                                                    .bg(p.secondary_container)
                                                    .text_color(p.on_secondary_container)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(IconName::Globe),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(16.))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(p.on_surface)
                                                    .child("系统代理"),
                                            ),
                                    )
                                    .child(
                                        m3_switch("switch-sys-proxy", self.settings.system_proxy, p)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_system_proxy(cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child(format!(
                                        "接管浏览器与遵循系统代理的软件 · 端口 127.0.0.1:{}",
                                        self.settings.mixed_port
                                    )),
                            ),
                    )
                    .child(
                        m3_card(p)
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .size(px(36.))
                                                    .rounded(px(12.))
                                                    .bg(p.secondary_container)
                                                    .text_color(p.on_secondary_container)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(IconName::Cpu),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(16.))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(p.on_surface)
                                                    .child("TUN 虚拟网卡"),
                                            ),
                                    )
                                    .child(
                                        m3_switch("switch-tun", self.settings.tun_enabled, p)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_tun_mode(cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("接管终端、游戏与全机 UDP/TCP 流量"),
                                    )
                                    .child(m3_badge(
                                        if self.is_admin { "已提权" } else { "需管理员" },
                                        if self.is_admin {
                                            p.success_container
                                        } else {
                                            p.warning_container
                                        },
                                        if self.is_admin { p.success } else { p.warning },
                                    )),
                            ),
                    ),
            )
            // 代理模式分段选择器（M3 Segmented Control）
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.on_surface)
                                    .child("出站模式"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child(self.settings.proxy_mode.description()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .p(px(4.))
                            .rounded_full()
                            .bg(p.surface_container_low)
                            .children([ProxyMode::Rule, ProxyMode::Global, ProxyMode::Direct].into_iter().map(
                                |mode| {
                                    let active = self.settings.proxy_mode == mode;
                                    div()
                                        .id(SharedString::from(format!("mode-{:?}", mode)))
                                        .cursor_pointer()
                                        .flex_1()
                                        .h(px(36.))
                                        .rounded_full()
                                        .bg(if active {
                                            p.secondary_container
                                        } else {
                                            p.surface_container_low
                                        })
                                        .text_color(if active {
                                            p.on_secondary_container
                                        } else {
                                            p.on_surface_variant
                                        })
                                        .text_size(px(13.))
                                        .font_weight(if active {
                                            gpui_kit::FontWeight::SEMIBOLD
                                        } else {
                                            gpui_kit::FontWeight::MEDIUM
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(6.))
                                        .when(active, |el| el.child(IconName::Check))
                                        .child(mode.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.switch_proxy_mode(mode, cx);
                                        }))
                                },
                            )),
                    ),
            )
            // 应用排除速览卡
            .child(
                m3_tonal_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("应用排除项"),
                                    )
                                    .child(m3_badge(
                                        format!("{} 条生效", enabled_rules.len()),
                                        p.primary_container,
                                        p.on_primary_container,
                                    )),
                            )
                            .child(
                                m3_button(
                                    "dash-goto-apprules",
                                    "管理应用排除",
                                    Some(IconName::SlidersHorizontal),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.page = NavPage::AppRules;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .children(enabled_rules.iter().take(8).map(|r| {
                                m3_badge(
                                    format!("{} ({})", r.name, r.pattern),
                                    p.surface_container_lowest,
                                    p.on_surface,
                                )
                            })),
                    ),
            )
    }

    fn render_proxies(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_group_name = self.selected_group.clone().unwrap_or_default();
        let active_group = self
            .snapshot
            .groups
            .iter()
            .find(|g| g.name == selected_group_name);

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            // 顶部组选择与测速操作条
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .children(self.snapshot.groups.iter().map(|g| {
                                let is_sel = g.name == selected_group_name;
                                let gname = g.name.clone();
                                div()
                                    .id(SharedString::from(format!("group-tab-{}", g.name)))
                                    .cursor_pointer()
                                    .px(px(16.))
                                    .py(px(8.))
                                    .rounded_full()
                                    .bg(if is_sel {
                                        p.primary
                                    } else {
                                        p.surface_container_low
                                    })
                                    .text_color(if is_sel {
                                        p.on_primary
                                    } else {
                                        p.on_surface_variant
                                    })
                                    .text_size(px(13.))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .child(g.name.clone())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_group = Some(gname.clone());
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                m3_button(
                                    "btn-sort-nodes",
                                    if self.sort_nodes_by_delay {
                                        "按延迟排序"
                                    } else {
                                        "默认排序"
                                    },
                                    Some(IconName::SlidersHorizontal),
                                    if self.sort_nodes_by_delay {
                                        M3ButtonStyle::Filled
                                    } else {
                                        M3ButtonStyle::Outlined
                                    },
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sort_nodes_by_delay = !this.sort_nodes_by_delay;
                                    cx.notify();
                                })),
                            )
                            .when_some(active_group, |el, grp| {
                                let gname = grp.name.clone();
                                el.child(
                                    m3_button(
                                        "btn-test-all-delay",
                                        "一键测速",
                                        Some(IconName::Zap),
                                        M3ButtonStyle::Tonal,
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.test_group_delays(gname.clone(), cx);
                                    })),
                                )
                            })
                            .child(
                                m3_button(
                                    "btn-refresh-proxies",
                                    "刷新",
                                    Some(IconName::RefreshCw),
                                    M3ButtonStyle::Outlined,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_snapshot_async(cx);
                                })),
                            ),
                    ),
            )
            // 节点搜索框
            .child(Input::new(&self.proxy_search_input).cleanable(true))
            // 节点网格或空状态
            .child(if !self.snapshot.core_running {
                m3_tonal_card(p)
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("代理内核尚未启动"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.on_surface_variant)
                            .child("请先在「概览」页启动 mihomo 内核，节点列表将自动加载"),
                    )
                    .into_any_element()
            } else if let Some(group) = active_group {
                let gname = group.name.clone();
                let current_now = group.now.clone();
                let search_kw = self.proxy_search_input.read(cx).value().to_lowercase();
                let mut visible_nodes: Vec<String> = group
                    .all
                    .iter()
                    .filter(|n| search_kw.is_empty() || n.to_lowercase().contains(&search_kw))
                    .cloned()
                    .collect();
                if self.sort_nodes_by_delay {
                    visible_nodes.sort_by_key(|n| {
                        self.snapshot
                            .nodes
                            .get(n)
                            .and_then(|info| info.delay_ms)
                            .unwrap_or(u32::MAX)
                    });
                }
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .children(visible_nodes.into_iter().enumerate().map(|(idx, node_name)| {
                        let is_selected = node_name == current_now;
                        let node_info = self.snapshot.nodes.get(&node_name);
                        let ptype = node_info
                            .map(|n| n.node_type.clone())
                            .unwrap_or_else(|| "Proxy".to_string());
                        let (delay_text, delay_bg, delay_fg) =
                            delay_colors(node_info.and_then(|n| n.delay_ms), p);
                        let g_clone = gname.clone();
                        let n_clone = node_name.clone();

                        div()
                            .id(SharedString::from(format!("node-card-{}-{}", idx, node_name)))
                            .cursor_pointer()
                            .w(px(268.))
                            .rounded(px(16.))
                            .p(px(14.))
                            .bg(if is_selected {
                                p.primary_container
                            } else {
                                p.surface_container_lowest
                            })
                            .border_1()
                            .border_color(if is_selected {
                                p.primary
                            } else {
                                p.outline_variant.opacity(0.5)
                            })
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(if is_selected {
                                                p.on_primary_container
                                            } else {
                                                p.on_surface
                                            })
                                            .truncate()
                                            .child(node_name.clone()),
                                    )
                                    .when(is_selected, |el| {
                                        el.child(
                                            div()
                                                .text_color(p.primary)
                                                .text_size(px(15.))
                                                .child(IconName::Check),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .child(ptype),
                                    )
                                    .child(m3_badge(delay_text, delay_bg, delay_fg)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_node(g_clone.clone(), n_clone.clone(), cx);
                            }))
                    }))
                    .into_any_element()
            } else {
                m3_tonal_card(p)
                    .py(px(36.))
                    .flex()
                    .justify_center()
                    .child("当前订阅没有可用的代理组")
                    .into_any_element()
            })
    }

    fn render_connections(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let kw = self.conn_search_input.read(cx).value().to_lowercase();
        let existing_patterns: HashSet<String> = self
            .settings
            .app_exclusions
            .iter()
            .map(|r| r.pattern.to_lowercase())
            .collect();

        // 汇总统计：直连 vs 代理数，以及按进程聚合 Top 应用
        let mut direct_count: usize = 0;
        let mut proxy_count: usize = 0;
        let mut per_app: std::collections::HashMap<String, (usize, u64)> =
            std::collections::HashMap::new();
        for c in &self.connections.connections {
            let is_direct = c
                .chains
                .last()
                .map(|s| s.eq_ignore_ascii_case("DIRECT"))
                .unwrap_or(true);
            if is_direct {
                direct_count += 1;
            } else {
                proxy_count += 1;
            }
            let app_key = if c.process.is_empty() {
                "未知进程".to_string()
            } else {
                c.process.clone()
            };
            let entry = per_app.entry(app_key).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += c.download + c.upload;
        }
        let active_app_count = per_app.len();
        let mut top_apps: Vec<(String, usize, u64)> = per_app
            .into_iter()
            .map(|(k, (cnt, bytes))| (k, cnt, bytes))
            .collect();
        top_apps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        top_apps.truncate(6);

        let filtered: Vec<_> = self
            .connections
            .connections
            .iter()
            .filter(|c| {
                let is_direct = c
                    .chains
                    .last()
                    .map(|s| s.eq_ignore_ascii_case("DIRECT"))
                    .unwrap_or(true);
                let route_ok = match self.conn_route_filter {
                    1 => !is_direct,
                    2 => is_direct,
                    _ => true,
                };
                if !route_ok {
                    return false;
                }
                if kw.is_empty() {
                    true
                } else {
                    c.host.to_lowercase().contains(&kw)
                        || c.process.to_lowercase().contains(&kw)
                        || c.process_path.to_lowercase().contains(&kw)
                        || c.destination_ip.to_lowercase().contains(&kw)
                        || c.rule.to_lowercase().contains(&kw)
                        || c.rule_payload.to_lowercase().contains(&kw)
                        || c.chains.iter().any(|ch| ch.to_lowercase().contains(&kw))
                }
            })
            .take(120)
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            // 1. 宏观总览：4 列统计卡片
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        m3_tonal_card(p)
                            .flex_1()
                            .py(px(14.))
                            .px(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("活跃请求（代理 / 直连）"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(22.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child(self.connections.connections.len().to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .child(format!("{} / {}", proxy_count, direct_count)),
                                    ),
                            ),
                    )
                    .child(
                        m3_tonal_card(p)
                            .flex_1()
                            .py(px(14.))
                            .px(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("累计下载"),
                            )
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.primary)
                                    .child(format_bytes(self.connections.download_total)),
                            ),
                    )
                    .child(
                        m3_tonal_card(p)
                            .flex_1()
                            .py(px(14.))
                            .px(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("累计上传"),
                            )
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.on_surface)
                                    .child(format_bytes(self.connections.upload_total)),
                            ),
                    )
                    .child(
                        m3_tonal_card(p)
                            .flex_1()
                            .py(px(14.))
                            .px(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("活跃应用数"),
                            )
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.on_surface)
                                    .child(active_app_count.to_string()),
                            ),
                    ),
            )
            // 2. 按应用聚合总览条（点击某个应用可直接过滤）
            .when(!top_apps.is_empty(), |el| {
                el.child(
                    m3_card(p)
                        .py(px(12.))
                        .px(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(p.on_surface_variant)
                                .child("按应用分布概览（点击筛选该应用请求）"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .children(top_apps.into_iter().enumerate().map(
                                    |(idx, (app_name, cnt, total_bytes))| {
                                        let filter_name = app_name.clone();
                                        div()
                                            .id(SharedString::from(format!("top-app-{}", idx)))
                                            .cursor_pointer()
                                            .px(px(12.))
                                            .py(px(5.))
                                            .rounded_full()
                                            .bg(p.surface_container_low)
                                            .border_1()
                                            .border_color(p.outline_variant.opacity(0.45))
                                            .text_size(px(12.))
                                            .text_color(p.on_surface)
                                            .child(format!(
                                                "{} · {} 连接 · {}",
                                                app_name,
                                                cnt,
                                                format_bytes(total_bytes)
                                            ))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if filter_name != "未知进程" {
                                                    this.conn_search_input.update(cx, |s, cx| {
                                                        s.set_value(
                                                            filter_name.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                    cx.notify();
                                                }
                                            }))
                                    },
                                )),
                        ),
                )
            })
            // 3. 搜索、路由过滤芯片与操作工具条
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .child(Input::new(&self.conn_search_input).cleanable(true)),
                    )
                    .child(
                        [
                            (0u8, "全部"),
                            (1u8, "仅代理"),
                            (2u8, "仅直连"),
                        ]
                        .into_iter()
                        .fold(div().flex().gap(px(6.)), |row, (val, label)| {
                                let active = self.conn_route_filter == val;
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("conn-filter-{}", val)))
                                        .cursor_pointer()
                                        .px(px(12.))
                                        .py(px(6.))
                                        .rounded_full()
                                        .bg(if active {
                                            p.secondary_container
                                        } else {
                                            p.surface_container_low
                                        })
                                        .text_color(if active {
                                            p.on_secondary_container
                                        } else {
                                            p.on_surface_variant
                                        })
                                        .text_size(px(12.))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.conn_route_filter = val;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface_variant)
                                    .child("自动刷新"),
                            )
                            .child(
                                m3_switch("sw-auto-conns", self.auto_refresh_conns, p).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.auto_refresh_conns = !this.auto_refresh_conns;
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        m3_button(
                            "btn-refresh-conns",
                            "刷新",
                            Some(IconName::RefreshCw),
                            M3ButtonStyle::Outlined,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_connections_async(cx);
                        })),
                    )
                    .child(
                        m3_button(
                            "btn-close-all-conns",
                            "断开全部",
                            Some(IconName::Trash),
                            M3ButtonStyle::Danger,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_all_connections(cx);
                        })),
                    ),
            )
            // 4. 细致请求列表（点击任意一条展开完整抓包明细）
            .child(if !self.snapshot.core_running {
                m3_tonal_card(p)
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("代理内核尚未启动"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.on_surface_variant)
                            .child("请先在「概览」页启动服务，即可实时监控请求与分流命中情况"),
                    )
                    .into_any_element()
            } else if filtered.is_empty() {
                m3_tonal_card(p)
                    .py(px(40.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.on_surface_variant)
                            .child("当前暂无匹配的活跃请求"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(filtered.into_iter().enumerate().map(|(i, conn)| {
                        let chain_text = if conn.chains.is_empty() {
                            "DIRECT".to_string()
                        } else {
                            conn.chains.join(" → ")
                        };
                        let is_direct = conn
                            .chains
                            .last()
                            .is_some_and(|s| s.eq_ignore_ascii_case("DIRECT"));
                        let rule_text = if conn.rule_payload.is_empty() {
                            conn.rule.clone()
                        } else {
                            format!("{}({})", conn.rule, conn.rule_payload)
                        };
                        let is_expanded =
                            self.expanded_conn_id.as_deref() == Some(conn.id.as_str());
                        let cid_toggle = conn.id.clone();
                        let cid_close = conn.id.clone();
                        let proc_name = conn.process.clone();
                        let proc_path = conn.process_path.clone();
                        let can_exclude = !proc_name.is_empty()
                            && !existing_patterns.contains(&proc_name.to_lowercase());
                        let clean_host = conn
                            .host
                            .split(':')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let can_exclude_domain = !clean_host.is_empty()
                            && clean_host.chars().any(|c| c.is_ascii_alphabetic())
                            && !self
                                .settings
                                .domain_exclusions
                                .iter()
                                .any(|r| r.pattern.eq_ignore_ascii_case(&clean_host));

                        m3_card(p)
                            .py(px(12.))
                            .px(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("conn-row-{}-{}", i, conn.id)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.expanded_conn_id.as_deref()
                                            == Some(cid_toggle.as_str())
                                        {
                                            this.expanded_conn_id = None;
                                        } else {
                                            this.expanded_conn_id = Some(cid_toggle.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .child(m3_badge(
                                                        conn.network.clone(),
                                                        p.surface_container_high,
                                                        p.on_surface_variant,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(13.))
                                                            .font_weight(
                                                                gpui_kit::FontWeight::SEMIBOLD,
                                                            )
                                                            .text_color(p.on_surface)
                                                            .truncate()
                                                            .child(conn.host.clone()),
                                                    )
                                                    .when(!conn.process.is_empty(), |el| {
                                                        el.child(m3_badge(
                                                            conn.process.clone(),
                                                            p.secondary_container,
                                                            p.on_secondary_container,
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .flex_wrap()
                                                    .gap(px(8.))
                                                    .child(m3_badge(
                                                        chain_text.clone(),
                                                        if is_direct {
                                                            p.success_container
                                                        } else {
                                                            p.primary_container
                                                        },
                                                        if is_direct {
                                                            p.success
                                                        } else {
                                                            p.on_primary_container
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(p.on_surface_variant)
                                                            .truncate()
                                                            .child(format!(
                                                                "规则: {}  ·  ↓{}  ↑{}  ·  {}",
                                                                rule_text,
                                                                format_bytes(conn.download),
                                                                format_bytes(conn.upload),
                                                                if is_expanded {
                                                                    "收起详情"
                                                                } else {
                                                                    "点击查看明细"
                                                                }
                                                            )),
                                                    ),
                                            ),
                                    ),
                            )
                            // 展开后的细致抓包详情面板
                            .when(is_expanded, |el| {
                                el.child(
                                    div()
                                        .rounded(px(14.))
                                        .bg(p.surface_container_low)
                                        .p(px(12.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_surface_variant)
                                                .child(format!(
                                                    "入站类型：{}  ·  源地址：{}  ·  目标 IP：{}:{}",
                                                    conn.inbound_type,
                                                    conn.source_addr,
                                                    conn.destination_ip,
                                                    conn.destination_port
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_surface_variant)
                                                .child(format!(
                                                    "出站链路：{}  ·  命中规则：{}",
                                                    chain_text, rule_text
                                                )),
                                        )
                                        .when(!conn.process_path.is_empty(), |el2| {
                                            el2.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.on_surface_variant)
                                                    .truncate()
                                                    .child(format!(
                                                        "进程路径：{}",
                                                        conn.process_path
                                                    )),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_surface_variant)
                                                .child(format!(
                                                    "建立时间：{}  ·  连接 ID：{}",
                                                    conn.start_time, conn.id
                                                )),
                                        )
                                        .child(
                                            div()
                                                .mt(px(4.))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .when(can_exclude, |el2| {
                                                    el2.child(
                                                        m3_button(
                                                            SharedString::from(format!(
                                                                "excl-conn-{}-{}",
                                                                i, conn.id
                                                            )),
                                                            "排除此应用",
                                                            Some(IconName::ShieldCheck),
                                                            M3ButtonStyle::Tonal,
                                                            p,
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.add_app_rule(
                                                                    proc_name.clone(),
                                                                    proc_name.clone(),
                                                                    AppRuleKind::ProcessName,
                                                                    proc_path.clone(),
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                })
                                                .when(can_exclude_domain, |el2| {
                                                    let dom = clean_host.clone();
                                                    el2.child(
                                                        m3_button(
                                                            SharedString::from(format!(
                                                                "excl-dom-{}-{}",
                                                                i, conn.id
                                                            )),
                                                            "排除此域名",
                                                            Some(IconName::Globe),
                                                            M3ButtonStyle::Tonal,
                                                            p,
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.add_domain_rule(
                                                                    dom.clone(),
                                                                    DomainRuleKind::DomainSuffix,
                                                                    "从请求概览一键排除".to_string(),
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                })
                                                .child(
                                                    m3_button(
                                                        SharedString::from(format!(
                                                            "kill-conn-{}-{}",
                                                            i, conn.id
                                                        )),
                                                        "断开此连接",
                                                        Some(IconName::Trash),
                                                        M3ButtonStyle::Danger,
                                                        p,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.close_single_connection(
                                                                cid_close.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        ),
                                )
                            })
                    }))
                    .into_any_element()
            })
    }

    fn render_app_rules(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let search_kw = self.proc_search_input.read(cx).value().to_lowercase();
        let existing_patterns: HashSet<String> = self
            .settings
            .app_exclusions
            .iter()
            .map(|r| r.pattern.to_lowercase())
            .collect();

        let filtered_procs: Vec<&RunningProcess> = self
            .running_processes
            .iter()
            .filter(|pr| {
                if search_kw.is_empty() {
                    true
                } else {
                    pr.name.to_lowercase().contains(&search_kw)
                        || pr.path.to_lowercase().contains(&search_kw)
                }
            })
            .take(40)
            .collect();

        let app_enabled = self
            .settings
            .app_exclusions
            .iter()
            .filter(|r| r.enabled)
            .count();
        let domain_enabled = self
            .settings
            .domain_exclusions
            .iter()
            .filter(|r| r.enabled)
            .count();

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            // 顶部模式切换 + 核心说明卡
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("应用与域名排除控制（支持系统代理 & TUN 模式）"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("同时支持按应用程序进程和按域名/关键词排除，修改后自动热重载"),
                                    ),
                            )
                            .child(
                                m3_button(
                                    "btn-apply-rules-now",
                                    "立即热重载",
                                    Some(IconName::RefreshCw),
                                    M3ButtonStyle::Filled,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reload_or_save_runtime("排除规则已刷新", cx);
                                })),
                            ),
                    )
                    // 黑名单 / 白名单分段按钮
                    .child(
                        [
                            (ExclusionMode::Blacklist, "黑名单模式（排除以下应用与域名直连）"),
                            (ExclusionMode::Whitelist, "白名单模式（仅以下应用与域名走代理）"),
                        ]
                        .into_iter()
                        .fold(
                            div()
                                .flex()
                                .gap(px(8.))
                                .p(px(4.))
                                .rounded_full()
                                .bg(p.surface_container_low),
                            |row, (mode, title)| {
                                let active = self.settings.exclusion_mode == mode;
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("exmode-{:?}", mode)))
                                        .cursor_pointer()
                                        .flex_1()
                                        .h(px(34.))
                                        .rounded_full()
                                        .bg(if active {
                                            p.secondary_container
                                        } else {
                                            p.surface_container_low
                                        })
                                        .text_color(if active {
                                            p.on_secondary_container
                                        } else {
                                            p.on_surface_variant
                                        })
                                        .text_size(px(12.))
                                        .font_weight(if active {
                                            gpui_kit::FontWeight::SEMIBOLD
                                        } else {
                                            gpui_kit::FontWeight::MEDIUM
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(6.))
                                        .when(active, |el| el.child(IconName::Check))
                                        .child(title)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.settings.exclusion_mode = mode;
                                            this.reload_or_save_runtime("已切换分流模式", cx);
                                        })),
                                )
                            },
                        ),
                    ),
            )
            // 应用排除 / 域名排除 子标签切换
            .child(
                [
                    (0u8, format!("应用排除（{} 条生效）", app_enabled)),
                    (1u8, format!("域名排除（{} 条生效）", domain_enabled)),
                ]
                .into_iter()
                .fold(div().flex().gap(px(10.)), |row, (tab, title)| {
                    let active = self.exclusion_tab == tab;
                    row.child(
                        div()
                            .id(SharedString::from(format!("excl-tab-{}", tab)))
                            .cursor_pointer()
                            .px(px(18.))
                            .py(px(9.))
                            .rounded_full()
                            .bg(if active {
                                p.primary
                            } else {
                                p.surface_container_low
                            })
                            .text_color(if active {
                                p.on_primary
                            } else {
                                p.on_surface_variant
                            })
                            .text_size(px(13.))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(title)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.exclusion_tab = tab;
                                cx.notify();
                            })),
                    )
                }),
            )
            .when(self.exclusion_tab == 1, |el| {
                let target_tag = if self.settings.exclusion_mode == ExclusionMode::Blacklist {
                    "DIRECT"
                } else {
                    "PROXY"
                };
                el.child(
                    m3_tonal_card(p)
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            [
                                DomainRuleKind::DomainSuffix,
                                DomainRuleKind::Domain,
                                DomainRuleKind::DomainKeyword,
                            ]
                            .into_iter()
                            .fold(
                                div().flex().items_center().gap(px(8.)),
                                |row, kind| {
                                    let active = self.new_domain_kind == kind;
                                    row.child(
                                        div()
                                            .id(SharedString::from(format!("dom-kind-{:?}", kind)))
                                            .cursor_pointer()
                                            .px(px(14.))
                                            .py(px(6.))
                                            .rounded_full()
                                            .bg(if active {
                                                p.secondary_container
                                            } else {
                                                p.surface_container_lowest
                                            })
                                            .text_color(if active {
                                                p.on_secondary_container
                                            } else {
                                                p.on_surface_variant
                                            })
                                            .text_size(px(12.))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .child(kind.label())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.new_domain_kind = kind;
                                                cx.notify();
                                            })),
                                    )
                                },
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex_1()
                                        .child(Input::new(&self.manual_domain_input).cleanable(true)),
                                )
                                .child(
                                    m3_button(
                                        "btn-add-domain",
                                        "添加域名排除",
                                        Some(IconName::Plus),
                                        M3ButtonStyle::Filled,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let val =
                                            this.manual_domain_input.read(cx).value().to_string();
                                        if !val.trim().is_empty() {
                                            let kind = this.new_domain_kind;
                                            this.manual_domain_input.update(cx, |s, cx| {
                                                s.set_value("", window, cx)
                                            });
                                            this.add_domain_rule(
                                                val,
                                                kind,
                                                "手动添加".to_string(),
                                                cx,
                                            );
                                        }
                                    })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .children(self.settings.domain_exclusions.iter().map(|rule| {
                            let rid_toggle = rule.id.clone();
                            let rid_del = rule.id.clone();
                            let preview = rule.to_mihomo_rule(target_tag);

                            m3_card(p)
                                .py(px(14.))
                                .px(px(18.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(14.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(
                                                    div()
                                                        .text_size(px(14.))
                                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                        .text_color(p.on_surface)
                                                        .child(rule.pattern.clone()),
                                                )
                                                .child(m3_badge(
                                                    rule.kind.label(),
                                                    p.secondary_container,
                                                    p.on_secondary_container,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_surface_variant)
                                                .truncate()
                                                .child(preview),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.))
                                        .child(
                                            m3_switch(
                                                SharedString::from(format!("sw-dom-{}", rule.id)),
                                                rule.enabled,
                                                p,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(item) = this
                                                    .settings
                                                    .domain_exclusions
                                                    .iter_mut()
                                                    .find(|r| r.id == rid_toggle)
                                                {
                                                    item.enabled = !item.enabled;
                                                }
                                                this.reload_or_save_runtime(
                                                    "已更新域名排除状态",
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "del-dom-{}",
                                                    rule.id
                                                )))
                                                .cursor_pointer()
                                                .size(px(34.))
                                                .rounded_full()
                                                .bg(p.surface_container_low)
                                                .text_color(p.error)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(IconName::Trash)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.settings
                                                        .domain_exclusions
                                                        .retain(|r| r.id != rid_del);
                                                    this.reload_or_save_runtime(
                                                        "已移除域名排除规则",
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                        })),
                )
            })
            // 应用排除面板（exclusion_tab == 0）
            .when(self.exclusion_tab == 0, |el| {
                el.child(
                m3_tonal_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                m3_button(
                                    "btn-scan-procs",
                                    if self.show_process_picker {
                                        "刷新运行中进程"
                                    } else {
                                        "从运行中进程添加"
                                    },
                                    Some(IconName::Activity),
                                    M3ButtonStyle::Filled,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.scan_running_processes(cx);
                                })),
                            )
                            .child(
                                m3_button(
                                    "btn-pick-exe",
                                    "选择 .exe 程序",
                                    Some(IconName::File),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_exe_and_add(cx);
                                })),
                            )
                            .child(
                                m3_button(
                                    "btn-pick-dir",
                                    "排除整个目录",
                                    Some(IconName::Folder),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_dir_and_add(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.manual_app_input).cleanable(true)),
                            )
                            .child(
                                m3_button(
                                    "btn-add-manual-app",
                                    "手动添加进程名",
                                    Some(IconName::Plus),
                                    M3ButtonStyle::Outlined,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let val = this.manual_app_input.read(cx).value().to_string();
                                    if !val.trim().is_empty() {
                                        this.manual_app_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.add_app_rule(
                                            val.trim().to_string(),
                                            val.trim().to_string(),
                                            AppRuleKind::ProcessName,
                                            "手动添加".to_string(),
                                            cx,
                                        );
                                    }
                                })),
                            ),
                    ),
            )
            // 可折叠：正在运行的进程选择器
            .when(self.show_process_picker, |el| {
                el.child(
                    m3_card(p)
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(p.on_surface)
                                        .child(format!(
                                            "正在运行的进程（显示 {} / {}）",
                                            filtered_procs.len(),
                                            self.running_processes.len()
                                        )),
                                )
                                .child(
                                    m3_button(
                                        "btn-close-proc-picker",
                                        "收起",
                                        None,
                                        M3ButtonStyle::Outlined,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_process_picker = false;
                                        cx.notify();
                                    })),
                                ),
                        )
                        .child(Input::new(&self.proc_search_input).cleanable(true))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .max_h(px(280.))
                                .id("proc-picker-scroll")
                                .overflow_y_scroll()
                                .children(filtered_procs.into_iter().enumerate().map(|(i, proc_)| {
                                    let added = existing_patterns.contains(&proc_.name.to_lowercase());
                                    let pname = proc_.name.clone();
                                    let ppath = proc_.path.clone();

                                    div()
                                        .px(px(12.))
                                        .py(px(8.))
                                        .rounded(px(12.))
                                        .bg(p.surface_container_low)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                        .text_color(p.on_surface)
                                                        .child(proc_.name.clone()),
                                                )
                                                .when(!proc_.path.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(p.on_surface_variant)
                                                            .truncate()
                                                            .child(proc_.path.clone()),
                                                    )
                                                }),
                                        )
                                        .child(if added {
                                            m3_badge("已添加", p.success_container, p.success)
                                                .into_any_element()
                                        } else {
                                            m3_button(
                                                SharedString::from(format!("add-proc-{}-{}", i, proc_.pid)),
                                                "排除",
                                                Some(IconName::Plus),
                                                M3ButtonStyle::Tonal,
                                                p,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.add_app_rule(
                                                    pname.clone(),
                                                    pname.clone(),
                                                    AppRuleKind::ProcessName,
                                                    ppath.clone(),
                                                    cx,
                                                );
                                            }))
                                            .into_any_element()
                                        })
                                })),
                        ),
                )
            })
            // 已配置的应用排除规则列表
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(self.settings.app_exclusions.iter().map(|rule| {
                        let rid_toggle = rule.id.clone();
                        let rid_del = rule.id.clone();
                        let preview = rule.to_mihomo_rule(
                            if self.settings.exclusion_mode == ExclusionMode::Blacklist {
                                "DIRECT"
                            } else {
                                "PROXY"
                            },
                        );

                        m3_card(p)
                            .py(px(14.))
                            .px(px(18.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(14.))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(p.on_surface)
                                                    .child(rule.name.clone()),
                                            )
                                            .child(m3_badge(
                                                rule.kind.label(),
                                                p.secondary_container,
                                                p.on_secondary_container,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .truncate()
                                            .child(preview),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .child(
                                        m3_switch(
                                            SharedString::from(format!("sw-rule-{}", rule.id)),
                                            rule.enabled,
                                            p,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(item) = this
                                                .settings
                                                .app_exclusions
                                                .iter_mut()
                                                .find(|r| r.id == rid_toggle)
                                            {
                                                item.enabled = !item.enabled;
                                            }
                                            this.reload_or_save_runtime("已更新应用排除状态", cx);
                                        })),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("del-rule-{}", rule.id)))
                                            .cursor_pointer()
                                            .size(px(34.))
                                            .rounded_full()
                                            .bg(p.surface_container_low)
                                            .text_color(p.error)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(IconName::Trash)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings
                                                    .app_exclusions
                                                    .retain(|r| r.id != rid_del);
                                                this.reload_or_save_runtime("已移除应用排除规则", cx);
                                            })),
                                    ),
                            )
                    })),
            )
            })
    }

    fn render_profiles(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            // 添加订阅卡
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("导入订阅链接"),
                    )
                    .child(Input::new(&self.sub_name_input).cleanable(true))
                    .child(Input::new(&self.sub_url_input).cleanable(true))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("自动更新："),
                                    )
                                    .child(
                                        [(0u32, "关闭"), (12, "12h"), (24, "24h"), (72, "72h")]
                                            .into_iter()
                                            .fold(div().flex().gap(px(6.)), |row, (h, label)| {
                                                let active = self.settings.sub_auto_update_hours == h;
                                                row.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "sub-auto-{}",
                                                            h
                                                        )))
                                                        .cursor_pointer()
                                                        .px(px(10.))
                                                        .py(px(4.))
                                                        .rounded_full()
                                                        .bg(if active {
                                                            p.secondary_container
                                                        } else {
                                                            p.surface_container_low
                                                        })
                                                        .text_color(if active {
                                                            p.on_secondary_container
                                                        } else {
                                                            p.on_surface_variant
                                                        })
                                                        .text_size(px(11.))
                                                        .child(label)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.settings.sub_auto_update_hours =
                                                                    h;
                                                                this.persist();
                                                                this.set_toast(
                                                                    if h == 0 {
                                                                        "已关闭订阅自动更新".to_string()
                                                                    } else {
                                                                        format!(
                                                                            "已设置每 {} 小时自动更新订阅",
                                                                            h
                                                                        )
                                                                    },
                                                                    false,
                                                                );
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                m3_button(
                                    "btn-import-sub",
                                    "下载并启用订阅",
                                    Some(IconName::Plus),
                                    M3ButtonStyle::Filled,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.import_subscription(window, cx);
                                })),
                            ),
                    ),
            )
            // 订阅列表
            .child(if self.settings.profiles.is_empty() {
                m3_tonal_card(p)
                    .py(px(40.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(p.on_surface)
                            .child("暂无已导入的订阅"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.on_surface_variant)
                            .child("把你的 Clash / FlClash 订阅链接粘贴到上方即可导入"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(self.settings.profiles.iter().map(|prof| {
                        let is_active = self.settings.active_profile_id.as_deref() == Some(&prof.id);
                        let pid_use = prof.id.clone();
                        let pid_del = prof.id.clone();
                        let prof_refresh = prof.clone();

                        div()
                            .rounded(px(20.))
                            .p(px(18.))
                            .bg(if is_active {
                                p.primary_container
                            } else {
                                p.surface_container_lowest
                            })
                            .border_1()
                            .border_color(if is_active {
                                p.primary
                            } else {
                                p.outline_variant.opacity(0.5)
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(15.))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(if is_active {
                                                        p.on_primary_container
                                                    } else {
                                                        p.on_surface
                                                    })
                                                    .child(prof.name.clone()),
                                            )
                                            .when(is_active, |el| {
                                                el.child(m3_badge("当前使用", p.primary, p.on_primary))
                                            })
                                            .child(m3_badge(
                                                format!("{} 节点", prof.node_count),
                                                p.surface_container_lowest.opacity(0.85),
                                                p.on_surface,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .truncate()
                                            .child(format!("更新于 {} · {}", prof.updated_at, prof.url)),
                                    )
                                    .when_some(
                                        prof.total_bytes.filter(|&t| t > 0),
                                        |el, total| {
                                            let used = prof.used_bytes.unwrap_or(0);
                                            let pct = ((used as f64 / total as f64) * 100.0)
                                                .clamp(0.0, 100.0);
                                            let expire_txt = prof
                                                .expire_timestamp
                                                .and_then(|ts| {
                                                    chrono::DateTime::from_timestamp(ts, 0).map(
                                                        |dt| {
                                                            format!(
                                                                " · 到期 {}",
                                                                dt.with_timezone(&chrono::Local)
                                                                    .format("%Y-%m-%d")
                                                            )
                                                        },
                                                    )
                                                })
                                                .unwrap_or_else(|| " · 长期有效".to_string());
                                            el.child(
                                                div()
                                                    .mt(px(6.))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.))
                                                    .child(
                                                        div()
                                                            .w(px(280.))
                                                            .h(px(6.))
                                                            .rounded_full()
                                                            .bg(p.surface_container_highest)
                                                            .child(
                                                                div()
                                                                    .h_full()
                                                                    .w(px((280.0 * pct as f32 / 100.0)
                                                                        .max(4.0)))
                                                                    .rounded_full()
                                                                    .bg(if pct > 85.0 {
                                                                        p.error
                                                                    } else {
                                                                        p.primary
                                                                    }),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(p.on_surface_variant)
                                                            .child(format!(
                                                                "已用 {} / {} ({:.0}%){}",
                                                                format_bytes(used),
                                                                format_bytes(total),
                                                                pct,
                                                                expire_txt
                                                            )),
                                                    ),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .when(!is_active, |el| {
                                        el.child(
                                            m3_button(
                                                SharedString::from(format!("use-prof-{}", prof.id)),
                                                "启用",
                                                Some(IconName::Check),
                                                M3ButtonStyle::Filled,
                                                p,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings.active_profile_id = Some(pid_use.clone());
                                                this.reload_or_save_runtime("已切换订阅配置", cx);
                                            })),
                                        )
                                    })
                                    .child(
                                        m3_button(
                                            SharedString::from(format!("upd-prof-{}", prof.id)),
                                            "更新",
                                            Some(IconName::RefreshCw),
                                            M3ButtonStyle::Tonal,
                                            p,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let pr = prof_refresh.clone();
                                            let ua = this.settings.user_agent.clone();
                                            let verify_tls = this.settings.verify_tls;
                                            let bg = cx.background_executor().clone();
                                            this.busy_text = Some(format!("正在更新 {}...", pr.name));
                                            cx.notify();
                                            cx.spawn(async move |this, cx| {
                                                let res = bg
                                                    .spawn(async move {
                                                        refresh_subscription(&pr, &ua, verify_tls)
                                                    })
                                                    .await;
                                                let _ = this.update(cx, |app, cx| {
                                                    app.busy_text = None;
                                                    match res {
                                                        Ok(updated) => {
                                                            if let Some(slot) = app
                                                                .settings
                                                                .profiles
                                                                .iter_mut()
                                                                .find(|x| x.id == updated.id)
                                                            {
                                                                *slot = updated;
                                                            }
                                                            app.reload_or_save_runtime("订阅更新成功", cx);
                                                        }
                                                        Err(e) => app.set_toast(format!("{}", e), true),
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .detach();
                                        })),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("del-prof-{}", prof.id)))
                                            .cursor_pointer()
                                            .size(px(36.))
                                            .rounded_full()
                                            .bg(p.surface_container_lowest)
                                            .text_color(p.error)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(IconName::Trash)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings.profiles.retain(|x| x.id != pid_del);
                                                if this.settings.active_profile_id.as_deref()
                                                    == Some(pid_del.as_str())
                                                {
                                                    this.settings.active_profile_id = this
                                                        .settings
                                                        .profiles
                                                        .first()
                                                        .map(|x| x.id.clone());
                                                }
                                                this.persist();
                                                this.set_toast("已删除订阅", false);
                                                cx.notify();
                                            })),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
    }

    fn render_logs(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let kw = self.log_search_input.read(cx).value().to_lowercase();
        let filtered: Vec<&LogEntry> = self
            .logs
            .iter()
            .filter(|e| {
                let lvl_ok = match self.log_level_filter {
                    1 => e.level == "INFO",
                    2 => e.level == "WARNING" || e.level == "WARN",
                    3 => e.level == "ERROR" || e.level == "FATAL",
                    _ => true,
                };
                if !lvl_ok {
                    return false;
                }
                kw.is_empty()
                    || e.message.to_lowercase().contains(&kw)
                    || e.level.to_lowercase().contains(&kw)
            })
            .take(150)
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .child(Input::new(&self.log_search_input).cleanable(true)),
                    )
                    .child(
                        [(0u8, "全部"), (1u8, "INFO"), (2u8, "WARN"), (3u8, "ERROR")]
                            .into_iter()
                            .fold(div().flex().gap(px(6.)), |row, (val, label)| {
                                let active = self.log_level_filter == val;
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("log-lvl-{}", val)))
                                        .cursor_pointer()
                                        .px(px(12.))
                                        .py(px(6.))
                                        .rounded_full()
                                        .bg(if active {
                                            p.secondary_container
                                        } else {
                                            p.surface_container_low
                                        })
                                        .text_color(if active {
                                            p.on_secondary_container
                                        } else {
                                            p.on_surface_variant
                                        })
                                        .text_size(px(12.))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.log_level_filter = val;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        m3_button(
                            "btn-refresh-logs",
                            "刷新日志",
                            Some(IconName::RefreshCw),
                            M3ButtonStyle::Outlined,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_logs_async(cx);
                        })),
                    ),
            )
            .child(if filtered.is_empty() {
                m3_tonal_card(p)
                    .py(px(40.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.on_surface_variant)
                            .child("暂无匹配的内核日志"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(filtered.into_iter().map(|entry| {
                        let (bg, fg) = match entry.level.as_str() {
                            "ERROR" | "FATAL" => (p.error_container, p.error),
                            "WARNING" | "WARN" => (p.warning_container, p.warning),
                            _ => (p.secondary_container, p.on_secondary_container),
                        };
                        div()
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(12.))
                            .bg(p.surface_container_lowest)
                            .border_1()
                            .border_color(p.outline_variant.opacity(0.4))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(m3_badge(entry.level.clone(), bg, fg))
                            .when(!entry.time.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.on_surface_variant)
                                        .child(entry.time.clone()),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(p.on_surface)
                                    .truncate()
                                    .child(entry.message.clone()),
                            )
                    }))
                    .into_any_element()
            })
    }

    fn render_settings(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let resolved_core = self.resolved_core.as_ref();

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            // 外观与 Material Design 3 动态主题
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("Material Design 3 外观与动态取色"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .text_color(p.on_surface)
                                            .child("深色模式"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("在浅色与深色 M3 Tonal Surface 之间切换"),
                                    ),
                            )
                            .child(
                                m3_switch("set-dark-mode", self.settings.dark_mode, p).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.settings.dark_mode = !this.settings.dark_mode;
                                        Self::sync_kit_theme(this.settings.dark_mode, window, cx);
                                        this.persist();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.on_surface_variant)
                                    .child("主题种子色 (Dynamic Color Seed)"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(10.))
                                    .children(SeedColor::all().iter().copied().map(|seed| {
                                        let active = self.settings.seed_color == seed;
                                        let swatch = M3Palette::seed_preview_color(seed);
                                        div()
                                            .id(SharedString::from(format!("seed-{:?}", seed)))
                                            .cursor_pointer()
                                            .px(px(14.))
                                            .py(px(8.))
                                            .rounded_full()
                                            .bg(if active {
                                                p.secondary_container
                                            } else {
                                                p.surface_container_low
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                p.primary
                                            } else {
                                                p.outline_variant.opacity(0.4)
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(div().size(px(14.)).rounded_full().bg(swatch))
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(p.on_surface)
                                                    .child(seed.label()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings.seed_color = seed;
                                                this.persist();
                                                cx.notify();
                                            }))
                                    })),
                            ),
                    ),
            )
            // 内核路径配置
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.on_surface)
                                    .child("mihomo 代理内核"),
                            )
                            .child(m3_badge(
                                if resolved_core.is_some() {
                                    "已就绪"
                                } else {
                                    "未找到内核"
                                },
                                if resolved_core.is_some() {
                                    p.success_container
                                } else {
                                    p.error_container
                                },
                                if resolved_core.is_some() {
                                    p.success
                                } else {
                                    p.error
                                },
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.on_surface_variant)
                            .child(match resolved_core {
                                Some(path) => format!("当前内核路径：{}", path.display()),
                                None => format!(
                                    "请将 mihomo.exe 放到 {} 或点击下方按钮手动指定",
                                    app_data_dir().join("core").display()
                                ),
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                m3_button(
                                    "btn-download-mihomo",
                                    "一键下载 / 更新内核",
                                    Some(IconName::Download),
                                    M3ButtonStyle::Filled,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.download_mihomo_core(cx);
                                })),
                            )
                            .child(
                                m3_button(
                                    "btn-pick-mihomo",
                                    "手动选择 mihomo.exe",
                                    Some(IconName::Folder),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_mihomo_path(cx);
                                })),
                            ),
                    ),
            )
            // 关于与自动更新
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child("关于与自动更新"),
                                    )
                                    .child(m3_badge(
                                        format!("v{}", CURRENT_VERSION),
                                        p.secondary_container,
                                        p.on_secondary_container,
                                    )),
                            )
                            .child(
                                m3_button(
                                    "btn-check-update",
                                    "检查更新",
                                    Some(IconName::RefreshCw),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.check_updates_manual(cx);
                                })),
                            ),
                    )
                    .when_some(self.available_update.clone(), |el, upd| {
                        el.child(
                            div()
                                .rounded(px(14.))
                                .bg(p.primary_container)
                                .p(px(14.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_size(px(14.))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(p.on_primary_container)
                                                .child(format!(
                                                    "发现新版本 {}",
                                                    upd.latest_version
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_primary_container.opacity(0.85))
                                                .child(if upd.release_notes.trim().is_empty() {
                                                    upd.html_url.clone()
                                                } else {
                                                    upd.release_notes.clone()
                                                }),
                                        ),
                                )
                                .when_some(upd.download_url.clone(), |el2, url| {
                                    el2.child(
                                        m3_button(
                                            "btn-do-self-update",
                                            "立即下载并更新",
                                            Some(IconName::Download),
                                            M3ButtonStyle::Filled,
                                            p,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.trigger_self_update(url.clone(), cx);
                                        })),
                                    )
                                }),
                        )
                    }),
            )
            // 常规设置（开机自启 / 局域网共享 / IPv6 / 日志级别）
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("常规"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .text_color(p.on_surface)
                                            .child("开机自启"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("登录 Windows 时自动运行 FlowProxy"),
                                    ),
                            )
                            .child(
                                m3_switch("set-auto-start", self.settings.auto_start, p).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let next = !this.settings.auto_start;
                                        match set_auto_start(next) {
                                            Ok(()) => {
                                                this.settings.auto_start = next;
                                                this.persist();
                                                this.set_toast(
                                                    if next {
                                                        "已开启开机自启"
                                                    } else {
                                                        "已关闭开机自启"
                                                    },
                                                    false,
                                                );
                                            }
                                            Err(e) => {
                                                this.set_toast(format!("设置开机自启失败: {}", e), true);
                                            }
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .text_color(p.on_surface)
                                            .child("允许局域网连接 (allow-lan)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("允许同一局域网内的手机或其他设备通过本机端口代理"),
                                    ),
                            )
                            .child(
                                m3_switch("set-allow-lan", self.settings.allow_lan, p).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.allow_lan = !this.settings.allow_lan;
                                        this.reload_or_save_runtime("已更新局域网共享设置", cx);
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .text_color(p.on_surface)
                                            .child("IPv6 支持"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("开启后内核允许处理并转发 IPv6 流量"),
                                    ),
                            )
                            .child(
                                m3_switch("set-ipv6", self.settings.ipv6, p).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.ipv6 = !this.settings.ipv6;
                                        this.reload_or_save_runtime("已更新 IPv6 设置", cx);
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.on_surface)
                                    .child("内核日志级别"),
                            )
                            .child(
                                ["debug", "info", "warning", "error", "silent"]
                                    .into_iter()
                                    .fold(div().flex().gap(px(6.)), |row, lvl| {
                                        let active = self.settings.log_level == lvl;
                                        row.child(
                                            div()
                                                .id(SharedString::from(format!("set-loglvl-{}", lvl)))
                                                .cursor_pointer()
                                                .px(px(12.))
                                                .py(px(5.))
                                                .rounded_full()
                                                .bg(if active {
                                                    p.secondary_container
                                                } else {
                                                    p.surface_container_low
                                                })
                                                .text_color(if active {
                                                    p.on_secondary_container
                                                } else {
                                                    p.on_surface_variant
                                                })
                                                .text_size(px(11.))
                                                .child(lvl)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.settings.log_level = lvl.to_string();
                                                    this.reload_or_save_runtime("已更新日志级别", cx);
                                                })),
                                        )
                                    }),
                            ),
                    ),
            )
            // 请求设置（用户代理 User-Agent + 校验 TLS 证书）
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(p.on_surface)
                            .child("请求"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(p.on_surface)
                                            .child("用户代理 (User-Agent)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.on_surface_variant)
                                            .child(if self.settings.user_agent.trim().is_empty() {
                                                "当前：默认".to_string()
                                            } else {
                                                format!("当前：{}", self.settings.user_agent)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&self.user_agent_input).cleanable(true)),
                                    )
                                    .child(
                                        m3_button(
                                            "btn-save-ua",
                                            "保存",
                                            Some(IconName::Check),
                                            M3ButtonStyle::Tonal,
                                            p,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.settings.user_agent = this
                                                .user_agent_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            this.persist();
                                            this.set_toast("已保存用户代理 (User-Agent)", false);
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(
                                [
                                    ("", "默认"),
                                    ("clash.meta", "clash.meta"),
                                    ("FlClash/v0.8", "FlClash"),
                                    ("mihomo/1.19", "mihomo"),
                                ]
                                .into_iter()
                                .fold(div().flex().flex_wrap().gap(px(6.)), |row, (val, label)| {
                                    let active = self.settings.user_agent.trim() == val;
                                    row.child(
                                        div()
                                            .id(SharedString::from(format!("ua-preset-{}", label)))
                                            .cursor_pointer()
                                            .px(px(12.))
                                            .py(px(4.))
                                            .rounded_full()
                                            .bg(if active {
                                                p.secondary_container
                                            } else {
                                                p.surface_container_low
                                            })
                                            .text_color(if active {
                                                p.on_secondary_container
                                            } else {
                                                p.on_surface_variant
                                            })
                                            .text_size(px(11.))
                                            .child(label)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.settings.user_agent = val.to_string();
                                                this.user_agent_input.update(cx, |s, cx| {
                                                    s.set_value(val.to_string(), window, cx)
                                                });
                                                this.persist();
                                                this.set_toast(
                                                    format!("用户代理已设为：{}", label),
                                                    false,
                                                );
                                                cx.notify();
                                            })),
                                    )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .h(px(1.))
                            .w_full()
                            .bg(p.outline_variant.opacity(0.35)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .text_color(p.on_surface)
                                            .child("校验 TLS 证书"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(if self.settings.verify_tls {
                                                p.on_surface_variant
                                            } else {
                                                p.warning
                                            })
                                            .child("关闭证书校验后，订阅和备份可能遭中间人攻击。"),
                                    ),
                            )
                            .child(
                                m3_switch("set-verify-tls", self.settings.verify_tls, p).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.verify_tls = !this.settings.verify_tls;
                                        this.persist();
                                        this.set_toast(
                                            if this.settings.verify_tls {
                                                "已开启 TLS 证书校验"
                                            } else {
                                                "已关闭 TLS 证书校验（仅建议用于自签名订阅）"
                                            },
                                            false,
                                        );
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            )
            // 端口与数据目录信息（支持自定义端口）
            .child(
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(p.on_surface)
                                    .child("代理端口与控制端口"),
                            )
                            .child(
                                m3_button(
                                    "btn-save-ports",
                                    "保存端口",
                                    Some(IconName::Check),
                                    M3ButtonStyle::Filled,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_port_settings(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("混合代理端口 (mixed-port，如 7897 / 17897)"),
                                    )
                                    .child(Input::new(&self.mixed_port_input)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("控制 API 端口 (controller-port，如 9097 / 19097)"),
                                    )
                                    .child(Input::new(&self.controller_port_input)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.on_surface_variant)
                            .child(format!(
                                "数据目录：{}  ·  内核日志：{}",
                                app_data_dir().display(),
                                MihomoManager::core_log_path().display()
                            )),
                    ),
            )
    }
}

impl Render for FlowProxyApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let page_title = match self.page {
            NavPage::Dashboard => "仪表盘",
            NavPage::Proxies => "节点选择",
            NavPage::Connections => "请求概览",
            NavPage::AppRules => "排除规则",
            NavPage::Profiles => "订阅管理",
            NavPage::Logs => "内核日志",
            NavPage::Settings => "设置",
        };

        div()
            .size_full()
            .bg(p.surface)
            .text_color(p.on_surface)
            .flex()
            .flex_row()
            // 左侧 Material 3 Navigation Rail
            .child(self.render_nav_rail(&p, cx))
            // 右侧主内容区
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // 顶部简洁页眉 + 状态提示条
                    .child(
                        div()
                            .px(px(28.))
                            .pt(px(22.))
                            .pb(px(12.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .child(
                                        div()
                                            .text_size(px(24.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(p.on_surface)
                                            .child(page_title),
                                    )
                                    .when_some(self.busy_text.clone(), |el, txt| {
                                        el.child(m3_badge(
                                            txt,
                                            p.secondary_container,
                                            p.on_secondary_container,
                                        ))
                                    })
                                    .when_some(self.available_update.clone(), |el, upd| {
                                        el.child(
                                            div()
                                                .id("header-update-pill")
                                                .cursor_pointer()
                                                .px(px(12.))
                                                .py(px(4.))
                                                .rounded_full()
                                                .bg(p.primary_container)
                                                .text_color(p.on_primary_container)
                                                .text_size(px(11.))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .child(format!("发现新版 {}", upd.latest_version))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.page = NavPage::Settings;
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .when_some(self.status_toast.clone(), |el, (msg, is_err)| {
                                el.child(
                                    div()
                                        .id("status-toast")
                                        .cursor_pointer()
                                        .px(px(14.))
                                        .py(px(6.))
                                        .rounded_full()
                                        .bg(if is_err {
                                            p.error_container
                                        } else {
                                            p.success_container
                                        })
                                        .text_color(if is_err { p.error } else { p.success })
                                        .text_size(px(12.))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(msg)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.status_toast = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    // 可滚动页面主体
                    .child(
                        div()
                            .id("main-content-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .px(px(28.))
                            .pb(px(28.))
                            .child(match self.page {
                                NavPage::Dashboard => {
                                    self.render_dashboard(&p, cx).into_any_element()
                                }
                                NavPage::Proxies => self.render_proxies(&p, cx).into_any_element(),
                                NavPage::Connections => {
                                    self.render_connections(&p, cx).into_any_element()
                                }
                                NavPage::AppRules => {
                                    self.render_app_rules(&p, cx).into_any_element()
                                }
                                NavPage::Profiles => {
                                    self.render_profiles(&p, cx).into_any_element()
                                }
                                NavPage::Logs => self.render_logs(&p, cx).into_any_element(),
                                NavPage::Settings => {
                                    self.render_settings(&p, cx).into_any_element()
                                }
                            }),
                    ),
            )
    }
}
