//! 工具箱的编辑、设置和确认对话框。

use super::*;
use crate::app::vault::{ConfirmKind, VaultButton, VaultDialog, VaultField, VaultHit};
use winc_i18n::t;

struct Chrome {
    inner: Rect,
    body: Rect,
    top: f32,
    x: f32,
    w: f32,
    footer_y: f32,
}

pub(super) fn draw_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
) {
    match app.vault.dialog.clone() {
        Some(VaultDialog::Target { id }) => {
            draw_target_dialog(app, frame, area, p, hits, id.as_deref())
        }
        Some(VaultDialog::Credential { id, target_id }) => draw_credential_dialog(
            app,
            frame,
            area,
            p,
            hits,
            id.as_deref(),
            target_id.as_deref(),
        ),
        Some(VaultDialog::Password) => draw_password_dialog(app, frame, area, p, hits),
        Some(VaultDialog::Settings) => draw_settings(app, frame, area, p, hits),
        Some(VaultDialog::Confirm {
            kind,
            title,
            message,
            confirm,
        }) => draw_confirm_dialog(app, frame, area, p, hits, &kind, &title, &message, &confirm),
        None => {}
    }
}

/// 画模态面板、标题、关闭按钮、固定底栏和行内错误；返回正文区域。
#[allow(clippy::too_many_arguments)]
fn begin_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    area: Rect,
    p: &Palette,
    width: f32,
    height: f32,
    title: &str,
    subtitle: &str,
) -> Chrome {
    let rect = panel_rect(area, width, height);
    let inner = panel(frame, rect, p);
    vault_text(app, frame, inner.x, inner.y, title, 15.0, p.text, inner);
    let title_w = frame.measure(Font::ui(15.0), title);
    if !subtitle.is_empty() {
        let subtitle = vault_fit(frame, subtitle, 11.5, (inner.w - title_w - 48.0).max(20.0));
        vault_text(
            app,
            frame,
            inner.x + title_w + 8.0,
            inner.y + 2.0,
            &subtitle,
            11.5,
            p.text_dim,
            inner,
        );
    }
    let close = Rect::new(inner.right() - 28.0, inner.y - 2.0, 28.0, 26.0);
    button(
        app,
        frame,
        hits,
        close,
        "×",
        ButtonStyle::Ghost,
        true,
        Some(VaultHit::Action(VaultButton::CloseDialog)),
        inner,
    );
    let footer_y = inner.bottom() - 32.0;
    let error = app.vault.error.clone().unwrap_or_default();
    let mut body_bottom = (footer_y - 8.0).max(inner.y + 42.0);
    if !error.is_empty() {
        error_line(app, frame, inner.x, footer_y - 34.0, inner.w, &error, inner);
        body_bottom = (footer_y - 34.0).max(inner.y + 42.0);
    }
    let body = Rect::new(
        inner.x,
        inner.y + 34.0,
        inner.w,
        (body_bottom - (inner.y + 34.0)).max(20.0),
    );
    app.vault.dialog_viewport = Some(body);
    let top = body.y - app.vault.dialog_scroll;
    Chrome {
        inner,
        body,
        top,
        x: body.x,
        w: body.w,
        footer_y,
    }
}

fn finish_dialog(app: &mut App, chrome: &Chrome, content_bottom: f32) {
    let content_h = (content_bottom - chrome.top + 8.0).max(chrome.body.h);
    app.vault.dialog_content_h = content_h;
    let max_scroll = (content_h - chrome.body.h).max(0.0);
    if app.vault.dialog_scroll > max_scroll {
        app.vault.dialog_scroll = max_scroll;
    }
}

fn dismiss_button(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    chrome: &Chrome,
    primary_label: &str,
    primary_hit: VaultButton,
    primary_style: ButtonStyle,
) {
    let primary_w = 96.0;
    let primary = Rect::new(
        chrome.inner.right() - primary_w,
        chrome.footer_y,
        primary_w,
        30.0,
    );
    button(
        app,
        frame,
        hits,
        primary,
        primary_label,
        primary_style,
        true,
        Some(VaultHit::Action(primary_hit)),
        chrome.inner,
    );
    let cancel = Rect::new(primary.x - 8.0 - 64.0, chrome.footer_y, 64.0, 30.0);
    button(
        app,
        frame,
        hits,
        cancel,
        t!("common-cancel"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::Cancel)),
        chrome.inner,
    );
}

fn close_button(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    chrome: &Chrome,
) {
    let done = Rect::new(chrome.inner.right() - 64.0, chrome.footer_y, 64.0, 30.0);
    button(
        app,
        frame,
        hits,
        done,
        t!("vault-done-button"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::CloseDialog)),
        chrome.inner,
    );
}

#[allow(clippy::too_many_arguments)]
fn labeled_field(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    x: f32,
    y: f32,
    w: f32,
    label_text: &str,
    field: VaultField,
    placeholder: &str,
    clip: Rect,
    p: &Palette,
) -> f32 {
    vault_text(app, frame, x, y + 5.0, label_text, 12.5, p.text_muted, clip);
    field_box(
        app,
        frame,
        hits,
        Rect::new(x + 80.0, y, (w - 80.0).max(60.0), 30.0),
        field,
        placeholder,
        clip,
    );
    y + 36.0
}

fn draw_target_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
    id: Option<&str>,
) {
    let title = if id.is_some() {
        t!("vault-target-dialog-edit-title")
    } else {
        t!("vault-target-dialog-new-title")
    };
    let chrome = begin_dialog(
        app,
        frame,
        hits,
        area,
        p,
        560.0,
        500.0,
        title,
        t!("vault-target-dialog-subtitle"),
    );
    let mut y = chrome.top;
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-target-name"),
        VaultField::TargetName,
        t!("vault-placeholder-target-name-example"),
        chrome.body,
        p,
    );
    let half = (chrome.w - 12.0) / 2.0;
    let next = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        half,
        t!("vault-label-environment"),
        VaultField::TargetEnvironment,
        t!("vault-placeholder-environment"),
        chrome.body,
        p,
    );
    labeled_field(
        app,
        frame,
        hits,
        chrome.x + half + 12.0,
        y,
        half,
        t!("vault-label-platform"),
        VaultField::TargetPlatform,
        t!("vault-placeholder-platform"),
        chrome.body,
        p,
    );
    y = next;
    vault_text(
        app,
        frame,
        chrome.x,
        y + 4.0,
        t!("vault-label-addresses"),
        12.5,
        p.text_muted,
        chrome.body,
    );
    field_box(
        app,
        frame,
        hits,
        Rect::new(chrome.x + 80.0, y, (chrome.w - 80.0).max(60.0), 58.0),
        VaultField::TargetAddresses,
        t!("vault-placeholder-addresses"),
        chrome.body,
    );
    vault_text(
        app,
        frame,
        chrome.x + 80.0,
        y + 61.0,
        t!("vault-addresses-hint"),
        11.5,
        p.text_dim,
        chrome.body,
    );
    y += 86.0;
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-tags"),
        VaultField::TargetTags,
        t!("vault-placeholder-tags"),
        chrome.body,
        p,
    );
    vault_text(
        app,
        frame,
        chrome.x,
        y + 4.0,
        t!("vault-label-notes"),
        12.5,
        p.text_muted,
        chrome.body,
    );
    field_box(
        app,
        frame,
        hits,
        Rect::new(chrome.x + 80.0, y, (chrome.w - 80.0).max(60.0), 64.0),
        VaultField::TargetNotes,
        t!("vault-placeholder-target-notes"),
        chrome.body,
    );
    y += 72.0;
    finish_dialog(app, &chrome, y);
    dismiss_button(
        app,
        frame,
        hits,
        &chrome,
        t!("vault-save-target-button"),
        VaultButton::SaveTarget,
        ButtonStyle::Primary,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_credential_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
    id: Option<&str>,
    _target_id: Option<&str>,
) {
    let title = if id.is_some() {
        t!("vault-credential-dialog-edit-title")
    } else {
        t!("vault-credential-dialog-new-title")
    };
    let height = if app.vault.generator_open {
        760.0
    } else {
        660.0
    };
    let chrome = begin_dialog(
        app,
        frame,
        hits,
        area,
        p,
        680.0,
        height,
        title,
        t!("vault-credential-dialog-subtitle"),
    );
    let mut y = chrome.top;
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-credential-name"),
        VaultField::CredName,
        t!("vault-placeholder-credential-name"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-username"),
        VaultField::CredUsername,
        t!("vault-placeholder-username"),
        chrome.body,
        p,
    );

    vault_text(
        app,
        frame,
        chrome.x,
        y + 5.0,
        t!("vault-label-password"),
        12.5,
        p.text_muted,
        chrome.body,
    );
    let generate_w = 56.0;
    let field_w = (chrome.w - 80.0 - 8.0 - generate_w).max(80.0);
    field_box(
        app,
        frame,
        hits,
        Rect::new(chrome.x + 80.0, y, field_w, 30.0),
        VaultField::CredPassword,
        t!("vault-placeholder-credential-password"),
        chrome.body,
    );
    let generate_label = if app.vault.generator_open {
        t!("vault-collapse-button")
    } else {
        t!("vault-generate-button")
    };
    button(
        app,
        frame,
        hits,
        Rect::new(chrome.x + 80.0 + field_w + 8.0, y, generate_w, 30.0),
        generate_label,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(if app.vault.generator_open {
            VaultButton::GeneratorClose
        } else {
            VaultButton::GeneratorOpen
        })),
        chrome.body,
    );
    y += 36.0;
    if app.vault.generator_open {
        draw_generator(app, frame, hits, chrome.x, y, chrome.w, chrome.body);
        y += 150.0;
    }
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-api-token"),
        VaultField::CredApiToken,
        t!("vault-placeholder-api-token"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-totp-secret"),
        VaultField::CredTotp,
        t!("vault-placeholder-totp"),
        chrome.body,
        p,
    );
    vault_text(
        app,
        frame,
        chrome.x,
        y + 4.0,
        t!("vault-label-notes"),
        12.5,
        p.text_muted,
        chrome.body,
    );
    field_box(
        app,
        frame,
        hits,
        Rect::new(chrome.x + 80.0, y, (chrome.w - 80.0).max(60.0), 56.0),
        VaultField::CredNotes,
        t!("vault-placeholder-credential-notes"),
        chrome.body,
    );
    y += 64.0;
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-tags"),
        VaultField::CredTags,
        t!("vault-placeholder-tags"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-ssh-key"),
        VaultField::CredSshKey,
        t!("vault-placeholder-ssh-key"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-cert-file"),
        VaultField::CredCert,
        t!("vault-placeholder-cert-file"),
        chrome.body,
        p,
    );
    y += 4.0;
    vault_text(
        app,
        frame,
        chrome.x,
        y,
        t!("vault-label-linked-targets"),
        12.5,
        p.text_muted,
        chrome.body,
    );
    draw_target_links(app, frame, hits, &chrome, y + 24.0);
    let target_count = app
        .vault
        .session
        .as_ref()
        .map_or(0, |s| s.data().targets.len());
    let rows = target_count.div_ceil(2);
    y += 24.0 + rows as f32 * 24.0 + 4.0;
    if target_count == 0 {
        vault_text(
            app,
            frame,
            chrome.x,
            y,
            t!("vault-no-targets-to-link"),
            11.5,
            p.text_dim,
            chrome.body,
        );
        y += 22.0;
    }
    let hint = t!("vault-links-hint");
    let bottom = draw_wrapped(
        app,
        frame,
        chrome.x,
        y,
        chrome.w,
        11.5,
        hint,
        p.text_dim,
        chrome.body,
    );
    finish_dialog(app, &chrome, bottom + 2.0);
    dismiss_button(
        app,
        frame,
        hits,
        &chrome,
        t!("vault-save-credential-button"),
        VaultButton::SaveCredential,
        ButtonStyle::Primary,
    );
}

fn draw_target_links(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    chrome: &Chrome,
    top: f32,
) {
    let targets: Vec<(String, String)> = app
        .vault
        .session
        .as_ref()
        .map(|session| {
            session
                .data()
                .targets
                .iter()
                .map(|target| (target.id.clone(), target.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let col_w = (chrome.w - 8.0) / 2.0;
    for (index, (id, name)) in targets.iter().enumerate() {
        let col = index % 2;
        let row = index / 2;
        let rect = Rect::new(
            chrome.x + col as f32 * (col_w + 8.0),
            top + row as f32 * 24.0,
            col_w,
            24.0,
        );
        let clip = rect.intersect(chrome.body);
        if clip.w <= 0.0 || clip.h <= 0.0 {
            continue;
        }
        let name = vault_fit(frame, name, 12.0, (col_w - 32.0).max(20.0));
        let checked = app.vault.links.contains(id);
        check_row(
            app,
            frame,
            hits,
            rect,
            checked,
            &name,
            VaultHit::LinkToggle(id.clone()),
            clip,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_generator(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    x: f32,
    y: f32,
    w: f32,
    clip: Rect,
) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let outer = Rect::new(x, y, w, 142.0);
    frame.rect_clipped(outer, 8.0, p.border, clip);
    frame.rect_clipped(outer.inset(1.0, 1.0), 7.0, p.group_bg, clip);
    let ix = x + 12.0;
    let right = x + w - 12.0;
    let mut gy = y + 8.0;
    vault_text(
        app,
        frame,
        ix,
        gy,
        t!("vault-generator-title"),
        12.5,
        p.text,
        clip,
    );
    let hint = t!("vault-generator-hint");
    let hw = frame.measure(Font::ui(11.0), hint);
    vault_text(
        app,
        frame,
        right - hw,
        gy + 1.5,
        hint,
        11.0,
        p.text_dim,
        clip,
    );
    gy += 24.0;
    vault_text(
        app,
        frame,
        ix,
        gy + 3.0,
        t!("vault-generator-length-label"),
        12.0,
        p.text_muted,
        clip,
    );
    field_box(
        app,
        frame,
        hits,
        Rect::new(ix + 40.0, gy, 50.0, 26.0),
        VaultField::GeneratorLength,
        "",
        clip,
    );
    vault_text(
        app,
        frame,
        ix + 98.0,
        gy + 3.0,
        t!("vault-generator-length-range"),
        11.5,
        p.text_dim,
        clip,
    );
    gy += 30.0;
    let options = [
        (
            t!("vault-generator-uppercase"),
            app.vault.generator.uppercase,
            0u8,
        ),
        (
            t!("vault-generator-lowercase"),
            app.vault.generator.lowercase,
            1u8,
        ),
        (
            t!("vault-generator-digits"),
            app.vault.generator.digits,
            2u8,
        ),
        (
            t!("vault-generator-symbols"),
            app.vault.generator.symbols,
            3u8,
        ),
    ];
    let tw = (w - 24.0 - 18.0) / 4.0;
    for (index, (label_text, checked, toggle)) in options.into_iter().enumerate() {
        let rect = Rect::new(ix + index as f32 * (tw + 6.0), gy, tw, 22.0);
        let label_text = vault_fit(frame, label_text, 11.0, (tw - 28.0).max(20.0));
        let row_clip = rect.intersect(clip);
        check_row(
            app,
            frame,
            hits,
            rect,
            checked,
            &label_text,
            VaultHit::Action(VaultButton::GeneratorToggle(toggle)),
            row_clip,
        );
    }
    gy += 28.0;
    let generated = app.vault.generated.clone().unwrap_or_default();
    let apply = Rect::new(right - 88.0, gy, 88.0, 26.0);
    let again = Rect::new(apply.x - 6.0 - 74.0, gy, 74.0, 26.0);
    let close = Rect::new(again.x - 6.0 - 44.0, gy, 44.0, 26.0);
    let result_w = (close.x - 8.0 - ix).max(40.0);
    let result = Rect::new(ix, gy, result_w, 26.0);
    frame.rect_clipped(result, 5.0, p.editor_bg, clip);
    let result_text = if generated.is_empty() {
        t!("vault-generator-empty-hint")
    } else {
        generated.as_str()
    };
    let result_text = vault_fit(frame, result_text, 11.5, (result_w - 14.0).max(20.0));
    vault_text(
        app,
        frame,
        ix + 7.0,
        gy + 3.0,
        &result_text,
        11.5,
        if generated.is_empty() {
            p.text_dim
        } else {
            p.accent
        },
        clip,
    );
    button(
        app,
        frame,
        hits,
        again,
        t!("vault-regenerate-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::GeneratorAgain)),
        clip,
    );
    button(
        app,
        frame,
        hits,
        close,
        t!("vault-collapse-button"),
        ButtonStyle::Ghost,
        true,
        Some(VaultHit::Action(VaultButton::GeneratorClose)),
        clip,
    );
    button(
        app,
        frame,
        hits,
        apply,
        t!("vault-use-password-button"),
        ButtonStyle::Primary,
        !generated.is_empty(),
        (!generated.is_empty()).then_some(VaultHit::Action(VaultButton::GeneratorApply)),
        clip,
    );
}

fn draw_password_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
) {
    let chrome = begin_dialog(
        app,
        frame,
        hits,
        area,
        p,
        540.0,
        380.0,
        t!("vault-change-master"),
        t!("vault-change-master-subtitle"),
    );
    let mut y = chrome.top;
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-current-master"),
        VaultField::ChangeCurrent,
        t!("vault-placeholder-master-password"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-new-master"),
        VaultField::ChangeNew,
        t!("vault-placeholder-min-8"),
        chrome.body,
        p,
    );
    y = labeled_field(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-confirm-master"),
        VaultField::ChangeConfirm,
        t!("vault-placeholder-confirm-new-master"),
        chrome.body,
        p,
    );
    let hint = t!("vault-change-master-hint");
    let bottom = draw_wrapped(
        app,
        frame,
        chrome.x,
        y + 2.0,
        chrome.w,
        12.0,
        hint,
        p.text_dim,
        chrome.body,
    );
    finish_dialog(app, &chrome, bottom + 2.0);
    dismiss_button(
        app,
        frame,
        hits,
        &chrome,
        t!("vault-change-master"),
        VaultButton::SavePassword,
        ButtonStyle::Primary,
    );
}

#[allow(clippy::too_many_arguments)]
fn setting_row(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    desc: &str,
    action: Option<(&str, VaultButton)>,
    p: &Palette,
    clip: Rect,
) -> f32 {
    let mut desc_w = w;
    if let Some((label_text, hit)) = action {
        let bw = frame.measure(Font::ui(12.5), label_text) + 24.0;
        let rect = Rect::new(x + w - bw, y - 3.0, bw, 28.0);
        button(
            app,
            frame,
            hits,
            rect,
            label_text,
            ButtonStyle::Secondary,
            true,
            Some(VaultHit::Action(hit)),
            clip,
        );
        desc_w = (w - bw - 14.0).max(90.0);
    }
    vault_text(app, frame, x, y, title, 13.0, p.text, clip);
    let bottom = draw_wrapped(
        app,
        frame,
        x,
        y + 25.0,
        desc_w,
        12.0,
        desc,
        p.text_muted,
        clip,
    );
    let next = bottom + 8.0;
    frame.rect(Rect::new(x, next, w, 1.0), p.border);
    next + 8.0
}

fn draw_settings(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
) {
    let hello = app
        .vault
        .session
        .as_ref()
        .is_some_and(|session| session.vault().has_hello());
    let chrome = begin_dialog(
        app,
        frame,
        hits,
        area,
        p,
        720.0,
        600.0,
        t!("vault-settings-title"),
        t!("vault-settings-subtitle"),
    );
    let mut y = chrome.top;
    y = setting_row(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-master-password"),
        t!("vault-settings-master-desc"),
        Some((t!("vault-change-master-button"), VaultButton::ChangeMaster)),
        p,
        chrome.body,
    );
    y = setting_row(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-settings-hello-title"),
        t!("vault-settings-hello-desc"),
        Some(if hello {
            (t!("vault-hello-disable-button"), VaultButton::HelloDisable)
        } else {
            (t!("vault-hello-enable-button"), VaultButton::HelloEnable)
        }),
        p,
        chrome.body,
    );
    y = setting_row(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-label-recovery-key"),
        t!("vault-settings-recovery-desc"),
        Some((
            t!("vault-rotate-recovery-button"),
            VaultButton::RotateRecovery,
        )),
        p,
        chrome.body,
    );
    y = setting_row(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-setting-auto-lock"),
        t!("vault-setting-auto-lock-desc"),
        None,
        p,
        chrome.body,
    );
    y = setting_row(
        app,
        frame,
        hits,
        chrome.x,
        y,
        chrome.w,
        t!("vault-setting-clipboard"),
        t!("vault-setting-clipboard-desc"),
        None,
        p,
        chrome.body,
    );

    vault_text(
        app,
        frame,
        chrome.x,
        y,
        t!("vault-setting-encrypted-backup"),
        13.0,
        p.text,
        chrome.body,
    );
    let restore_label = t!("vault-restore-button");
    let backup_label = t!("vault-create-backup-button");
    let restore_w = frame.measure(Font::ui(12.5), restore_label) + 24.0;
    let backup_w = frame.measure(Font::ui(12.5), backup_label) + 24.0;
    let restore = Rect::new(chrome.inner.right() - restore_w, y - 3.0, restore_w, 28.0);
    let backup = Rect::new(restore.x - 6.0 - backup_w, y - 3.0, backup_w, 28.0);
    button(
        app,
        frame,
        hits,
        backup,
        backup_label,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::Backup)),
        chrome.body,
    );
    button(
        app,
        frame,
        hits,
        restore,
        restore_label,
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::Restore)),
        chrome.body,
    );
    let desc_w = (chrome.w - restore_w - backup_w - 20.0).max(90.0);
    let bottom = draw_wrapped(
        app,
        frame,
        chrome.x,
        y + 25.0,
        desc_w,
        12.0,
        t!("vault-settings-backup-desc"),
        p.text_muted,
        chrome.body,
    );
    y = bottom + 12.0;
    finish_dialog(app, &chrome, y);
    close_button(app, frame, hits, &chrome);
}

#[allow(clippy::too_many_arguments)]
fn draw_confirm_dialog(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    p: &Palette,
    hits: &mut Vec<(Rect, VaultHit)>,
    kind: &ConfirmKind,
    title: &str,
    message: &str,
    confirm: &str,
) {
    let width = 500.0;
    let text_w: f32 = (width - 52.0_f32 - 44.0).max(120.0);
    let msg_h = wrapped_height(app, frame, message, text_w, 12.5);
    let height = (msg_h + 170.0).min(area.h - 24.0).max(200.0);
    let chrome = begin_dialog(
        app,
        frame,
        hits,
        area,
        p,
        width,
        height,
        title,
        t!("vault-confirm-dialog-subtitle"),
    );
    let badge = Rect::new(chrome.x, chrome.top + 2.0, 32.0, 32.0);
    frame.rect_clipped(badge, 8.0, p.group_bg, chrome.body);
    let glyph_w = frame.measure(Font::ui(16.0), "!");
    vault_text(
        app,
        frame,
        badge.x + (badge.w - glyph_w) / 2.0,
        badge.y + 5.0,
        "!",
        16.0,
        p.warning,
        chrome.body,
    );
    let bottom = draw_wrapped(
        app,
        frame,
        chrome.x + 42.0,
        chrome.top + 4.0,
        chrome.w - 42.0,
        12.5,
        message,
        p.text,
        chrome.body,
    );
    finish_dialog(app, &chrome, bottom + 2.0);
    let style = match kind {
        ConfirmKind::DeleteTarget(_) | ConfirmKind::DeleteCredential(_) => ButtonStyle::Danger,
        _ => ButtonStyle::Primary,
    };
    dismiss_button(
        app,
        frame,
        hits,
        &chrome,
        confirm,
        VaultButton::Confirm,
        style,
    );
}
