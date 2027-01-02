use crate::{
    dev_git::{self, Scope, State},
    dev_shell, diagnostics,
    mihomo::MihomoManager,
    model::SiteStatus,
    store_access,
    ui::{
        app::FlowProxyApp,
        theme::M3Palette,
        widgets::{M3ButtonStyle, m3_button, m3_card},
    },
};
use anyhow::{Result, ensure};
use gpui_kit::{Context, Div, SharedString, div, prelude::*, px};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Checks,
    Developer,
    Store,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Refresh,
    Git(Scope, State, Option<u16>),
    Terminal(bool),
    Store(bool),
    Probe,
}

#[derive(Default)]
pub struct Tools {
    tab: Tab,
    pub busy: bool,
    git: Option<[State; 2]>,
    store: Option<Result<bool>>,
    pending: Option<Action>,
    probe: Option<String>,
}

impl Action {
    fn execute(self, port: u16, controller: u16) -> Result<&'static str> {
        if matches!(
            self,
            Self::Git(_, _, Some(_)) | Self::Terminal(_) | Self::Probe
        ) {
            ensure!(
                diagnostics::proxy_ready(port, controller),
                "请先启动内核，并检查混合端口和控制端口"
            );
        }
        match self {
            Self::Git(scope, expected, target) => {
                ensure!(target.is_none_or(|p| p == port), "端口已变更，请刷新后重试");
                dev_git::change(scope, expected, target)?;
                Ok(if target.is_some() {
                    "已写入 Git 用户配置"
                } else {
                    "已移除此项 Git 代理"
                })
            }
            Self::Store(enable) => {
                store_access::set_enabled(enable)?;
                Ok("已更新回环豁免，请完全关闭并重新打开微软商店")
            }
            Self::Terminal(ps) => {
                dev_shell::launch(port, ps)?;
                Ok("已打开代理终端，关闭该终端即可结束会话")
            }
            Self::Probe | Self::Refresh => Ok(""),
        }
    }
}

fn store_probe(port: u16) -> String {
    let site = SiteStatus {
        name: "微软商店".into(),
        url: "https://storeedge.microsoft.com/v9.0/pages/home?market=CN&locale=zh-CN&deviceFamily=Windows.Desktop".into(),
        ok: None, reason: None, latency_ms: None,
    };
    match MihomoManager::check_sites_connectivity(port, true, vec![site]).pop() {
        Some(site) if site.ok == Some(true) => {
            format!("首页接口可达 · {} ms", site.latency_ms.unwrap_or_default())
        }
        Some(site) => format!(
            "首页接口未通过 · {}",
            site.reason.as_deref().unwrap_or("未知原因")
        ),
        None => "无法完成首页测试".into(),
    }
}

fn note(text: impl Into<SharedString>, p: &M3Palette) -> Div {
    div()
        .text_size(px(13.))
        .text_color(p.on_surface_variant)
        .child(text.into())
}

fn card(title: impl Into<SharedString>, p: &M3Palette) -> Div {
    m3_card(p).flex().flex_col().gap(px(10.)).child(
        div()
            .text_size(px(16.))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .child(title.into()),
    )
}

fn row() -> Div {
    div().flex().items_center().flex_wrap().gap(px(8.))
}

impl FlowProxyApp {
    pub(crate) fn refresh_tools(&mut self, cx: &mut Context<Self>) {
        if self.tools.tab != Tab::Checks {
            self.run_tool(Action::Refresh, cx);
        }
    }

    fn run_tool(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.tools.busy || self.diagnostics.running {
            return;
        }
        if matches!(action, Action::Git(..) | Action::Store(_))
            && self.tools.pending != Some(action)
        {
            self.tools.pending = Some(action);
            cx.notify();
            return;
        }
        self.tools.busy = true;
        self.tools.pending = None;
        let tab = self.tools.tab;
        let port = self.settings.mixed_port;
        let controller = self.settings.controller_port;
        let bg = cx.background_executor().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (result, git, store, probe) = bg
                .spawn(async move {
                    let result = action.execute(port, controller);
                    let git = (tab == Tab::Developer)
                        .then(|| [dev_git::read(Scope::GitHub), dev_git::read(Scope::Global)]);
                    let store = (tab == Tab::Store).then(store_access::enabled);
                    let probe =
                        (result.is_ok() && action == Action::Probe).then(|| store_probe(port));
                    (result, git, store, probe)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.tools.busy = false;
                app.tools.git = git;
                app.tools.store = store;
                app.tools.probe = probe;
                if matches!(action, Action::Git(..) | Action::Store(_)) {
                    app.diagnostics.checks.clear();
                    app.diagnostics.changes.clear();
                    app.diagnostics.confirm = false;
                    if matches!(action, Action::Git(Scope::Global, ..)) {
                        app.diagnostics.undo.clear();
                    }
                }
                match result {
                    Ok("") => (),
                    Ok(message) => app.set_toast(message, false),
                    Err(e) => app.set_toast(e.to_string(), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_diagnostics(
        &self,
        p: &M3Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab = self.tools.tab;
        let busy = self.tools.busy || self.diagnostics.running;
        let tabs = row()
            .children(
                [
                    ("tab-check", "网络检查", Tab::Checks),
                    ("tab-dev", "开发工具", Tab::Developer),
                    ("tab-store", "微软商店", Tab::Store),
                ]
                .into_iter()
                .map(|(id, label, next)| {
                    let style = if tab == next {
                        M3ButtonStyle::Filled
                    } else {
                        M3ButtonStyle::Outlined
                    };
                    m3_button(id, label, None, style, p).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if !busy && next != tab {
                                this.tools.tab = next;
                                this.tools.pending = None;
                                this.diagnostics.confirm = false;
                                this.refresh_tools(cx);
                                cx.notify();
                            }
                        },
                    ))
                }),
            )
            .when(tab != Tab::Checks && !busy, |el| {
                el.child(
                    m3_button("tools-refresh", "刷新状态", None, M3ButtonStyle::Tonal, p)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_tools(cx))),
                )
            })
            .when(self.tools.busy, |el| el.child(note("处理中…", p)));
        let content = match tab {
            Tab::Checks => self.render_checks(p, cx).into_any_element(),
            Tab::Developer => self.developer_panel(p, cx).into_any_element(),
            Tab::Store => self.store_panel(p, cx).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(tabs)
            .child(content)
    }

    fn confirm_row(
        &self,
        action: Action,
        text: String,
        p: &M3Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(note(text, p))
            .child(
                row()
                    .child(
                        m3_button("tool-confirm", "确认更改", None, M3ButtonStyle::Filled, p)
                            .on_click(cx.listener(move |this, _, _, cx| this.run_tool(action, cx))),
                    )
                    .child(
                        m3_button("tool-cancel", "取消", None, M3ButtonStyle::Outlined, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tools.pending = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn developer_panel(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        let port = self.settings.mixed_port;
        let active = !self.tools.busy && self.tools.pending.is_none();
        let mut git = card("Git 仓库代理", p)
            .child(note(
                format!(
                    "当前混合端口 127.0.0.1:{port} · GitHub 专用配置优先于全局代理，SSH 不受影响。"
                ),
                p,
            ))
            .child(note(
                "设置会保留在当前用户的 Git 配置中。更换混合端口后请在这里更新，停用代理时可移除。",
                p,
            ));
        if let Some(states) = self.tools.git {
            for ((scope, label, apply, clear), state) in [
                (
                    Scope::GitHub,
                    "仅 GitHub HTTPS",
                    "github-apply",
                    "github-clear",
                ),
                (
                    Scope::Global,
                    "全局 HTTP / HTTPS",
                    "global-apply",
                    "global-clear",
                ),
            ]
            .into_iter()
            .zip(states)
            {
                let status = match state {
                    State::Unset if scope == Scope::GitHub => "未单独设置，沿用常规配置".into(),
                    State::Unset => "未设置".into(),
                    State::Local(n) if n == port => format!("已指向当前端口 {n}"),
                    State::Local(n) => format!("本机端口 {n}"),
                    State::Custom => "自定义或多值配置，已保护".into(),
                    State::Unavailable => "未找到 Git 或配置不可读".into(),
                };
                let mut line = row().child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .child(label)
                        .child(note(status, p)),
                );
                if active {
                    if matches!(state, State::Unset | State::Local(_))
                        && state != State::Local(port)
                    {
                        line = line.child(
                            m3_button(apply, format!("使用 {port}"), None, M3ButtonStyle::Tonal, p)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_tool(Action::Git(scope, state, Some(port)), cx)
                                })),
                        );
                    }
                    if matches!(state, State::Local(_)) {
                        line = line.child(
                            m3_button(clear, "移除", None, M3ButtonStyle::Outlined, p).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.run_tool(Action::Git(scope, state, None), cx)
                                }),
                            ),
                        );
                    }
                }
                git = git.child(line);
                if let Some(action @ Action::Git(s, _, target)) = self.tools.pending {
                    if scope == s {
                        let msg = match target {
                            Some(n) => format!(
                                "将「{label}」设置为 http://127.0.0.1:{n}？现有本机代理值会被替换。"
                            ),
                            None => format!(
                                "移除「{label}」的本机代理？其他作用域和环境变量仍可能生效。"
                            ),
                        };
                        git = git.child(self.confirm_row(action, msg, p, cx));
                    }
                }
            }
        }
        let mut shell = card("临时代理终端", p)
            .child(note("在新终端中运行 gh、npm、pip、Cargo 或 Go。仅为这个终端和子进程设置 HTTP_PROXY 和 HTTPS_PROXY，工具自身的设置可能优先。",p));
        if self.is_admin {
            shell = shell.child(note(
                "当前以管理员身份运行，请复制命令到普通 PowerShell。",
                p,
            ));
        }
        if active {
            let mut buttons = row();
            if !self.is_admin {
                for (id, label, ps) in [
                    ("launch-ps", "打开 PowerShell", true),
                    ("launch-cmd", "打开 CMD", false),
                ] {
                    buttons = buttons.child(
                        m3_button(id, label, None, M3ButtonStyle::Tonal, p).on_click(cx.listener(
                            move |this, _, _, cx| this.run_tool(Action::Terminal(ps), cx),
                        )),
                    );
                }
            }
            shell = shell.child(
                buttons.child(
                    m3_button(
                        "copy-dev",
                        "复制 PowerShell 命令",
                        None,
                        M3ButtonStyle::Outlined,
                        p,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            dev_shell::powershell(port),
                        ));
                        this.set_toast("已复制，粘贴到目标 PowerShell 会话即可", false);
                        cx.notify();
                    })),
                ),
            );
        }
        div().flex().flex_col().gap(px(12.)).child(git).child(shell)
    }

    fn store_panel(&self, p: &M3Palette, cx: &mut Context<Self>) -> Div {
        let mut access = card("微软商店回环豁免", p)
            .child(note("当系统代理指向本机、浏览器能访问而商店首页无法加载时，可临时开启豁免排查。",p))
            .child(note("这将允许 Microsoft Store 访问本机网络服务，包括其他本地端口。更改需要管理员确认，测试后可在此撤销。",p));
        match &self.tools.store {
            Some(Ok(enabled)) => {
                let enable = !enabled;
                access = access.child(if enable {
                    "当前未豁免"
                } else {
                    "已允许商店访问本机服务"
                });
                if let Some(action @ Action::Store(_)) = self.tools.pending {
                    access = access.child(
                        self.confirm_row(
                            action,
                            if enable {
                                "仅为微软商店开启回环豁免？此设置将保留到手动撤销。"
                            } else {
                                "撤销微软商店的回环豁免？商店可能无法再连接本机代理。"
                            }
                            .into(),
                            p,
                            cx,
                        ),
                    );
                } else if !self.tools.busy {
                    access = access.child(
                        row().child(
                            m3_button(
                                "store-toggle",
                                if enable {
                                    "开启豁免"
                                } else {
                                    "撤销豁免"
                                },
                                None,
                                M3ButtonStyle::Tonal,
                                p,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.run_tool(Action::Store(enable), cx),
                            )),
                        ),
                    );
                }
            }
            Some(Err(e)) => access = access.child(note(e.to_string(), p)),
            None => (),
        }
        let mut probe = card("商店首页连接测试",p)
            .child(note("由 FlowProxy 通过混合端口访问 storeedge.microsoft.com。通过后仍需重新打开商店，确认应用本身可以联网。",p));
        if let Some(result) = &self.tools.probe {
            probe = probe.child(result.clone());
        }
        if !self.tools.busy && self.tools.pending.is_none() {
            probe = probe.child(
                row().child(
                    m3_button(
                        "store-probe",
                        "测试首页接口",
                        None,
                        M3ButtonStyle::Outlined,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.run_tool(Action::Probe, cx))),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(access)
            .child(probe)
    }
}
