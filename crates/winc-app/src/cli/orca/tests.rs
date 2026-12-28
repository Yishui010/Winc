//! Orca 兼容子命令的测试：POSIX 命令解析、环境变量前缀、JSON 列表响应与外部终端请求构造。

use super::*;

fn strings(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// 把参数列表拼成 omp `quotePosixArgumentAsciiSafe` 的输出。
///
/// 测试独立写出期望格式，不复用被测模块的实现：ASCII 段用单引号，`'` 写成 `'\''`；非 ASCII 段
/// 用 `"$(printf '\ooo...')"`；相邻片段直接拼接。
fn quote_arg(value: &str) -> String {
    let mut pieces = Vec::new();
    let mut ascii = String::new();
    let mut wide = String::new();
    let flush_ascii = |ascii: &mut String, pieces: &mut Vec<String>| {
        if !ascii.is_empty() {
            pieces.push(format!("'{}'", ascii.replace('\'', "'\\''")));
            ascii.clear();
        }
    };
    let flush_wide = |wide: &mut String, pieces: &mut Vec<String>| {
        if !wide.is_empty() {
            let octal: String = wide
                .as_bytes()
                .iter()
                .map(|byte| format!("\\{:03o}", byte))
                .collect();
            pieces.push(format!("\"$(printf '{octal}')\""));
            wide.clear();
        }
    };
    for ch in value.chars() {
        if ch.is_ascii() {
            flush_wide(&mut wide, &mut pieces);
            ascii.push(ch);
        } else {
            flush_ascii(&mut ascii, &mut pieces);
            wide.push(ch);
        }
    }
    flush_ascii(&mut ascii, &mut pieces);
    flush_wide(&mut wide, &mut pieces);
    if pieces.is_empty() {
        "''".to_owned()
    } else {
        pieces.concat()
    }
}

fn quote_command(argv: &[&str], cwd: Option<&str>) -> String {
    let command = argv
        .iter()
        .map(|arg| quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ");
    match cwd {
        Some(cwd) => format!("cd {} && {command}", quote_arg(cwd)),
        None => command,
    }
}

fn command_text(argv: &[&str], cwd: &str) -> String {
    quote_command(argv, Some(cwd))
}

/// ASCII、空格、单引号、`$`、反斜杠、中文和相邻片段拼接都能还原成原参数。
#[test]
fn parses_omp_posix_command_arguments() {
    let cwd = "/tmp/目录 一";
    let program = "/usr/local/bin/omp";
    let args = [
        "--fork",
        "/tmp/会话 'one'.json",
        "a b'c$d\\e",
        "中文a'b",
        "",
        "plain",
        "x=y",
    ];
    let mut argv = vec![
        "env",
        "-u",
        "OMP_PROFILE",
        "-u",
        "XDG_STATE_HOME",
        "PI_CONFIG_FILES=/a:/b",
        "OMP_PROFILE=work",
        program,
    ];
    argv.extend(args);
    let text = command_text(&argv, cwd);
    // 命令里的中文确实用 printf 片段表示。
    assert!(text.contains("\"$(printf '"), "{text}");
    let parsed = parse_command(&text).unwrap();
    assert_eq!(parsed.cwd, Some(PathBuf::from(cwd)));
    assert_eq!(
        parsed.set,
        vec![
            ("PI_CONFIG_FILES".to_owned(), "/a:/b".to_owned()),
            ("OMP_PROFILE".to_owned(), "work".to_owned()),
        ]
    );
    assert_eq!(parsed.unset, ["OMP_PROFILE", "XDG_STATE_HOME"]);
    assert_eq!(parsed.program, OsString::from(program));
    assert_eq!(
        parsed.args,
        args.iter().map(OsString::from).collect::<Vec<_>>()
    );
}

/// 没有 `cd` 前缀时不带工作目录；没有 `env` 前缀时不解析环境变量。
#[test]
fn parses_command_without_cwd_or_env_prefix() {
    let text = quote_command(&["/bin/prog", "arg"], None);
    let parsed = parse_command(&text).unwrap();
    assert_eq!(parsed.cwd, None);
    assert_eq!(parsed.program, OsString::from("/bin/prog"));
    assert_eq!(parsed.args, [OsString::from("arg")]);
    assert!(parsed.set.is_empty());
    assert!(parsed.unset.is_empty());
}

/// 单个引号、空参数、只看作字面量的 `$` 与 `\`（例如 Windows 路径）都能解析。
#[test]
fn parses_quotes_empty_arguments_and_windows_paths() {
    let args = [
        "/bin/prog",
        "'",
        "C:\\Program Files\\omp.exe",
        "\\\\server\\share",
        "a&&b",
        "",
    ];
    let text = quote_command(&args, None);
    let parsed = parse_command(&text).unwrap();
    assert_eq!(parsed.program, OsString::from("/bin/prog"));
    assert_eq!(
        parsed.args,
        args[1..].iter().map(OsString::from).collect::<Vec<_>>()
    );
    assert!(parse_command("''").is_err(), "空程序应被拒绝");
}

/// 非 omp 生成的 shell 语法和不完整引用一律拒绝。
#[test]
fn rejects_unsupported_command_forms() {
    for bad in [
        "",
        "'omp' --fork x",
        "'a' && 'b'",
        "'a'; 'b'",
        "'a' | 'b'",
        "'a' > 'b'",
        "'a' < 'b'",
        "( 'a' )",
        "'a' ",
        " 'a'",
        "'unterminated",
        "\"foo\"",
        "'a'\\x'b'",
        "\"$(printf '')\"",
        "\"$(printf '\\34')\"",
        "\"$(printf '\\999')\"",
        "\"$(printf '\\377')\"",
        "\"$(printf '$HOME')\"",
        "cd '/tmp' &&",
        "cd '' && 'omp'",
        "cd '/tmp' 'omp'",
        "cd /tmp && 'omp'",
        "'env'",
        "env",
        "env -u",
        "env -u 'bad-name' 'omp'",
        "env -x 'omp'",
        "env 1BAD=1 'omp'",
        "env A=1",
    ] {
        assert!(parse_command(bad).is_err(), "{bad:?}");
    }
}

/// 环境变量名按 POSIX 规则校验；赋值里的 `=` 保留。
#[test]
fn env_prefix_requires_valid_names_and_preserves_values() {
    let text = quote_command(&["env", "A=", "B=x=y", "A_B1=ok", "/bin/prog", "arg"], None);
    let parsed = parse_command(&text).unwrap();
    assert_eq!(
        parsed.set,
        vec![
            ("A".to_owned(), String::new()),
            ("B".to_owned(), "x=y".to_owned()),
            ("A_B1".to_owned(), "ok".to_owned()),
        ]
    );
    assert_eq!(parsed.program, OsString::from("/bin/prog"));
    assert_eq!(parsed.args, [OsString::from("arg")]);
    assert!(parse_command("env BAD-NAME=x 'omp'").is_err());
}

/// 句柄和窗格编号互相对应；非法句柄拒绝。
#[test]
fn handles_round_trip_and_reject_garbage() {
    assert_eq!(pane_from_handle(&handle_for_pane(7)), Some(7));
    assert_eq!(pane_from_handle("winc:65535"), Some(65535));
    for bad in [
        "", "7", "winc:", "winc:0", "winc:x", "winc:7:0", "orca:7", "winc:-1",
    ] {
        assert_eq!(pane_from_handle(bad), None, "{bad:?}");
    }
}

/// `terminal list` 只返回与当前环境匹配的那一个窗格；`--limit` 按 Orca 约定截断并标出总数。
#[test]
fn list_json_matches_current_pane_and_respects_limit() {
    let env = |key: &str| match key {
        "ORCA_WORKTREE_ID" => Some("winc".to_owned()),
        "ORCA_PANE_KEY" => Some("7:0".to_owned()),
        _ => None,
    };
    assert_eq!(
        list_json(&env, "id:winc", None).unwrap(),
        concat!(
            r#"{"ok":true,"result":{"terminals":["#,
            r#"{"handle":"winc:7","worktreeId":"winc","tabId":"7","leafId":"0"}"#,
            r#"],"truncated":false,"totalCount":1}}"#
        )
    );
    assert_eq!(
        list_json(&env, "id:winc", Some(1)).unwrap(),
        concat!(
            r#"{"ok":true,"result":{"terminals":["#,
            r#"{"handle":"winc:7","worktreeId":"winc","tabId":"7","leafId":"0"}"#,
            r#"],"truncated":false,"totalCount":1}}"#
        )
    );
    assert_eq!(
        list_json(&env, "id:winc", Some(0)).unwrap(),
        r#"{"ok":true,"result":{"terminals":[],"truncated":true,"totalCount":1}}"#
    );
    // 不匹配的工作区或缺少环境变量时返回空列表，让 omp 报找不到句柄。
    assert_eq!(
        list_json(&env, "id:other", None).unwrap(),
        r#"{"ok":true,"result":{"terminals":[],"truncated":false,"totalCount":0}}"#
    );
    assert_eq!(
        list_json(&|_| None, "id:winc", None).unwrap(),
        r#"{"ok":true,"result":{"terminals":[],"truncated":false,"totalCount":0}}"#
    );
    assert!(list_json(&env, "winc", None).is_err());
    assert!(list_json(&env, "id:", None).is_err());
}

/// 拆分请求使用 handle 指向的窗格编号，并原样带上命令的工作目录、环境与参数。
#[test]
fn split_request_targets_handle_pane_and_keeps_command() {
    let cwd = "/tmp/项目";
    let text = command_text(
        &[
            "env",
            "-u",
            "OLD",
            "A=1",
            "/usr/bin/omp",
            "--fork",
            "/s/中文.json",
        ],
        cwd,
    );
    let request = split_request("winc:12", &text).unwrap();
    assert_eq!(request.mode, TerminalMode::Split);
    assert_eq!(request.origin, Some(12));
    assert_eq!(request.cwd, crate::instance::absolute(&PathBuf::from(cwd)));
    assert!(request.focus);
    assert_eq!(request.name, None);
    assert_eq!(request.set, [("A".to_owned(), "1".to_owned())]);
    assert_eq!(request.unset, ["OLD"]);
    assert_eq!(request.program, OsString::from("/usr/bin/omp"));
    assert_eq!(
        request.args,
        [OsString::from("--fork"), OsString::from("/s/中文.json")]
    );

    assert!(split_request("bad", &text).is_err());
    assert!(split_request("winc:12", "echo hi").is_err());
}

/// 新建请求沿用请求方窗格所在的容器；工作区必须与当前环境一致，命令无效时报错。
#[test]
fn create_request_uses_current_worktree_and_pane() {
    let env = |key: &str| match key {
        "ORCA_WORKTREE_ID" => Some("winc".to_owned()),
        "WINC_PANE_ID" => Some("9".to_owned()),
        _ => None,
    };
    let cwd = "/tmp/项目";
    let text = command_text(&["env", "A=1", "/usr/bin/omp", "--fork", "s.json"], cwd);
    let request = create_request("id:winc", &text, &env).unwrap();
    assert_eq!(request.mode, TerminalMode::Window);
    assert_eq!(request.origin, Some(9));
    assert_eq!(request.cwd, crate::instance::absolute(&PathBuf::from(cwd)));
    assert!(request.focus);
    assert_eq!(request.name, None);
    assert_eq!(request.program, OsString::from("/usr/bin/omp"));

    for (worktree, command) in [
        ("od:winc", text.as_str()),
        ("id:", text.as_str()),
        ("id:other", text.as_str()),
        ("id:winc", "not quoted"),
    ] {
        let env = |key: &str| match key {
            "ORCA_WORKTREE_ID" => Some("winc".to_owned()),
            "WINC_PANE_ID" => Some("9".to_owned()),
            _ => None,
        };
        assert!(
            create_request(worktree, command, &env).is_err(),
            "{worktree} {command:?}"
        );
    }
    // 没有 ORCA_WORKTREE_ID 环境时可以给出任意合法工作区；没有 WINC_PANE_ID 时不指定容器。
    let bare = |_key: &str| None;
    let request = create_request("id:other", &text, &bare).unwrap();
    assert_eq!(request.origin, None);
    assert_eq!(request.mode, TerminalMode::Window);
}

/// 成功响应是 omp 的 Orca 提供方校验的 JSON 形状。
#[test]
fn success_responses_have_expected_shape() {
    assert_eq!(
        split_success_json(),
        r#"{"ok":true,"result":{"split":{"handle":"winc:new"}}}"#
    );
    assert_eq!(
        create_success_json(),
        r#"{"ok":true,"result":{"terminal":{"handle":"winc:new"}}}"#
    );
    assert_eq!(
        json_quoted("a\"b\\c\nd\te\u{1}"),
        "\"a\\\"b\\\\c\\nd\\te\\u0001\""
    );
}

/// 子命令只在首个参数是 `terminal`、第二个参数是 `list`、`split` 或 `create` 时拦截。
#[test]
fn parse_only_intercepts_terminal_list_split_create() {
    for plain in [
        &["terminal"][..],
        &["terminal", "foo"][..],
        &["terminal", "--help"][..],
        &["terminal", "listx"][..],
        &["terminal.rs"][..],
        &["open", "terminal", "list"][..],
    ] {
        assert!(parse(strings(plain)).is_none(), "{plain:?}");
    }

    let list = parse(strings(&[
        "terminal",
        "list",
        "--worktree=id:winc",
        "--limit=5",
        "--json",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        list,
        Command::List {
            worktree: "id:winc".to_owned(),
            limit: Some(5),
        }
    );

    let split = parse(strings(&[
        "terminal",
        "split",
        "--terminal=winc:7",
        "--direction=vertical",
        "--command='omp' '--fork'",
        "--json",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        split,
        Command::Split {
            terminal: "winc:7".to_owned(),
            command: "'omp' '--fork'".to_owned(),
        }
    );

    let create = parse(strings(&[
        "terminal",
        "create",
        "--worktree=id:winc",
        "--title=omp fork",
        "--focus",
        "--command='omp'",
        "--json",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        create,
        Command::Create {
            worktree: "id:winc".to_owned(),
            command: "'omp'".to_owned(),
        }
    );

    // 选项值与选项分开写也可以。
    let spaced = parse(strings(&[
        "terminal",
        "create",
        "--worktree",
        "id:winc",
        "--command",
        "'omp'",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        spaced,
        Command::Create {
            worktree: "id:winc".to_owned(),
            command: "'omp'".to_owned(),
        }
    );
}

/// 缺必填选项、选项值非法、未知选项和多余位置参数都报错。
#[test]
fn invalid_subcommand_arguments_are_errors() {
    for bad in [
        &["terminal", "list"][..],
        &["terminal", "list", "--limit=x", "--worktree=id:winc"][..],
        &["terminal", "list", "--worktree=id:winc", "extra"][..],
        &["terminal", "list", "--worktree", "id:winc", "--bad"][..],
        &["terminal", "split", "--terminal=winc:7"][..],
        &["terminal", "split", "--command='omp'"][..],
        &["terminal", "split", "--terminal=", "--command='omp'"][..],
        &[
            "terminal",
            "split",
            "--terminal=winc:7",
            "--worktree=id:winc",
            "--command='omp'",
        ][..],
        &["terminal", "create", "--command='omp'"][..],
        &[
            "terminal",
            "create",
            "--worktree=id:winc",
            "--terminal=winc:7",
            "--command='omp'",
        ][..],
        &["terminal", "create", "--worktree=id:winc", "--command"][..],
        &["terminal", "create", "--worktree=id:winc", "--command="][..],
    ] {
        assert!(parse(strings(bad)).unwrap().is_err(), "{bad:?}");
    }
}
