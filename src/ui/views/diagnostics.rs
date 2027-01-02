use crate::diagnostics;
use crate::ui::app::FlowProxyApp;
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{M3ButtonStyle, m3_badge, m3_button, m3_card};
use gpui_kit::prelude::*;
use gpui_kit::{Context, div, px};

impl FlowProxyApp {
    pub(crate) fn diagnose(&mut self, cx: &mut Context<Self>) {
        if self.diagnostics.running || self.tools.busy {
            return;
        }
        let settings = self.settings.clone();
        let bg = cx.background_executor().clone();
        self.diagnostics.running = true;
        self.diagnostics.confirm = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (checks, changes) = bg
                .spawn(async move { diagnostics::inspect(&settings) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.diagnostics.checks = checks;
                app.diagnostics.changes = changes;
                app.diagnostics.running = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn fix_git(&mut self, undo: bool, cx: &mut Context<Self>) {
        if self.diagnostics.running || self.tools.busy {
            return;
        }
        let expected = (!undo).then_some((self.settings.mixed_port, self.settings.controller_port));
        let changes = if undo {
            self.diagnostics.undo.clone()
        } else {
            self.diagnostics.changes.clone()
        };
        let bg = cx.background_executor().clone();
        self.diagnostics.running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = bg
                .spawn(async move { diagnostics::apply(&changes, expected) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.diagnostics.running = false;
                match result {
                    Ok(reverse) => {
                        app.diagnostics.undo = if undo { vec![] } else { reverse };
                        app.set_toast(
                            if undo {
                                "已恢复原 Git 端口"
                            } else {
                                "Git 全局端口已更新"
                            },
                            false,
                        );
                    }
                    Err(e) => app.set_toast(e.to_string(), true),
                }
                app.diagnose(cx);
            });
        })
        .detach();
    }

    pub(crate) fn render_checks(
        &self,
        p: &M3Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let diag = &self.diagnostics;
        let issues = diag.checks.iter().filter(|r| !r.ok).count();
        let title = if diag.running {
            "正在检查本机网络…".into()
        } else if diag.checks.is_empty() {
            "检查连接与配置".into()
        } else if issues == 0 {
            "当前检查项均正常".into()
        } else {
            format!("{issues} 项需要检查")
        };
        div().flex().flex_col().gap(px(12.)).child(
            m3_card(p).flex().items_center().justify_between().gap(px(16.))
                .child(div().flex_1().flex().flex_col().gap(px(8.))
                    .child(div().text_size(px(18.)).child(title))
                    .child(div().text_size(px(12.)).text_color(p.on_surface_variant)
                        .child("检查本机端口、系统代理、Git 和当前配置。会解析 github.com，内核可能下载缺失的规则资源。")))
                .when(!diag.running, |el| el.child(m3_button("diagnose", if diag.checks.is_empty() {"开始诊断"}else{"重新检查"},None,M3ButtonStyle::Filled,p)
                    .on_click(cx.listener(|this,_,_,cx| this.diagnose(cx))))))
            .when(!diag.running && (!diag.changes.is_empty() || !diag.undo.is_empty()), |el| {
                el.child(m3_card(p).flex().flex_col().gap(px(10.))
                    .child(div().text_size(px(13.)).child("仅调整已失效的本机 Git HTTP 代理。影响当前用户的所有仓库，可在本次会话内撤销。"))
                    .child(div().flex().flex_wrap().gap(px(8.))
                        .when(!diag.changes.is_empty(), |row| row.child(m3_button("git-fix",
                            if diag.confirm {format!("确认改为 127.0.0.1:{}",self.settings.mixed_port)}else{"修复 Git 端口".into()},
                            None,M3ButtonStyle::Tonal,p).on_click(cx.listener(|this,_,_,cx| {
                                if this.diagnostics.confirm {this.fix_git(false,cx);}
                                else {this.diagnostics.confirm=true;cx.notify();}
                            }))))
                        .when(diag.confirm, |row| row.child(m3_button("git-cancel","取消",None,M3ButtonStyle::Outlined,p)
                            .on_click(cx.listener(|this,_,_,cx| {this.diagnostics.confirm=false;cx.notify();}))))
                        .when(!diag.undo.is_empty(),|row| row.child(m3_button("git-undo","撤销上次修改",None,M3ButtonStyle::Outlined,p)
                            .on_click(cx.listener(|this,_,_,cx| this.fix_git(true,cx)))))))
            })
            .when(!diag.checks.is_empty(),|el| el.child(m3_card(p).flex().flex_col().gap(px(14.))
                .children(diag.checks.iter().map(|row| {
                    div().flex().items_center().gap(px(12.)).text_size(px(13.))
                        .child(div().w(px(104.)).child(row.label))
                        .child(div().flex_1().text_color(p.on_surface_variant).child(row.detail.clone()))
                        .child(if row.ok {m3_badge("正常",p.success_container,p.success)}
                            else {m3_badge("请检查",p.warning_container,p.warning)})
                }))))
    }
}
