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
    pub(crate) fn render_dashboard(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
                                        site.reason.clone().unwrap_or_else(|| "不可达".into()),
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

}
