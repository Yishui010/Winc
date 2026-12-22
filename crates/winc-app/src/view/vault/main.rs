//! 密码工具箱主工作台：顶部标题与搜索筛选，下方按目标或全部凭据浏览。

use super::*;
use crate::app::vault::{VaultButton, VaultField, VaultHit, ViewMode};
use crate::theme::RADIUS_ROW;
use crate::view::controls::segment_track;
use winc_i18n::t;

/// 绘制已解锁的工作台；`hits` 为空时只画背景（模态对话框后方）。
pub(super) fn draw_main(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
) {
    let x = area.x + PAD;
    let w = (area.w - PAD * 2.0).max(240.0);
    let right = x + w;
    let top = area.y + 12.0;

    // 标题行：标志、名称、本机状态和解锁动作。
    let logo = Rect::new(x, top, 36.0, 36.0);
    frame.rect_clipped(logo, 8.0, p.accent_fill, area);
    let glyph = t!("vault-glyph-logo");
    let glyph_w = frame.measure(Font::ui(15.0), glyph);
    vault_text(
        app,
        frame,
        logo.x + (logo.w - glyph_w) / 2.0,
        logo.y + 8.0,
        glyph,
        15.0,
        p.text_on_accent,
        area,
    );
    vault_text(
        app,
        frame,
        x + 46.0,
        top - 3.0,
        t!("vault-title"),
        18.0,
        p.text,
        area,
    );
    let dot = Rect::new(x + 48.0, top + 29.0, 6.0, 6.0);
    frame.rect(dot, p.accent);
    vault_text(
        app,
        frame,
        x + 59.0,
        top + 20.0,
        &t!("vault-main-subtitle", minutes = 5),
        11.5,
        p.text_muted,
        area,
    );

    let lock_rect = Rect::new(right - 64.0, top + 3.0, 64.0, 28.0);
    button(
        app,
        frame,
        hits,
        lock_rect,
        t!("vault-lock-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::Lock)),
        area,
    );
    let settings_rect = Rect::new(lock_rect.x - 72.0, top + 3.0, 64.0, 28.0);
    button(
        app,
        frame,
        hits,
        settings_rect,
        t!("vault-settings-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::Settings)),
        area,
    );
    frame.rect(Rect::new(x, area.y + 56.0, w, 1.0), p.border);

    draw_search_row(app, frame, hits, x, right, area.y + 68.0, w, p, area);
    let filters_y = area.y + 112.0;
    draw_filters(app, frame, hits, x, right, filters_y, w, p, area);
    let content = Rect::new(
        x,
        filters_y + 34.0,
        w,
        (area.bottom() - 8.0 - filters_y - 34.0).max(60.0),
    );
    app.vault.targets_viewport = None;
    app.vault.detail_viewport = None;
    app.vault.targets_content_h = 0.0;
    app.vault.detail_content_h = 0.0;

    if app.vault.view == ViewMode::Targets {
        let list_w = (w * 0.36).clamp(210.0, 330.0).min((w - 220.0).max(180.0));
        let list = Rect::new(content.x, content.y, list_w, content.h);
        let detail = Rect::new(
            content.x + list_w + 12.0,
            content.y,
            (content.w - list_w - 12.0).max(100.0),
            content.h,
        );
        app.vault.targets_viewport = Some(list);
        app.vault.detail_viewport = Some(detail);
        cards::draw_target_list(app, frame, hits, list, p);
        cards::draw_target_detail(app, frame, hits, detail, p);
    } else {
        app.vault.detail_viewport = Some(content);
        cards::draw_credentials(app, frame, hits, content, p);
    }
}

/// 顶部搜索框、浏览方式切换和新建按钮。
#[allow(clippy::too_many_arguments)]
fn draw_search_row(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    x: f32,
    right: f32,
    y: f32,
    w: f32,
    p: &Palette,
    clip: Rect,
) {
    let gap = 8.0;
    let action_w = 94.0;
    let targets_label = t!("vault-view-targets");
    let credentials_label = t!("vault-view-credentials");
    let mut label_w = |label: &str| frame.measure(Font::ui(12.5), label) + 20.0;
    let seg_w = 56.0f32
        .max(label_w(targets_label))
        .max(label_w(credentials_label));
    let switch_w = seg_w * 2.0 + 6.0;
    let search_w = (w - action_w - switch_w - gap * 3.0).max(140.0);
    let search = Rect::new(x, y, search_w, 34.0);
    field_box(
        app,
        frame,
        hits,
        search,
        VaultField::Search,
        t!("vault-search-placeholder"),
        clip,
    );
    draw_view_switch(
        app,
        frame,
        hits,
        Rect::new(x + search_w + gap, y, switch_w, 34.0),
        seg_w,
        targets_label,
        credentials_label,
        p,
        clip,
    );
    let (create_label, create_hit) = if app.vault.view == ViewMode::Targets {
        (t!("vault-new-target-button"), VaultButton::NewTarget)
    } else {
        (
            t!("vault-new-credential-button"),
            VaultButton::NewCredential,
        )
    };
    let create = Rect::new(right - action_w, y, action_w, 34.0);
    button(
        app,
        frame,
        hits,
        create,
        create_label,
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(create_hit)),
        clip,
    );
}

/// 系统分段控件样式的「按目标 / 全部凭据」切换。
#[allow(clippy::too_many_arguments)]
fn draw_view_switch(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    track: Rect,
    seg_w: f32,
    targets: &str,
    credentials: &str,
    p: &Palette,
    clip: Rect,
) {
    const INSET: f32 = 2.0;
    let h = track.h - INSET * 2.0;
    let targets_rect = Rect::new(track.x + INSET, track.y + INSET, seg_w, h);
    let credentials_rect = Rect::new(targets_rect.right() + 2.0, track.y + INSET, seg_w, h);
    let active = if app.vault.view == ViewMode::Targets {
        targets_rect
    } else {
        credentials_rect
    };
    segment_track(frame, p, track, p.editor_bg, Some(active), clip);
    for (rect, mode, text) in [
        (targets_rect, ViewMode::Targets, targets),
        (credentials_rect, ViewMode::Credentials, credentials),
    ] {
        let hit = VaultHit::Action(VaultButton::View(mode));
        let selected = app.vault.view == mode;
        let hovered = app.vault.hovered.as_ref() == Some(&hit);
        let pressed = app.vault.pressed.as_ref() == Some(&hit);
        if !selected && (hovered || pressed) {
            let fill = if pressed {
                p.selected_inactive
            } else {
                p.hover
            };
            frame.rect_clipped(rect, RADIUS_ROW, fill, clip);
        }
        let ink = if selected || hovered {
            p.text
        } else {
            p.text_muted
        };
        let text_w = frame.measure(Font::ui(12.5), text);
        let text_x = (rect.x + (rect.w - text_w) / 2.0).round();
        let _ = label(frame, app, 12.5, (text_x, rect), text, ink, clip);
        hits.push((rect.intersect(clip), hit));
    }
}

/// 环境、平台、标签三个循环筛选器，以及已启用的清除入口。
#[allow(clippy::too_many_arguments)]
fn draw_filters(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    x: f32,
    right: f32,
    y: f32,
    _w: f32,
    p: &Palette,
    clip: Rect,
) {
    let h = 26.0;
    let fw = 108.0;
    let gap = 8.0;
    let env = vault_fit(
        frame,
        &t!(
            "vault-filter-environment",
            value = app.vault.env.as_deref().unwrap_or(t!("vault-filter-all"))
        ),
        12.5,
        fw - 10.0,
    );
    let platform = vault_fit(
        frame,
        &t!(
            "vault-filter-platform",
            value = app
                .vault
                .platform
                .as_deref()
                .unwrap_or(t!("vault-filter-all"))
        ),
        12.5,
        fw - 10.0,
    );
    let tag = vault_fit(
        frame,
        &t!(
            "vault-filter-tag",
            value = app.vault.tag.as_deref().unwrap_or(t!("vault-filter-all"))
        ),
        12.5,
        fw - 10.0,
    );
    button(
        app,
        frame,
        hits,
        Rect::new(x, y, fw, h),
        &env,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::CycleEnvironment)),
        clip,
    );
    button(
        app,
        frame,
        hits,
        Rect::new(x + fw + gap, y, fw, h),
        &platform,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::CyclePlatform)),
        clip,
    );
    button(
        app,
        frame,
        hits,
        Rect::new(x + (fw + gap) * 2.0, y, fw, h),
        &tag,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::CycleTag)),
        clip,
    );
    let filtered =
        app.vault.env.is_some() || app.vault.platform.is_some() || app.vault.tag.is_some();
    if filtered {
        button(
            app,
            frame,
            hits,
            Rect::new(x + (fw + gap) * 3.0, y, 78.0, h),
            t!("vault-clear-filters"),
            ButtonStyle::Ghost,
            true,
            Some(VaultHit::Action(VaultButton::ClearFilters)),
            clip,
        );
    }
    let count = if app.vault.view == ViewMode::Targets {
        t!(
            "vault-target-count",
            count = app.vault.filtered_targets().len()
        )
    } else {
        t!(
            "vault-credential-count",
            count = app.vault.filtered_credentials().len()
        )
    };
    let tw = frame.measure(Font::ui(11.5), &count);
    vault_text(
        app,
        frame,
        right - tw,
        y + 3.0,
        &count,
        11.5,
        p.text_dim,
        clip,
    );
}
