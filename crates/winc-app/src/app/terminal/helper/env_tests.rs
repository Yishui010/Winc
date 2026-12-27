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
    apply_launch_env(&mut unix, &launch, false, 5);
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
    apply_launch_env(&mut windows, &launch, true, 12);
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
    apply_launch_env(&mut env, &launch, false, 3);
    assert_eq!(
        env.iter()
            .filter(|(name, _)| name == PANE_ENV.as_bytes())
            .map(|(_, value)| value.as_slice())
            .collect::<Vec<_>>(),
        vec![&b"3"[..]]
    );
}
