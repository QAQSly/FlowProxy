#![allow(unused_imports)]
use crate::config::{app_data_dir, refresh_subscription};
use crate::mihomo::MihomoManager;
use crate::model::{
    AppExclusionRule, AppRuleKind, DomainRuleKind, ExclusionMode, LogEntry, ProxyMode,
    RunningProcess, SeedColor, format_bytes,
};
use crate::platform::set_auto_start;
use crate::ui::app::{FlowProxyApp, NavPage};
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{
    M3ButtonStyle, delay_colors, m3_badge, m3_button, m3_card, m3_switch, m3_tonal_card,
};
use crate::updater::CURRENT_VERSION;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, div, px};
use std::collections::HashSet;

impl FlowProxyApp {
    pub(crate) fn render_settings(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
            // AI / MCP 集成配置
            .child({
                let exe_path = std::env::current_exe()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| "FlowProxy-windows-x64.exe".to_string());
                let mcp_snippet = format!(
                    "{{\n  \"mcpServers\": {{\n    \"flowproxy\": {{\n      \"command\": \"{}\",\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}",
                    exe_path
                );
                let snippet_copy = mcp_snippet.clone();
                m3_card(p)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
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
                                            .child("AI / MCP 集成"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("让 Antigravity / Cursor / Claude / Codex 直接控制代理、选最快节点与管理排除规则"),
                                    ),
                            )
                            .child(
                                m3_button(
                                    "btn-copy-mcp-cfg",
                                    "复制 MCP 配置",
                                    Some(IconName::Check),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                        snippet_copy.clone(),
                                    ));
                                    this.set_toast("已复制 MCP 配置 JSON 到剪贴板", false);
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .rounded(px(12.))
                            .bg(p.surface_container_low)
                            .p(px(12.))
                            .text_size(px(11.))
                            .text_color(p.on_surface_variant)
                            .child(mcp_snippet),
                    )
            })
            // 跨端同步与配置备份（局域网扫码 + 本地 JSON 导入/导出）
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
                            .gap(px(10.))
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
                                            .child("跨端同步与配置备份"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("同 Wi-Fi 下手机扫码一键同步订阅与域名排除，或导出/导入 JSON 备份"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                m3_button(
                                    "btn-toggle-lan-sync",
                                    if self.lan_sync.is_some() {
                                        "关闭同步二维码"
                                    } else {
                                        "生成手机同步二维码"
                                    },
                                    Some(IconName::Globe),
                                    if self.lan_sync.is_some() {
                                        M3ButtonStyle::Danger
                                    } else {
                                        M3ButtonStyle::Filled
                                    },
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_lan_sync(cx);
                                })),
                            )
                            .child(
                                m3_button(
                                    "btn-export-backup",
                                    "导出配置备份",
                                    Some(IconName::Download),
                                    M3ButtonStyle::Tonal,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.export_backup(cx);
                                })),
                            )
                            .child(
                                m3_button(
                                    "btn-import-backup",
                                    "导入配置备份",
                                    Some(IconName::Folder),
                                    M3ButtonStyle::Outlined,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_backup(cx);
                                })),
                            ),
                    )
                    .when_some(self.lan_sync.clone(), |el, sess| {
                        let w = sess.qr_width;
                        let cell_px = if w > 0 { (180.0 / w as f32).clamp(3.0, 6.0) } else { 4.0 };
                        let white = gpui_kit::rgb(0xFFFFFF);
                        let black = gpui_kit::rgb(0x111111);
                        el.child(
                            div()
                                .rounded(px(16.))
                                .bg(p.surface_container_low)
                                .p(px(16.))
                                .flex()
                                .items_center()
                                .gap(px(18.))
                                .child(
                                    div()
                                        .p(px(10.))
                                        .rounded(px(12.))
                                        .bg(white)
                                        .flex()
                                        .flex_col()
                                        .children((0..w).map(|y| {
                                            div().flex().flex_row().children((0..w).map(|x| {
                                                let dark = sess.qr_cells[y * w + x];
                                                div()
                                                    .w(px(cell_px))
                                                    .h(px(cell_px))
                                                    .bg(if dark { black } else { white })
                                            }))
                                        })),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(14.))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(p.on_surface)
                                                .child("请使用手机端 FlowProxy 扫描左侧二维码"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.on_surface_variant)
                                                .child("仅在可信 Wi-Fi 内使用，HTTP 明文传输。成功拉取一次或 5 分钟后关闭。"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.primary)
                                                .truncate()
                                                .child(sess.url.clone()),
                                        ),
                                ),
                        )
                    }),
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
                                            .child("混合代理端口 (mixed-port，默认 7890)"),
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

