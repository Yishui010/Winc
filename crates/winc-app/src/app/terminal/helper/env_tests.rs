//! 终端环境合并的测试：变量删除与覆盖的匹配规则、终端窗格编号写入。

use super::*;

fn sample_launch(env: Vec<(&[u8], &[u8])>, remove: Vec<&[u8]>) -> Launch {
    Launch {
        program: None,
        args: Vec::new(),
        login: false,
        cwd: Vec::new(),
        env: env
            .into_iter()
            .map(|(key, value)| (key.to_vec(), value.to_vec()))
            .collect(),
        env_remove: remove.into_iter().map(|key| key.to_vec()).collect(),
        external: true,
    }
}

/// 非 Windows 区分大小写；Windows 上 `--unset` 与 `--set` 按不区分大小写匹配。
#[test]
fn launch_env_matches_names_case_insensitively_on_windows() {
    let start = || {
        vec![
            (b"Path".to_vec(), b"/old".to_vec()),
            (b"KEEP".to_vec(), b"1".to_vec()),
            (b"DROP".to_vec(), b"upper".to_vec()),
            (b"drop".to_vec(), b"lower".to_vec()),
        ]
    };
    let launch = sample_launch(vec![(b"PATH", b"/new")], vec![b"DROP"]);

    let mut unix = start();
    apply_launch_env(&mut unix, &launch, false, 5, false);
    assert!(unix.contains(&(b"Path".to_vec(), b"/old".to_vec())));
    assert!(unix.contains(&(b"PATH".to_vec(), b"/new".to_vec())));
    assert!(unix.contains(&(b"drop".to_vec(), b"lower".to_vec())));
    assert!(!unix.iter().any(|(name, _)| name == b"DROP"));
    assert_eq!(
        unix.iter()
            .find(|(name, _)| name == PANE_ENV.as_bytes())
            .map(|(_, value)| value.as_slice()),
        Some(&b"5"[..])
    );

    let mut windows = start();
    apply_launch_env(&mut windows, &launch, true, 12, false);
    assert!(!windows.iter().any(|(name, _)| name == b"Path"));
    assert_eq!(
        windows
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(b"PATH"))
            .map(|(_, value)| value.as_slice())
            .collect::<Vec<_>>(),
        vec![&b"/new"[..]]
    );
    assert!(
        !windows
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(b"DROP"))
    );
    assert!(windows.contains(&(b"KEEP".to_vec(), b"1".to_vec())));
    assert_eq!(
        windows
            .iter()
            .find(|(name, _)| name == PANE_ENV.as_bytes())
            .map(|(_, value)| value.as_slice()),
        Some(&b"12"[..])
    );
}

/// 终端窗格编号由程序写入，`--set` 不能覆盖它。
#[test]
fn pane_id_is_not_overridden_by_launch_env() {
    let launch = sample_launch(vec![(PANE_ENV.as_bytes(), b"99")], Vec::new());
    let mut env = Vec::new();
    apply_launch_env(&mut env, &launch, false, 3, true);
    assert_eq!(
        env.iter()
            .filter(|(name, _)| name == PANE_ENV.as_bytes())
            .map(|(_, value)| value.as_slice())
            .collect::<Vec<_>>(),
        vec![&b"3"[..]]
    );
}

/// 本机终端写入三个 Orca 兼容变量并覆盖继承来的同名值；远端/SSH 连接终端清掉它们。
#[test]
fn orca_env_is_injected_only_for_local_terminals() {
    let start = || {
        vec![
            (b"ORCA_WORKTREE_ID".to_vec(), b"outer".to_vec()),
            (b"ORCA_PANE_KEY".to_vec(), b"outer:9".to_vec()),
            (b"ORCA_CLI_COMMAND".to_vec(), b"/outer/orca".to_vec()),
            (b"KEEP".to_vec(), b"1".to_vec()),
        ]
    };
    let launch = sample_launch(Vec::new(), Vec::new());
    let cli = std::env::current_exe().unwrap();
    let cli = path_bytes(&cli);

    let mut local = start();
    apply_launch_env(&mut local, &launch, false, 7, true);
    let values = |env: &[(Vec<u8>, Vec<u8>)], key: &[u8]| -> Vec<Vec<u8>> {
        env.iter()
            .filter(|(name, _)| name.as_slice() == key)
            .map(|(_, value)| value.clone())
            .collect()
    };
    assert_eq!(values(&local, b"ORCA_WORKTREE_ID"), vec![b"winc".to_vec()]);
    assert_eq!(values(&local, b"ORCA_PANE_KEY"), vec![b"7:0".to_vec()]);
    assert_eq!(values(&local, b"ORCA_CLI_COMMAND"), vec![cli]);
    assert!(local.contains(&(b"KEEP".to_vec(), b"1".to_vec())));

    let mut remote = start();
    apply_launch_env(&mut remote, &launch, false, 7, false);
    for key in [
        b"ORCA_WORKTREE_ID".as_slice(),
        b"ORCA_PANE_KEY",
        b"ORCA_CLI_COMMAND",
    ] {
        assert!(values(&remote, key).is_empty(), "{key:?}");
    }
    assert!(remote.contains(&(b"KEEP".to_vec(), b"1".to_vec())));
}

/// 平台路径转成终端环境使用的字节。
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        os_bytes(path.as_os_str())
    }
}
