//! 标准 SFTP 双栏面板的绘制：本地与远端各占一栏。
//!
//! 每帧把可点击的矩形记进 [`SftpTab::hits`]，点击由 `app::sftp::App::click_sftp`
//! 按区域分派。上传、下载按钮放在各自栏的面包屑行右侧；进度条在面板底部。

use std::collections::HashSet;
use std::sync::Arc;

use cpui_render::{Color, Font, Frame, Rect};
use winc_i18n::t;

use super::*;
use crate::app::sftp::{SftpConfirm, SftpEntry, SftpHit, SftpTab, SftpTask, TaskState};
use crate::icons::Direction;
use crate::theme::{Palette, RADIUS_ROW};

/// 面板四周的留白。
const PAD: f32 = 12.0;
/// 左右两栏之间的空隙。
const GAP: f32 = 12.0;
/// 每栏顶部面包屑行的高度。
const HEADER: f32 = 30.0;
/// 列头的高度。
const COLUMNS: f32 = 20.0;
/// 文件行的高度。
const ROW: f32 = 26.0;
/// 工具按钮的边长。
const TOOL: f32 = 22.0;
/// 底部状态提示行的高度。
const MESSAGE: f32 = 18.0;
/// 底部每条传输任务占的高度。
const TASK: f32 = 22.0;
/// 确认栏的高度。
const CONFIRM: f32 = 30.0;

/// 在当前编辑器窗格绘制 SFTP 面板。
pub(in crate::view) fn draw_editor_sftp(app: &mut App, frame: &mut Frame<'_>) {
    let Some(id) = app.editor.active().filter(|doc| doc.sftp).map(|doc| doc.id) else {
        return;
    };
    if !app.sftp.tabs.contains_key(&id) {
        return;
    }
    let area = app.layout.editor;
    if area.w < 120.0 || area.h < 100.0 {
        return;
    }
    let palette = Arc::clone(&app.palette);
    let p = &*palette;
    frame.surface(area, p.editor_bg);

    let inner = Rect::new(
        area.x + PAD,
        area.y + 6.0,
        (area.w - 2.0 * PAD).max(0.0),
        (area.h - 10.0).max(0.0),
    );
    let mut bottom = inner.bottom();
    let tasks_rect = if app.sftp.tabs[&id].tasks.is_empty() {
        None
    } else {
        let shown = app.sftp.tabs[&id].tasks.len().min(3) as f32;
        let height = 6.0 + shown * TASK;
        bottom -= height;
        Some(Rect::new(inner.x, bottom, inner.w, height))
    };
    bottom -= 4.0;
    let confirm_rect = if app.sftp.tabs[&id].confirm.is_some() {
        bottom -= CONFIRM;
        let rect = Rect::new(inner.x, bottom, inner.w, CONFIRM);
        bottom -= 6.0;
        Some(rect)
    } else {
        None
    };
    let message = app.sftp.tabs[&id]
        .message
        .clone()
        .or_else(|| (!app.sftp.tabs[&id].connected).then(|| t!("sftp-connecting").to_owned()));
    let message_rect = message.as_ref().map(|_| {
        bottom -= MESSAGE + 2.0;
        Rect::new(
            inner.x + 2.0,
            bottom + 2.0,
            (inner.w - 4.0).max(0.0),
            MESSAGE,
        )
    });
    let pane_h = (bottom - inner.y - 4.0).max(0.0);
    let pane_w = ((inner.w - GAP) / 2.0).max(0.0);
    let local = Rect::new(inner.x, inner.y, pane_w, pane_h);
    let remote = Rect::new(inner.x + pane_w + GAP, inner.y, pane_w, pane_h);
    let tab = &app.sftp.tabs[&id];
    let mut hits: Vec<(Rect, SftpHit)> = Vec::new();
    if pane_h > 40.0 && pane_w > 120.0 {
        draw_pane(app, frame, p, tab, local, false, &mut hits);
        draw_pane(app, frame, p, tab, remote, true, &mut hits);
    }
    if let (Some(rect), Some(text)) = (message_rect, message.as_deref()) {
        ui_text_small(frame, app, rect.x, rect, text, p.text_muted, inner);
    }
    if let (Some(rect), Some(confirm)) = (confirm_rect, tab.confirm.as_ref()) {
        draw_confirm(app, frame, p, confirm, rect, &mut hits);
    }
    if let Some(rect) = tasks_rect {
        draw_tasks(app, frame, p, tab, rect, &mut hits);
    }
    if let Some(tab) = app.sftp.tabs.get_mut(&id) {
        tab.hits = hits;
    }
}

/// 画一栏：面包屑行、列头、文件行与计数底栏。`remote` 为真时是远端栏。
fn draw_pane(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    tab: &SftpTab,
    pane: Rect,
    remote: bool,
    hits: &mut Vec<(Rect, SftpHit)>,
) {
    let (entries, selected) = if remote {
        (&tab.remote_entries, &tab.remote_sel)
    } else {
        (&tab.local_entries, &tab.local_sel)
    };
    let path = if remote {
        tab.remote_dir.clone()
    } else {
        tab.local_dir.display().to_string()
    };
    let label = if remote {
        t!("sftp-remote")
    } else {
        t!("sftp-local")
    };
    let title_w = frame.measure(Font::ui(app.fonts.ui_small), label);
    let row = Rect::new(pane.x, pane.y, pane.w, HEADER);
    ui_text_small(frame, app, pane.x + 6.0, row, label, p.text_muted, pane);
    let right = draw_pane_tools(app, frame, p, tab, pane, remote, selected, hits);
    let text_x = pane.x + 6.0 + title_w + 10.0;
    let max = (right - text_x - 8.0).max(0.0);
    let crumbs = crumbs_text(&path);
    let shown = truncate_end(frame, &crumbs, app.fonts.ui_small, max);
    ui_text_small(frame, app, text_x, row, &shown, p.text, pane);

    let head = Rect::new(pane.x, pane.y + HEADER, pane.w, COLUMNS);
    ui_text_small(
        frame,
        app,
        pane.x + 54.0,
        head,
        t!("sftp-name"),
        p.text_dim,
        pane,
    );
    let size_label = t!("sftp-size");
    let size_w = frame.measure(Font::ui(app.fonts.ui_small), size_label);
    ui_text_small(
        frame,
        app,
        pane.right() - 8.0 - size_w,
        head,
        size_label,
        p.text_dim,
        pane,
    );

    let top = pane.y + HEADER + COLUMNS + 2.0;
    let limit = pane.bottom() - 24.0;
    let (mx, my) = app.mouse();
    let mut y = top;
    for (index, entry) in entries.iter().enumerate() {
        if y + ROW > limit + 0.5 {
            break;
        }
        let row = Rect::new(pane.x + 2.0, y, (pane.w - 4.0).max(0.0), ROW);
        let hovered = row.contains(mx, my);
        draw_entry(
            app,
            frame,
            p,
            entry,
            row,
            selected.contains(&entry.name),
            hovered,
            remote,
            index,
            hits,
        );
        y += ROW;
    }
    if entries.is_empty() {
        let row = Rect::new(pane.x + 8.0, top, (pane.w - 16.0).max(0.0), ROW);
        ui_text_small(frame, app, row.x, row, t!("sftp-empty"), p.text_dim, pane);
    }
    let footer = Rect::new(
        pane.x + 8.0,
        pane.bottom() - 22.0,
        (pane.w - 16.0).max(0.0),
        20.0,
    );
    let count = t!(
        "sftp-count",
        count = entries.len(),
        selected = selected.len()
    );
    ui_text_small(frame, app, footer.x, footer, &count, p.text_muted, pane);
}

/// 画一栏右侧的工具：本地栏是上传、上一级、刷新；远端栏还有新建、重命名与删除。
/// 返回工具区左边界。
#[allow(clippy::too_many_arguments)]
fn draw_pane_tools(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    tab: &SftpTab,
    pane: Rect,
    remote: bool,
    selected: &HashSet<String>,
    hits: &mut Vec<(Rect, SftpHit)>,
) -> f32 {
    let (mx, my) = app.mouse();
    let mouse = (mx, my);
    let y = pane.y + (HEADER - TOOL) / 2.0;
    let mut right = pane.right() - 4.0;
    let entries: &[SftpEntry] = if remote {
        &tab.remote_entries
    } else {
        &tab.local_entries
    };
    let can_transfer = tab.connected
        && selected.iter().any(|name| {
            entries
                .iter()
                .any(|entry| entry.name == *name && !entry.is_dir)
        });
    if remote {
        let del_enabled = tab.connected && !selected.is_empty();
        let rect = tool_at(&mut right, y);
        hover_bg(frame, p, rect, del_enabled, mouse, pane);
        let color = tool_color(p, del_enabled, rect.contains(mx, my));
        icons::trash(frame, center(rect), color, pane);
        hits.push((rect, SftpHit::RemoteDelete));

        let ren_enabled = tab.connected && selected.len() == 1;
        let rect = tool_at(&mut right, y);
        hover_bg(frame, p, rect, ren_enabled, mouse, pane);
        let color = tool_color(p, ren_enabled, rect.contains(mx, my));
        icons::stroke(frame, icons::Icon::Edit, center(rect), color, pane);
        hits.push((rect, SftpHit::RemoteRename));

        let mk_enabled = tab.connected;
        let rect = tool_at(&mut right, y);
        hover_bg(frame, p, rect, mk_enabled, mouse, pane);
        let color = tool_color(p, mk_enabled, rect.contains(mx, my));
        icons::add_folder(frame, center(rect), color, pane);
        hits.push((rect, SftpHit::RemoteMkdir));
    }
    let refresh_enabled = !remote || tab.connected;
    let rect = tool_at(&mut right, y);
    hover_bg(frame, p, rect, refresh_enabled, mouse, pane);
    let color = tool_color(p, refresh_enabled, rect.contains(mx, my));
    icons::refresh(frame, center(rect), color, pane);
    hits.push((
        rect,
        if remote {
            SftpHit::RemoteRefresh
        } else {
            SftpHit::LocalRefresh
        },
    ));

    let up_enabled = !remote || tab.connected;
    let rect = tool_at(&mut right, y);
    hover_bg(frame, p, rect, up_enabled, mouse, pane);
    let color = tool_color(p, up_enabled, rect.contains(mx, my));
    icons::chevron(frame, center(rect), 6.5, Direction::Up, color, pane);
    hits.push((
        rect,
        if remote {
            SftpHit::RemoteUp
        } else {
            SftpHit::LocalUp
        },
    ));

    let label = if remote {
        t!("sftp-download")
    } else {
        t!("sftp-upload")
    };
    let width = frame.measure(Font::ui(app.fonts.ui_small), label) + 22.0;
    right -= width;
    let rect = Rect::new(right, y, width, TOOL);
    let bg = if can_transfer {
        p.accent_fill
    } else {
        p.group_bg
    };
    frame.rect_clipped(rect, RADIUS_ROW, bg, pane);
    let color = if can_transfer {
        p.text_on_accent
    } else {
        p.text_dim
    };
    ui_text_small(
        frame,
        app,
        rect.x + (rect.w - (width - 22.0)) / 2.0,
        rect,
        label,
        color,
        pane,
    );
    hits.push((
        rect,
        if remote {
            SftpHit::RemoteDownload
        } else {
            SftpHit::LocalUpload
        },
    ));
    right
}

/// 从右侧取一个工具按钮的位置。
fn tool_at(right: &mut f32, y: f32) -> Rect {
    *right -= TOOL;
    Rect::new(*right, y, TOOL, TOOL)
}

/// 工具按钮的悬停底色。
fn hover_bg(
    frame: &mut Frame<'_>,
    p: &Palette,
    rect: Rect,
    enabled: bool,
    mouse: (f32, f32),
    clip: Rect,
) {
    if enabled && rect.contains(mouse.0, mouse.1) {
        frame.rect_clipped(rect, RADIUS_ROW, p.hover, clip);
    }
}

/// 工具按钮的图标颜色。
fn tool_color(p: &Palette, enabled: bool, hovered: bool) -> Color {
    if enabled && hovered {
        p.text
    } else if enabled {
        p.text_muted
    } else {
        p.text_dim
    }
}

/// 画一行文件或目录：勾选框、图标、名称与大小。
#[allow(clippy::too_many_arguments)]
fn draw_entry(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    entry: &SftpEntry,
    row: Rect,
    selected: bool,
    hovered: bool,
    remote: bool,
    index: usize,
    hits: &mut Vec<(Rect, SftpHit)>,
) {
    if selected {
        frame.rect_clipped(row, RADIUS_ROW, p.selected_inactive, row);
    } else if hovered {
        frame.rect_clipped(row, RADIUS_ROW, p.hover, row);
    }
    let check = Rect::new(row.x + 8.0, row.y + (ROW - 14.0) / 2.0, 14.0, 14.0);
    if selected {
        frame.rect_clipped(check, 3.0, p.accent_fill, row);
        icons::check(frame, center(check), 8.5, p.text_on_accent, row);
    } else {
        frame.rect_clipped(check, 3.0, p.group_bg, row);
    }
    let (ix, iy) = (row.x + 30.0, row.y + (ROW - 15.0) / 2.0);
    if entry.is_dir {
        icons::folder(frame, (ix, iy), false, p.folder, row);
    } else {
        let (glyph, colors) = crate::theme::file_kind(&entry.name);
        let rgb = if p.dark { colors[0] } else { colors[1] };
        icons::file(frame, (ix, iy), glyph, Color::hex(rgb), row);
    }
    let size = if entry.is_dir {
        String::new()
    } else {
        format_size(entry.size)
    };
    let size_w = if size.is_empty() {
        0.0
    } else {
        frame.measure(Font::ui(app.fonts.ui_small), &size) + 10.0
    };
    let text_x = row.x + 54.0;
    let max = (row.right() - 8.0 - size_w - 8.0 - text_x).max(0.0);
    let name = truncate_end(frame, &entry.name, app.fonts.ui, max);
    ui_text(frame, app, text_x, row, &name, p.text, row);
    if !size.is_empty() {
        let x = row.right() - 8.0 - size_w;
        ui_text_small(frame, app, x, row, &size, p.text_muted, row);
    }
    hits.push((
        row,
        if remote {
            SftpHit::RemoteRow(index)
        } else {
            SftpHit::LocalRow(index)
        },
    ));
    hits.push((
        Rect::new(row.x + 2.0, row.y, 24.0, ROW),
        if remote {
            SftpHit::RemoteCheck(index)
        } else {
            SftpHit::LocalCheck(index)
        },
    ));
}

/// 文件大小的短写法：不足 1 KB 用字节，其余保留一位小数。
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} B", bytes)
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 把路径画成面包屑一样的文字：`/ › home › ops01`。
fn crumbs_text(path: &str) -> String {
    let sep = if path.contains('\\') { '\\' } else { '/' };
    let parts: Vec<&str> = path.split(sep).filter(|part| !part.is_empty()).collect();
    let joined = parts.join(" › ");
    if path.starts_with('/') {
        format!("/ › {joined}")
    } else {
        joined
    }
}

/// 画面板内的确认栏：说明文字在左，主按钮与取消在右。
fn draw_confirm(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    confirm: &SftpConfirm,
    rect: Rect,
    hits: &mut Vec<(Rect, SftpHit)>,
) {
    frame.rect_clipped(rect, RADIUS_ROW, p.group_bg, rect);
    let height = rect.h - 6.0;
    let label_w = frame.measure(Font::ui(app.fonts.ui_small), &confirm.label) + 22.0;
    let cancel_label = t!("sftp-cancel");
    let cancel_w = frame.measure(Font::ui(app.fonts.ui_small), cancel_label) + 22.0;
    let ok = Rect::new(rect.right() - 4.0 - label_w, rect.y + 3.0, label_w, height);
    let cancel = Rect::new(ok.x - 4.0 - cancel_w, ok.y, cancel_w, height);
    frame.rect_clipped(ok, RADIUS_ROW, p.accent_fill, rect);
    let lw = frame.measure(Font::ui(app.fonts.ui_small), &confirm.label);
    ui_text_small(
        frame,
        app,
        ok.x + (ok.w - lw) / 2.0,
        ok,
        &confirm.label,
        p.text_on_accent,
        rect,
    );
    let cw = frame.measure(Font::ui(app.fonts.ui_small), cancel_label);
    ui_text_small(
        frame,
        app,
        cancel.x + (cancel.w - cw) / 2.0,
        cancel,
        cancel_label,
        p.text,
        rect,
    );
    hits.push((ok, SftpHit::ConfirmYes));
    hits.push((cancel, SftpHit::ConfirmNo));
    let max = (cancel.x - rect.x - 16.0).max(0.0);
    let text = truncate_end(frame, &confirm.message, app.fonts.ui_small, max);
    ui_text_small(frame, app, rect.x + 10.0, rect, &text, p.text, rect);
}

/// 画底部传输区：最多显示最近三条，每条带进度与取消按钮。
fn draw_tasks(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    tab: &SftpTab,
    rect: Rect,
    hits: &mut Vec<(Rect, SftpHit)>,
) {
    frame.rect_clipped(rect, RADIUS_ROW, p.group_bg, rect);
    let (mx, my) = app.mouse();
    let shown: Vec<&SftpTask> = tab.tasks.iter().rev().take(3).collect();
    for (at, task) in shown.iter().enumerate() {
        let top = rect.y + 3.0 + at as f32 * TASK;
        let row = Rect::new(rect.x + 4.0, top, (rect.w - 8.0).max(0.0), TASK - 2.0);
        draw_task(app, frame, p, task, row, (mx, my), hits);
    }
}

/// 画一条传输任务：状态文字、百分比、取消按钮与进度条。
fn draw_task(
    app: &App,
    frame: &mut Frame<'_>,
    p: &Palette,
    task: &SftpTask,
    row: Rect,
    mouse: (f32, f32),
    hits: &mut Vec<(Rect, SftpHit)>,
) {
    let label = task_label(task);
    let color = if matches!(task.state, TaskState::Failed) {
        p.error
    } else {
        p.text
    };
    let percent = if task.total > 0 {
        let ratio = (task.done as f64 / task.total as f64).clamp(0.0, 1.0);
        format!("{:.0}%", ratio * 100.0)
    } else if matches!(task.state, TaskState::Done) {
        "100%".to_owned()
    } else {
        String::new()
    };
    let pct_w = if percent.is_empty() {
        0.0
    } else {
        frame.measure(Font::ui(app.fonts.ui_small), &percent) + 8.0
    };
    let mut right = row.right() - 2.0;
    if matches!(task.state, TaskState::Running | TaskState::Cancelling) {
        let cancel = Rect::new(right - 18.0, row.y + 1.0, 18.0, row.h - 2.0);
        if cancel.contains(mouse.0, mouse.1) {
            frame.rect_clipped(cancel, RADIUS_ROW, p.hover, row);
        }
        icons::close(frame, center(cancel), 8.0, p.text_muted, cancel);
        hits.push((cancel, SftpHit::TaskCancel(task.id)));
        right -= 22.0;
    }
    let pct_x = right - pct_w;
    if !percent.is_empty() {
        ui_text_small(frame, app, pct_x, row, &percent, p.text_muted, row);
    }
    let max = (pct_x - row.x - 12.0).max(0.0);
    let shown = truncate_end(frame, &label, app.fonts.ui_small, max);
    ui_text_small(frame, app, row.x + 6.0, row, &shown, color, row);
    let bar = Rect::new(
        row.x + 6.0,
        row.bottom() - 3.0,
        (row.w - 12.0).max(0.0),
        2.0,
    );
    frame.rect_clipped(bar, 1.0, p.border, row);
    let ratio = if task.total > 0 {
        (task.done as f64 / task.total as f64).clamp(0.0, 1.0) as f32
    } else if matches!(task.state, TaskState::Done) {
        1.0
    } else {
        0.0
    };
    if ratio > 0.0 {
        let fill = Rect::new(bar.x, bar.y, bar.w * ratio, bar.h);
        let fill_color = match task.state {
            TaskState::Failed => p.error,
            _ => p.accent,
        };
        frame.rect_clipped(fill, 1.0, fill_color, row);
    }
}

/// 传输任务在不同状态下的说明文字。
fn task_label(task: &SftpTask) -> String {
    match task.state {
        TaskState::Running => {
            if task.upload {
                t!("sftp-uploading", name = task.name.as_str())
            } else {
                t!("sftp-downloading", name = task.name.as_str())
            }
        }
        TaskState::Cancelling => t!("sftp-cancelling", name = task.name.as_str()),
        TaskState::Done => t!("sftp-done", name = task.name.as_str()),
        TaskState::Cancelled => t!("sftp-cancelled", name = task.name.as_str()),
        TaskState::Failed => t!(
            "sftp-failed",
            name = task.name.as_str(),
            error = task.error.as_deref().unwrap_or("")
        ),
    }
}
