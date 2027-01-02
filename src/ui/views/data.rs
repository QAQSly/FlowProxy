use crate::data::{History, WebDav, merge_profiles};
use crate::model::format_bytes;
use crate::sync::SyncPayload;
use crate::ui::app::FlowProxyApp;
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{M3ButtonStyle, m3_badge, m3_button, m3_card};
use chrono::{Duration, Local};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Div, Entity, SharedString, Window, div, px};
use std::collections::HashSet;

pub(crate) struct DataState {
    pub history: History,
    days: i64,
    confirm_clear: bool,
    selected: HashSet<String>,
    alias: Entity<InputState>,
    budget: Entity<InputState>,
    url: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    passphrase: Entity<InputState>,
    preview: Option<SyncPayload>,
}

impl DataState {
    pub fn new(window: &mut Window, cx: &mut Context<FlowProxyApp>) -> Self {
        let history = History::load();
        let budget = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).placeholder("本月流量预算（GiB，0 表示关闭）");
            if history.budget_gib > 0 {
                input.set_value(history.budget_gib.to_string(), window, cx);
            }
            input
        });
        Self {
            history,
            budget,
            alias: cx.new(|cx| InputState::new(window, cx).placeholder("为选中的订阅设置显示名称")),
            days: 7,
            confirm_clear: false,
            selected: HashSet::new(),
            url: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("完整文件地址，如 https://dav.example/flowproxy/backup.flow")
            }),
            user: cx.new(|cx| InputState::new(window, cx).placeholder("WebDAV 用户名")),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("WebDAV 密码")
                    .masked(true)
            }),
            passphrase: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("独立备份口令，至少 12 个字符")
                    .masked(true)
            }),
            preview: None,
        }
    }
}

impl Drop for DataState {
    fn drop(&mut self) {
        self.history.save();
    }
}

fn title(text: &'static str, p: &M3Palette) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(p.on_surface)
        .child(text)
}

fn note(text: impl Into<SharedString>, p: &M3Palette) -> Div {
    div()
        .text_size(px(12.))
        .text_color(p.on_surface_variant)
        .child(text.into())
}

fn row() -> Div {
    div().flex().items_center().gap(px(10.))
}

impl FlowProxyApp {
    pub(crate) fn render_data(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.traffic_card(p, cx))
            .child(self.merge_card(p, cx))
            .child(self.webdav_card(p, cx))
    }

    fn traffic_card(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let history = &self.data.history;
        let summary = history.summary(today, self.data.days);
        let mut ranking = summary.apps.into_iter().collect::<Vec<_>>();
        ranking.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
        let mut days = Vec::new();
        for d in (0..self.data.days).rev() {
            let date = today - Duration::days(d);
            let bytes = history
                .days
                .get(&date.to_string())
                .map(|v| v.upload.saturating_add(v.download))
                .unwrap_or_default();
            days.push((date, bytes));
        }
        let peak = days.iter().map(|(_, n)| *n).max().unwrap_or(0);
        let totals = summary.download.saturating_add(summary.upload);

        m3_card(p).flex().flex_col().gap(px(12.))
            .child(row().justify_between().child(title("流量历史",p))
                .child(row().children([(1,"今天"), (7,"近 7 天"), (30,"近 30 天")].into_iter()
                    .map(|(num, label)| {
                        let style = if num == self.data.days {M3ButtonStyle::Tonal} else {M3ButtonStyle::Outlined};
                        m3_button(SharedString::from(format!("history-{num}")), label, None, style,p)
                            .on_click(cx.listener(move |app,_,_,cx| {
                                app.data.days=num;
                                cx.notify();
                            }))
                    }))))
            .child(row().child(div().text_size(px(23.)).text_color(p.primary)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD).child(format_bytes(totals)))
                .child(m3_badge(format!("下载  {}",format_bytes(summary.download)),p.secondary_container,p.on_secondary_container))
                .child(m3_badge(format!("上传  {}",format_bytes(summary.upload)),p.surface_container_high,p.on_surface_variant)))
            .when(self.data.days > 1, |card| card
                .child(div().flex().h(px(55.)).items_end().gap(px(4.)).children(days.iter().map(|(_,bytes)| {
                    div().flex_1().rounded(px(4.)).h(px((52. * *bytes as f32 / peak.max(1) as f32).max(3.)))
                        .bg(if *bytes > 0 {p.primary} else {p.surface_container_high})
                })))
                .child(row().justify_between()
                    .child(note(days[0].0.format("%m-%d").to_string(),p))
                    .child(note(format!("每日合计  ·  峰值 {}",format_bytes(peak)),p))
                    .child(note("今天",p))))
            .child(title("应用流量排行",p))
            .when(ranking.is_empty(), |c| c.child(note("暂无数据，启动代理并产生连接后将自动统计。",p)))
            .children(ranking.into_iter().take(8).enumerate().map(|(i,(app,bytes))|
                row().justify_between()
                    .child(note(format!("{:02}    {app}",i+1),p))
                    .child(div().text_size(px(13.)).text_color(p.on_surface).child(format_bytes(bytes)))))
            .child(note("总量取自内核计数器，包含直连。应用排行按连接采样，可能遗漏短连接。本机保留 31 天，不记录域名。",p))
            .child(self.budget_row(p,cx))
            .when(history.save_error, |c| c.child(div().text_color(p.error).text_size(px(12.)).child("本地流量文件读写失败，请检查数据目录。")))
            .child(row()
                .child(m3_button("traffic-pause",if history.paused {"恢复统计"} else {"暂停统计"},None,M3ButtonStyle::Outlined,p)
                    .on_click(cx.listener(|app,_,_,cx| {
                        let paused = app.data.history.paused;
                        app.data.history.set_paused(!paused);
                        app.data.confirm_clear=false;
                        cx.notify();
                    })))
                .child(m3_button("traffic-clear",if self.data.confirm_clear {"确认清除历史"} else {"清除历史"},None,M3ButtonStyle::Danger,p)
                    .on_click(cx.listener(|app,_,_,cx| {
                        if app.data.confirm_clear {
                            let history = &mut app.data.history;
                            history.days.clear();
                            history.set_budget(history.budget_gib);
                            history.set_paused(history.paused);
                        }
                        app.data.confirm_clear = !app.data.confirm_clear;
                        cx.notify();
                    })))
                .when(self.data.confirm_clear,|r| r.child(
                    m3_button("traffic-cancel","取消",None,M3ButtonStyle::Outlined,p)
                        .on_click(cx.listener(|app,_,_,cx| {
                            app.data.confirm_clear=false;
                            cx.notify();
                        })))))
    }

    fn budget_row(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        let history = &self.data.history;
        let used = history.monthly_bytes(Local::now().date_naive());
        let limit = u64::from(history.budget_gib) << 30;
        let label = if limit == 0 {
            "预算提醒已关闭".to_owned()
        } else {
            format!(
                "预算 {} GiB  ·  使用 {:.1}%",
                history.budget_gib,
                100.0 * used as f64 / limit as f64
            )
        };
        let color = if limit > 0 && used >= limit / 5 * 4 {
            p.warning
        } else {
            p.primary
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                row().child(title("本月预算", p)).child(
                    div()
                        .text_color(color)
                        .text_size(px(13.))
                        .child(format!("累计 {}  ·  {label}", format_bytes(used))),
                ),
            )
            .child(note(
                "按本机自然月累计，达到 80% 和 100% 时提醒，不会自动断网。",
                p,
            ))
            .child(
                row()
                    .child(div().flex_1().child(Input::new(&self.data.budget)))
                    .child(
                        m3_button("traffic-budget", "设置预算", None, M3ButtonStyle::Tonal, p)
                            .on_click(cx.listener(|app, _, _, cx| {
                                let value = app.data.budget.read(cx).value();
                                match value.trim().parse::<u32>() {
                                    Ok(limit) => {
                                        app.data.history.set_budget(limit);
                                        app.set_toast(
                                            if limit == 0 {
                                                "已关闭预算提醒"
                                            } else {
                                                "已设置每月预算"
                                            },
                                            false,
                                        );
                                    }
                                    Err(_) => app.set_toast("请输入整数 GiB，填 0 关闭提醒", true),
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    fn merge_card(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        let selected = &self.data.selected;
        m3_card(p).flex().flex_col().gap(px(12.))
            .child(title("订阅名称与合并",p))
            .child(note("选一份修改显示名称，选多份合并内联节点。合并忽略原分流规则和远程节点提供器，相同配置去重，同名节点自动编号。",p))
            .children(self.settings.profiles.iter().map(|profile| {
                let id = profile.id.clone();
                let active = selected.contains(&id);
                div().id(SharedString::from(format!("merge-{id}")))
                    .cursor_pointer().flex().items_center().justify_between().p(px(10.)).rounded(px(10.))
                    .bg(if active {p.secondary_container} else {p.surface_container_low})
                    .text_color(if active {p.on_secondary_container} else {p.on_surface})
                    .text_size(px(13.))
                    .child(format!("{}  {}", if active {"✓"} else {"○"}, profile.name))
                    .child(format!("{} 个节点", profile.node_count))
                    .on_click(cx.listener(move |app,_,_,cx| {
                        if !app.data.selected.remove(&id) {
                            app.data.selected.insert(id.clone());
                        }
                        cx.notify();
                    }))
            }))
            .when(self.settings.profiles.len()<2, |card| card.child(note("合并前请先在订阅页导入至少两份订阅。",p)))
            .when(self.settings.profiles.iter().filter(|pr| selected.contains(&pr.id)).count()==1,
                |card| card.child(self.alias_row(p,cx)))
            .child(note("生成独立的本地快照，默认全部流量交由「合并节点」选择组处理。原订阅保持不变，需前往订阅页手动启用。",p))
            .child(row().child(m3_button("merge-submit","创建去重快照",None,M3ButtonStyle::Filled,p)
                .on_click(cx.listener(|app,_,_,cx| app.start_merge(cx)))))
    }

    fn alias_row(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        row()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&self.data.alias).cleanable(true)),
            )
            .child(
                m3_button("profile-alias", "保存名称", None, M3ButtonStyle::Tonal, p).on_click(
                    cx.listener(|app, _, window, cx| {
                        let alias = app.data.alias.read(cx).value().trim().to_owned();
                        if alias.is_empty()
                            || alias.chars().count() > 64
                            || alias.chars().any(char::is_control)
                        {
                            app.set_toast("请输入 1 至 64 个字符的名称", true);
                        } else if let Some(profile) = app
                            .settings
                            .profiles
                            .iter_mut()
                            .find(|pr| app.data.selected.contains(&pr.id))
                        {
                            profile.name = alias;
                            app.data
                                .alias
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            app.set_toast("已修改订阅名称", false);
                            app.persist();
                        }
                        cx.notify();
                    }),
                ),
            )
    }

    fn start_merge(&mut self, cx: &mut Context<Self>) {
        if self.busy_text.is_some() {
            return;
        }
        let selected = self.data.selected.clone();
        let settings = self.settings.clone();
        self.busy_text = Some("正在合并节点并验证快照…".into());
        cx.notify();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move { merge_profiles(&settings, &selected) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match result {
                    Ok((profile, duplicates)) => {
                        let count = profile.node_count;
                        app.data.selected.clear();
                        app.settings.profiles.push(profile);
                        app.set_toast(
                            format!("已创建快照，共 {count} 个节点，去重 {duplicates} 个"),
                            false,
                        );
                        app.persist();
                    }
                    Err(e) => app.set_toast(format!("合并失败：{e}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn webdav_card(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        m3_card(p).flex().flex_col().gap(px(12.))
            .child(title("WebDAV 加密备份",p))
            .child(note("使用 HTTPS 与独立口令加密订阅和规则。地址需指向已有目录中的新文件。账号与口令仅在本次会话中使用，忘记口令将无法恢复。",p))
            .child(Input::new(&self.data.url).cleanable(true))
            .child(Input::new(&self.data.user).cleanable(true))
            .child(Input::new(&self.data.password))
            .child(Input::new(&self.data.passphrase))
            .child(row()
                .child(m3_button("dav-put","新建备份",None,M3ButtonStyle::Filled,p)
                    .on_click(cx.listener(|app,_,_,cx| app.transfer_backup(true,cx))))
                .child(m3_button("dav-get","下载并预览",None,M3ButtonStyle::Tonal,p)
                    .on_click(cx.listener(|app,_,_,cx| app.transfer_backup(false,cx))))
                .child(m3_button("dav-clear","清空凭据",None,M3ButtonStyle::Outlined,p)
                    .on_click(cx.listener(|app,_,window,cx| {
                        app.data.preview=None;
                        for field in [&app.data.url,&app.data.user,&app.data.password,&app.data.passphrase] {
                            field.update(cx, |s,cx| s.set_value("",window,cx));
                        }
                        cx.notify();
                    }))))
            .when_some(self.data.preview.as_ref(), |card,payload| card
                .child(note(format!("已解密版本 {} 备份，内含 {} 条订阅。确认后将合并规则并拉取新增订阅。",payload.version,payload.profiles.len()),p))
                .child(row().child(m3_button("dav-import","确认导入",None,M3ButtonStyle::Filled,p)
                    .on_click(cx.listener(|app,_,_,cx| {
                        if let Some(payload)=app.data.preview.take() {
                            app.import_payload(payload,cx);
                        }
                    })))
                    .child(m3_button("dav-cancel","取消",None,M3ButtonStyle::Outlined,p)
                        .on_click(cx.listener(|app,_,_,cx| {
                            app.data.preview=None;
                            cx.notify();
                        })))))
    }

    fn transfer_backup(&mut self, upload: bool, cx: &mut Context<Self>) {
        if self.busy_text.is_some() {
            return;
        }
        let connection = WebDav {
            url: self.data.url.read(cx).value().to_string(),
            username: self.data.user.read(cx).value().to_string(),
            password: self.data.password.read(cx).value().to_string(),
            passphrase: self.data.passphrase.read(cx).value().to_string(),
        };
        self.data.preview = None;
        let payload = upload.then(|| SyncPayload::from_settings(&self.settings));
        self.busy_text = Some(
            if upload {
                "正在加密并上传备份…"
            } else {
                "正在下载并验证备份…"
            }
            .into(),
        );
        cx.notify();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { connection.transfer(payload) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match result {
                    Ok(Some(payload)) => app.data.preview = Some(payload),
                    Ok(None) => app.set_toast("已上传加密备份", false),
                    Err(e) => app.set_toast(format!("WebDAV 操作失败：{e}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
