//! 密码工具箱的界面：主工作台、解锁/创建页和对话框。

mod cards;
mod dialogs;
mod main;

use super::*;
use crate::app::vault::{Screen, VaultButton, VaultField, VaultHit};
use winc_i18n::t;

/// 编辑区内四周的留白。
const PAD: f32 = 18.0;
/// 主区域与侧栏中的圆角。
const CARD_RADIUS: f32 = 8.0;

/// 绘制主编辑区中的密码工具箱。
pub(in crate::view) fn draw_editor_vault(app: &mut App, frame: &mut Frame<'_>) {
    if !app.vault_tab_active() {
        return;
    }
    let area = app.layout.editor;
    if area.w < 200.0 || area.h < 160.0 {
        return;
    }
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &*palette;
    frame.surface(area, p.editor_bg);

    let screen = app.vault.screen;
    let mut hits = Vec::new();
    match screen {
        Screen::Setup => draw_setup(app, frame, area, &mut hits),
        Screen::Locked => draw_locked(app, frame, area, &mut hits),
        Screen::Reset => draw_reset(app, frame, area, &mut hits),
        Screen::Recovery => draw_recovery(app, frame, area, &mut hits),
        Screen::Main if app.vault.session.is_some() => {
            if app.vault.dialog.is_some() {
                // 对话框是模态的：背景只绘制，不记录可点击目标。
                main::draw_main(app, frame, area, p, &mut Vec::new());
                frame.surface(area, p.scrim);
                dialogs::draw_dialog(app, frame, area, p, &mut hits);
            } else {
                main::draw_main(app, frame, area, p, &mut hits);
            }
        }
        Screen::Main => draw_locked(app, frame, area, &mut hits),
    }
    draw_toast(app, frame, area, p);
    app.vault.hits.extend(hits);
}

/// 绘制侧栏里的密码工具箱入口；只在当前侧栏视图为密码工具箱时调用。
pub(in crate::view) fn draw_vault_sidebar(app: &mut App, frame: &mut Frame<'_>) {
    let area = app.layout.tree;
    if area.w < 80.0 || area.h < 80.0 {
        return;
    }
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &*palette;
    let mut hits = Vec::new();
    let inner = area.inset(10.0, 8.0);
    ui_text_small(
        frame,
        app,
        inner.x,
        Rect::new(inner.x, inner.y, inner.w, 24.0),
        t!("vault-title"),
        p.text_muted,
        inner,
    );
    let row = Rect::new(inner.x, inner.y + 28.0, inner.w, 24.0);
    let open = Rect::new(inner.x, row.y, inner.w, 32.0);
    button(
        app,
        frame,
        &mut hits,
        open,
        t!("vault-sidebar-open"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::Open)),
        inner,
    );
    let mut y = open.bottom() + 12.0;
    if app.vault.session.is_some() && app.vault.screen == Screen::Main {
        let data = app.vault.session.as_ref().map(|s| s.data());
        if let Some(data) = data {
            let summary = t!(
                "vault-sidebar-summary",
                targets = data.targets.len(),
                credentials = data.credentials.len()
            );
            let row = Rect::new(inner.x, y, inner.w, 22.0);
            ui_text_small(frame, app, inner.x, row, &summary, p.text_muted, inner);
            y += 28.0;
            let tags = data.tags();
            if !tags.is_empty() {
                let label_row = Rect::new(inner.x, y, inner.w, 20.0);
                ui_text_small(
                    frame,
                    app,
                    inner.x,
                    label_row,
                    t!("vault-sidebar-tags"),
                    p.text_dim,
                    inner,
                );
                y += 24.0;
                for tag in tags.into_iter().take(12) {
                    let text = format!("#{tag}");
                    let width =
                        (frame.measure(Font::ui(app.fonts.ui_small), &text) + 16.0).min(inner.w);
                    let rect = Rect::new(inner.x, y, width, 22.0);
                    button(
                        app,
                        frame,
                        &mut hits,
                        rect,
                        &text,
                        ButtonStyle::Ghost,
                        true,
                        Some(VaultHit::FilterTag(tag)),
                        inner,
                    );
                    y += 26.0;
                    if y > inner.bottom() - 30.0 {
                        break;
                    }
                }
            }
        }
    } else {
        let text = if app.vault.vault.is_some() {
            t!("vault-sidebar-locked")
        } else {
            t!("vault-sidebar-not-created")
        };
        let row = Rect::new(inner.x, y, inner.w, 44.0);
        ui_text_small(frame, app, inner.x, row, text, p.text_dim, inner);
    }
    app.vault.hits.extend(hits.clone());
}

/// 按钮的视觉类别。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonStyle {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerStrong,
}

/// 绘制一枚按钮；`clip` 之外不画。禁用时不记录点击。
#[allow(clippy::too_many_arguments)]
pub(super) fn button(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    text: &str,
    style: ButtonStyle,
    enabled: bool,
    hit: Option<VaultHit>,
    clip: Rect,
) {
    if rect.intersect(clip).w <= 0.0 || rect.intersect(clip).h <= 0.0 {
        return;
    }
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let hovered = enabled
        && hit
            .as_ref()
            .is_some_and(|hit| app.vault.hovered.as_ref() == Some(hit));
    let pressed = enabled
        && hit
            .as_ref()
            .is_some_and(|hit| app.vault.pressed.as_ref() == Some(hit));
    frame.within(clip, |frame| match style {
        ButtonStyle::Primary => draw_action_button_state(
            app,
            frame,
            rect,
            text,
            ButtonRole::Primary,
            enabled,
            hovered,
            pressed,
        ),
        ButtonStyle::Secondary => draw_action_button_state(
            app,
            frame,
            rect,
            text,
            ButtonRole::Normal,
            enabled,
            hovered,
            pressed,
        ),
        ButtonStyle::Danger => draw_action_button_state(
            app,
            frame,
            rect,
            text,
            ButtonRole::Destructive,
            enabled,
            hovered,
            pressed,
        ),
        ButtonStyle::DangerStrong => draw_action_button_state(
            app,
            frame,
            rect,
            text,
            ButtonRole::PrimaryDestructive,
            enabled,
            hovered,
            pressed,
        ),
        ButtonStyle::Ghost => {
            if enabled && (hovered || pressed) {
                let fill = if pressed {
                    p.selected_inactive
                } else {
                    p.hover
                };
                frame.rounded(rect, 6.0, fill);
            }
            let ink = if enabled { p.accent } else { p.text_dim };
            let width = frame.measure(Font::ui(app.fonts.ui), text);
            let x = (rect.x + (rect.w - width) / 2.0).round();
            ui_text(frame, app, x, rect, text, ink, rect);
        }
    });
    if enabled && let Some(hit) = hit {
        hits.push((rect.intersect(clip), hit));
    }
}

/// 绘制一个输入框并记录点击焦点。
#[allow(clippy::too_many_arguments)]
pub(super) fn field_box(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    field: VaultField,
    placeholder: &str,
    clip: Rect,
) {
    let focused = app.vault.focus == Some(field);
    let accent = app.palette.accent;
    let border = app.palette.border;
    let fill = app.palette.group_bg;
    frame.rect_clipped(rect, 6.0, if focused { accent } else { border }, clip);
    let body = rect.inset(1.0, 1.0);
    frame.rect_clipped(body, 5.0, fill, clip);
    let Some(mut input) = app.vault.fields.remove(&field) else {
        return;
    };
    let multiline = matches!(
        field,
        VaultField::TargetAddresses | VaultField::TargetNotes | VaultField::CredNotes
    );
    if multiline {
        let inner = Rect::new(
            body.x + 8.0,
            body.y + 4.0,
            (body.w - 16.0).max(1.0),
            (body.h - 8.0).max(1.0),
        );
        let wrap = super::fields::wrap_area_field(app, frame, inner.w, &mut input, focused);
        super::fields::draw_area_field(app, frame, inner, &mut input, wrap, placeholder, focused);
    } else {
        let inner = Rect::new(body.x + 8.0, body.y, (body.w - 16.0).max(1.0), body.h);
        super::fields::draw_form_field(app, frame, inner, &mut input, placeholder, focused);
    }
    app.vault.fields.insert(field, input);
    hits.push((rect.intersect(clip), VaultHit::Focus(field)));
}

/// 底部短暂提示。
fn draw_toast(app: &App, frame: &mut Frame<'_>, area: Rect, p: &Palette) {
    let Some((text, _)) = &app.vault.toast else {
        return;
    };
    let width = (frame.measure(Font::ui(app.fonts.ui), text) + 28.0).min(area.w - 24.0);
    let rect = Rect::new(
        area.x + (area.w - width) / 2.0,
        area.bottom() - 40.0,
        width,
        28.0,
    );
    frame.rect_clipped(rect, 8.0, p.popup_border, area);
    frame.rect_clipped(rect.inset(1.0, 1.0), 7.0, p.popup_bg, area);
    ui_text(frame, app, rect.x + 14.0, rect, text, p.text, rect);
}

/// 解锁、创建等窄面板的矩形。
pub(super) fn panel_rect(area: Rect, width: f32, height: f32) -> Rect {
    let w = width.min(area.w - 32.0);
    let h = height.min(area.h - 24.0);
    Rect::new(
        area.x + (area.w - w) / 2.0,
        area.y + ((area.h - h) / 2.0).max(12.0),
        w,
        h,
    )
}

/// 画一个与现有对话框一致的圆角面板，返回内容区域。
pub(super) fn panel(frame: &mut Frame<'_>, rect: Rect, p: &Palette) -> Rect {
    frame.rect_clipped(rect, CARD_RADIUS + 4.0, p.popup_border, rect);
    frame.rect_clipped(rect.inset(1.0, 1.0), CARD_RADIUS + 3.0, p.popup_bg, rect);
    rect.inset(26.0, 24.0)
}

/// 在宽度内逐字折行并绘制多行文字，返回下一行的 y。
#[allow(
    clippy::too_many_arguments,
    reason = "CPUI 绘图辅助函数，坐标、字号、颜色与裁剪区域都要显式传入"
)]
pub(super) fn draw_wrapped(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    width: f32,
    size: f32,
    text: &str,
    color: Color,
    clip: Rect,
) -> f32 {
    let font = Font::ui(size);
    let line_h = (size * 1.55).ceil();
    let mut row_y = y;
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut line_width = 0.0;
        for ch in paragraph.chars() {
            let mut buf = [0u8; 4];
            let piece = ch.encode_utf8(&mut buf);
            let char_width = frame.measure(font, piece);
            if !line.is_empty() && line_width + char_width > width {
                let row = Rect::new(x, row_y, width, line_h);
                label(frame, app, size, (x, row), &line, color, clip);
                row_y += line_h;
                line.clear();
                line_width = 0.0;
            }
            line.push(ch);
            line_width += char_width;
        }
        let row = Rect::new(x, row_y, width, line_h);
        label(frame, app, size, (x, row), &line, color, clip);
        row_y += line_h;
    }
    row_y
}

/// 与 [`draw_wrapped`] 相同的折行规则下，文本需要的高度。
pub(super) fn wrapped_height(
    app: &App,
    frame: &mut Frame<'_>,
    text: &str,
    width: f32,
    size: f32,
) -> f32 {
    let font = Font::ui(size);
    let line_h = (size * 1.55).ceil();
    let mut rows = 0usize;
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut line_width = 0.0;
        for ch in paragraph.chars() {
            let mut buf = [0u8; 4];
            let piece = ch.encode_utf8(&mut buf);
            let char_width = frame.measure(font, piece);
            if !line.is_empty() && line_width + char_width > width {
                rows += 1;
                line.clear();
                line_width = 0.0;
            }
            line.push(ch);
            line_width += char_width;
        }
        rows += 1;
    }
    let _ = app;
    rows as f32 * line_h
}

/// 单行界面文字，`y` 是 20 像素高文字框的上边。
#[allow(
    clippy::too_many_arguments,
    reason = "CPUI 绘图辅助函数，坐标、字号、颜色与裁剪区域都要显式传入"
)]
pub(super) fn vault_text(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    text: &str,
    size: f32,
    color: Color,
    clip: Rect,
) -> f32 {
    label(
        frame,
        app,
        size,
        (x, Rect::new(x, y, 1.0, 20.0)),
        text,
        color,
        clip,
    )
}

/// 按宽度截断并加省略号。
pub(super) fn vault_fit(frame: &mut Frame<'_>, text: &str, size: f32, max_width: f32) -> String {
    let font = Font::ui(size);
    if max_width <= 0.0 {
        return String::new();
    }
    if frame.measure(font, text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = "…";
    let ellipsis_w = frame.measure(font, ellipsis);
    let mut out = String::new();
    let mut used = 0.0;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let piece = ch.encode_utf8(&mut buf);
        let width = frame.measure(font, piece);
        if used + width + ellipsis_w > max_width {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

/// 画一枚复选框行，整行可点击。
#[allow(clippy::too_many_arguments)]
pub(super) fn check_row(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    checked: bool,
    text: &str,
    hit: VaultHit,
    clip: Rect,
) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let box_rect = Rect::new(rect.x, rect.y + (rect.h - 16.0) / 2.0, 16.0, 16.0);
    frame.rect_clipped(box_rect, 4.0, p.border, clip);
    frame.rect_clipped(
        box_rect.inset(1.0, 1.0),
        3.0,
        if checked { p.accent_fill } else { p.group_bg },
        clip,
    );
    if checked {
        label(
            frame,
            app,
            11.0,
            (box_rect.x + 3.0, box_rect),
            "✓",
            p.text_on_accent,
            box_rect,
        );
    }
    let text_rect = Rect::new(rect.x + 24.0, rect.y, (rect.w - 24.0).max(1.0), rect.h);
    ui_text(frame, app, text_rect.x, text_rect, text, p.text, clip);
    hits.push((rect.intersect(clip), hit));
}

/// 画错误文字，返回下一个可用的 y。
#[allow(clippy::too_many_arguments)]
pub(super) fn error_line(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    width: f32,
    message: &str,
    clip: Rect,
) -> f32 {
    if message.is_empty() {
        return y;
    }
    draw_wrapped(
        app,
        frame,
        x,
        y,
        width,
        12.0,
        message,
        app.palette.error,
        clip,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "CPUI 绘图辅助函数，坐标、标题、副标题与裁剪区域都要显式传入"
)]
fn screen_title(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    subtitle: &str,
    clip: Rect,
) -> f32 {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    label(
        frame,
        app,
        19.0,
        (x, Rect::new(x, y, width, 28.0)),
        title,
        p.text,
        clip,
    );
    draw_wrapped(
        app,
        frame,
        x,
        y + 34.0,
        width,
        12.5,
        subtitle,
        p.text_muted,
        clip,
    )
}

fn field_label(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    width: f32,
    text: &str,
    clip: Rect,
) {
    let row = Rect::new(x, y, width, 20.0);
    ui_text_small(frame, app, x, row, text, app.palette.text_muted, clip);
}

fn draw_locked(app: &mut App, frame: &mut Frame<'_>, area: Rect, hits: &mut Vec<(Rect, VaultHit)>) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let rect = panel_rect(area, 560.0, 410.0);
    let inner = panel(frame, rect, p);
    let (x, w) = (inner.x, inner.w);
    let mut y = inner.y;

    let badge = Rect::new(x, y, 34.0, 34.0);
    frame.rect_clipped(badge, 9.0, p.accent.alpha(0.14), inner);
    label(
        frame,
        app,
        14.0,
        (badge.x + 9.0, badge),
        t!("vault-glyph-lock"),
        p.accent,
        inner,
    );
    y += 44.0;
    y = screen_title(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-locked-title"),
        t!("vault-locked-subtitle"),
        inner,
    ) + 14.0;
    field_label(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-label-master-password"),
        inner,
    );
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::UnlockPassword,
        t!("vault-placeholder-master-password"),
        inner,
    );
    y += 40.0;
    if let Some(error) = app
        .vault
        .error
        .clone()
        .or_else(|| app.vault.load_error.clone())
    {
        y = error_line(app, frame, x, y, w, &error, inner) + 4.0;
    } else {
        y += 2.0;
    }
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        t!("vault-unlock-button"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::Unlock)),
        inner,
    );
    y += 42.0;
    let hello = app
        .vault
        .vault
        .as_ref()
        .is_some_and(|vault| vault.has_hello());
    if hello {
        button(
            app,
            frame,
            hits,
            Rect::new(x, y, w, 30.0),
            t!("vault-unlock-hello-button"),
            ButtonStyle::Secondary,
            true,
            Some(VaultHit::Action(VaultButton::UnlockHello)),
            inner,
        );
        y += 38.0;
    }
    let half = (w - 8.0) / 2.0;
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, half, 28.0),
        t!("vault-show-setup-button"),
        ButtonStyle::Ghost,
        app.vault.load_error.is_none(),
        Some(VaultHit::Action(VaultButton::ShowSetup)),
        inner,
    );
    button(
        app,
        frame,
        hits,
        Rect::new(x + half + 8.0, y, half, 28.0),
        t!("vault-show-reset-button"),
        ButtonStyle::Ghost,
        app.vault.vault.is_some(),
        Some(VaultHit::Action(VaultButton::ShowReset)),
        inner,
    );
    y += 36.0;
    if app.vault.load_error.is_some() {
        button(
            app,
            frame,
            hits,
            Rect::new(x, y, w, 30.0),
            t!("vault-restore-button"),
            ButtonStyle::Secondary,
            true,
            Some(VaultHit::Action(VaultButton::Restore)),
            inner,
        );
        y += 36.0;
    }
    ui_text_small(
        frame,
        app,
        x,
        Rect::new(x, y, w, 22.0),
        &t!("vault-locked-footnote", minutes = 5),
        p.text_dim,
        inner,
    );
}

fn draw_setup(app: &mut App, frame: &mut Frame<'_>, area: Rect, hits: &mut Vec<(Rect, VaultHit)>) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let rect = panel_rect(area, 580.0, 500.0);
    let inner = panel(frame, rect, p);
    let (x, w) = (inner.x, inner.w);
    let mut y = inner.y;
    let badge = Rect::new(x, y, 34.0, 34.0);
    frame.rect_clipped(badge, 9.0, p.accent.alpha(0.14), inner);
    label(
        frame,
        app,
        14.0,
        (badge.x + 9.0, badge),
        t!("vault-glyph-setup"),
        p.accent,
        inner,
    );
    y += 44.0;
    y = screen_title(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-setup-title"),
        t!("vault-setup-subtitle"),
        inner,
    ) + 12.0;
    field_label(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-label-master-password"),
        inner,
    );
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::SetupPassword,
        t!("vault-placeholder-min-8"),
        inner,
    );
    y += 42.0;
    field_label(app, frame, x, y, w, t!("vault-label-confirm-master"), inner);
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::SetupConfirm,
        t!("vault-placeholder-confirm-master"),
        inner,
    );
    y += 44.0;
    check_row(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 26.0),
        app.vault.ack,
        t!("vault-setup-ack"),
        VaultHit::Action(VaultButton::ToggleAck),
        inner,
    );
    y += 34.0;
    if let Some(error) = app.vault.error.clone().filter(|text| !text.is_empty()) {
        y = error_line(app, frame, x, y, w, &error, inner) + 4.0;
    }
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 36.0),
        t!("vault-create-button"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::CreateVault)),
        inner,
    );
    y += 44.0;
    if app.vault.vault.is_some() {
        button(
            app,
            frame,
            hits,
            Rect::new(x, y, 100.0, 26.0),
            t!("vault-back-button"),
            ButtonStyle::Ghost,
            true,
            Some(VaultHit::Action(VaultButton::BackToLock)),
            inner,
        );
        y += 32.0;
    }
    ui_text_small(
        frame,
        app,
        x,
        Rect::new(x, y, w, 22.0),
        t!("vault-setup-footnote"),
        p.text_dim,
        inner,
    );
}

/// 画一条提示横幅。
#[allow(
    clippy::too_many_arguments,
    reason = "CPUI 绘图辅助函数，位置、尺寸、文字与裁剪区域都要显式传入"
)]
fn notice(
    app: &App,
    frame: &mut Frame<'_>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    text: &str,
    clip: Rect,
) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let rect = Rect::new(x, y, width, height);
    frame.rect_clipped(rect, 8.0, p.group_bg, clip);
    label(
        frame,
        app,
        14.0,
        (x + 12.0, Rect::new(x, y + 8.0, 20.0, 20.0)),
        "!",
        p.warning,
        clip,
    );
    draw_wrapped(
        app,
        frame,
        x + 32.0,
        y + 9.0,
        width - 46.0,
        12.0,
        text,
        p.text_muted,
        clip,
    );
}

fn draw_recovery(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    hits: &mut Vec<(Rect, VaultHit)>,
) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let rect = panel_rect(area, 600.0, 550.0);
    let inner = panel(frame, rect, p);
    let (x, w) = (inner.x, inner.w);
    let mut y = inner.y;
    let badge = Rect::new(x, y, 34.0, 34.0);
    frame.rect_clipped(badge, 9.0, p.accent.alpha(0.14), inner);
    label(
        frame,
        app,
        14.0,
        (badge.x + 9.0, badge),
        t!("vault-glyph-key"),
        p.accent,
        inner,
    );
    y += 44.0;
    y = screen_title(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-recovery-title"),
        t!("vault-recovery-subtitle"),
        inner,
    ) + 10.0;
    notice(
        app,
        frame,
        x,
        y,
        w,
        74.0,
        t!("vault-recovery-notice"),
        inner,
    );
    y += 86.0;
    field_label(app, frame, x, y, w, t!("vault-label-recovery-key"), inner);
    y += 22.0;
    let key = app
        .vault
        .recovery_key
        .clone()
        .unwrap_or_else(|| t!("vault-recovery-missing").to_owned());
    let key_box = Rect::new(x, y, w, 44.0);
    frame.rect_clipped(key_box, 8.0, p.border, inner);
    frame.rect_clipped(key_box.inset(1.0, 1.0), 7.0, p.group_bg, inner);
    let key_width = frame.measure(Font::ui(14.0), &key);
    let size = if key_width > w - 28.0 { 12.0 } else { 14.0 };
    let key_width = frame.measure(Font::ui(size), &key);
    label(
        frame,
        app,
        size,
        (x + (w - key_width) / 2.0, key_box),
        &key,
        p.text,
        key_box.inset(6.0, 0.0),
    );
    y += 52.0;
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, 120.0, 28.0),
        t!("vault-copy-recovery-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::CopyRecovery)),
        inner,
    );
    y += 38.0;
    check_row(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 26.0),
        app.vault.ack,
        t!("vault-recovery-ack"),
        VaultHit::Action(VaultButton::ToggleAck),
        inner,
    );
    y += 34.0;
    if let Some(error) = app.vault.error.clone().filter(|text| !text.is_empty()) {
        y = error_line(app, frame, x, y, w, &error, inner) + 4.0;
    }
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 36.0),
        t!("vault-recovery-done-button"),
        ButtonStyle::Primary,
        app.vault.ack,
        Some(VaultHit::Action(VaultButton::RecoveryDone)),
        inner,
    );
    y += 44.0;
    ui_text_small(
        frame,
        app,
        x,
        Rect::new(x, y, w, 22.0),
        t!("vault-recovery-footnote"),
        p.text_dim,
        inner,
    );
}

fn draw_reset(app: &mut App, frame: &mut Frame<'_>, area: Rect, hits: &mut Vec<(Rect, VaultHit)>) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let rect = panel_rect(area, 600.0, 640.0);
    let inner = panel(frame, rect, p);
    let (x, w) = (inner.x, inner.w);
    let mut y = inner.y;
    y = screen_title(
        app,
        frame,
        x,
        y,
        w,
        t!("vault-reset-title"),
        t!("vault-reset-subtitle"),
        inner,
    ) + 10.0;
    notice(app, frame, x, y, w, 70.0, t!("vault-reset-notice"), inner);
    y += 82.0;
    field_label(app, frame, x, y, w, t!("vault-label-recovery"), inner);
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::ResetRecovery,
        t!("vault-placeholder-recovery"),
        inner,
    );
    y += 42.0;
    field_label(app, frame, x, y, w, t!("vault-label-new-master"), inner);
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::ResetPassword,
        t!("vault-placeholder-min-8"),
        inner,
    );
    y += 42.0;
    field_label(app, frame, x, y, w, t!("vault-label-confirm-master"), inner);
    y += 22.0;
    field_box(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 34.0),
        VaultField::ResetConfirm,
        t!("vault-placeholder-confirm-new-master"),
        inner,
    );
    y += 44.0;
    if let Some(error) = app.vault.error.clone().filter(|text| !text.is_empty()) {
        y = error_line(app, frame, x, y, w, &error, inner) + 4.0;
    }
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, w, 36.0),
        t!("vault-reset-button"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::ResetMaster)),
        inner,
    );
    y += 44.0;
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, 100.0, 26.0),
        t!("vault-back-button"),
        ButtonStyle::Ghost,
        true,
        Some(VaultHit::Action(VaultButton::BackToLock)),
        inner,
    );
}
