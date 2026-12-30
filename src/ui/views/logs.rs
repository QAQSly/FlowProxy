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
    pub(crate) fn render_logs(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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

}
