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
    pub(crate) fn render_profiles(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
                                            .child(format!("更新于 {} · {}", prof.updated_at, if prof.url.is_empty() { "本地快照" } else { "远程订阅" })),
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
                                    )
                                    .when(!prof.url.is_empty(), |el| el.child({
                                        let pid_auto = prof.id.clone();
                                        let cur_hours = prof.auto_update_hours;
                                        div()
                                            .mt(px(6.))
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.on_surface_variant)
                                                    .child("自动更新间隔："),
                                            )
                                            .child(
                                                [
                                                    (0u32, "关闭"),
                                                    (6, "6h"),
                                                    (12, "12h"),
                                                    (24, "24h"),
                                                    (72, "72h"),
                                                ]
                                                .into_iter()
                                                .fold(div().flex().gap(px(5.)), |row, (h, lbl)| {
                                                    let sel = cur_hours == h;
                                                    let pid = pid_auto.clone();
                                                    row.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "prof-auto-{}-{}",
                                                                pid, h
                                                            )))
                                                            .cursor_pointer()
                                                            .px(px(9.))
                                                            .py(px(3.))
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
                                                                    if let Some(slot) = this
                                                                        .settings
                                                                        .profiles
                                                                        .iter_mut()
                                                                        .find(|x| x.id == pid)
                                                                    {
                                                                        slot.auto_update_hours = h;
                                                                    }
                                                                    this.persist();
                                                                    this.set_toast(
                                                                        if h == 0 {
                                                                            "已关闭该订阅自动更新"
                                                                                .to_string()
                                                                        } else {
                                                                            format!(
                                                                                "已设置该订阅每 {} 小时自动更新",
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
                                            )
                                    })),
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
                                    .when(!prof.url.is_empty(), |el| {
                                        let previous = std::path::Path::new(&prof.file_path).with_extension("previous.yaml");
                                        [false, true].into_iter().filter(|restore| !restore || previous.exists()).fold(el, |el, restore| {
                                            let item = prof_refresh.clone();
                                            el.child(m3_button(
                                                SharedString::from(format!("profile-{restore}-{}", item.id)),
                                                if restore { "恢复上版" } else { "更新" },
                                                Some(IconName::RefreshCw), M3ButtonStyle::Tonal, p,
                                            ).on_click(cx.listener(move |this, _, _, cx| {
                                                if this.busy_text.is_some() { return; }
                                                let item = item.clone();
                                                let settings = this.settings.clone();
                                                let bg = cx.background_executor().clone();
                                                this.busy_text = Some("正在验证订阅…".into());
                                                cx.notify();
                                                cx.spawn(async move |this, cx| {
                                                    let result = bg.spawn(async move {
                                                        if restore { crate::config::restore_profile(&item, &settings) }
                                                        else { refresh_subscription(&item, &settings) }
                                                    }).await;
                                                    let _ = this.update(cx, |app, cx| {
                                                        app.busy_text = None;
                                                        match result {
                                                            Ok(updated) => {
                                                                if let Some(slot) = app.settings.profiles.iter_mut().find(|x| x.id == updated.id) {
                                                                    *slot = updated;
                                                                    app.reload_or_save_runtime(if restore { "已恢复上一版，自动更新已暂停" } else { "订阅更新成功" }, cx);
                                                                }
                                                            }
                                                            Err(e) => app.set_toast(format!("原订阅保留：{e}"), true),
                                                        }
                                                        cx.notify();
                                                    });
                                                }).detach();
                                            })))
                                        })
                                    })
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

}
