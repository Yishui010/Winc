//! 侧栏「连接」视图的绘制：标题、工具图标、分组树和保存的连接。
//!
//! 每一帧把可点击的矩形记在 [`crate::app::connections::ConnectionUi::hits`] 里，
//! 点击由 `app::connections` 按这些区域分派；编辑和删除在右键菜单里。

use cpui_render::{Font, Frame, Rect};
use winc_i18n::t;

use super::*;
use crate::app::connections::ConnectionHit;
use crate::icons::Direction;
use crate::theme::{Palette, TREE_ROW};
use winc_config::connections::{ConnectionGroup, ConnectionRecord};

/// 顶部工具按钮的边长。
const BUTTON: f32 = 22.0;
/// 面板四周的留白。
const PAD: f32 = 8.0;
/// 每进一层分组缩进的距离。
const INDENT: f32 = 12.0;
/// 行内图标占的宽度。
const ICON_W: f32 = 22.0;

/// 绘制「连接」视图。
pub(in crate::view) fn draw_connections(app: &mut App, frame: &mut Frame<'_>) {
    let area = app.panel_rect();
    let mut hits: Vec<(Rect, ConnectionHit)> = Vec::new();
    if area.w > 0.0 && area.h > 0.0 {
        let p = &*app.palette;
        draw_tools(app, frame, p, area, &mut hits);
        let mut y = area.y + PAD + BUTTON + 6.0;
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

/// 绘制顶部的标题「连接」和右侧三个图标按钮：新建连接、新建分组、从 SSH 配置导入。
fn draw_tools(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    area: Rect,
    hits: &mut Vec<(Rect, ConnectionHit)>,
) {
    let row = Rect::new(
        area.x + PAD,
        area.y + PAD,
        (area.w - 2.0 * PAD).max(0.0),
        BUTTON,
    );
    ui_text_small(
        frame,
        app,
        row.x,
        row,
        t!("workspace-sidebar-connections"),
        p.text_muted,
        area,
    );

    let (mx, my) = app.mouse();
    let gap = 2.0;
    let mut x = (row.right() - (BUTTON * 3.0 + gap * 2.0)).max(row.x);
    for (index, hit) in [
        ConnectionHit::New,
        ConnectionHit::NewGroup,
        ConnectionHit::Import,
    ]
    .into_iter()
    .enumerate()
    {
        let rect = Rect::new(x, row.y, BUTTON, BUTTON);
        let hovered = rect.contains(mx, my);
        draw_button(frame, p, rect, area, hovered, false);
        let color = if hovered { p.text } else { p.text_muted };
        let c = center(rect);
        match index {
            0 => icons::plus(frame, c, 8.0, color, rect),
            1 => icons::add_folder(frame, c, color, rect),
            _ => icons::download(frame, c, color, rect),
        }
        hits.push((rect, hit));
        x += BUTTON + gap;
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

/// 画一个分组及其展开时的内容；折叠时只画自己。右侧显示组内直接包含的连接数。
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
    let members = app
        .connections
        .connections
        .iter()
        .filter(|record| record.group.as_deref() == Some(group.id.as_str()))
        .count();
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
        Some(members),
        true,
        collapsed,
        ConnectionHit::Toggle(id),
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
        None,
        false,
        false,
        ConnectionHit::Open(record.id.clone()),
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
    count: Option<usize>,
    group: bool,
    collapsed: bool,
    hit: ConnectionHit,
) -> bool {
    let top = *y;
    if top + TREE_ROW > area.bottom() + 0.5 {
        return false;
    }
    let row = Rect::new(area.x + PAD, top, (area.w - 2.0 * PAD).max(0.0), TREE_ROW);
    let (mx, my) = app.mouse();
    draw_button(frame, p, row, area, row.contains(mx, my), false);
    let x = row.x + INDENT * depth as f32;
    let icon_center = (x + 11.0, top + TREE_ROW / 2.0);
    if group {
        let direction = match collapsed {
            true => Direction::Right,
            false => Direction::Down,
        };
        icons::chevron(frame, icon_center, 6.5, direction, p.text_muted, row);
    } else {
        icons::remote(frame, icon_center, p.text_muted, row);
    }
    let text_x = x + ICON_W;
    let mut right = row.right() - 6.0;
    if let Some(count) = count {
        let text = count.to_string();
        let width = frame.measure(Font::ui(app.fonts.ui_small), &text);
        let at = Rect::new(right - width, top, width, TREE_ROW);
        ui_text_small(frame, app, at.x, at, &text, p.text_dim, row);
        right = at.x - 6.0;
    }
    let max = (right - text_x).max(0.0);
    let name = truncate_end(frame, label, app.fonts.ui, max);
    let end = ui_text(frame, app, text_x, row, &name, p.text, row);
    if let Some(detail) = detail {
        let max = (right - end - 8.0).max(0.0);
        if max > 12.0 {
            let shown = truncate_end(frame, detail, app.fonts.ui_small, max);
            ui_text_small(frame, app, end + 8.0, row, &shown, p.text_dim, row);
        }
    }
    hits.push((row, hit));
    *y = top + TREE_ROW;
    true
}
