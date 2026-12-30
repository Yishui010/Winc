//! 转到文件面板（⌘P）的测试：匹配与排序、最近打开、选区预填、`文件:行:列` 跳转、选中项的移动、
//! 滚动、滚动条与卡片高度动画。

use super::*;

/// 选中的是只在最近打开中的文件（被忽略）时后台换了文件表：换表以后仍选中它，回车打开的
/// 还是它。
#[test]
fn rewalking_keeps_a_selected_history_only_file() {
    let dir = sample_folder("picker-rewalk-history");
    let project = dir.join("workspace");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join(".gitignore"), ".env*\n").unwrap();
    std::fs::write(project.join(".env"), "").unwrap();
    for name in ["env.txt", "envoy.txt", "venv.txt"] {
        std::fs::write(project.join(name), "").unwrap();
    }
    let mut app = app_with(&project, false);
    let root = app.editor.root().unwrap().to_path_buf();
    app.open_path(&root.join(".env"));
    app.close_tab(app.editor.active.unwrap());
    app.open_picker();
    app.overlays.picker.input.set_text("env");
    app.picker_refresh();
    let picker = &app.overlays.picker;
    let selected = (picker.hits.iter())
        .position(|&i| picker.index.absolute(i).as_deref() == Some(root.join(".env").as_path()))
        .unwrap();
    app.overlays.picker.selected = selected;

    app.overlays.picker.index.refresh();
    for _ in 0..500 {
        app.picker_indexed();
        if app.overlays.picker.index.is_ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.overlays.picker.index.is_ready());
    let picker = &app.overlays.picker;
    let chosen = picker.hits.get(picker.selected).copied();
    let path = chosen.and_then(|i| picker.index.absolute(i));
    assert_eq!(path.as_deref(), Some(root.join(".env").as_path()));
    app.picker_accept();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_deref(), Some(root.join(".env").as_path()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 等待文件表建好或更新完成：测试中没有事件循环，需要手动取回结果。
fn wait_index(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !app.overlays.picker.index.is_ready() {
        assert!(std::time::Instant::now() < deadline, "文件表没建好");
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.picker_indexed();
    }
}

fn picker_paths(app: &App) -> Vec<PathBuf> {
    let picker = &app.overlays.picker;
    picker
        .hits
        .iter()
        .filter_map(|&i| picker.index.absolute(i))
        .collect()
}

#[test]
fn absolute_path_opens_a_file_without_using_the_file_table() {
    let dir = sample_folder("picker-absolute-path");
    for path in ["root/a.rs", "extra/b.rs"] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "fn main() {}\n").unwrap();
    }
    let mut app = app_with(&dir.join("root"), false);
    app.add_folder(&dir.join("extra"));
    let root = app.editor.root().unwrap().to_path_buf();
    let extra = app.extra_folders()[0].clone();
    app.open_picker();
    wait_index(&mut app);

    // 附加目录中已进文件表的文件：输入绝对路径只列出这一条。
    app.overlays
        .picker
        .input
        .set_text(&extra.join("b.rs").to_string_lossy());
    app.picker_refresh();
    assert_eq!(picker_paths(&app), vec![extra.join("b.rs")]);

    // 附加目录中尚未进文件表的新文件：绝对路径也能打开（不依赖索引与监视）。
    let new_file = extra.join("new.rs");
    std::fs::write(&new_file, "").unwrap();
    app.overlays
        .picker
        .input
        .set_text(&new_file.to_string_lossy());
    app.picker_refresh();
    assert_eq!(picker_paths(&app), vec![new_file]);

    // 被忽略规则排除的文件同样可以。
    std::fs::write(extra.join(".gitignore"), "*.log\n").unwrap();
    let ignored = extra.join("debug.log");
    std::fs::write(&ignored, "").unwrap();
    app.overlays
        .picker
        .input
        .set_text(&ignored.to_string_lossy());
    app.picker_refresh();
    assert_eq!(picker_paths(&app), vec![ignored]);

    // 工作区外的文件。
    let outside = dir.join("outside.rs");
    std::fs::write(&outside, "").unwrap();
    app.overlays
        .picker
        .input
        .set_text(&outside.to_string_lossy());
    app.picker_refresh();
    assert_eq!(picker_paths(&app), vec![outside]);

    // `path:line:col` 后缀仍解析为跳转位置。
    let target = root.join("a.rs");
    app.overlays
        .picker
        .input
        .set_text(&format!("{}:3:2", target.to_string_lossy()));
    app.picker_refresh();
    assert_eq!(picker_paths(&app), vec![target]);
    let goto = app.overlays.picker.goto.expect("解析出位置");
    assert_eq!((goto.line, goto.col), (3, Some(2)));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changes_in_an_added_folder_reach_the_file_table() {
    let dir = sample_folder("picker-extra-patch");
    for path in ["root/a.rs", "extra/b.rs"] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let mut app = app_with(&dir.join("root"), false);
    app.add_folder(&dir.join("extra"));
    let extra = app.extra_folders()[0].clone();
    app.open_picker();
    wait_index(&mut app);

    // 附加目录中新建立的文件经监视通知到达，增量更新进文件表（不重新遍历整个目录）。
    let new_file = extra.join("new.rs");
    std::fs::write(&new_file, "").unwrap();
    app.apply_changes(winc_editor::Changes {
        paths: vec![new_file.clone()],
        ..Default::default()
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.overlays.picker.index.position_of(&new_file).is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "附加目录的变化没更新到文件表"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.picker_indexed();
    }
    assert!(app.overlays.picker.index.position_of(&new_file).is_some());

    let _ = std::fs::remove_dir_all(&dir);
}
