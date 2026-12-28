//! 隐藏的 `winc terminal <list|split|create>` 兼容子命令：在 omp 上游的 Winc 终端启动提供方发布前，
//! 让终端里的 omp 把 Winc 当作 Orca 终端，从而继续使用内置的 `/fork pane|window|tab`。
//!
//! 与 `winc plugin` 一样在主参数解析之前分派：仅当第一个参数是 `terminal`、第二个参数是 `list`、
//! `split` 或 `create` 时拦截，不干扰打开名为 `terminal` 的路径。
//!
//! Orca 的调用方式（见 omp 的 Orca 终端启动提供方）：
//! - `terminal list --worktree=id:<id> [--limit=N] --json`
//! - `terminal split --terminal=<handle> --direction=<方向> --command=<POSIX 命令> --json`
//! - `terminal create --worktree=id:<id> [--title=<名称>] [--focus] --command=<POSIX 命令> --json`
//!
//! `--command` 是 omp 用 `quotePosixArgvAsciiSafe` 生成的固定格式：可选的 `cd '<目录>' && ` 前缀，
//! 每个参数由单引号片段、`'\''` 转义和 `"$(printf '\ooo...')"` UTF-8 片段拼接而成；命令本身以
//! `env [-u NAME]... [NAME=VALUE]... <程序> [参数...]` 开头。这里只解析这一种格式，映射到外部终端
//! 启动请求；`--direction` 忽略（Winc 按停靠位置决定拆分方向），`--title`/`--focus` 接受但忽略
//! （新标签的初始名称和焦点按 Winc 新建终端标签的默认行为处理）。

use std::ffi::OsString;
use std::path::PathBuf;

use winc_i18n::t;

use super::{TerminalMode, TerminalRequest};

/// `winc terminal ...` 兼容子命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 列出与当前环境 `ORCA_PANE_KEY` 匹配的终端窗格。
    List {
        /// `--worktree=id:<id>` 的值。
        worktree: String,
        /// `--limit=N` 的页大小；没有给出时不截断。
        limit: Option<usize>,
    },
    /// 拆分 handle 所在的终端标签并运行命令。
    Split {
        /// `--terminal=<handle>` 的值。
        terminal: String,
        /// `--command=<POSIX 命令>` 的值。
        command: String,
    },
    /// 在当前终端所在容器新建终端标签并运行命令。
    Create {
        /// `--worktree=id:<id>` 的值。
        worktree: String,
        /// `--command=<POSIX 命令>` 的值。
        command: String,
    },
}

/// 子命令的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verb {
    List,
    Split,
    Create,
}

/// 解析命令行参数（不含程序名）。不是 `winc terminal <list|split|create>` 子命令时返回 `None`。
///
/// 仅当第一个参数是 `terminal`、第二个参数是 `list`、`split` 或 `create` 时拦截；其余参数（包括
/// 名为 `terminal` 的路径或 `terminal` 之后的未知命令）仍按普通参数处理。
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Option<Result<Command, String>> {
    let mut args = args.into_iter();
    if args.next()? != "terminal" {
        return None;
    }
    let verb = match args.next()?.to_str()? {
        "list" => Verb::List,
        "split" => Verb::Split,
        "create" => Verb::Create,
        _ => return None,
    };
    let rest: Vec<OsString> = args.collect();
    Some(parse_verb(verb, &rest))
}

/// 解析子命令 `verb` 之后的选项。
fn parse_verb(verb: Verb, args: &[OsString]) -> Result<Command, String> {
    let mut worktree = None;
    let mut limit = None;
    let mut terminal = None;
    let mut command = None;
    for arg in args {
        let Some(text) = arg.to_str() else {
            return Err(t!(
                "cmd-cli-orca-extra-argument",
                arg = arg.to_string_lossy()
            ));
        };
        if text == "--json" || (verb == Verb::Create && text == "--focus") {
            continue;
        }
        let (name, value) = match text.split_once('=') {
            Some((name, value)) => (name, value),
            None => {
                if !text.starts_with('-') {
                    return Err(t!("cmd-cli-orca-extra-argument", arg = text));
                }
                let takes_value = matches!(
                    (verb, text),
                    (Verb::List, "--worktree" | "--limit")
                        | (Verb::Split, "--terminal" | "--direction" | "--command")
                        | (Verb::Create, "--worktree" | "--title" | "--command")
                );
                return Err(if takes_value {
                    t!("cmd-cli-terminal-needs-value", option = text)
                } else {
                    t!("cmd-cli-unknown-option", flag = text)
                });
            }
        };
        let allowed = matches!(
            (verb, name),
            (Verb::List, "--worktree" | "--limit")
                | (Verb::Split, "--terminal" | "--direction" | "--command")
                | (Verb::Create, "--worktree" | "--title" | "--command")
        );
        if !allowed {
            return Err(t!("cmd-cli-unknown-option", flag = name));
        }
        if value.is_empty() {
            return Err(t!("cmd-cli-terminal-needs-value", option = name));
        }
        match name {
            "--worktree" => worktree = Some(value.to_owned()),
            "--limit" => {
                if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(t!("cmd-cli-orca-limit").to_owned());
                }
                let parsed = value
                    .parse::<usize>()
                    .map_err(|_| t!("cmd-cli-orca-limit").to_owned())?;
                limit = Some(parsed);
            }
            "--terminal" => terminal = Some(value.to_owned()),
            // Winc 按停靠位置决定拆分方向；接受并忽略。
            "--direction" | "--title" => {}
            "--command" => command = Some(value.to_owned()),
            _ => unreachable!("已检查选项是否适用于这个子命令"),
        }
    }
    let missing = |option: &str| t!("cmd-cli-terminal-needs-value", option = option);
    Ok(match verb {
        Verb::List => Command::List {
            worktree: worktree.ok_or_else(|| missing("--worktree"))?,
            limit,
        },
        Verb::Split => Command::Split {
            terminal: terminal.ok_or_else(|| missing("--terminal"))?,
            command: command.ok_or_else(|| missing("--command"))?,
        },
        Verb::Create => Command::Create {
            worktree: worktree.ok_or_else(|| missing("--worktree"))?,
            command: command.ok_or_else(|| missing("--command"))?,
        },
    })
}

/// 执行兼容子命令，把结果按 Orca 期望的 JSON 写到标准输出，返回退出码。
pub fn run(command: Command) -> i32 {
    let env = |key: &str| std::env::var(key).ok();
    match command {
        Command::List { worktree, limit } => match list_json(&env, &worktree, limit) {
            Ok(json) => success(&json),
            Err(message) => fail(&message),
        },
        Command::Split { terminal, command } => {
            let request = match split_request(&terminal, &command) {
                Ok(request) => request,
                Err(message) => return fail(&message),
            };
            send(request, split_success_json())
        }
        Command::Create { worktree, command } => {
            let request = match create_request(&worktree, &command, &env) {
                Ok(request) => request,
                Err(message) => return fail(&message),
            };
            send(request, create_success_json())
        }
    }
}

/// 把失败原因以 `{"ok":false,"error":"..."}` 写到标准输出，返回非零退出码。
pub fn fail(message: &str) -> i32 {
    println!("{{\"ok\":false,\"error\":{}}}", json_quoted(message));
    1
}

fn success(json: &str) -> i32 {
    println!("{json}");
    0
}

fn send(request: TerminalRequest, success_json: String) -> i32 {
    match crate::instance::forward_terminal(request) {
        Ok(()) => success(&success_json),
        Err(error) => fail(&match error {
            crate::instance::TerminalError::NoApp => t!("cmd-cli-terminal-no-app").to_owned(),
            crate::instance::TerminalError::Unreachable => {
                t!("cmd-cli-terminal-unreachable").to_owned()
            }
            crate::instance::TerminalError::Refused => t!("cmd-cli-terminal-refused").to_owned(),
        }),
    }
}

/// 把终端窗格编号写成对 omp 透明的终端句柄。
fn handle_for_pane(pane: u16) -> String {
    format!("winc:{pane}")
}

/// 从 `terminal split --terminal=<handle>` 的句柄还原终端窗格编号。
fn pane_from_handle(handle: &str) -> Option<u16> {
    let pane = handle.strip_prefix("winc:")?.parse::<u16>().ok()?;
    (pane > 0).then_some(pane)
}

/// 解析 `--worktree=id:<id>` 中的工作区编号。
fn worktree_id(selector: &str) -> Option<&str> {
    selector.strip_prefix("id:").filter(|id| !id.is_empty())
}

/// 生成 `terminal list` 的 JSON。
///
/// 只返回与当前环境 `ORCA_WORKTREE_ID`/`ORCA_PANE_KEY` 匹配的那一个终端窗格；`--limit` 小于窗格
/// 数时截断并标明 `truncated`，让 omp 带上 `--limit=<totalCount>` 重新取全。
fn list_json(
    env: &impl Fn(&str) -> Option<String>,
    worktree: &str,
    limit: Option<usize>,
) -> Result<String, String> {
    let Some(id) = worktree_id(worktree) else {
        return Err(t!("cmd-cli-orca-worktree").to_owned());
    };
    let mut terminals: Vec<(u16, String, String)> = Vec::new();
    if env("ORCA_WORKTREE_ID").as_deref() == Some(id)
        && let Some(pane_key) = env("ORCA_PANE_KEY")
        && let Some((tab, leaf)) = pane_key.split_once(':')
        && !tab.is_empty()
        && !leaf.is_empty()
        && let Ok(pane) = tab.parse::<u16>()
        && pane > 0
    {
        terminals.push((pane, tab.to_owned(), leaf.to_owned()));
    }
    let total = terminals.len();
    let truncated = limit.is_some_and(|limit| limit < total);
    let shown = limit.map_or(total, |limit| limit.min(total));
    let mut out = String::from("{\"ok\":true,\"result\":{\"terminals\":[");
    for (index, (pane, tab, leaf)) in terminals.iter().take(shown).enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"handle\":");
        out.push_str(&json_quoted(&handle_for_pane(*pane)));
        out.push_str(",\"worktreeId\":");
        out.push_str(&json_quoted(id));
        out.push_str(",\"tabId\":");
        out.push_str(&json_quoted(tab));
        out.push_str(",\"leafId\":");
        out.push_str(&json_quoted(leaf));
        out.push('}');
    }
    out.push_str("],\"truncated\":");
    out.push_str(if truncated { "true" } else { "false" });
    out.push_str(",\"totalCount\":");
    out.push_str(&total.to_string());
    out.push_str("}}");
    Ok(out)
}

/// 把字符串写成 JSON 字符串字面量（含引号）。
fn json_quoted(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// 兼容层受理请求后返回的占位句柄：外部终端启动接口不回传新窗格编号，而 omp 只要求非空字符串。
const CREATED_HANDLE: &str = "winc:new";

fn split_success_json() -> String {
    format!(
        "{{\"ok\":true,\"result\":{{\"split\":{{\"handle\":{}}}}}}}",
        json_quoted(CREATED_HANDLE)
    )
}

fn create_success_json() -> String {
    format!(
        "{{\"ok\":true,\"result\":{{\"terminal\":{{\"handle\":{}}}}}}}",
        json_quoted(CREATED_HANDLE)
    )
}

/// `--command` 解析后的内容：工作目录、环境变量的删除/覆盖项、程序和参数。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedCommand {
    cwd: Option<PathBuf>,
    set: Vec<(String, String)>,
    unset: Vec<String>,
    program: OsString,
    args: Vec<OsString>,
}

/// 从 `terminal split` 的参数生成外部终端启动请求。
fn split_request(handle: &str, command: &str) -> Result<TerminalRequest, String> {
    let pane = pane_from_handle(handle).ok_or_else(|| t!("cmd-cli-orca-handle").to_owned())?;
    let parsed = parse_command(command)?;
    Ok(request_from_parsed(TerminalMode::Split, Some(pane), parsed))
}

/// 从 `terminal create` 的参数生成外部终端启动请求。
fn create_request(
    worktree: &str,
    command: &str,
    env: &impl Fn(&str) -> Option<String>,
) -> Result<TerminalRequest, String> {
    let Some(id) = worktree_id(worktree) else {
        return Err(t!("cmd-cli-orca-worktree").to_owned());
    };
    if let Some(current) = env("ORCA_WORKTREE_ID").filter(|current| !current.is_empty())
        && current != id
    {
        return Err(t!("cmd-cli-orca-worktree").to_owned());
    }
    let parsed = parse_command(command)?;
    let origin = env("WINC_PANE_ID").and_then(|id| id.parse::<u16>().ok());
    Ok(request_from_parsed(TerminalMode::Window, origin, parsed))
}

fn request_from_parsed(
    mode: TerminalMode,
    origin: Option<u16>,
    parsed: ParsedCommand,
) -> TerminalRequest {
    let cwd = match parsed.cwd {
        Some(path) => crate::instance::absolute(&path),
        None => crate::instance::absolute(std::path::Path::new(".")),
    };
    TerminalRequest {
        mode,
        cwd,
        focus: true,
        name: None,
        origin,
        set: parsed.set,
        unset: parsed.unset,
        program: parsed.program,
        args: parsed.args,
    }
}

fn command_error() -> String {
    t!("cmd-cli-orca-command").to_owned()
}

/// 解析 omp 用 `quotePosixArgvAsciiSafe` 生成的命令：可选的 `cd '<目录>' && ` 前缀，随后是若干
/// 带引号的参数；第一个参数是 `env` 时再解析它前面的 `-u NAME` 与 `NAME=VALUE`。
fn parse_command(input: &str) -> Result<ParsedCommand, String> {
    let mut pos = 0;
    let mut cwd = None;
    if let Some(rest) = input.strip_prefix("cd ") {
        let start = input.len() - rest.len();
        let (dir, next) = parse_word(input, start).ok_or_else(command_error)?;
        let after = &input[next..];
        let Some(rest) = after.strip_prefix(" && ") else {
            return Err(command_error());
        };
        if dir.is_empty() || rest.is_empty() {
            return Err(command_error());
        }
        cwd = Some(PathBuf::from(dir));
        pos = input.len() - rest.len();
    }
    let mut argv = Vec::new();
    while pos < input.len() {
        let (word, next) = parse_word(input, pos).ok_or_else(command_error)?;
        argv.push(word);
        pos = next;
        if pos == input.len() {
            break;
        }
        if !input[pos..].starts_with(' ') {
            return Err(command_error());
        }
        pos += 1;
        if pos == input.len() {
            return Err(command_error());
        }
    }
    if argv.is_empty() {
        return Err(command_error());
    }
    let mut set = Vec::new();
    let mut unset = Vec::new();
    let mut at = 0;
    if argv[0] == "env" {
        at = 1;
        while at < argv.len() {
            let word = &argv[at];
            if word == "-u" {
                let Some(name) = argv.get(at + 1) else {
                    return Err(command_error());
                };
                if !valid_env_name(name) {
                    return Err(command_error());
                }
                unset.push(name.clone());
                at += 2;
            } else if word.starts_with('-') {
                return Err(command_error());
            } else if let Some((name, value)) = word.split_once('=') {
                if !valid_env_name(name) {
                    return Err(command_error());
                }
                set.push((name.to_owned(), value.to_owned()));
                at += 1;
            } else {
                break;
            }
        }
        if at >= argv.len() {
            return Err(command_error());
        }
    }
    if argv[at].is_empty() {
        return Err(command_error());
    }
    let program = OsString::from(argv[at].clone());
    let args = argv[at + 1..]
        .iter()
        .map(OsString::from)
        .collect::<Vec<_>>();
    Ok(ParsedCommand {
        cwd,
        set,
        unset,
        program,
        args,
    })
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// 从 `input[start..]` 解析一个带引号的参数（`quotePosixArgumentAsciiSafe` 的输出格式），返回它的
/// 内容和结束位置；下一个字符是空格或结尾。不是这一格式时返回 `None`。
fn parse_word(input: &str, start: usize) -> Option<(String, usize)> {
    const PRINTF_PREFIX: &str = "\"$(printf '";
    let mut pos = start;
    let mut out = String::new();
    let mut saw = false;
    while pos < input.len() {
        let rest = &input[pos..];
        if let Some(after) = rest.strip_prefix('\'') {
            saw = true;
            let end = after.find('\'')?;
            let content = &after[..end];
            if content.contains('\0') {
                return None;
            }
            out.push_str(content);
            pos += 1 + end + 1;
        } else if let Some(after) = rest.strip_prefix(PRINTF_PREFIX) {
            saw = true;
            let bytes = after.as_bytes();
            let mut at = 0;
            let mut decoded = Vec::new();
            loop {
                if bytes
                    .get(at..)
                    .is_some_and(|rest| rest.starts_with(b"')\""))
                {
                    if decoded.is_empty() {
                        return None;
                    }
                    at += 3;
                    break;
                }
                if bytes.get(at) != Some(&b'\\') {
                    return None;
                }
                let digits = bytes.get(at + 1..at + 4)?;
                let mut value = 0u16;
                for &digit in digits {
                    if !(b'0'..=b'7').contains(&digit) {
                        return None;
                    }
                    value = value * 8 + u16::from(digit - b'0');
                }
                decoded.push(u8::try_from(value).ok()?);
                at += 4;
            }
            let text = String::from_utf8(decoded).ok()?;
            if text.contains('\0') {
                return None;
            }
            out.push_str(&text);
            pos += PRINTF_PREFIX.len() + at;
        } else if let Some(_after) = rest.strip_prefix("\\'") {
            saw = true;
            out.push('\'');
            pos += 2;
        } else {
            break;
        }
    }
    saw.then_some((out, pos))
}

#[cfg(test)]
mod tests;
