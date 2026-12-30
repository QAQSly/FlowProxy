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
    pub(crate) fn render_proxies(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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

}
