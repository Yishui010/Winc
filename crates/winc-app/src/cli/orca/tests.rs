//! Orca 兼容子命令的测试：POSIX 命令解析、JSON 列表响应、外部终端请求构造与隐藏子命令分派。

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

/// 完整解析 omp 生成的命令：`cd` 前缀、`env -u`/赋值、中文、空格、单引号、`$`、反斜杠、相邻片段、
/// 空参数、Windows 路径和值中的 `=`；同时覆盖没有 `cd`/`env` 前缀的简单命令。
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
        "C:\\Program Files\\omp.exe",
        "'",
        "a&&b",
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

    let text = quote_command(&["/bin/prog", "arg"], None);
    let parsed = parse_command(&text).unwrap();
    assert_eq!(parsed.cwd, None);
    assert_eq!(parsed.program, OsString::from("/bin/prog"));
    assert_eq!(parsed.args, [OsString::from("arg")]);
    assert!(parsed.set.is_empty());
    assert!(parsed.unset.is_empty());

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

    // 非法赋值、空程序和非法 `-u` 变量名拒绝。
    for bad in [
        quote_command(&["env", "BAD-NAME=x", "omp"], None),
        quote_command(&["env", "1BAD=1", "omp"], None),
        quote_command(&["env", "-u", "bad-name", "omp"], None),
        "''".to_owned(),
    ] {
        assert!(parse_command(&bad).is_err(), "{bad:?}");
    }
}

/// 非 omp 生成的 shell 语法、不完整引用和不支持的环境前缀一律拒绝。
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
        "env -x 'omp'",
        "env A=1",
        "'env' '-x' 'omp'",
        "'env' '-u'",
    ] {
        assert!(parse_command(bad).is_err(), "{bad:?}");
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
    let single = concat!(
        r#"{"ok":true,"result":{"terminals":["#,
        r#"{"handle":"winc:7","worktreeId":"winc","tabId":"7","leafId":"0"}"#,
        r#"],"truncated":false,"totalCount":1}}"#
    );
    assert_eq!(list_json(&env, "id:winc", None).unwrap(), single);
    assert_eq!(list_json(&env, "id:winc", Some(1)).unwrap(), single);
    assert_eq!(
        list_json(&env, "id:winc", Some(0)).unwrap(),
        r#"{"ok":true,"result":{"terminals":[],"truncated":true,"totalCount":1}}"#
    );
    // 不匹配的工作区或缺少环境变量时返回空列表，让 omp 报找不到句柄。
    let empty = r#"{"ok":true,"result":{"terminals":[],"truncated":false,"totalCount":0}}"#;
    assert_eq!(list_json(&env, "id:other", None).unwrap(), empty);
    assert_eq!(list_json(&|_| None, "id:winc", None).unwrap(), empty);
    assert!(list_json(&env, "winc", None).is_err());
    assert!(list_json(&env, "id:", None).is_err());
}

/// 拆分与新建请求映射到外部终端启动请求：拆分用 handle 指向的窗格，新建沿用请求方窗格所在的
/// 容器；工作区、命令和 handle 无效时报错。成功响应是 omp 的 Orca 提供方校验的 JSON 形状。
#[test]
fn requests_map_to_external_terminal_launch() {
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
    let expected_cwd = crate::instance::absolute(&PathBuf::from(cwd));
    let expected_args = [OsString::from("--fork"), OsString::from("/s/中文.json")];

    let request = split_request("winc:12", &text).unwrap();
    assert_eq!(request.mode, TerminalMode::Split);
    assert_eq!(request.origin, Some(12));
    assert_eq!(request.cwd, expected_cwd);
    assert!(request.focus);
    assert_eq!(request.name, None);
    assert_eq!(request.set, [("A".to_owned(), "1".to_owned())]);
    assert_eq!(request.unset, ["OLD"]);
    assert_eq!(request.program, OsString::from("/usr/bin/omp"));
    assert_eq!(request.args, expected_args);
    assert_eq!(
        split_success_json(),
        r#"{"ok":true,"result":{"split":{"handle":"winc:new"}}}"#
    );

    let env = |key: &str| match key {
        "ORCA_WORKTREE_ID" => Some("winc".to_owned()),
        "WINC_PANE_ID" => Some("9".to_owned()),
        _ => None,
    };
    let request = create_request("id:winc", &text, &env).unwrap();
    assert_eq!(request.mode, TerminalMode::Window);
    assert_eq!(request.origin, Some(9));
    assert_eq!(request.cwd, expected_cwd);
    assert!(request.focus);
    assert_eq!(request.name, None);
    assert_eq!(request.program, OsString::from("/usr/bin/omp"));
    assert_eq!(
        create_success_json(),
        r#"{"ok":true,"result":{"terminal":{"handle":"winc:new"}}}"#
    );

    // 没有 ORCA_WORKTREE_ID 时可以给出任意合法工作区；没有 WINC_PANE_ID 时不指定容器。
    let bare = |_key: &str| None;
    let request = create_request("id:other", &text, &bare).unwrap();
    assert_eq!(request.origin, None);
    assert_eq!(request.mode, TerminalMode::Window);

    for handle in ["", "7", "winc:", "winc:0", "winc:65536", "winc:x", "orca:7"] {
        assert!(split_request(handle, &text).is_err(), "{handle:?}");
    }
    assert!(split_request("winc:12", "echo hi").is_err());
    for (worktree, command) in [
        ("od:winc", text.as_str()),
        ("id:", text.as_str()),
        ("id:other", text.as_str()),
        ("id:winc", "not quoted"),
    ] {
        assert!(
            create_request(worktree, command, &env).is_err(),
            "{worktree} {command:?}"
        );
    }
}

/// 子命令只在首个参数是 `terminal`、第二个参数是 `list`、`split` 或 `create` 时拦截；解析参数时
/// 只接受 `--选项=值`、`--json` 和 create 的 `--focus`，忽略 `--direction`/`--title`。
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

    for bad in [
        &["terminal", "list"][..],
        &["terminal", "list", "--limit=x", "--worktree=id:winc"][..],
        &["terminal", "list", "--worktree=id:winc", "extra"][..],
        &["terminal", "list", "--worktree", "id:winc"][..],
        &["terminal", "list", "--worktree=id:winc", "--bad"][..],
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
