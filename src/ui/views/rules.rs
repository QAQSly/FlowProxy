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
    pub(crate) fn render_app_rules(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
        let route_targets = self.available_route_targets();
        let default_target_tag = if self.settings.exclusion_mode == ExclusionMode::Blacklist {
            "DIRECT"
        } else {
            "PROXY"
        };

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.render_scenes(p, cx))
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
                                            .child("应用与域名分流控制（支持指定应用走不同节点 / 择优组 / 直连）"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.on_surface_variant)
                                            .child("可为任意应用或域名单独指定出口（如 Codex 走美国最快、Unity 走全局最快、国内软件直连），修改后自动热重载"),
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
                                    this.reload_or_save_runtime("分流规则已刷新", cx);
                                })),
                            ),
                    )
                    // 黑名单 / 白名单分段按钮
                    .child(
                        [
                            (ExclusionMode::Blacklist, "黑名单模式（默认直连，可为单项指定节点/择优组）"),
                            (ExclusionMode::Whitelist, "白名单模式（仅以下应用与域名走指定代理，其余直连）"),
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
            // 应用分流 / 域名分流 子标签切换
            .child(
                [
                    (0u8, format!("应用分流（{} 条生效）", app_enabled)),
                    (1u8, format!("域名分流（{} 条生效）", domain_enabled)),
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
            // 域名分流面板（exclusion_tab == 1）
            .when(self.exclusion_tab == 1, |el| {
                let target_tag = default_target_tag;
                let targets_for_add = route_targets.clone();
                let targets_for_list = route_targets.clone();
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
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.on_surface_variant)
                                        .child("新规则出口："),
                                )
                                .children(targets_for_add.into_iter().enumerate().map(|(ti, (val, label))| {
                                    let active = self.new_rule_target == val;
                                    div()
                                        .id(SharedString::from(format!("dom-new-tgt-{}", ti)))
                                        .cursor_pointer()
                                        .px(px(10.))
                                        .py(px(4.))
                                        .rounded_full()
                                        .bg(if active { p.primary } else { p.surface_container_lowest })
                                        .text_color(if active { p.on_primary } else { p.on_surface_variant })
                                        .text_size(px(11.))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.new_rule_target = val.clone();
                                            cx.notify();
                                        }))
                                })),
                        )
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
                                        "添加域名规则",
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
                            let rid_edit = rule.id.clone();
                            let resolved_tgt = rule.resolved_target(target_tag).to_string();
                            let is_custom = !rule.target.trim().is_empty() && resolved_tgt != "DIRECT";
                            let is_editing = self.editing_target_rule_id.as_deref() == Some(rule.id.as_str());
                            let preview = rule.to_mihomo_rule(&resolved_tgt);
                            let card_targets = targets_for_list.clone();

                            m3_card(p)
                                .py(px(14.))
                                .px(px(18.))
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(
                                    div()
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
                                                .gap(px(10.))
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!("dom-tgt-pill-{}", rule.id)))
                                                        .cursor_pointer()
                                                        .px(px(12.))
                                                        .py(px(5.))
                                                        .rounded_full()
                                                        .bg(if is_custom {
                                                            p.primary_container
                                                        } else {
                                                            p.surface_container_low
                                                        })
                                                        .text_color(if is_custom {
                                                            p.on_primary_container
                                                        } else {
                                                            p.on_surface_variant
                                                        })
                                                        .text_size(px(11.))
                                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                        .child(format!("→ {}", resolved_tgt))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            if this.editing_target_rule_id.as_deref() == Some(rid_edit.as_str()) {
                                                                this.editing_target_rule_id = None;
                                                            } else {
                                                                this.editing_target_rule_id = Some(rid_edit.clone());
                                                            }
                                                            cx.notify();
                                                        })),
                                                )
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
                                                            "已更新域名分流状态",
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
                                                                "已移除域名分流规则",
                                                                cx,
                                                            );
                                                        })),
                                                ),
                                        ),
                                )
                                .when(is_editing, |card| {
                                    let rid_pick = rule.id.clone();
                                    let cur_raw = rule.target.clone();
                                    card.child(
                                        div()
                                            .pt(px(8.))
                                            .border_t_1()
                                            .border_color(p.outline_variant)
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.on_surface_variant)
                                                    .child("选择出口："),
                                            )
                                            .children(card_targets.into_iter().enumerate().map(|(ci, (val, label))| {
                                                let active = cur_raw == val;
                                                let rid_set = rid_pick.clone();
                                                div()
                                                    .id(SharedString::from(format!("dom-pick-{}-{}", rid_set, ci)))
                                                    .cursor_pointer()
                                                    .px(px(10.))
                                                    .py(px(4.))
                                                    .rounded_full()
                                                    .bg(if active { p.primary } else { p.surface_container_low })
                                                    .text_color(if active { p.on_primary } else { p.on_surface })
                                                    .text_size(px(11.))
                                                    .child(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(item) = this
                                                            .settings
                                                            .domain_exclusions
                                                            .iter_mut()
                                                            .find(|r| r.id == rid_set)
                                                        {
                                                            item.target = val.clone();
                                                        }
                                                        this.editing_target_rule_id = None;
                                                        this.reload_or_save_runtime("已更新域名出口并热重载", cx);
                                                    }))
                                            })),
                                    )
                                })
                        })),
                )
            })
            // 应用分流面板（exclusion_tab == 0）
            .when(self.exclusion_tab == 0, |el| {
                let targets_for_add = route_targets.clone();
                let targets_for_list = route_targets.clone();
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
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.on_surface_variant)
                                        .child("新规则出口："),
                                )
                                .children(targets_for_add.into_iter().enumerate().map(|(ti, (val, label))| {
                                    let active = self.new_rule_target == val;
                                    div()
                                        .id(SharedString::from(format!("app-new-tgt-{}", ti)))
                                        .cursor_pointer()
                                        .px(px(10.))
                                        .py(px(4.))
                                        .rounded_full()
                                        .bg(if active { p.primary } else { p.surface_container_lowest })
                                        .text_color(if active { p.on_primary } else { p.on_surface_variant })
                                        .text_size(px(11.))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.new_rule_target = val.clone();
                                            cx.notify();
                                        }))
                                })),
                        )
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
                                        "按整个目录添加",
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
                                                    "添加",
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
                // 已配置的应用分流规则列表
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .children(self.settings.app_exclusions.iter().map(|rule| {
                            let rid_toggle = rule.id.clone();
                            let rid_del = rule.id.clone();
                            let rid_edit = rule.id.clone();
                            let resolved_tgt = rule.resolved_target(default_target_tag).to_string();
                            let is_custom = !rule.target.trim().is_empty() && resolved_tgt != "DIRECT";
                            let is_editing = self.editing_target_rule_id.as_deref() == Some(rule.id.as_str());
                            let preview = rule.to_mihomo_rule(&resolved_tgt);
                            let card_targets = targets_for_list.clone();

                            m3_card(p)
                                .py(px(14.))
                                .px(px(18.))
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(
                                    div()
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
                                                .gap(px(10.))
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!("app-tgt-pill-{}", rule.id)))
                                                        .cursor_pointer()
                                                        .px(px(12.))
                                                        .py(px(5.))
                                                        .rounded_full()
                                                        .bg(if is_custom {
                                                            p.primary_container
                                                        } else {
                                                            p.surface_container_low
                                                        })
                                                        .text_color(if is_custom {
                                                            p.on_primary_container
                                                        } else {
                                                            p.on_surface_variant
                                                        })
                                                        .text_size(px(11.))
                                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                        .child(format!("→ {}", resolved_tgt))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            if this.editing_target_rule_id.as_deref() == Some(rid_edit.as_str()) {
                                                                this.editing_target_rule_id = None;
                                                            } else {
                                                                this.editing_target_rule_id = Some(rid_edit.clone());
                                                            }
                                                            cx.notify();
                                                        })),
                                                )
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
                                                        this.reload_or_save_runtime("已更新应用分流状态", cx);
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
                                                            this.reload_or_save_runtime("已移除应用分流规则", cx);
                                                        })),
                                                ),
                                        ),
                                )
                                .when(is_editing, |card| {
                                    let rid_pick = rule.id.clone();
                                    let cur_raw = rule.target.clone();
                                    card.child(
                                        div()
                                            .pt(px(8.))
                                            .border_t_1()
                                            .border_color(p.outline_variant)
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.on_surface_variant)
                                                    .child("选择该应用出口："),
                                            )
                                            .children(card_targets.into_iter().enumerate().map(|(ci, (val, label))| {
                                                let active = cur_raw == val;
                                                let rid_set = rid_pick.clone();
                                                div()
                                                    .id(SharedString::from(format!("app-pick-{}-{}", rid_set, ci)))
                                                    .cursor_pointer()
                                                    .px(px(10.))
                                                    .py(px(4.))
                                                    .rounded_full()
                                                    .bg(if active { p.primary } else { p.surface_container_low })
                                                    .text_color(if active { p.on_primary } else { p.on_surface })
                                                    .text_size(px(11.))
                                                    .child(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(item) = this
                                                            .settings
                                                            .app_exclusions
                                                            .iter_mut()
                                                            .find(|r| r.id == rid_set)
                                                        {
                                                            item.target = val.clone();
                                                        }
                                                        this.editing_target_rule_id = None;
                                                        this.reload_or_save_runtime("已更新应用出口并热重载", cx);
                                                    }))
                                            })),
                                    )
                                })
                        })),
                )
            })
    }
}
