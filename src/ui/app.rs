use crate::config::{
    download_subscription, generate_runtime_config, load_settings, refresh_subscription,
    save_settings,
};
use crate::mihomo::MihomoManager;
use crate::model::{
    AppExclusionRule, AppRuleKind, AppSettings, ConnectionsSnapshot, DomainExclusionRule,
    DomainRuleKind, ExclusionMode, ExitIpInfo, LogEntry, ProxyMode, RunningProcess, RuntimeSnapshot,
    SiteStatus, SmartAutoGroup, UpdateInfo,
};
use crate::platform::{
    is_elevated, list_running_processes, pick_directory, pick_executable_file, pick_mihomo_binary,
    set_system_proxy,
};
use crate::sync::{
    LanSyncSession, export_backup_dialog, import_backup_dialog, merge_payload_into_settings,
    start_lan_sync_server,
};
use crate::tray::{TrayCommand, hide_main_window, start_system_tray};
use crate::updater::{CURRENT_VERSION, check_for_updates, download_and_schedule_replace};
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{m3_badge, nav_rail_item};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Window, div, px};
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
    pub(crate) page: NavPage,
    pub(crate) settings: AppSettings,
    pub(crate) mihomo: MihomoManager,
    pub(crate) snapshot: RuntimeSnapshot,
    pub(crate) connections: ConnectionsSnapshot,
    pub(crate) auto_refresh_conns: bool,
    pub(crate) expanded_conn_id: Option<String>,
    pub(crate) conn_route_filter: u8, // 0 = 全部, 1 = 仅代理, 2 = 仅直连
    // 仪表盘实时速率与波形历史（最近 24 个采样点，单位 B/s）
    pub(crate) last_total_down: u64,
    pub(crate) last_total_up: u64,
    pub(crate) down_speed_bps: u64,
    pub(crate) up_speed_bps: u64,
    pub(crate) speed_history: Vec<u64>,
    // 常用网站服务状态 & 出口 IP & 版本更新
    pub(crate) sites: Vec<SiteStatus>,
    pub(crate) exit_ip: Option<ExitIpInfo>,
    pub(crate) available_update: Option<UpdateInfo>,
    pub(crate) lan_sync: Option<LanSyncSession>,
    // 日志页状态
    pub(crate) logs: Vec<LogEntry>,
    pub(crate) log_level_filter: u8, // 0=全部, 1=INFO, 2=WARN, 3=ERROR
    // 节点页搜索与排序
    pub(crate) sort_nodes_by_delay: bool,
    pub(crate) show_smart_group_panel: bool,
    pub(crate) new_sg_interval: u32,
    pub(crate) selected_group: Option<String>,
    pub(crate) exclusion_tab: u8, // 0 = 应用分流, 1 = 域名分流
    pub(crate) new_domain_kind: DomainRuleKind,
    pub(crate) new_rule_target: String,
    pub(crate) editing_target_rule_id: Option<String>,
    pub(crate) running_processes: Vec<RunningProcess>,
    pub(crate) show_process_picker: bool,
    pub(crate) is_admin: bool,
    pub(crate) resolved_core: Option<std::path::PathBuf>,
    pub(crate) status_toast: Option<(String, bool)>, // (message, is_error)
    pub(crate) busy_text: Option<String>,

    // gpui-kit Input entities
    pub(crate) sub_name_input: Entity<InputState>,
    pub(crate) sub_url_input: Entity<InputState>,
    pub(crate) manual_app_input: Entity<InputState>,
    pub(crate) manual_domain_input: Entity<InputState>,
    pub(crate) proc_search_input: Entity<InputState>,
    pub(crate) conn_search_input: Entity<InputState>,
    pub(crate) proxy_search_input: Entity<InputState>,
    pub(crate) sg_name_input: Entity<InputState>,
    pub(crate) sg_include_input: Entity<InputState>,
    pub(crate) sg_exclude_input: Entity<InputState>,
    pub(crate) log_search_input: Entity<InputState>,
    pub(crate) mixed_port_input: Entity<InputState>,
    pub(crate) controller_port_input: Entity<InputState>,
    pub(crate) user_agent_input: Entity<InputState>,
}

impl FlowProxyApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = load_settings();
        let mihomo = MihomoManager::new();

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
        let sg_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("择优组名称（如：美国最快）"));
        let sg_include_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("包含关键词（逗号分隔，如：美国,US,洛杉矶；留空为全部）"));
        let sg_exclude_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("排除关键词（可选，如：剩余,到期,倍率）"));
        let log_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索内核日志关键词..."));
        let mixed_port_str = settings.mixed_port.to_string();
        let ctrl_port_str = settings.controller_port.to_string();
        let mixed_port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("如 7890");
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
            lan_sync: None,
            logs: Vec::new(),
            log_level_filter: 0,
            sort_nodes_by_delay: false,
            show_smart_group_panel: false,
            new_sg_interval: 180,
            selected_group: None,
            exclusion_tab: 0,
            new_domain_kind: DomainRuleKind::DomainSuffix,
            new_rule_target: String::new(),
            editing_target_rule_id: None,
            running_processes: Vec::new(),
            show_process_picker: false,
            is_admin: false,
            resolved_core: None,
            status_toast: None,
            busy_text: None,
            sub_name_input,
            sub_url_input,
            manual_app_input,
            manual_domain_input,
            proc_search_input,
            conn_search_input,
            proxy_search_input,
            sg_name_input,
            sg_include_input,
            sg_exclude_input,
            log_search_input,
            mixed_port_input,
            controller_port_input,
            user_agent_input,
        };

        // 把耗时的内核解压释放与管理员权限检测全部放到后台线程，确保主窗口零阻塞秒开
        app.init_startup_async(cx);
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

    fn init_startup_async(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (resolved, admin) = bg
                .spawn(async move {
                    let _ = MihomoManager::ensure_embedded_core();
                    let resolved = MihomoManager::resolve_binary(&settings);
                    let admin = is_elevated();
                    (resolved, admin)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.resolved_core = resolved;
                app.is_admin = admin;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn sync_kit_theme(dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
    }

    pub(crate) fn palette(&self) -> M3Palette {
        M3Palette::from_seed(self.settings.seed_color, self.settings.dark_mode)
    }

    pub(crate) fn persist(&mut self) {
        if let Err(e) = save_settings(&self.settings) {
            self.set_toast(format!("保存配置失败: {}", e), true);
        }
    }

    pub(crate) fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_toast = Some((msg.into(), is_error));
    }

    pub(crate) fn start_tray_listener(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn start_background_maintenance(&mut self, cx: &mut Context<Self>) {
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

            // 每 10 分钟检查一次各订阅是否到达各自配置的自动更新间隔
            loop {
                bg.timer(std::time::Duration::from_secs(600)).await;
                let due_tasks: Vec<(crate::model::ProfileItem, String, bool)> = this
                    .update(cx, |app, _| {
                        let now_ts = chrono::Local::now().timestamp();
                        app.settings
                            .profiles
                            .iter()
                            .filter(|p| {
                                p.auto_update_hours > 0
                                    && now_ts - p.updated_timestamp
                                        >= (p.auto_update_hours as i64) * 3600
                            })
                            .map(|p| {
                                (
                                    p.clone(),
                                    app.settings.user_agent.clone(),
                                    app.settings.verify_tls,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                for (prof, ua, verify_tls) in due_tasks {
                    let res = bg
                        .spawn(async move { refresh_subscription(&prof, &ua, verify_tls) })
                        .await;
                    if let Ok(updated) = res {
                        let _ = this.update(cx, |app, cx| {
                            let is_active =
                                app.settings.active_profile_id.as_deref() == Some(updated.id.as_str());
                            if let Some(slot) = app
                                .settings
                                .profiles
                                .iter_mut()
                                .find(|x| x.id == updated.id)
                            {
                                *slot = updated;
                            }
                            if is_active {
                                app.reload_or_save_runtime("已自动更新当前订阅", cx);
                            } else {
                                app.persist();
                                cx.notify();
                            }
                        });
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn toggle_lan_sync(&mut self, cx: &mut Context<Self>) {
        if let Some(sess) = self.lan_sync.take() {
            sess.stop();
            self.set_toast("已关闭局域网同步服务", false);
            cx.notify();
            return;
        }
        match start_lan_sync_server(&self.settings) {
            Ok(sess) => {
                self.lan_sync = Some(sess);
                self.set_toast("局域网同步已开启，请用手机端 FlowProxy 扫码", false);
            }
            Err(e) => self.set_toast(format!("启动同步服务失败: {}", e), true),
        }
        cx.notify();
    }

    pub(crate) fn export_backup(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg.spawn(async move { export_backup_dialog(&settings) }).await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(Some(path)) => app.set_toast(format!("配置已导出到 {}", path), false),
                    Ok(None) => {}
                    Err(e) => app.set_toast(format!("导出失败: {}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_backup(&mut self, cx: &mut Context<Self>) {
        let ua = self.settings.user_agent.clone();
        let verify_tls = self.settings.verify_tls;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let picked = bg.spawn(async move { import_backup_dialog() }).await;
            let payload = match picked {
                Ok(Some(p)) => p,
                Ok(None) => return,
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.set_toast(format!("{}", e), true);
                        cx.notify();
                    });
                    return;
                }
            };

            let (new_subs, added_domains) = this
                .update(cx, |app, cx| {
                    let res = merge_payload_into_settings(&mut app.settings, &payload);
                    app.busy_text = Some("正在同步导入订阅...".to_string());
                    cx.notify();
                    res
                })
                .unwrap_or_default();

            let downloaded = bg
                .spawn(async move {
                    let mut items = Vec::new();
                    for entry in new_subs {
                        if let Ok(mut item) =
                            download_subscription(&entry.name, &entry.url, &ua, verify_tls)
                        {
                            item.auto_update_hours = entry.auto_update_hours;
                            items.push(item);
                        }
                    }
                    items
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                let sub_cnt = downloaded.len();
                for item in downloaded {
                    if app.settings.active_profile_id.is_none() {
                        app.settings.active_profile_id = Some(item.id.clone());
                    }
                    app.settings.profiles.push(item);
                }
                app.reload_or_save_runtime("配置备份导入完成", cx);
                app.set_toast(
                    format!("导入完成：新增 {} 个订阅、{} 条域名排除", sub_cnt, added_domains),
                    false,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn check_updates_manual(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn trigger_self_update(&mut self, download_url: String, cx: &mut Context<Self>) {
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

    pub(crate) fn start_connections_poller(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn check_all_sites(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn check_exit_ip(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn refresh_logs_async(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn refresh_connections_async(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn close_single_connection(&mut self, id: String, cx: &mut Context<Self>) {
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

    pub(crate) fn close_all_connections(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn refresh_snapshot_async(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn toggle_core(&mut self, cx: &mut Context<Self>) {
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
                                // 启动成功后，自动同步 GLOBAL 组指向当前主组，并刷新系统代理通知浏览器
                                if let Some(first_grp) = app.snapshot.groups.first() {
                                    let target = if !first_grp.now.is_empty() {
                                        first_grp.now.clone()
                                    } else {
                                        first_grp.name.clone()
                                    };
                                    let port = app.settings.controller_port;
                                    let _ = MihomoManager::select_proxy(port, "GLOBAL", &target);
                                }
                                if app.settings.system_proxy {
                                    let _ = set_system_proxy(
                                        true,
                                        app.settings.mixed_port,
                                        &app.settings.bypass_domains,
                                    );
                                }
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

    pub(crate) fn reload_or_save_runtime(&mut self, toast_msg: &'static str, cx: &mut Context<Self>) {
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

    pub(crate) fn toggle_system_proxy(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn toggle_tun_mode(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn switch_proxy_mode(&mut self, mode: ProxyMode, cx: &mut Context<Self>) {
        self.settings.proxy_mode = mode;
        self.persist();
        let port = self.settings.controller_port;
        let running = self.snapshot.core_running;

        if running {
            // 切换到全局模式时，同步把内置 GLOBAL 组指向当前选中的主组/节点，防止 GLOBAL 指向不可用默认项
            let global_target = if mode == ProxyMode::Global {
                self.snapshot
                    .groups
                    .iter()
                    .find(|g| Some(&g.name) == self.selected_group.as_ref())
                    .or_else(|| self.snapshot.groups.first())
                    .map(|g| {
                        if !g.now.is_empty() {
                            g.now.clone()
                        } else {
                            g.name.clone()
                        }
                    })
            } else {
                None
            };
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let res = bg
                    .spawn(async move {
                        MihomoManager::set_mode(port, mode)?;
                        if let Some(target) = global_target {
                            let _ = MihomoManager::select_proxy(port, "GLOBAL", &target);
                        }
                        Ok::<(), anyhow::Error>(())
                    })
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

    pub(crate) fn select_node(&mut self, group: String, node: String, cx: &mut Context<Self>) {
        let port = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    MihomoManager::select_proxy(port, &group, &node)?;
                    // 同步更新 GLOBAL 组指向，确保切到全局模式也走用户刚选的节点
                    let _ = MihomoManager::select_proxy(port, "GLOBAL", &node);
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

    pub(crate) fn select_fastest_node(
        &mut self,
        group_name: String,
        candidates: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let port = self.settings.controller_port;
        // 过滤掉 DIRECT / REJECT 与组名本身
        let targets: Vec<String> = candidates
            .into_iter()
            .filter(|n| {
                !n.eq_ignore_ascii_case("DIRECT")
                    && !n.eq_ignore_ascii_case("REJECT")
                    && !self.snapshot.groups.iter().any(|g| &g.name == n)
            })
            .collect();

        if targets.is_empty() {
            self.set_toast("当前筛选下没有可测速的节点", true);
            cx.notify();
            return;
        }

        self.busy_text = Some(format!("正在从 {} 个节点中寻找最快线路...", targets.len()));
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    let mut best: Option<(String, u32)> = None;
                    for chunk in targets.chunks(8) {
                        let mut handles = Vec::new();
                        for name in chunk {
                            let n = name.clone();
                            handles.push(std::thread::spawn(move || {
                                let d = MihomoManager::test_node_delay(port, &n).ok();
                                (n, d)
                            }));
                        }
                        for h in handles {
                            if let Ok((name, Some(ms))) = h.join() {
                                if ms > 0 {
                                    match &best {
                                        Some((_, cur_ms)) if ms >= *cur_ms => {}
                                        _ => best = Some((name, ms)),
                                    }
                                }
                            }
                        }
                    }

                    if let Some((ref best_name, best_ms)) = best {
                        let _ = MihomoManager::select_proxy(port, &group_name, best_name);
                        let _ = MihomoManager::select_proxy(port, "GLOBAL", best_name);
                        let snap = MihomoManager::fetch_snapshot(port);
                        Ok::<(RuntimeSnapshot, String, u32), anyhow::Error>((
                            snap,
                            best_name.clone(),
                            best_ms,
                        ))
                    } else {
                        Err(anyhow::anyhow!("所有候选节点均测速超时"))
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match res {
                    Ok((snap, best_name, best_ms)) => {
                        app.snapshot = snap;
                        app.set_toast(
                            format!("已自动切至最快节点：{} ({} ms)", best_name, best_ms),
                            false,
                        );
                    }
                    Err(e) => app.set_toast(format!("{}", e), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn add_smart_group(
        &mut self,
        name: String,
        include_keywords: String,
        exclude_keywords: String,
        interval_secs: u32,
        cx: &mut Context<Self>,
    ) {
        let clean_name = name.trim().to_string();
        if clean_name.is_empty() {
            self.set_toast("请输入智能择优组名称", true);
            cx.notify();
            return;
        }
        if self
            .settings
            .smart_groups
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(&clean_name))
        {
            self.set_toast(format!("择优组「{}」已存在", clean_name), false);
            cx.notify();
            return;
        }
        self.settings.smart_groups.insert(
            0,
            SmartAutoGroup {
                id: Uuid::new_v4().to_string(),
                name: clean_name.clone(),
                include_keywords: include_keywords.trim().to_string(),
                exclude_keywords: exclude_keywords.trim().to_string(),
                interval_secs,
                tolerance_ms: 50,
                enabled: true,
            },
        );
        self.reload_or_save_runtime("已添加自定义智能择优组", cx);
    }

    pub(crate) fn test_group_delays(&mut self, group_name: String, cx: &mut Context<Self>) {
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

    pub(crate) fn import_subscription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(crate) fn add_app_rule(&mut self, name: String, pattern: String, kind: AppRuleKind, note: String, cx: &mut Context<Self>) {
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
                target: self.new_rule_target.clone(),
            },
        );
        self.reload_or_save_runtime("已添加应用分流规则", cx);
    }

    /// 收集当前可选的分流目标出口（默认直连/代理 + 智能择优组 + 订阅策略组 + REJECT）
    pub(crate) fn available_route_targets(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

        let default_label = if self.settings.exclusion_mode == ExclusionMode::Blacklist {
            "默认直连 (DIRECT)".to_string()
        } else {
            "默认代理组".to_string()
        };
        out.push((String::new(), default_label));
        seen.insert(String::new());

        if self.settings.exclusion_mode == ExclusionMode::Whitelist {
            out.push(("DIRECT".to_string(), "直连 (DIRECT)".to_string()));
            seen.insert("DIRECT".to_string());
        } else {
            seen.insert("DIRECT".to_string());
        }

        for sg in self.settings.smart_groups.iter().filter(|g| g.enabled) {
            if seen.insert(sg.name.clone()) {
                out.push((sg.name.clone(), format!("⚡ {}", sg.name)));
            }
        }

        for g in &self.snapshot.groups {
            if matches!(g.name.as_str(), "GLOBAL" | "DIRECT" | "REJECT") {
                continue;
            }
            if seen.insert(g.name.clone()) {
                out.push((g.name.clone(), g.name.clone()));
            }
        }

        if seen.insert("REJECT".to_string()) {
            out.push(("REJECT".to_string(), "拦截 (REJECT)".to_string()));
        }
        out
    }

    pub(crate) fn add_domain_rule(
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
                target: self.new_rule_target.clone(),
            },
        );
        self.reload_or_save_runtime("已添加域名排除规则", cx);
    }

    pub(crate) fn scan_running_processes(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn pick_exe_and_add(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn pick_dir_and_add(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn pick_mihomo_path(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn save_port_settings(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn download_mihomo_core(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn render_nav_rail(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
