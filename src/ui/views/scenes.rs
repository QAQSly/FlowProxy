use crate::config::{generate_runtime_config, save_settings, validate_settings};
use crate::mihomo::MihomoManager;
use crate::model::AppSettings;
use crate::routing::Scene;
use crate::ui::app::FlowProxyApp;
use crate::ui::theme::M3Palette;
use crate::ui::widgets::{M3ButtonStyle, m3_button, m3_card};
use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, div, px};

fn install(manager: &MihomoManager, running: bool, settings: &AppSettings) -> Result<()> {
    if running {
        manager.reload_config(settings)?;
    } else {
        generate_runtime_config(settings)?;
    }
    Ok(())
}

impl FlowProxyApp {
    fn save_scenes(&mut self, settings: AppSettings, msg: &str) -> bool {
        match save_settings(&settings) {
            Ok(()) => {
                self.settings = settings;
                self.set_toast(msg, false);
                true
            }
            Err(err) => {
                self.set_toast(format!("场景保存失败：{err}"), true);
                false
            }
        }
    }

    fn apply_scene(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.busy_text.is_some() {
            self.set_toast("请等待当前操作完成", true);
            cx.notify();
            return;
        }
        let Some(scene) = self.settings.scenes.iter().find(|s| s.name == name) else {
            return;
        };
        let mut candidate = self.settings.clone();
        scene.apply(&mut candidate);
        let running = self.snapshot.core_running;
        let before = self.settings.clone();
        let manager = self.mihomo.clone();
        let bg = cx.background_executor().clone();
        let label = name.to_owned();
        self.busy_text = Some("正在验证场景…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (candidate, before, result) = bg
                .spawn(async move {
                    let result = validate_settings(&candidate).and_then(|_| {
                        install(&manager, running, &candidate).or_else(|err| {
                            install(&manager, running, &before).map_err(|restore| {
                                anyhow::anyhow!("{err}，恢复运行配置失败：{restore}")
                            })?;
                            Err(err)
                        })
                    });
                    (candidate, before, result)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.busy_text = None;
                match result {
                    Err(err) => app.set_toast(format!("未应用场景：{err}"), true),
                    Ok(()) => {
                        let stale = serde_json::to_vec(&before).ok()
                            != serde_json::to_vec(&app.settings).ok()
                            || app.snapshot.core_running != running;
                        if stale || !app.save_scenes(candidate, &format!("已切换至「{label}」"))
                        {
                            // A longer validation may race edits or a profile refresh.
                            // Keep the latest settings and put the core back in sync.
                            let msg = if stale {
                                "配置已变化，取消场景切换"
                            } else {
                                "保存失败，恢复原分流"
                            };
                            app.reload_or_save_runtime(msg, cx);
                        } else {
                            app.new_rule_target.clear();
                            app.editing_target_rule_id = None;
                            app.selected_group = None;
                            if running {
                                app.refresh_snapshot_async(cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_scenes(&self, p: &M3Palette, cx: &mut Context<Self>) -> impl IntoElement {
        m3_card(p)
            .flex().flex_col().gap(px(12.))
            .child(
                div().flex().items_center().justify_between().gap(px(8.))
                    .child(div().flex_1().flex().flex_col().gap(px(3.))
                        .child(div().text_size(px(15.)).font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child("分流场景"))
                        .child(div().text_size(px(12.)).text_color(p.on_surface_variant)
                            .child("保存代理模式、应用和域名规则、择优组。切换时沿用当前订阅，并保留上一次分流配置。")))
                    .child(m3_button("scene-toggle", if self.show_scenes { "收起".into() } else { format!("管理场景 ({})", self.settings.scenes.len()) },
                        Some(IconName::SlidersHorizontal), M3ButtonStyle::Tonal, p)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_scenes = !this.show_scenes;
                            cx.notify();
                        }))))
            .when(self.show_scenes, |panel| panel
                .child(div().flex().items_center().gap(px(10.))
                    .child(div().flex_1().child(Input::new(&self.scene_name_input).cleanable(true)))
                    .child(m3_button("scene-add", "保存当前场景", Some(IconName::Plus), M3ButtonStyle::Filled, p)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let name = this.scene_name_input.read(cx).value().to_string();
                            let mut candidate = this.settings.clone();
                            match Scene::save(&name, &mut candidate) {
                                Ok(()) => {
                                    if this.save_scenes(candidate, "已保存当前场景") {
                                        this.scene_name_input.update(cx, |s, cx| s.set_value("", window, cx));
                                    }
                                }
                                Err(err) => this.set_toast(err.to_string(), true),
                            }
                            cx.notify();
                        }))))
                .children(self.settings.scenes.iter().enumerate().map(|(i, scene)| {
                    let apply = scene.name.clone();
                    let remove = scene.name.clone();
                    div().flex().items_center().gap(px(10.)).px(px(14.)).py(px(10.))
                        .rounded(px(12.)).bg(p.surface_container_low)
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().truncate().text_size(px(14.)).child(scene.name.clone()))
                            .child(div().text_size(px(12.)).text_color(p.on_surface_variant)
                                .child(format!("{} · {} 条应用规则 · {} 条域名规则 · {} 个择优组",
                                    scene.proxy_mode.label(), scene.app_exclusions.len(), scene.domain_exclusions.len(), scene.smart_groups.len()))))
                        .child(m3_button(SharedString::from(format!("scene-apply-{i}")),
                            if scene.name == Scene::PREVIOUS { "恢复" } else { "切换" },
                            Some(IconName::Check), M3ButtonStyle::Tonal, p)
                            .on_click(cx.listener(move |this, _, _, cx| this.apply_scene(&apply, cx))))
                        .child(m3_button(SharedString::from(format!("scene-delete-{i}")),
                            "删除", Some(IconName::Trash), M3ButtonStyle::Outlined, p)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut candidate = this.settings.clone();
                                candidate.scenes.retain(|s| s.name != remove);
                                this.save_scenes(candidate, "已删除场景，当前分流不变");
                                cx.notify();
                            })))
                })))
    }
}
