//! 侧栏「连接」视图的绘制：工具按钮、分组树和保存的连接。
//!
//! 每一帧把可点击的矩形记在 [`crate::app::connections::ConnectionUi::hits`] 里，
//! 点击由 `app::connections` 按这些区域分派。

use cpui_render::{Frame, Rect};
use winc_i18n::t;

use super::*;
use crate::app::connections::ConnectionHit;
use crate::icons::Direction;
use crate::theme::{Palette, TREE_ROW};
use winc_config::connections::{ConnectionGroup, ConnectionRecord};

/// 工具按钮的高度。
const TOOL_H: f32 = 26.0;
/// 面板四周的留白。
const PAD: f32 = 8.0;
/// 每进一层分组缩进的距离。
const INDENT: f32 = 12.0;
/// 行内图标占的宽度。
const ICON_W: f32 = 24.0;

/// 绘制「连接」视图。
pub(in crate::view) fn draw_connections(app: &mut App, frame: &mut Frame<'_>) {
    let area = app.panel_rect();
    let mut hits: Vec<(Rect, ConnectionHit)> = Vec::new();
    if area.w > 0.0 && area.h > 0.0 {
        let p = &*app.palette;
        draw_tools(app, frame, p, area, &mut hits);
        let mut y = area.y + PAD + TOOL_H + PAD;
        if app.connections.groups.is_empty() && app.connections.connections.is_empty() {
            let row = Rect::new(area.x + PAD, y, (area.w - 2.0 * PAD).max(0.0), TREE_ROW);
            ui_text(
                frame,
                app,
                row.x,
                row,
                t!("connections-empty"),
                p.text_muted,
                area,
            );
        } else {
            draw_list(app, frame, p, area, &mut y, &mut hits);
        }
        if let Some(message) = &app.connection_ui.message {
            let row = Rect::new(
                area.x + PAD,
                area.bottom() - TREE_ROW - 4.0,
                (area.w - 2.0 * PAD).max(0.0),
                TREE_ROW,
            );
            ui_text_small(frame, app, row.x, row, message, p.text_muted, area);
        }
    }
    app.connection_ui.hits = hits;
}

/// 绘制顶部的工具按钮：新建连接、新建分组、从 SSH 配置导入。
fn draw_tools(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    hits: &mut Vec<(Rect, ConnectionHit)>,
) {
    let mut x = area.x + PAD;
    for (label, hit) in [
        (t!("connections-create"), ConnectionHit::New),
        (t!("connections-create-group"), ConnectionHit::NewGroup),
        (t!("connections-import-button"), ConnectionHit::Import),
    ] {
        let width = fitted_button_w(frame, app.fonts.ui, label) + 16.0;
        if x + width > area.right() - PAD + 0.5 {
            break;
        }
        let rect = Rect::new(x, area.y + PAD, width, TOOL_H);
        frame.rounded(rect, 6.0, p.group_bg);
        ui_text(frame, app, x + 8.0, rect, label, p.text, area);
        hits.push((rect, hit));
        x += width + 6.0;
    }
}

/// 先画顶层分组（含子分组和组内连接），再画没分组的顶层连接。
fn draw_list(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    y: &mut f32,
    hits: &mut Vec<(Rect, ConnectionHit)>,
) {
    let groups = &app.connections.groups;
    let known = |parent: &str| groups.iter().any(|group| group.id == parent);
    for group in groups
        .iter()
        .filter(|group| group.parent.as_deref().is_none_or(|parent| !known(parent)))
    {
        draw_group(app, frame, p, area, y, hits, group, 0);
    }
    for record in app
        .connections
        .connections
        .iter()
        .filter(|record| record.group.as_deref().is_none_or(|group| !known(group)))
    {
        draw_connection(app, frame, p, area, y, hits, record, 0);
    }
}

/// 画一个分组及其展开时的内容；折叠时只画自己。
#[allow(clippy::too_many_arguments)]
fn draw_group(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    y: &mut f32,
    hits: &mut Vec<(Rect, ConnectionHit)>,
    group: &ConnectionGroup,
    depth: usize,
) {
    let id = group.id.clone();
    let collapsed = app.connection_ui.collapsed.contains(&id);
    let drawn = draw_row(
        app,
        frame,
        p,
        area,
        y,
        hits,
        depth,
        &group.name,
        None,
        true,
        collapsed,
        ConnectionHit::Toggle(id.clone()),
        ConnectionHit::EditGroup(id.clone()),
        ConnectionHit::DeleteGroup(id),
    );
    if !drawn || collapsed {
        return;
    }
    let groups = &app.connections.groups;
    for child in groups
        .iter()
        .filter(|child| child.parent.as_deref() == Some(group.id.as_str()))
    {
        draw_group(app, frame, p, area, y, hits, child, depth + 1);
    }
    for record in app
        .connections
        .connections
        .iter()
        .filter(|record| record.group.as_deref() == Some(group.id.as_str()))
    {
        draw_connection(app, frame, p, area, y, hits, record, depth + 1);
    }
}

/// 画一条保存的连接：名称和地址。
#[allow(clippy::too_many_arguments)]
fn draw_connection(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    y: &mut f32,
    hits: &mut Vec<(Rect, ConnectionHit)>,
    record: &ConnectionRecord,
    depth: usize,
) {
    let detail = match record.port {
        Some(port) => format!("{}@{}:{port}", record.user, record.host),
        None => format!("{}@{}", record.user, record.host),
    };
    draw_row(
        app,
        frame,
        p,
        area,
        y,
        hits,
        depth,
        &record.name,
        Some(&detail),
        false,
        false,
        ConnectionHit::Open(record.id.clone()),
        ConnectionHit::EditConnection(record.id.clone()),
        ConnectionHit::DeleteConnection(record.id.clone()),
    );
}

/// 画一行并记下它的点击区域；放不下时返回 `false`。
#[allow(clippy::too_many_arguments)]
fn draw_row(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    y: &mut f32,
    hits: &mut Vec<(Rect, ConnectionHit)>,
    depth: usize,
    label: &str,
    detail: Option<&str>,
    group: bool,
    collapsed: bool,
    main: ConnectionHit,
    edit: ConnectionHit,
    delete: ConnectionHit,
) -> bool {
    let top = *y;
    if top + TREE_ROW > area.bottom() + 0.5 {
        return false;
    }
    let x = area.x + PAD + INDENT * depth as f32;
    let row = Rect::new(x, top, (area.right() - PAD - x).max(0.0), TREE_ROW);
    let edit_label = t!("connections-edit");
    let delete_label = t!("connections-delete");
    let edit_w = fitted_button_w(frame, app.fonts.ui_small, edit_label) + 8.0;
    let delete_w = fitted_button_w(frame, app.fonts.ui_small, delete_label) + 8.0;
    let delete_rect = Rect::new(row.right() - delete_w, top, delete_w, TREE_ROW);
    let edit_rect = Rect::new(delete_rect.x - edit_w, top, edit_w, TREE_ROW);
    let main_rect = Rect::new(row.x, top, (edit_rect.x - row.x).max(0.0), TREE_ROW);
    let center = (row.x + 10.0, top + TREE_ROW / 2.0);
    if group {
        let direction = match collapsed {
            true => Direction::Right,
            false => Direction::Down,
        };
        icons::chevron(frame, center, 6.5, direction, p.text_muted, main_rect);
    } else {
        icons::remote(frame, center, p.text_muted, main_rect);
    }
    let end = ui_text(
        frame,
        app,
        row.x + ICON_W,
        main_rect,
        label,
        p.text,
        main_rect,
    );
    if let Some(detail) = detail {
        ui_text_small(
            frame,
            app,
            end + 8.0,
            main_rect,
            detail,
            p.text_dim,
            main_rect,
        );
    }
    ui_text_small(
        frame,
        app,
        edit_rect.x + 4.0,
        edit_rect,
        edit_label,
        p.text_muted,
        edit_rect,
    );
    ui_text_small(
        frame,
        app,
        delete_rect.x + 4.0,
        delete_rect,
        delete_label,
        p.text_muted,
        delete_rect,
    );
    hits.push((main_rect, main));
    hits.push((edit_rect, edit));
    hits.push((delete_rect, delete));
    *y = top + TREE_ROW;
    true
}
