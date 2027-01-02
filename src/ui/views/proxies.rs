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
    pub(crate) fn measure_nodes(
        &mut self,
        group: String,
        targets: Vec<String>,
        select: bool,
        cx: &mut Context<Self>,
    ) {
        if self.busy_text.is_some() || targets.is_empty() {
            self.set_toast(if targets.is_empty() { "没有可测速的节点" } else { "请等待当前操作完成" }, true);
            cx.notify();
            return;
        }
        let port = self.settings.controller_port;
        let profile = self.settings.active_profile_id.clone();
        let current = self.snapshot.groups.iter().find(|g| g.name == group)
            .map(|g| g.now.clone()).unwrap_or_default();
        let mut history = self.node_history.clone();
        self.busy_text = Some(format!("正在测速 · {} 个节点", targets.len()));
        cx.notify();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let key = profile.clone().unwrap_or_default();
            let incumbent = current.clone();
            let (history, saved, snapshot, result) = bg.spawn(async move {
                let mut samples = Vec::with_capacity(targets.len());
                for chunk in targets.chunks(8) {
                    std::thread::scope(|scope| {
                        let jobs: Vec<_> = chunk.iter().map(|name| {
                            scope.spawn(move || {
                                let ms = MihomoManager::test_node_delay(port, name)
                                    .ok().filter(|d| *d > 0);
                                (name.clone(), ms)
                            })
                        }).collect();
                        samples.extend(jobs.into_iter().filter_map(|job| job.join().ok()));
                    });
                }
                let snapshot = MihomoManager::fetch_snapshot(port);
                let now = chrono::Utc::now().timestamp();
                history.record(&key, &samples, now);
                let saved = history.save().is_ok();
                let result = history.choose(&key, &samples, &incumbent, now);
                (history, saved, snapshot, result)
            }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                app.node_history = history;
                let active = snapshot.groups.iter().find(|g| g.name == group);
                let unchanged = active.is_some_and(|g| g.now == current);
                if app.settings.controller_port != port || app.settings.active_profile_id != profile
                    || !app.snapshot.core_running || !snapshot.core_running || active.is_none() {
                    app.set_toast("测速期间连接或订阅发生变化，已取消切换", true);
                } else {
                    app.snapshot = snapshot;
                    match result {
                        None => app.set_toast("本轮测速未发现可用节点", true),
                        Some(_) if !select => app.set_toast(
                            if saved { "测速完成，已更新评分" } else { "测速完成，历史保存失败" },
                            !saved,
                        ),
                        Some(_) if !unchanged => app.set_toast("当前选择已变化，保留新选择", false),
                        Some((name, score)) if name == current => {
                            app.set_toast(format!("保留当前节点 {name} · {score:.1} 分"), false);
                        }
                        Some((name, _)) => app.select_node(group, name, cx),
                    }
                }
                cx.notify();
            });
        }).detach();
    }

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
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                m3_button(
                                    "btn-toggle-smart-groups",
                                    format!("智能择优组 ({})", self.settings.smart_groups.len()),
                                    Some(IconName::Plus),
                                    if self.show_smart_group_panel {
                                        M3ButtonStyle::Filled
                                    } else {
                                        M3ButtonStyle::Tonal
                                    },
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_smart_group_panel = !this.show_smart_group_panel;
                                    cx.notify();
                                })),
                            )
                            .when_some(active_group, |el, grp| {
                                let gname = grp.name.clone();
                                let search_kw =
                                    self.proxy_search_input.read(cx).value().to_lowercase();
                                let candidates: Vec<String> = grp
                                    .all
                                    .iter()
                                    .filter(|n| {
                                        search_kw.is_empty()
                                            || n.to_lowercase().contains(&search_kw)
                                    })
                                    .cloned()
                                    .collect();
                                el.child(
                                    m3_button(
                                        "btn-pick-fastest-node",
                                        "综合择优",
                                        Some(IconName::Zap),
                                        M3ButtonStyle::Filled,
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_fastest_node(
                                            gname.clone(),
                                            candidates.clone(),
                                            cx,
                                        );
                                    })),
                                )
                            })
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
            // 可展开：自定义智能择优组管理面板
            .when(self.show_smart_group_panel, |el| {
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
                                                .child("自定义智能择优组（自动动态切到最快节点）"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.on_surface_variant)
                                                .child("创建后自动注入内核并置顶到主代理组，选中该组即可 24h 自动保持最低延迟"),
                                        ),
                                )
                                .child(
                                    m3_button(
                                        "btn-close-sg-panel",
                                        "收起",
                                        None,
                                        M3ButtonStyle::Outlined,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_smart_group_panel = false;
                                        cx.notify();
                                    })),
                                ),
                        )
                        // 一键预设模板
                        .child(
                            [
                                ("⚡ 全部最快", "", "剩余,到期,官网,倍率"),
                                ("🇺🇸 美国最快", "美国,US,United States,洛杉矶,硅谷", "剩余,到期"),
                                ("🇭🇰 香港最快", "香港,HK,Hong Kong", "剩余,到期"),
                                ("🇯🇵 日本最快", "日本,JP,Japan,东京,大阪", "剩余,到期"),
                                ("🇸🇬 新加坡最快", "新加坡,SG,Singapore,狮城", "剩余,到期"),
                            ]
                            .into_iter()
                            .fold(
                                div().flex().flex_wrap().items_center().gap(px(8.)),
                                |row, (title, inc, exc)| {
                                    row.child(
                                        div()
                                            .id(SharedString::from(format!("sg-preset-{}", title)))
                                            .cursor_pointer()
                                            .px(px(12.))
                                            .py(px(6.))
                                            .rounded_full()
                                            .bg(p.secondary_container)
                                            .text_color(p.on_secondary_container)
                                            .text_size(px(12.))
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .child(format!("+ {}", title))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.add_smart_group(
                                                    title.to_string(),
                                                    inc.to_string(),
                                                    exc.to_string(),
                                                    180,
                                                    cx,
                                                );
                                            })),
                                    )
                                },
                            ),
                        )
                        // 自定义创建表单
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .w(px(200.))
                                                .child(Input::new(&self.sg_name_input).cleanable(true)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(Input::new(&self.sg_include_input).cleanable(true)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(Input::new(&self.sg_exclude_input).cleanable(true)),
                                        )
                                        .child(
                                            [(60u32, "60s"), (180, "180s"), (300, "300s")]
                                                .into_iter()
                                                .fold(div().flex().gap(px(4.)), |row, (sec, lbl)| {
                                                    let sel = self.new_sg_interval == sec;
                                                    row.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "sg-int-{}",
                                                                sec
                                                            )))
                                                            .cursor_pointer()
                                                            .px(px(10.))
                                                            .py(px(6.))
                                                            .rounded_full()
                                                            .bg(if sel {
                                                                p.primary
                                                            } else {
                                                                p.surface_container_low
                                                            })
                                                            .text_color(if sel {
                                                                p.on_primary
                                                            } else {
                                                                p.on_surface_variant
                                                            })
                                                            .text_size(px(11.))
                                                            .child(lbl)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.new_sg_interval = sec;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                }),
                                        )
                                        .child(
                                            m3_button(
                                                "btn-create-sg",
                                                "创建并生效",
                                                Some(IconName::Check),
                                                M3ButtonStyle::Filled,
                                                p,
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let name =
                                                    this.sg_name_input.read(cx).value().to_string();
                                                let inc = this
                                                    .sg_include_input
                                                    .read(cx)
                                                    .value()
                                                    .to_string();
                                                let exc = this
                                                    .sg_exclude_input
                                                    .read(cx)
                                                    .value()
                                                    .to_string();
                                                let interval = this.new_sg_interval;
                                                this.sg_name_input
                                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                                this.sg_include_input
                                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                                this.sg_exclude_input
                                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                                this.add_smart_group(
                                                    name, inc, exc, interval, cx,
                                                );
                                            })),
                                        ),
                                ),
                        )
                        // 已创建的智能择优组列表
                        .when(!self.settings.smart_groups.is_empty(), |el2| {
                            el2.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .children(self.settings.smart_groups.iter().map(|sg| {
                                        let id_sw = sg.id.clone();
                                        let id_del = sg.id.clone();
                                        let inc_txt = if sg.include_keywords.is_empty() {
                                            "全部节点".to_string()
                                        } else {
                                            sg.include_keywords.clone()
                                        };
                                        div()
                                            .px(px(14.))
                                            .py(px(10.))
                                            .rounded(px(12.))
                                            .bg(p.surface_container_low)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(10.))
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
                                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                            .text_color(p.on_surface)
                                                            .child(sg.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(p.on_surface_variant)
                                                            .truncate()
                                                            .child(format!(
                                                                "匹配：{}  ·  间隔 {}s",
                                                                inc_txt, sg.interval_secs
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.))
                                                    .child(
                                                        m3_switch(
                                                            SharedString::from(format!(
                                                                "sw-sg-{}",
                                                                sg.id
                                                            )),
                                                            sg.enabled,
                                                            p,
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some(item) = this
                                                                    .settings
                                                                    .smart_groups
                                                                    .iter_mut()
                                                                    .find(|x| x.id == id_sw)
                                                                {
                                                                    item.enabled = !item.enabled;
                                                                }
                                                                this.reload_or_save_runtime(
                                                                    "已更新智能择优组",
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "del-sg-{}",
                                                                sg.id
                                                            )))
                                                            .cursor_pointer()
                                                            .size(px(32.))
                                                            .rounded_full()
                                                            .bg(p.surface_container_lowest)
                                                            .text_color(p.error)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(IconName::Trash)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.settings
                                                                        .smart_groups
                                                                        .retain(|x| x.id != id_del);
                                                                    this.reload_or_save_runtime(
                                                                        "已移除智能择优组",
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    ),
                                            )
                                    })),
                            )
                        }),
                )
            })
            // 节点搜索框
            .child(Input::new(&self.proxy_search_input).cleanable(true))
            .when(active_group.is_some(), |el| {
                el.child(div().text_size(px(12.)).text_color(p.on_surface_variant)
                    .child("综合择优按当前筛选测速，结合近 7 天最近 12 次的成功率、平均延迟与抖动。领先不超过 3 分时保留当前节点。"))
            })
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
                let profile = self.settings.active_profile_id.as_deref().unwrap_or_default();
                let now = chrono::Utc::now().timestamp();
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
                        let quality = self.node_history.quality(profile, &node_name, now);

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
                            .when_some(quality, |el, q| {
                                let summary = if q.success == 0.0 {
                                    format!("最近 {} 次测速均未成功", q.samples.len())
                                } else {
                                    format!("{:.1} 分 · 成功 {:.0}% · 均值 {:.0} · 抖动 {:.0} ms",
                                            q.score, q.success * 100., q.mean, q.jitter)
                                };
                                el.child(div().text_size(px(11.)).text_color(p.on_surface_variant)
                                        .child(summary))
                                    .child(div().flex().items_end().gap(px(3.)).h(px(18.))
                                        .children(q.samples.into_iter().map(|sample| {
                                            let height = sample.map_or(18., |ms| {
                                                3. + 15. * (ms as f32 / 500.).min(1.)
                                            });
                                            div().rounded(px(2.)).w(px(10.)).h(px(height))
                                                .bg(if sample.is_none() { p.error } else { p.primary })
                                        })))
                            })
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
