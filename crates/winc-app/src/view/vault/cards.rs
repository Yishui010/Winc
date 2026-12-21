//! 工具箱中的目标列表、目标详情和凭据卡片。

use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::app::vault::{SecretKind, VaultButton, VaultHit, vault_credential_label};
use winc_i18n::t;
use winc_vault::{Credential, Target, Totp};

const LABEL_W: f32 = 78.0;
const ROW_H: f32 = 28.0;
const CARD_PAD: f32 = 14.0;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 目标列表为空时的提示。
fn empty_targets(app: &App, frame: &mut Frame<'_>, rect: Rect, p: &Palette) {
    let title = Rect::new(rect.x, rect.y + 28.0, rect.w, 24.0);
    let tw = frame.measure(Font::ui(14.0), t!("vault-empty-targets-title"));
    vault_text(
        app,
        frame,
        rect.x + (rect.w - tw) / 2.0,
        title.y,
        t!("vault-empty-targets-title"),
        14.0,
        p.text,
        rect,
    );
    let hint = Rect::new(
        rect.x + 10.0,
        rect.y + 58.0,
        (rect.w - 20.0).max(40.0),
        40.0,
    );
    draw_wrapped(
        app,
        frame,
        hint.x,
        hint.y,
        hint.w,
        12.0,
        t!("vault-empty-targets-hint"),
        p.text_muted,
        rect,
    );
    let _ = title;
}

/// 目标列表：一行一个目标，整行选中后由右侧展示其凭据。
pub(super) fn draw_target_list(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    p: &Palette,
) {
    let targets: Vec<Target> = app.vault.filtered_targets().into_iter().cloned().collect();
    let content_h = (targets.len() as f32 * 60.0 + 8.0).max(rect.h);
    app.vault.targets_content_h = content_h;
    let max_scroll = (content_h - rect.h).max(0.0);
    if app.vault.targets_scroll > max_scroll {
        app.vault.targets_scroll = max_scroll;
    }
    if targets.is_empty() {
        empty_targets(app, frame, rect, p);
        return;
    }
    let scroll = app.vault.targets_scroll;
    let mut y = rect.y - scroll + 4.0;
    for target in &targets {
        let row = Rect::new(rect.x + 2.0, y, rect.w - 4.0, 54.0);
        if row.bottom() >= rect.y && row.y <= rect.bottom() {
            let selected = app.vault.target_id.as_deref() == Some(target.id.as_str());
            frame.rect_clipped(
                row,
                7.0,
                if selected { p.selected } else { p.group_bg },
                rect,
            );
            if selected {
                frame.rect(Rect::new(row.x, row.y + 10.0, 2.0, row.h - 20.0), p.accent);
            }
            let badge = Rect::new(row.x + 9.0, row.y + 11.0, 30.0, 30.0);
            frame.rect_clipped(badge, 7.0, p.border, rect);
            let initial = target
                .name
                .chars()
                .next()
                .or_else(|| t!("vault-target-initial-fallback").chars().next())
                .unwrap_or('?')
                .to_string();
            let iw = frame.measure(Font::ui(12.0), &initial);
            vault_text(
                app,
                frame,
                badge.x + (badge.w - iw).max(0.0) / 2.0,
                badge.y + 5.0,
                &initial,
                12.0,
                p.accent,
                rect,
            );
            let count_text = t!(
                "vault-target-credential-badge",
                count = target.credential_ids.len()
            );
            let cw = frame.measure(Font::ui(11.0), &count_text);
            vault_text(
                app,
                frame,
                row.right() - 10.0 - cw,
                row.y + 7.0,
                &count_text,
                11.0,
                p.text_dim,
                rect,
            );
            let name = vault_fit(frame, &target.name, 13.0, row.w - 112.0);
            vault_text(
                app,
                frame,
                row.x + 48.0,
                row.y + 6.0,
                &name,
                13.0,
                p.text,
                rect,
            );
            let sub_source = if !target.addresses.is_empty() {
                target.addresses.join(" · ")
            } else if !target.platform.is_empty() {
                target.platform.clone()
            } else {
                t!("vault-no-address").to_owned()
            };
            let sub = vault_fit(frame, &sub_source, 11.0, row.w - 62.0);
            vault_text(
                app,
                frame,
                row.x + 48.0,
                row.y + 27.0,
                &sub,
                11.0,
                p.text_muted,
                rect,
            );
            let clipped = row.intersect(rect);
            if clipped.w > 0.0 && clipped.h > 0.0 {
                hits.push((clipped, VaultHit::SelectTarget(target.id.clone())));
            }
        }
        y += 60.0;
    }
}

/// 右侧目标详情：目标资料和该目标下的凭据卡片。
pub(super) fn draw_target_detail(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    p: &Palette,
) {
    let target = app
        .vault
        .target_id
        .as_ref()
        .and_then(|id| app.vault.session.as_ref()?.data().target(id))
        .cloned();
    let Some(target) = target else {
        frame.rect_clipped(rect, 8.0, p.group_bg, rect);
        vault_text(
            app,
            frame,
            rect.x + 16.0,
            rect.y + 18.0,
            t!("vault-select-target-hint"),
            13.0,
            p.text_muted,
            rect,
        );
        app.vault.detail_content_h = rect.h;
        return;
    };
    let creds: Vec<Credential> = app
        .vault
        .session
        .as_ref()
        .map(|session| {
            target
                .credential_ids
                .iter()
                .filter_map(|id| session.data().credential(id).cloned())
                .collect()
        })
        .unwrap_or_default();

    frame.rect_clipped(rect, 8.0, p.group_bg, rect);
    let x = rect.x + CARD_PAD;
    let w = (rect.w - CARD_PAD * 2.0).max(120.0);
    let top = rect.y - app.vault.detail_scroll;
    let mut y = top + 12.0;

    let title = vault_fit(frame, &target.name, 16.0, (w - 132.0).max(60.0));
    vault_text(app, frame, x, y, &title, 16.0, p.text, rect);
    let mut bx = x + frame.measure(Font::ui(16.0), &title) + 8.0;
    for badge in [&target.environment, &target.platform] {
        if badge.is_empty() {
            continue;
        }
        let bw = frame.measure(Font::ui(11.0), badge) + 12.0;
        if bx + bw > rect.right() - 112.0 {
            break;
        }
        frame.rect_clipped(Rect::new(bx, y + 2.0, bw, 20.0), 5.0, p.border, rect);
        vault_text(
            app,
            frame,
            bx + 6.0,
            y + 3.0,
            badge,
            11.0,
            p.text_muted,
            rect,
        );
        bx += bw + 5.0;
    }
    let edit = Rect::new(
        rect.right() - CARD_PAD - 48.0 - 6.0 - 48.0,
        y - 3.0,
        48.0,
        25.0,
    );
    button(
        app,
        frame,
        hits,
        edit,
        t!("vault-edit-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Action(VaultButton::EditTarget)),
        rect,
    );
    let delete = Rect::new(rect.right() - CARD_PAD - 48.0, y - 3.0, 48.0, 25.0);
    button(
        app,
        frame,
        hits,
        delete,
        t!("vault-delete-button"),
        ButtonStyle::Danger,
        true,
        Some(VaultHit::Action(VaultButton::DeleteTarget)),
        rect,
    );
    y += 32.0;

    if target.addresses.is_empty() {
        vault_text(
            app,
            frame,
            x,
            y,
            t!("vault-no-address"),
            12.0,
            p.text_dim,
            rect,
        );
        y += 20.0;
    } else {
        for address in target.addresses.iter().take(3) {
            let line = vault_fit(frame, address, 12.0, w);
            vault_text(app, frame, x, y, &line, 12.0, p.text_muted, rect);
            y += 20.0;
        }
        if target.addresses.len() > 3 {
            let more = t!("vault-more-addresses", count = target.addresses.len() - 3);
            vault_text(app, frame, x, y, &more, 11.5, p.text_dim, rect);
            y += 20.0;
        }
    }
    if !target.notes.trim().is_empty() {
        y += 2.0;
        y = draw_wrapped(app, frame, x, y, w, 12.0, &target.notes, p.text_muted, rect);
        y += 2.0;
    } else {
        y += 4.0;
    }
    if !target.tags.is_empty() {
        let tags = target
            .tags
            .iter()
            .map(|tag| format!("#{tag}"))
            .collect::<Vec<_>>()
            .join("  ");
        let tags = vault_fit(frame, &tags, 11.5, w);
        vault_text(app, frame, x, y, &tags, 11.5, p.accent, rect);
        y += 22.0;
    }
    y += 8.0;
    let header = t!("vault-target-credentials-header", count = creds.len());
    vault_text(app, frame, x, y, &header, 13.0, p.text, rect);
    let new_rect = Rect::new(rect.right() - CARD_PAD - 84.0, y - 3.0, 84.0, 26.0);
    button(
        app,
        frame,
        hits,
        new_rect,
        t!("vault-new-credential-button"),
        ButtonStyle::Primary,
        true,
        Some(VaultHit::Action(VaultButton::NewCredential)),
        rect,
    );
    y += 32.0;
    if creds.is_empty() {
        vault_text(
            app,
            frame,
            x,
            y,
            t!("vault-target-no-credentials"),
            12.0,
            p.text_dim,
            rect,
        );
        y += 26.0;
    }
    for credential in &creds {
        let height = credential_card_height(app, frame, credential, w, false);
        let card = Rect::new(x, y, w, height);
        if card.bottom() >= rect.y && card.y <= rect.bottom() {
            draw_credential_card(app, frame, hits, card, credential, p, rect, None);
        }
        y += height + 8.0;
    }
    app.vault.detail_content_h = (y - top + 8.0).max(rect.h);
    let max_scroll = (app.vault.detail_content_h - rect.h).max(0.0);
    if app.vault.detail_scroll > max_scroll {
        app.vault.detail_scroll = max_scroll;
    }
}

fn note_width(card_width: f32) -> f32 {
    (card_width - CARD_PAD * 2.0 - LABEL_W).max(40.0)
}

/// 凭据卡片的高度，必须与 [`draw_credential_card`] 的纵向排版一致。
fn credential_card_height(
    app: &App,
    frame: &mut Frame<'_>,
    credential: &Credential,
    card_width: f32,
    has_links: bool,
) -> f32 {
    let mut height = 12.0 + 26.0;
    if !credential.tags.is_empty() {
        height += 20.0;
    }
    if has_links {
        height += 20.0;
    }
    if !credential.username.is_empty() {
        height += ROW_H;
    }
    if !credential.password.is_empty() {
        height += ROW_H;
    }
    if !credential.totp.is_empty() {
        height += ROW_H;
    }
    if !credential.api_token.is_empty() {
        height += ROW_H;
    }
    if !credential.notes.trim().is_empty() {
        height += wrapped_height(app, frame, &credential.notes, note_width(card_width), 12.5)
            .max(20.0)
            + 4.0;
    }
    if !credential.ssh_key_path.trim().is_empty() {
        height += 24.0;
    }
    if !credential.cert_path.trim().is_empty() {
        height += 24.0;
    }
    height + 10.0
}

/// 一行密码或 API Token：默认遮蔽，提供显示切换和复制。
#[allow(clippy::too_many_arguments)]
fn draw_secret_row(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    credential: &Credential,
    kind: SecretKind,
    label_text: &str,
    value: &str,
    x: f32,
    y: f32,
    right: f32,
    clip: Rect,
) {
    let p_owned = app.palette.clone();
    let p = &*p_owned;
    let revealed = app.vault.reveal.contains(&(credential.id.clone(), kind));
    let action_w = 44.0;
    let gap = 4.0;
    let copy = Rect::new(right - action_w, y + 1.0, action_w, 24.0);
    let reveal_rect = Rect::new(copy.x - gap - action_w, y + 1.0, action_w, 24.0);
    let value_right = reveal_rect.x - gap;
    let max_w = (value_right - (x + LABEL_W) - 4.0).max(36.0);
    let shown = if revealed {
        value.to_owned()
    } else {
        "••••••••••••••".to_owned()
    };
    let shown = vault_fit(frame, &shown, 12.5, max_w);
    vault_text(app, frame, x, y + 2.0, label_text, 12.0, p.text_muted, clip);
    vault_text(
        app,
        frame,
        x + LABEL_W,
        y + 2.0,
        &shown,
        12.5,
        if revealed { p.text } else { p.text_muted },
        clip,
    );
    button(
        app,
        frame,
        hits,
        reveal_rect,
        if revealed {
            t!("vault-hide-button")
        } else {
            t!("vault-reveal-button")
        },
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Reveal(credential.id.clone(), kind)),
        clip,
    );
    button(
        app,
        frame,
        hits,
        copy,
        t!("vault-copy-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::Copy(credential.id.clone(), kind)),
        clip,
    );
}

/// 绘制一张凭据卡：标题和编辑/删除、标签、秘密行和备注。
#[allow(clippy::too_many_arguments)]
fn draw_credential_card(
    app: &App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    credential: &Credential,
    p: &Palette,
    clip: Rect,
    links: Option<&str>,
) {
    if rect.intersect(clip).w <= 0.0 || rect.intersect(clip).h <= 0.0 {
        return;
    }
    frame.rect_clipped(rect, 8.0, p.border, clip);
    frame.rect_clipped(rect.inset(1.0, 1.0), 7.0, p.editor_bg, clip);
    let x = rect.x + CARD_PAD;
    let right = rect.right() - CARD_PAD;
    let inner_w = (rect.w - CARD_PAD * 2.0).max(80.0);
    let mut y = rect.y + 12.0;

    let title = vault_credential_label(credential);
    let title = vault_fit(frame, &title, 13.0, (inner_w - 110.0).max(40.0));
    vault_text(app, frame, x, y, &title, 13.0, p.text, clip);
    let edit = Rect::new(right - 48.0 - 6.0 - 48.0, y - 3.0, 48.0, 24.0);
    button(
        app,
        frame,
        hits,
        edit,
        t!("vault-edit-button"),
        ButtonStyle::Secondary,
        true,
        Some(VaultHit::EditCredential(credential.id.clone())),
        clip,
    );
    let delete = Rect::new(right - 48.0, y - 3.0, 48.0, 24.0);
    button(
        app,
        frame,
        hits,
        delete,
        t!("vault-delete-button"),
        ButtonStyle::Danger,
        true,
        Some(VaultHit::DeleteCredential(credential.id.clone())),
        clip,
    );
    y += 26.0;

    if !credential.tags.is_empty() {
        let tags = credential
            .tags
            .iter()
            .map(|tag| format!("#{tag}"))
            .collect::<Vec<_>>()
            .join("  ");
        let tags = vault_fit(frame, &tags, 11.0, inner_w);
        vault_text(app, frame, x, y, &tags, 11.0, p.text_dim, clip);
        y += 20.0;
    }
    if let Some(links) = links {
        let text = vault_fit(
            frame,
            &t!("vault-links-label", links = links),
            11.0,
            inner_w,
        );
        vault_text(app, frame, x, y, &text, 11.0, p.accent, clip);
        y += 20.0;
    }
    if !credential.username.is_empty() {
        let value = vault_fit(
            frame,
            &credential.username,
            12.5,
            (inner_w - LABEL_W - 56.0).max(36.0),
        );
        vault_text(
            app,
            frame,
            x,
            y + 2.0,
            t!("vault-label-username"),
            12.0,
            p.text_muted,
            clip,
        );
        vault_text(app, frame, x + LABEL_W, y + 2.0, &value, 12.5, p.text, clip);
        let copy = Rect::new(right - 52.0, y + 1.0, 52.0, 24.0);
        button(
            app,
            frame,
            hits,
            copy,
            t!("vault-copy-button"),
            ButtonStyle::Secondary,
            true,
            Some(VaultHit::CopyUsername(credential.id.clone())),
            clip,
        );
        y += ROW_H;
    }
    if !credential.password.is_empty() {
        draw_secret_row(
            app,
            frame,
            hits,
            credential,
            SecretKind::Password,
            t!("vault-label-password"),
            &credential.password,
            x,
            y,
            right,
            clip,
        );
        y += ROW_H;
    }
    if !credential.totp.is_empty() {
        let now = now_secs();
        let parsed = Totp::parse(&credential.totp);
        let (shown, valid) = match parsed {
            Ok(totp) => match totp.code(now) {
                Ok(code) => (
                    t!(
                        "vault-totp-code",
                        code = code,
                        seconds = totp.remaining(now)
                    ),
                    true,
                ),
                Err(_) => (t!("vault-totp-invalid-code").to_owned(), false),
            },
            Err(_) => (t!("vault-totp-invalid-code").to_owned(), false),
        };
        let copy = Rect::new(right - 52.0, y + 1.0, 52.0, 24.0);
        let max_w = (copy.x - 4.0 - (x + LABEL_W)).max(36.0);
        let shown = vault_fit(frame, &shown, 12.5, max_w);
        vault_text(
            app,
            frame,
            x,
            y + 2.0,
            t!("vault-label-totp"),
            12.0,
            p.text_muted,
            clip,
        );
        vault_text(app, frame, x + LABEL_W, y + 2.0, &shown, 12.5, p.text, clip);
        button(
            app,
            frame,
            hits,
            copy,
            t!("vault-copy-button"),
            ButtonStyle::Secondary,
            valid,
            valid.then(|| VaultHit::Copy(credential.id.clone(), SecretKind::Totp)),
            clip,
        );
        y += ROW_H;
    }
    if !credential.api_token.is_empty() {
        draw_secret_row(
            app,
            frame,
            hits,
            credential,
            SecretKind::ApiToken,
            t!("vault-label-api-token"),
            &credential.api_token,
            x,
            y,
            right,
            clip,
        );
        y += ROW_H;
    }
    if !credential.notes.trim().is_empty() {
        vault_text(
            app,
            frame,
            x,
            y,
            t!("vault-label-notes"),
            12.0,
            p.text_muted,
            clip,
        );
        draw_wrapped(
            app,
            frame,
            x + LABEL_W,
            y,
            note_width(rect.w),
            12.5,
            &credential.notes,
            p.text,
            clip,
        );
        y +=
            wrapped_height(app, frame, &credential.notes, note_width(rect.w), 12.5).max(20.0) + 4.0;
    }
    for (label_text, value) in [
        (t!("vault-label-ssh-key"), credential.ssh_key_path.as_str()),
        (t!("vault-label-cert-file"), credential.cert_path.as_str()),
    ] {
        if value.trim().is_empty() {
            continue;
        }
        let shown = vault_fit(frame, value.trim(), 12.0, (inner_w - LABEL_W).max(40.0));
        vault_text(app, frame, x, y + 2.0, label_text, 12.0, p.text_muted, clip);
        vault_text(app, frame, x + LABEL_W, y + 2.0, &shown, 12.0, p.text, clip);
        y += 24.0;
    }
    let _ = y;
}

/// “全部凭据”视图：跨目标平铺凭据卡，并标出各自关联的目标。
pub(super) fn draw_credentials(
    app: &mut App,
    frame: &mut Frame<'_>,
    hits: &mut Vec<(Rect, VaultHit)>,
    rect: Rect,
    p: &Palette,
) {
    let entries: Vec<(Credential, String)> = {
        let mut entries = Vec::new();
        for credential in app.vault.filtered_credentials() {
            let links = app
                .vault
                .session
                .as_ref()
                .map(|session| {
                    session
                        .data()
                        .targets
                        .iter()
                        .filter(|target| {
                            target.credential_ids.iter().any(|id| id == &credential.id)
                        })
                        .map(|target| target.name.clone())
                        .collect::<Vec<_>>()
                        .join(t!("vault-list-separator"))
                })
                .unwrap_or_default();
            entries.push((credential.clone(), links));
        }
        entries
    };

    let mut heights = Vec::with_capacity(entries.len());
    let mut content_h = 38.0;
    for (credential, links) in &entries {
        let height = credential_card_height(app, frame, credential, rect.w, !links.is_empty());
        heights.push(height);
        content_h += height + 8.0;
    }
    app.vault.detail_content_h = content_h.max(rect.h);
    let max_scroll = (content_h - rect.h).max(0.0);
    if app.vault.detail_scroll > max_scroll {
        app.vault.detail_scroll = max_scroll;
    }
    let top = rect.y - app.vault.detail_scroll;
    let mut y = top;
    vault_text(
        app,
        frame,
        rect.x,
        y + 2.0,
        t!("vault-view-credentials"),
        15.0,
        p.text,
        rect,
    );
    let count = t!("vault-credentials-total", count = entries.len());
    let cw = frame.measure(Font::ui(11.5), &count);
    vault_text(
        app,
        frame,
        rect.right() - cw,
        y + 5.0,
        &count,
        11.5,
        p.text_dim,
        rect,
    );
    y += 32.0;
    if entries.is_empty() {
        vault_text(
            app,
            frame,
            rect.x,
            y + 6.0,
            t!("vault-empty-credentials-title"),
            12.5,
            p.text_muted,
            rect,
        );
        vault_text(
            app,
            frame,
            rect.x,
            y + 30.0,
            t!("vault-empty-credentials-hint"),
            12.0,
            p.text_dim,
            rect,
        );
        return;
    }
    for ((credential, links), height) in entries.iter().zip(heights.iter()) {
        let card = Rect::new(rect.x, y, rect.w, *height);
        if card.bottom() >= rect.y && card.y <= rect.bottom() {
            draw_credential_card(
                app,
                frame,
                hits,
                card,
                credential,
                p,
                rect,
                (!links.is_empty()).then_some(links.as_str()),
            );
        }
        y += height + 8.0;
    }
}
