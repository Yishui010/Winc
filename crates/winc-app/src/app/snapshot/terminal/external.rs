//! 外部终端启动请求的测试：落点、焦点、环境、拆分、失败与退出后的保留，以及不随现场恢复。

use super::*;
use crate::app::terminal::TabEnd;
use crate::cli::{TerminalMode, TerminalRequest};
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

fn request(dir: &Path, mode: TerminalMode) -> TerminalRequest {
    TerminalRequest {
        mode,
        cwd: dir.to_path_buf(),
        program: OsString::from("/bin/prog"),
        args: vec![OsString::from("arg1"), OsString::from("--arg2")],
        set: vec![("A".to_owned(), "B".to_owned())],
        unset: vec!["PATH".to_owned()],
        name: Some("omp fork".to_owned()),
        origin: None,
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
    app.open_terminal_request(request(&dir, TerminalMode::Window));
    app.relayout();

    assert_eq!(app.terminal.tabs.len(), 2);
    let tab = app.terminal.tab().unwrap();
    assert_ne!(tab.id, old);
    assert_eq!(tab.name, "omp fork");
    assert!(tab.external);
    assert_eq!(app.focus, Focus::Terminal);
    assert_eq!(app.terminal.active, 1);
    assert!(!app.terminals_untouched());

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
    let tab_id = tab.id;
    assert_eq!(program.as_deref(), Some(&b"/bin/prog"[..]));
    assert_eq!(args, &vec![b"arg1".to_vec(), b"--arg2".to_vec()]);
    assert!(!*login);
    assert_eq!(cwd.as_slice(), dir.to_str().unwrap().as_bytes());
    assert_eq!(integration, &None);
    assert!(env.contains(&(b"A".to_vec(), b"B".to_vec())));
    assert!(!env.iter().any(|(key, _)| key.as_slice() == b"PATH"));
    assert!(env.contains(&(b"WINC_PANE_ID".to_vec(), tab_id.to_string().into_bytes())));
    let cli = env
        .iter()
        .find_map(|(key, value)| (key.as_slice() == b"WINC_CLI").then(|| value.clone()))
        .expect("终端环境应包含 WINC_CLI");
    assert_eq!(cli, path_bytes(&std::env::current_exe().unwrap()));
    let value = |key: &[u8]| -> Option<Vec<u8>> {
        env.iter()
            .find_map(|(name, value)| (name.as_slice() == key).then(|| value.clone()))
    };
    assert_eq!(value(b"ORCA_WORKTREE_ID"), Some(b"winc".to_vec()));
    assert_eq!(
        value(b"ORCA_PANE_KEY"),
        Some(format!("{tab_id}:0").into_bytes())
    );
    assert_eq!(value(b"ORCA_CLI_COMMAND"), Some(cli));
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
    let mut request = request(&dir, TerminalMode::Window);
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
    app.open_terminal_request(request(&dir, TerminalMode::Split));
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
    app.open_terminal_request(request(&dir, TerminalMode::Split));
    app.relayout();
    assert_eq!(app.terminal.tabs.len(), 1);
    let tab = app.terminal.tab().unwrap();
    assert_eq!(tab.pane_count(), 1);
    assert!(tab.external);
    assert_eq!(app.focus, Focus::Terminal);
    assert!(!app.terminals_untouched());
    let _ = std::fs::remove_dir_all(dir);
}

/// 启动失败时保留窗格，原因显示在窗格里；不随现场恢复。
#[test]
fn failed_external_terminal_keeps_pane_and_is_not_restored() {
    let (mut app, dir) = setup("external-failed");
    let _log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, TerminalMode::Window));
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
    app.open_terminal_request(request(&dir, TerminalMode::Window));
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
    let mut background = request(&dir, TerminalMode::Window);
    background.focus = false;
    background.name = Some("background".to_owned());
    app.open_terminal_request(background);
    app.relayout();
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(app.focus, Focus::Terminal);
    let _ = std::fs::remove_dir_all(dir);
}

/// `window` 放在发出请求的终端所在的容器：请求方在主编辑区终端时，即使当前活动的是面板终端，
/// 新标签仍进入主编辑区。
#[test]
fn window_request_uses_the_requesting_terminal_container() {
    let (mut app, dir) = setup("external-origin");
    let editor_tab = normal_tab(&mut app, &dir);
    app.move_terminal_to_editor();
    let _log = app.attach_recording_helper(&dir);
    app.new_terminal_tab();
    app.relayout();
    assert!(!app.terminal_in_editor(), "面板终端成为当前终端");
    let before = app.editor.documents.len();
    let mut request = request(&dir, TerminalMode::Window);
    request.origin = Some(editor_tab);
    app.open_terminal_request(request);
    app.relayout();
    assert_eq!(app.editor.documents.len(), before + 1, "新标签进入主编辑区");
    let _ = std::fs::remove_dir_all(dir);
}

/// 普通标签随现场保存，外部启动的标签排除在外。
#[test]
fn session_excludes_external_terminals() {
    let (mut app, dir) = setup("external-session");
    normal_tab(&mut app, &dir);
    let _log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, TerminalMode::Window));
    app.relayout();
    let session = app.terminal_session_with_tabs(&[]).expect("普通标签应保存");
    assert_eq!(session.tabs.len(), 1);
    assert_eq!(session.tabs[0], dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// 拆分请求指定了窗格时拆它所在的标签，而不是当前活动的其他标签。
#[test]
fn split_request_targets_the_given_pane_tab() {
    let (mut app, dir) = setup("external-split-target");
    let first = normal_tab(&mut app, &dir);
    let second = normal_tab(&mut app, &dir);
    let log = app.attach_recording_helper(&dir);
    assert_eq!(app.terminal.tabs.len(), 2);
    assert_eq!(app.terminal.tab().unwrap().id, second);

    let mut request = request(&dir, TerminalMode::Split);
    request.origin = Some(first);
    assert!(app.accepts_terminal_request(&request));
    app.open_terminal_request(request);
    app.relayout();

    assert_eq!(app.terminal.tabs.len(), 2);
    let first_tab = &app.terminal.tabs[0];
    assert_eq!(first_tab.pane_count(), 2);
    assert!(first_tab.panes().any(|pane| pane.id == first));
    assert!(first_tab.panes().any(|pane| pane.external));
    let new_id = first_tab.id;
    assert_ne!(new_id, first, "标签里前台的是新拆出的窗格");
    let second_tab = &app.terminal.tabs[1];
    assert_eq!(second_tab.id, second);
    assert_eq!(second_tab.pane_count(), 1);
    assert_eq!(app.terminal.tab().unwrap().id, new_id, "新窗格成为前台");
    let sent = app.sent_to_helper(&log);
    let spawned = sent
        .iter()
        .find_map(|message| match message {
            ToHelper::Spawn { tab, env, .. } => Some((*tab, env)),
            _ => None,
        })
        .expect("应该为新窗格发了 Spawn");
    assert_eq!(spawned.0, new_id);
    assert!(spawned.1.contains(&(
        b"ORCA_PANE_KEY".to_vec(),
        format!("{new_id}:0").into_bytes()
    )));

    // 指定不存在的窗格时请求无效；不指定时拆分当前活动标签。
    let mut missing = request(&dir, TerminalMode::Split);
    missing.origin = Some(9999);
    assert!(!app.accepts_terminal_request(&missing));
    let mut active = request(&dir, TerminalMode::Split);
    active.origin = None;
    assert!(app.accepts_terminal_request(&active));
    assert!(app.accepts_terminal_request(&request(&dir, TerminalMode::Window)));
    let _ = std::fs::remove_dir_all(dir);
}

/// SSH 连接终端（虚拟路径指向远端主机）不注入 Orca 兼容变量，但仍写入窗格编号。
#[test]
fn ssh_connection_terminal_does_not_receive_orca_env() {
    let (mut app, dir) = setup("external-ssh-env");
    let log = app.attach_recording_helper(&dir);
    let target = winc_backend::Target::new("me@example-host").unwrap();
    let cwd = winc_backend::virtual_path(&target, b"/")
        .into_os_string()
        .into_encoded_bytes();
    app.new_editor_terminal_ssh(
        cwd,
        vec!["-t".to_owned(), "example-host".to_owned()],
        "example-host".to_owned(),
        Vec::new(),
    );
    app.relayout();
    let sent = app.sent_to_helper(&log);
    let spawned = sent
        .iter()
        .find(|message| matches!(message, ToHelper::Spawn { .. }))
        .expect("应该发了 Spawn");
    let ToHelper::Spawn {
        tab: tab_id, env, ..
    } = spawned
    else {
        unreachable!();
    };
    for key in [
        b"ORCA_WORKTREE_ID".as_slice(),
        b"ORCA_PANE_KEY",
        b"ORCA_CLI_COMMAND",
    ] {
        assert!(
            !env.iter().any(|(name, _)| name.as_slice() == key),
            "{key:?}"
        );
    }
    assert!(env.contains(&(b"WINC_PANE_ID".to_vec(), tab_id.to_string().into_bytes())));
    let _ = std::fs::remove_dir_all(dir);
}

/// 外部启动的终端不加载项目里的 Python 环境，也不弹出询问。
#[test]
fn external_terminal_skips_python_environment() {
    let (mut app, dir) = setup("external-python");
    std::fs::create_dir_all(dir.join(".venv")).unwrap();
    std::fs::write(dir.join(".venv").join("pyvenv.cfg"), "").unwrap();
    let log = app.attach_recording_helper(&dir);
    app.open_terminal_request(request(&dir, TerminalMode::Window));
    app.relayout();
    let tab = app.terminal.tab().unwrap();
    let sent = app.sent_to_helper(&log);
    let ToHelper::Spawn { env, .. } = spawn_of(&sent, tab.id) else {
        unreachable!();
    };
    assert!(env.contains(&(b"WINC_PYTHON".to_vec(), b"0".to_vec())));
    let _ = std::fs::remove_dir_all(dir);
}
