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
    pub(crate) fn render_connections(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
            if let Some(endpoint) = c.chains.last() {
                if endpoint.eq_ignore_ascii_case("DIRECT") {
                    direct_count += 1;
                } else {
                    proxy_count += 1;
                }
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
                let route = c.chains.last().map(|s| s.eq_ignore_ascii_case("DIRECT"));
                let route_ok = match self.conn_route_filter {
                    1 => route == Some(false),
                    2 => route == Some(true),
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
                            "出口未报告".to_string()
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
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.primary)
                                                .child(crate::routing::explain(conn, &self.settings)),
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

}
