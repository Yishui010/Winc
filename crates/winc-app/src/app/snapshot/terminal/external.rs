//! 外部终端启动请求的测试：落点、焦点、环境、拆分、失败与退出后的保留，以及不随现场恢复。

use super::*;
use crate::app::terminal::TabEnd;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use winc_pty::protocol::{FromHelper, StartFailure, ToHelper};

/// 路径转为终端协议中的字节（Unix 原样传输）。
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

/// 打开样本目录、开启终端模块并接上记录消息的假辅助进程。
fn setup(name: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = crate::app::terminal::DEFAULT_HEIGHT;
    app.relayout();
    (app, dir)
}

/// 在面板里放一个普通终端标签并记录其工作目录。
fn normal_tab(app: &mut App, dir: &Path) -> u16 {
    show_terminal(app, "");
    let tab = app.terminal.tab_mut().unwrap();
    tab.cwd = path_bytes(dir);
    tab.id
}

fn request(dir: &Path, mode: crate::instance::TerminalMode) -> crate::instance::Terminal {
    crate::instance::Terminal {
        mode,
        cwd: dir.to_path_buf(),
        program: OsString::from("/bin/prog"),
        args: vec![OsString::from("arg1"), OsString::from("--arg2")],
        set: vec![("A".to_owned(), "B".to_owned())],
        unset: vec!["PATH".to_owned()],
        name: Some("omp fork".to_owned()),
        focus: true,
    }
}

fn spawn_of(sent: &[ToHelper], id: u16) -> &ToHelper {
    sent.iter()
        .find(|message| matches!(message, ToHelper::Spawn { tab, .. } if *tab == id))
        .expect("新标签应该发了 Spawn")
}

/// `window` 在面板新建活动标签：直接运行给定程序、目录与环境，不注入 shell 集成，
/// 不向已有终端写入输入。
#[test]
fn window_request_opens_tab_with_program_and_environment() {
    let (mut app, dir) = setup("external-window");
    let old = normal_tab(&mut app, &dir);
    let log = app.attach_recording_helper(&dir);
    app.focus = Focus::Terminal;
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Window));
    app.relayout();

    assert_eq!(app.terminal.tabs.len(), 2);
    let tab = app.terminal.tab().unwrap();
    assert_ne!(tab.id, old);
    assert_eq!(tab.name, "omp fork");
    assert!(tab.external);
    assert_eq!(app.focus, Focus::Terminal);
    assert_eq!(app.terminal.active, 1);

    let sent = app.sent_to_helper(&log);
    let ToHelper::Spawn {
        program,
        args,
        login,
        cwd,
        env,
        integration,
        ..
    } = spawn_of(&sent, tab.id)
    else {
        unreachable!();
    };
    assert_eq!(program.as_deref(), Some(&b"/bin/prog"[..]));
    assert_eq!(args, &vec![b"arg1".to_vec(), b"--arg2".to_vec()]);
    assert!(!*login);
    assert_eq!(cwd.as_slice(), dir.to_str().unwrap().as_bytes());
    assert_eq!(integration, &None);
    assert!(env.contains(&(b"A".to_vec(), b"B".to_vec())));
    assert!(!env.iter().any(|(key, _)| key.as_slice() == b"PATH"));
    let cli = env
        .iter()
        .find_map(|(key, value)| (key.as_slice() == b"WINC_CLI").then(|| value.clone()))
        .expect("终端环境应包含 WINC_CLI");
    assert_eq!(cli, path_bytes(&std::env::current_exe().unwrap()));
    assert!(
        sent.iter()
            .all(|message| !matches!(message, ToHelper::Input { .. }))
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// 带 `--no-focus` 时焦点和原来的活动标签都不变。
#[test]
fn no_focus_request_keeps_focus_and_active_tab() {
    let (mut app, dir) = setup("external-no-focus");
    let old = normal_tab(&mut app, &dir);
    let _log = app.attach_recording_helper(&dir);
    app.focus = Focus::Terminal;
    let mut request = request(&dir, crate::instance::TerminalMode::Window);
    request.focus = false;
    app.open_terminal_request(request);
    app.relayout();
    assert_eq!(app.terminal.tabs.len(), 2);
    assert_eq!(app.focus, Focus::Terminal);
    assert_eq!(app.terminal.tab().unwrap().id, old);
    assert_eq!(app.terminal.active, 0);
    assert!(app.terminal.tabs[1].external);
    let _ = std::fs::remove_dir_all(dir);
}

/// 焦点在编辑区时 `pane` 仍拆分当前活动的终端标签；程序退出后窗格与输出保留。
#[test]
fn split_request_targets_active_tab_and_retains_output() {
    let (mut app, dir) = setup("external-split");
    let old = normal_tab(&mut app, &dir);
    let _log = app.attach_recording_helper(&dir);
    app.focus = Focus::Editor;
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Split));
    app.relayout();

    assert_eq!(app.terminal.tabs.len(), 1);
    let new_id = {
        let tab = &app.terminal.tabs[0];
        let panes: Vec<_> = tab.panes().collect();
        assert_eq!(panes.len(), 2);
        assert!(panes.iter().any(|pane| pane.id == old));
        let new = panes.iter().find(|pane| pane.id != old).unwrap();
        assert!(new.external);
        new.id
    };
    let tab = app.terminal.tab().unwrap();
    assert_eq!(tab.id, new_id, "新窗格成为前台");
    assert_eq!(tab.pane_at(), 1);
    assert_eq!(app.focus, Focus::Terminal);
    app.terminal_message(FromHelper::Exited {
        tab: new_id,
        code: 0,
    });
    let tab = &app.terminal.tabs[0];
    assert_eq!(tab.pane_count(), 2);
    assert!(
        tab.panes()
            .any(|pane| pane.id == new_id && pane.ended == Some(TabEnd::Exited(0)))
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// 没有终端标签时 `pane` 退化为新建标签。
#[test]
fn split_request_without_tabs_degrades_to_new_tab() {
    let (mut app, dir) = setup("external-split-empty");
    let _log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Split));
    app.relayout();
    assert_eq!(app.terminal.tabs.len(), 1);
    let tab = app.terminal.tab().unwrap();
    assert_eq!(tab.pane_count(), 1);
    assert!(tab.external);
    assert_eq!(app.focus, Focus::Terminal);
    let _ = std::fs::remove_dir_all(dir);
}

/// 启动失败时保留窗格，原因显示在窗格里；不随现场恢复。
#[test]
fn failed_external_terminal_keeps_pane_and_is_not_restored() {
    let (mut app, dir) = setup("external-failed");
    let _log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Window));
    app.relayout();
    let id = app.terminal.tab().unwrap().id;
    app.terminal_message(FromHelper::Failed {
        tab: id,
        reason: StartFailure::NotFound,
        program: "/bin/missing".to_owned(),
        error: String::new(),
    });
    let tab = app.terminal.tab().unwrap();
    assert_eq!(tab.id, id);
    assert!(
        tab.error
            .as_deref()
            .is_some_and(|error| error.contains("/bin/missing"))
    );
    assert!(tab.ended.is_some());
    assert!(app.terminal_session_with_tabs(&[]).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// 终端在主编辑区时 `window` 在主编辑区新建标签；`--no-focus` 保持原活动编辑区标签。
#[test]
fn window_request_in_editor_container_opens_editor_tab() {
    let (mut app, dir) = setup("external-editor");
    show_terminal(&mut app, "zsh");
    app.move_terminal_to_editor();
    let log = app.attach_recording_helper(&dir);
    assert!(app.terminal_in_editor());
    let before = app.editor.documents.len();
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Window));
    app.relayout();
    assert_eq!(app.editor.documents.len(), before + 1);
    assert!(app.terminal_in_editor());
    let tab = app.terminal.tab().unwrap();
    assert!(tab.external);
    assert_eq!(tab.name, "omp fork");
    let sent = app.sent_to_helper(&log);
    assert!(matches!(
        spawn_of(&sent, tab.id),
        ToHelper::Spawn {
            integration: None,
            ..
        }
    ));

    let active = app.editor.active().unwrap().id;
    let mut background = request(&dir, crate::instance::TerminalMode::Window);
    background.focus = false;
    background.name = Some("background".to_owned());
    app.open_terminal_request(background);
    app.relayout();
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(app.focus, Focus::Terminal);
    let _ = std::fs::remove_dir_all(dir);
}

/// 普通标签随现场保存，外部启动的标签排除在外。
#[test]
fn session_excludes_external_terminals() {
    let (mut app, dir) = setup("external-session");
    normal_tab(&mut app, &dir);
    let _log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, crate::instance::TerminalMode::Window));
    app.relayout();
    let session = app.terminal_session_with_tabs(&[]).expect("普通标签应保存");
    assert_eq!(session.tabs.len(), 1);
    assert_eq!(session.tabs[0], dir);
    let _ = std::fs::remove_dir_all(dir);
}
