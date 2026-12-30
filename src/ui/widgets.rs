use crate::ui::theme::M3Palette;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Div, ElementId, Hsla, SharedString, Stateful, div, px};

/// Material Design 3 圆润 Tonal Card
pub fn m3_card(p: &M3Palette) -> Div {
    div()
        .rounded(px(20.))
        .bg(p.surface_container_lowest)
        .border_1()
        .border_color(p.outline_variant.opacity(if p.is_dark { 0.45 } else { 0.55 }))
        .p(px(20.))
}

/// Material Design 3 次级填充容器卡片
pub fn m3_tonal_card(p: &M3Palette) -> Div {
    div()
        .rounded(px(20.))
        .bg(p.surface_container_low)
        .p(px(20.))
}

/// Material Design 3 药丸开关（Switch）
pub fn m3_switch(id: impl Into<ElementId>, checked: bool, p: &M3Palette) -> Stateful<Div> {
    let track_bg = if checked {
        p.primary
    } else {
        p.surface_container_highest
    };
    let track_border = if checked { p.primary } else { p.outline };
    let thumb_color = if checked { p.on_primary } else { p.outline };
    let thumb_size = if checked { px(20.) } else { px(14.) };

    div()
        .id(id)
        .cursor_pointer()
        .w(px(48.))
        .h(px(28.))
        .rounded_full()
        .bg(track_bg)
        .border_1()
        .border_color(track_border)
        .px(px(4.))
        .flex()
        .items_center()
        .map(|el| {
            if checked {
                el.justify_end()
            } else {
                el.justify_start()
            }
        })
        .child(div().size(thumb_size).rounded_full().bg(thumb_color))
}

#[derive(Clone, Copy)]
pub enum M3ButtonStyle {
    Filled,
    Tonal,
    Outlined,
    Danger,
}

/// Material Design 3 Pill Button（支持 Filled / Tonal / Outlined / Danger）
pub fn m3_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    style: M3ButtonStyle,
    p: &M3Palette,
) -> Stateful<Div> {
    let (bg, fg, border) = match style {
        M3ButtonStyle::Filled => (p.primary, p.on_primary, p.primary),
        M3ButtonStyle::Tonal => (
            p.secondary_container,
            p.on_secondary_container,
            p.secondary_container,
        ),
        M3ButtonStyle::Outlined => (
            p.surface_container_lowest,
            p.primary,
            p.outline_variant,
        ),
        M3ButtonStyle::Danger => (p.error_container, p.error, p.error_container),
    };

    let hover_bg = bg.opacity(0.88);

    let mut el = div()
        .id(id)
        .cursor_pointer()
        .h(px(38.))
        .px(px(18.))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .text_size(px(13.))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .hover(move |s| s.bg(hover_bg));

    if let Some(ic) = icon {
        el = el.child(div().text_size(px(15.)).text_color(fg).child(ic));
    }

    el.child(label.into())
}

/// Material Design 3 紧凑徽章（Chip / Badge）
pub fn m3_badge(label: impl Into<SharedString>, bg: Hsla, fg: Hsla) -> Div {
    div()
        .px(px(10.))
        .py(px(3.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(label.into())
}

/// 延迟颜色计算（遵循直观绿/黄/红分级）
pub fn delay_colors(delay: Option<u32>, p: &M3Palette) -> (String, Hsla, Hsla) {
    match delay {
        Some(ms) if ms < 180 => (format!("{} ms", ms), p.success_container, p.success),
        Some(ms) if ms < 420 => (format!("{} ms", ms), p.warning_container, p.warning),
        Some(ms) => (format!("{} ms", ms), p.error_container, p.error),
        None => ("未测速".to_string(), p.surface_container_high, p.on_surface_variant),
    }
}

/// Navigation Rail 单个导航项（M3 经典药丸选中指示器）
pub fn nav_rail_item(
    id: impl Into<ElementId>,
    label: &'static str,
    icon: IconName,
    active: bool,
    badge_count: Option<usize>,
    p: &M3Palette,
) -> Stateful<Div> {
    let pill_bg = if active {
        p.secondary_container
    } else {
        p.surface_container_low
    };
    let icon_color = if active {
        p.on_secondary_container
    } else {
        p.on_surface_variant
    };
    let text_color = if active {
        p.on_surface
    } else {
        p.on_surface_variant
    };
    let hover_bg = p.surface_container_high;

    div()
        .id(id)
        .cursor_pointer()
        .w_full()
        .py(px(4.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.))
        .child(
            div()
                .relative()
                .w(px(56.))
                .h(px(32.))
                .rounded_full()
                .bg(pill_bg)
                .hover(move |s| if active { s } else { s.bg(hover_bg) })
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_size(px(18.)).text_color(icon_color).child(icon))
                .when_some(badge_count.filter(|&c| c > 0), |el, count| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .right(px(4.))
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(p.primary)
                            .text_color(p.on_primary)
                            .text_size(px(10.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(if count > 99 {
                                "99+".to_string()
                            } else {
                                count.to_string()
                            }),
                    )
                }),
        )
        .child(
            div()
                .text_size(px(11.))
                .font_weight(if active {
                    gpui_kit::FontWeight::SEMIBOLD
                } else {
                    gpui_kit::FontWeight::MEDIUM
                })
                .text_color(text_color)
                .child(label),
        )
}
