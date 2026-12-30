//! 连接地址簿：侧栏「连接」视图、保存的 SSH 连接与分组、从 `~/.ssh/config` 导入。
//!
//! 地址簿的数据是 [`winc_config::connections::Connections`]，用户级、跨工作区和窗口共用。
//! 这里只管本窗口的界面状态和操作：折叠了哪些分组、每帧画出的点击区域，以及打开和提交表单。
//! 单击一条连接就在当前编辑器窗格新建一个 SSH 终端标签；每次打开都另起一个终端。

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use winc_backend::Target;
use winc_config::connections::{ConnectionGroup, ConnectionRecord, Connections};
use winc_editor::git::ASKPASS_ENDPOINT;
use winc_i18n::t;

use crate::app::git::form::{FormDialog, FormKind};
use crate::app::git::question::Asker;
use crate::app::input::context_menu::{MenuCommand, MenuEntry, MenuTarget, menu_below};
use crate::app::{App, Focus, TextField, UserEvent};
use crate::askpass::{Listener, Prompt, Question};
use crate::layout::DialogPart;
use cpui_render::Rect;

/// 侧栏「连接」视图里按下的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnectionHit {
    /// 新建连接。
    New,
    /// 新建分组。
    NewGroup,
    /// 从 `~/.ssh/config` 导入。
    Import,
    /// 展开或折叠分组。
    Toggle(String),
    /// 打开连接：在主编辑区新建 SSH 终端。
    Open(String),
}

/// 连接终端的 `ssh` 发来的一条输入请求。
pub(crate) struct TerminalQuestion {
    /// 第几个连接终端（即 `Asker::Terminal` 的参数）。
    pub(crate) asker: u64,
    pub(crate) question: Question,
}

/// 勾选了「记住密码」、正在等待确认登录成功的终端登录密码。
pub(crate) struct TerminalPassword {
    /// 这次等待的票据号：过期的定时唤醒不会保存之后的一笔。
    pub(crate) ticket: u64,
    /// 是哪个连接终端询问的。
    pub(crate) asker: u64,
    /// 连接 ID，也是凭据管理器中的条目名。
    pub(crate) connection: String,
    /// `ssh` 提示中的 `用户@主机`。
    pub(crate) login: String,
    pub(crate) password: String,
}

/// 勾选了「记住密码」、正在等待确认口令正确的连接私钥口令。
pub(crate) struct TerminalPassphrase {
    /// 这次等待的票据号：过期的定时唤醒不会保存之后的一笔。
    pub(crate) ticket: u64,
    /// 是哪个连接终端（或 SFTP 面板）询问的。
    pub(crate) asker: u64,
    /// 连接 ID，也是凭据管理器中的条目名。
    pub(crate) connection: String,
    pub(crate) passphrase: String,
}

/// 答复终端登录密码后等多久认为登录成功：`ssh` 被拒绝时会立即再次询问。
const TERMINAL_PASSWORD_WAIT: Duration = Duration::from_secs(5);

/// 本窗口「连接」视图的状态。
#[derive(Default)]
pub(crate) struct ConnectionUi {
    /// 绘制时记下的点击区域；按绘制顺序，后画的在上面。
    pub(crate) hits: Vec<(Rect, ConnectionHit)>,
    /// 折叠起来的分组。
    pub(crate) collapsed: HashSet<String>,
    /// 上一次操作的结果提示。
    pub(crate) message: Option<String>,
    /// 分组选择菜单里的条目：第 0 项是顶层（`None`）。
    pub(crate) picker_ids: Vec<Option<String>>,
    pub(crate) picker_labels: Vec<String>,
    pub(crate) picker_selected: Option<usize>,
    /// 从连接对话框里点了「新建分组」时，原来的连接对话框暂存在这里。
    pub(crate) return_dialog: Option<Box<FormDialog>>,
}

/// 从 `~/.ssh/config` 读到的一条可导入主机。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportCandidate {
    /// `Host` 段的第一个具体别名。
    pub alias: String,
    pub host: String,
    pub user: String,
    pub port: Option<u16>,
}

/// 「从 SSH 配置导入」表单的内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectionImport {
    pub candidates: Vec<ImportCandidate>,
    /// 读到配置时的错误（例如文件不存在）；有错误时没有候选。
    pub error: Option<String>,
}

/// 连接的地址输入：`user@host[:port]`，IPv6 地址加方括号。
fn address_of(record: &ConnectionRecord) -> String {
    let host = match record.host.contains(':') {
        true => format!("[{}]", record.host),
        false => record.host.clone(),
    };
    let port = record.port.map(|p| format!(":{p}")).unwrap_or_default();
    format!("{}@{host}{port}", record.user)
}

/// 解析地址输入 `user@host[:port]`；不合法时返回 `None`。
fn parse_address(text: &str) -> Option<(String, String, Option<u16>)> {
    let rest = text.trim();
    let (user, rest) = rest.split_once('@')?;
    if user.is_empty() || rest.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after) = rest.strip_prefix('[') {
        let (host, tail) = after.split_once(']')?;
        let port = match tail.strip_prefix(':') {
            Some(port) => Some(port.parse::<u16>().ok()?),
            None if tail.is_empty() => None,
            None => return None,
        };
        (host.to_owned(), port)
    } else if rest.matches(':').count() > 1 {
        (rest.to_owned(), None)
    } else if let Some((host, port)) = rest.split_once(':') {
        (host.to_owned(), Some(port.parse::<u16>().ok()?))
    } else {
        (rest.to_owned(), None)
    };
    let target = Target::with_port(&format!("{user}@{host}"), port)?;
    if target.port() != port && port.is_some() {
        return None;
    }
    Some((user.to_owned(), host.to_owned(), target.port()))
}

/// 把私钥文件输入展开成本机路径：`~/`（或 `~\`）相对用户主目录，其余按原样。
pub(crate) fn expand_identity_file(text: &str) -> Option<std::path::PathBuf> {
    let text = text.trim();
    let rest = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\"));
    match rest {
        Some(rest) => Some(crate::app::workspace::picker::home_dir()?.join(rest)),
        None => Some(std::path::PathBuf::from(text)),
    }
}

/// 检查私钥文件输入：留空表示交给系统 OpenSSH 自动选择；填写时必须是绝对路径（或以 `~/` 开头），
/// 且是当前可读的文件。返回错误原因。
#[allow(
    clippy::disallowed_methods,
    reason = "只读本机私钥文件：校验它存在、是文件且可读"
)]
pub(crate) fn identity_file_problem(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let path = match text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        Some(rest) => match crate::app::workspace::picker::home_dir() {
            Some(home) => home.join(rest),
            None => return Some(t!("connections-identity-missing", path = text).to_owned()),
        },
        None => {
            let path = std::path::PathBuf::from(text);
            if !path.is_absolute() && !text.starts_with('/') {
                return Some(t!("connections-identity-absolute").to_owned());
            }
            path
        }
    };
    let shown = path.display().to_string();
    match std::fs::metadata(&path) {
        Err(_) => Some(t!("connections-identity-missing", path = shown).to_owned()),
        Ok(metadata) if !metadata.is_file() => {
            Some(t!("connections-identity-not-file", path = shown).to_owned())
        }
        Ok(_) if std::fs::File::open(&path).is_err() => {
            Some(t!("connections-identity-unreadable", path = shown).to_owned())
        }
        Ok(_) => None,
    }
}

/// 有私钥文件时给 `ssh` 加的参数：只用这一份密钥，不再试其他文件。
pub(crate) fn identity_file_args(record: &ConnectionRecord) -> Vec<String> {
    let Some(path) = record
        .identity_file
        .as_deref()
        .and_then(expand_identity_file)
    else {
        return Vec::new();
    };
    [
        "-i".to_owned(),
        path.to_string_lossy().into_owned(),
        "-o".to_owned(),
        "IdentitiesOnly=yes".to_owned(),
    ]
    .to_vec()
}

/// `ssh` 提示里的密钥路径；Windows 上 Git 附带的 `ssh` 把 `C:/` 写作 `/c/`。
fn prompt_key_path(key: &str) -> std::path::PathBuf {
    let bytes = key.as_bytes();
    if cfg!(windows)
        && bytes.len() > 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b'/'
    {
        return std::path::PathBuf::from(format!("{}:/{}", char::from(bytes[1]), &key[3..]));
    }
    std::path::PathBuf::from(key)
}

/// 提示里的密钥路径是否就是连接指定的私钥文件（展开、规范化后比较）。
fn same_identity(key: &str, expected: &str) -> bool {
    let Some(expected) = expand_identity_file(expected) else {
        return false;
    };
    let prompt = prompt_key_path(key.trim());
    let norm = |path: &std::path::Path| {
        winc_config::files::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned()
    };
    let (a, b) = (norm(&prompt), norm(&expected));
    if cfg!(windows) {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// 返回用户的 `~/.ssh/config` 路径。
fn ssh_config_path() -> Option<std::path::PathBuf> {
    let home = crate::app::workspace::picker::home_dir()?;
    Some(home.join(".ssh").join("config"))
}

/// 读取并解析 `~/.ssh/config` 中可导入的具体主机。
#[allow(
    clippy::disallowed_methods,
    reason = "只访问本机：读取用户的 ~/.ssh/config"
)]
fn read_import_candidates() -> ConnectionImport {
    let Some(path) = ssh_config_path() else {
        return ConnectionImport {
            candidates: Vec::new(),
            error: Some(t!("connections-import-no-home").to_owned()),
        };
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => ConnectionImport {
            candidates: parse_ssh_config(&text, &default_user()),
            error: None,
        },
        Err(error) => ConnectionImport {
            candidates: Vec::new(),
            error: Some(
                t!(
                    "connections-import-read-error",
                    path = path.display().to_string(),
                    error = error.to_string()
                )
                .to_owned(),
            ),
        },
    }
}

/// 当前登录用户名，作为配置中没有写 `User` 的主机的默认用户。
fn default_user() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
}

/// 解析 SSH 客户端的 `Host` 段：只取具体主机（跳过通配符、`!` 和 `Match` 段）。
///
/// 同一关键字在一个 `Host` 段里首次出现的值生效，同一别名被多个段提到时第一个段生效，
/// 与 `ssh` 的匹配顺序一致。`HostName` 缺省为别名，`User` 缺省为 `default_user`。
fn parse_ssh_config(text: &str, default_user: &str) -> Vec<ImportCandidate> {
    let mut candidates: Vec<ImportCandidate> = Vec::new();
    fn flush(
        aliases: &[String],
        name: Option<&str>,
        user: Option<&str>,
        port: Option<u16>,
        default_user: &str,
        out: &mut Vec<ImportCandidate>,
    ) {
        let user = user.filter(|u| !u.is_empty()).unwrap_or(default_user);
        if user.is_empty() {
            return;
        }
        for alias in aliases {
            if out.iter().any(|candidate| candidate.alias == *alias) || Target::new(alias).is_none()
            {
                continue;
            }
            let host = name.filter(|n| !n.is_empty()).unwrap_or(alias).to_owned();
            out.push(ImportCandidate {
                alias: alias.clone(),
                host,
                user: user.to_owned(),
                port,
            });
        }
    }
    let mut aliases: Vec<String> = Vec::new();
    let mut name: Option<String> = None;
    let mut user: Option<String> = None;
    let mut port: Option<u16> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.splitn(2, char::is_whitespace);
        let keyword = words.next().unwrap_or_default();
        let value = words.next().unwrap_or_default().trim();
        if keyword.eq_ignore_ascii_case("host") || keyword.eq_ignore_ascii_case("match") {
            flush(
                &aliases,
                name.as_deref(),
                user.as_deref(),
                port,
                default_user,
                &mut candidates,
            );
            aliases = match keyword.eq_ignore_ascii_case("host") {
                true => value
                    .split_whitespace()
                    .filter(|alias| !alias.contains(['*', '?', '!']))
                    .map(str::to_owned)
                    .collect(),
                false => Vec::new(),
            };
            name = None;
            user = None;
            port = None;
        } else if aliases.is_empty() {
            continue;
        } else if keyword.eq_ignore_ascii_case("hostname") && name.is_none() {
            name = (!value.is_empty()).then(|| value.to_owned());
        } else if keyword.eq_ignore_ascii_case("user") && user.is_none() {
            user = (!value.is_empty()).then(|| value.to_owned());
        } else if keyword.eq_ignore_ascii_case("port") && port.is_none() {
            port = value.parse::<u16>().ok().filter(|p| *p != 0);
        }
    }
    flush(
        &aliases,
        name.as_deref(),
        user.as_deref(),
        port,
        default_user,
        &mut candidates,
    );
    candidates
}

impl App {
    /// 首次使用连接地址簿时读取磁盘上的文件；启动时不读取，避免增加启动开销。
    pub(crate) fn ensure_connections_loaded(&mut self) {
        if !self.connections_loaded {
            self.connections = winc_config::connections::Connections::load();
            self.connections_loaded = true;
        }
    }

    /// 切到侧栏的「连接」视图。
    pub(in crate::app) fn show_connections(&mut self) {
        self.ensure_connections_loaded();
        self.set_sidebar_view(crate::layout::SidebarView::Connections);
        if !self.panels.sidebar.visible {
            self.set_sidebar(true);
        }
        self.set_focus(Focus::Editor);
        self.request_redraw();
    }

    /// 处理「连接」视图里的点击：按绘制时记下的区域分派。
    pub(in crate::app) fn click_connections(&mut self, x: f32, y: f32) -> bool {
        let hit = self
            .connection_ui
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit.clone());
        let Some(hit) = hit else {
            return false;
        };
        match hit {
            ConnectionHit::New => self.open_connection_dialog(None, None),
            ConnectionHit::NewGroup => self.open_connection_group_dialog(None, None),
            ConnectionHit::Import => self.open_import_connections_dialog(),
            ConnectionHit::Toggle(id) => {
                if !self.connection_ui.collapsed.remove(&id) {
                    self.connection_ui.collapsed.insert(id);
                }
            }
            ConnectionHit::Open(id) => self.open_connection_terminal(&id),
        }
        self.request_redraw();
        true
    }

    /// 打开新建（`editing` 为 `None`）或编辑连接的对话框；新建时可用 `group` 预选一个分组。
    fn open_connection_dialog(&mut self, editing: Option<&str>, group: Option<&str>) {
        let record = editing
            .and_then(|id| self.connections.connection(id))
            .cloned();
        if editing.is_some() && record.is_none() {
            return;
        }
        let editing = record.as_ref().map(|record| record.id.clone());
        let known = |id: Option<&str>| {
            id.filter(|id| self.connections.group(id).is_some())
                .map(str::to_owned)
        };
        let (name_text, address, identity_text, group_id) = match &record {
            Some(record) => (
                record.name.clone(),
                address_of(record),
                record.identity_file.clone().unwrap_or_default(),
                known(record.group.as_deref()),
            ),
            None => (String::new(), String::new(), String::new(), known(group)),
        };
        let group_text = group_id
            .as_deref()
            .map(|id| self.group_path(id))
            .unwrap_or_default();
        let mut name = TextField::default();
        name.set_text(&name_text);
        self.show_form_dialog(FormKind::Connection { editing }, name, DialogPart::Branch);
        if let Some(dialog) = self.overlays.form_dialog.as_mut() {
            // 地址是明文输入；`show_form_dialog` 的第二个输入框默认按口令遮住。
            dialog.second = TextField::default();
            dialog.second.set_text(&address);
            dialog.third.set_text(&identity_text);
            dialog.fourth.set_text(&group_text);
            dialog.base = group_id;
        }
        self.request_redraw();
    }

    /// 打开新建（`editing` 为 `None`）或编辑分组的对话框；新建时可用 `parent` 预选上级。
    fn open_connection_group_dialog(&mut self, editing: Option<&str>, parent: Option<&str>) {
        let group = editing.and_then(|id| self.connections.group(id)).cloned();
        if editing.is_some() && group.is_none() {
            return;
        }
        let editing = group.as_ref().map(|group| group.id.clone());
        let known = |id: Option<&str>| {
            id.filter(|id| self.connections.group(id).is_some())
                .map(str::to_owned)
        };
        let (name_text, parent_id) = match &group {
            Some(group) => (group.name.clone(), known(group.parent.as_deref())),
            None => (String::new(), known(parent)),
        };
        let parent_text = parent_id
            .as_deref()
            .map(|id| self.group_path(id))
            .unwrap_or_default();
        let mut name = TextField::default();
        name.set_text(&name_text);
        self.show_form_dialog(
            FormKind::ConnectionGroup { editing },
            name,
            DialogPart::Branch,
        );
        if let Some(dialog) = self.overlays.form_dialog.as_mut() {
            dialog.second.set_text(&parent_text);
            dialog.base = parent_id;
        }
        self.request_redraw();
    }

    /// 打开「从 SSH 配置导入」对话框。
    fn open_import_connections_dialog(&mut self) {
        let import = read_import_candidates();
        self.show_form_dialog(
            FormKind::ImportConnections(import),
            TextField::default(),
            DialogPart::Branch,
        );
        self.request_redraw();
    }

    /// 分组在树里的完整路径（祖先到自身，以「 / 」分隔）。
    fn group_path(&self, id: &str) -> String {
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor = Some(id.to_owned());
        while let Some(current) = cursor {
            if !seen.insert(current.clone()) {
                break;
            }
            let Some(group) = self.connections.group(&current) else {
                break;
            };
            names.push(group.name.clone());
            cursor = group.parent.clone();
        }
        names.reverse();
        names.join(" / ")
    }

    /// 分组选择器的候选：`(id, 显示文字)`；第 0 项是顶层。
    fn picker_candidates(&self, exclude: Option<&str>) -> Vec<(Option<String>, String)> {
        let mut out = vec![(None, t!("connections-group-top-level").to_owned())];
        for (id, name, depth) in ordered_groups(&self.connections.groups, exclude) {
            out.push((Some(id), format!("{}{name}", "  ".repeat(depth))));
        }
        out
    }

    /// 对话框里的某个部件是不是分组选择器（连接表单是第四个输入框，分组表单是第二个）。
    pub(crate) fn connection_picker_part(&self, part: DialogPart) -> bool {
        let Some(dialog) = self.overlays.form_dialog.as_ref() else {
            return false;
        };
        match dialog.kind {
            FormKind::Connection { .. } => part == DialogPart::Fourth,
            FormKind::ConnectionGroup { .. } => part == DialogPart::Second,
            _ => false,
        }
    }

    /// 当前焦点是否停在分组选择器上。
    pub(in crate::app) fn connection_picker_focused(&self) -> bool {
        let Some(dialog) = self.overlays.form_dialog.as_ref() else {
            return false;
        };
        self.connection_picker_part(dialog.focus)
    }

    /// 弹出分组选择菜单；`parent` 为真时选的是新建/编辑分组的上级（排除自己与子分组）。
    pub(in crate::app) fn open_connection_group_menu(&mut self, parent: bool) {
        let Some(dialog) = self.overlays.form_dialog.as_ref() else {
            return;
        };
        let layout = self.dialog_layout();
        let (editing, current, rect) = match (&dialog.kind, parent) {
            (FormKind::Connection { .. }, false) => (None, dialog.base.clone(), layout.fourth),
            (FormKind::ConnectionGroup { editing }, true) => {
                (editing.clone(), dialog.base.clone(), layout.second)
            }
            _ => return,
        };
        let candidates = self.picker_candidates(editing.as_deref());
        let selected = candidates.iter().position(|(id, _)| id == &current);
        let (ids, labels): (Vec<_>, Vec<_>) = candidates.into_iter().unzip();
        self.connection_ui.picker_ids = ids;
        self.connection_ui.picker_labels = labels;
        self.connection_ui.picker_selected = selected;
        let target = if parent {
            MenuTarget::ConnectionGroupParentPicker
        } else {
            MenuTarget::ConnectionGroupPicker
        };
        self.open_context_menu(target, menu_below(rect));
    }

    /// 把当前对话框的分组设为 `id`（`None` 为顶层），并填好显示文字。
    fn set_dialog_group(&mut self, id: Option<&str>) {
        let text = id.map(|id| self.group_path(id)).unwrap_or_default();
        let Some(dialog) = self.overlays.form_dialog.as_mut() else {
            return;
        };
        dialog.base = id.map(str::to_owned);
        match &dialog.kind {
            FormKind::Connection { .. } => dialog.fourth.set_text(&text),
            FormKind::ConnectionGroup { .. } => dialog.second.set_text(&text),
            _ => {}
        }
    }

    /// 在分组选择菜单里选中第 `index` 项。
    pub(in crate::app) fn choose_connection_group(&mut self, index: usize) {
        let Some(id) = self.connection_ui.picker_ids.get(index).cloned() else {
            return;
        };
        self.set_dialog_group(id.as_deref());
        self.request_redraw();
    }

    /// 选择器里点「新建分组…」：把当前对话框暂存起来，开一个新建分组的对话框。
    pub(in crate::app) fn new_connection_group_from_picker(&mut self) {
        let Some(dialog) = self.overlays.form_dialog.take() else {
            return;
        };
        self.connection_ui.return_dialog = Some(Box::new(dialog));
        self.open_connection_group_dialog(None, None);
    }

    /// 新建分组的对话框关闭后，回到原来的连接表单。
    pub(in crate::app) fn restore_connection_return_dialog(&mut self) {
        if let Some(dialog) = self.connection_ui.return_dialog.take() {
            self.overlays.form_dialog = Some(*dialog);
            self.set_focus(Focus::Dialog);
            self.request_redraw();
        }
    }

    /// 保存连接地址簿；失败时返回提示文字。
    fn save_connections(&mut self) -> Result<(), String> {
        let path = Connections::path().ok_or_else(|| t!("connections-error-path").to_owned())?;
        self.connections
            .save_to(&path)
            .map_err(|error| t!("connections-error-save", error = error.to_string()).to_owned())
    }

    /// 「新建/编辑连接」表单的主按钮。
    pub(in crate::app) fn submit_connection(&mut self) {
        let (editing, name_text, address, identity_text, group_id) = {
            let Some(dialog) = self.overlays.form_dialog.as_ref() else {
                return;
            };
            let FormKind::Connection { editing } = &dialog.kind else {
                return;
            };
            (
                editing.clone(),
                dialog.name.text().trim().to_owned(),
                dialog.second.text().trim().to_owned(),
                dialog.third.text().trim().to_owned(),
                dialog.base.clone(),
            )
        };
        if name_text.is_empty() {
            self.flash(t!("connections-name-required"));
            return;
        }
        let Some((user, host, port)) = parse_address(&address) else {
            self.flash(t!("connections-address-invalid"));
            return;
        };
        if let Some(problem) = identity_file_problem(&identity_text) {
            self.flash(problem);
            return;
        }
        let identity_file = (!identity_text.is_empty()).then_some(identity_text);
        let group = group_id.filter(|id| self.connections.group(id).is_some());
        let existing = editing
            .as_deref()
            .and_then(|id| self.connections.connection(id))
            .cloned();
        if editing.is_some() && existing.is_none() {
            return;
        }
        let old_identity = existing
            .as_ref()
            .and_then(|record| record.identity_file.clone());
        let record = match existing {
            Some(mut record) => {
                record.name = name_text;
                record.host = host;
                record.user = user;
                record.port = port;
                record.group = group;
                record.identity_file = identity_file.clone();
                record
            }
            None => ConnectionRecord {
                id: self.connections.new_connection_id(),
                name: name_text,
                host,
                user,
                port,
                alias: None,
                identity_file: identity_file.clone(),
                group,
            },
        };
        let id = record.id.clone();
        match self
            .connections
            .connections
            .iter()
            .position(|known| known.id == id)
        {
            Some(at) => self.connections.connections[at] = record,
            None => self.connections.connections.push(record),
        }
        if let Err(problem) = self.save_connections() {
            self.flash(problem);
            return;
        }
        if old_identity.is_some() && old_identity != identity_file {
            forget_ssh_passphrase(id.clone());
        }
        self.close_form_dialog();
        self.flash(t!("connections-saved"));
    }

    /// 「新建/编辑分组」表单的主按钮。
    pub(in crate::app) fn submit_connection_group(&mut self) {
        let (editing, name_text, parent_id) = {
            let Some(dialog) = self.overlays.form_dialog.as_ref() else {
                return;
            };
            let FormKind::ConnectionGroup { editing } = &dialog.kind else {
                return;
            };
            (
                editing.clone(),
                dialog.name.text().trim().to_owned(),
                dialog.base.clone(),
            )
        };
        if name_text.is_empty() {
            self.flash(t!("connections-name-required"));
            return;
        }
        let parent = parent_id.filter(|id| self.connections.group(id).is_some());
        let existing = editing
            .as_deref()
            .and_then(|id| self.connections.group(id))
            .cloned();
        let mut created: Option<String> = None;
        match existing {
            Some(group) => {
                let id = group.id.clone();
                if group.parent != parent && !self.connections.move_group(&id, parent.as_deref()) {
                    self.flash(t!("connections-group-cycle"));
                    return;
                }
                if let Some(group) = self.connections.groups.iter_mut().find(|g| g.id == id) {
                    group.name = name_text;
                }
            }
            None if editing.is_some() => return,
            None => {
                let id = self.connections.new_group_id();
                self.connections.groups.push(ConnectionGroup {
                    id: id.clone(),
                    name: name_text,
                    parent,
                });
                created = Some(id);
            }
        }
        if let Err(problem) = self.save_connections() {
            self.flash(problem);
            return;
        }
        self.close_form_dialog();
        if let Some(id) = created {
            self.set_dialog_group(Some(&id));
        }
        self.flash(t!("connections-saved"));
    }

    /// 「从 SSH 配置导入」表单的主按钮：按编号或别名导入选中的主机。
    pub(in crate::app) fn submit_import_connections(&mut self) {
        let (chosen, candidates) = {
            let Some(dialog) = self.overlays.form_dialog.as_ref() else {
                return;
            };
            let FormKind::ImportConnections(import) = &dialog.kind else {
                return;
            };
            (
                dialog.name.text().trim().to_owned(),
                import.candidates.clone(),
            )
        };
        if candidates.is_empty() {
            return;
        }
        let mut selected: Vec<usize> = Vec::new();
        if chosen.is_empty() {
            selected.extend(0..candidates.len());
        } else {
            for token in chosen
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|token| !token.is_empty())
            {
                let index = match token.parse::<usize>() {
                    Ok(n) if (1..=candidates.len()).contains(&n) => n - 1,
                    _ => match candidates.iter().position(|c| c.alias == token) {
                        Some(index) => index,
                        None => {
                            self.flash(t!("connections-import-unknown", name = token));
                            return;
                        }
                    },
                };
                if !selected.contains(&index) {
                    selected.push(index);
                }
            }
        }
        let mut added = 0usize;
        for index in selected {
            let candidate = candidates[index].clone();
            if self
                .connections
                .connections
                .iter()
                .any(|record| record.alias.as_deref() == Some(candidate.alias.as_str()))
            {
                continue;
            }
            let id = self.connections.new_connection_id();
            self.connections.connections.push(ConnectionRecord {
                id,
                name: candidate.alias.clone(),
                host: candidate.host,
                user: candidate.user,
                port: candidate.port,
                alias: Some(candidate.alias),
                identity_file: None,
                group: None,
            });
            added += 1;
        }
        if added == 0 {
            self.flash(t!("connections-import-none-new"));
            return;
        }
        if let Err(problem) = self.save_connections() {
            self.flash(problem);
            return;
        }
        self.close_form_dialog();
        self.flash(t!("connections-imported", count = added));
    }

    /// 右键点在连接视图上：鼠标下的连接或分组对应的菜单目标（空白处为 `None`）。
    pub(in crate::app) fn connection_context_target(&self, x: f32, y: f32) -> Option<MenuTarget> {
        if y < self.panel_rect().y {
            return None;
        }
        let hit = self
            .connection_ui
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit)?;
        match hit {
            ConnectionHit::Open(id) => Some(MenuTarget::Connection(id.clone())),
            ConnectionHit::Toggle(id) => Some(MenuTarget::ConnectionGroup(id.clone())),
            _ => None,
        }
    }

    /// 连接、分组与分组选择器右键菜单的条目。
    pub(in crate::app) fn connection_menu_entries(&self, target: &MenuTarget) -> Vec<MenuEntry> {
        match target {
            MenuTarget::Connection(id) => {
                if self.connections.connection(id).is_none() {
                    return Vec::new();
                }
                vec![
                    MenuEntry::Item(MenuCommand::ConnectionOpen, true),
                    MenuEntry::Item(MenuCommand::ConnectionSftp, true),
                    MenuEntry::Item(MenuCommand::ConnectionEdit, true),
                    MenuEntry::Separator,
                    MenuEntry::Item(MenuCommand::ConnectionDelete, true),
                ]
            }
            MenuTarget::ConnectionGroup(id) => {
                if self.connections.group(id).is_none() {
                    return Vec::new();
                }
                vec![
                    MenuEntry::Item(MenuCommand::ConnectionNewInGroup, true),
                    MenuEntry::Item(MenuCommand::ConnectionNewSubgroup, true),
                    MenuEntry::Separator,
                    MenuEntry::Item(MenuCommand::ConnectionEditGroup, true),
                    MenuEntry::Item(MenuCommand::ConnectionDeleteGroup, true),
                ]
            }
            MenuTarget::ConnectionGroupPicker | MenuTarget::ConnectionGroupParentPicker => {
                let mut entries: Vec<MenuEntry> = self
                    .connection_ui
                    .picker_labels
                    .iter()
                    .enumerate()
                    .map(|(i, _)| MenuEntry::Item(MenuCommand::ConnectionGroupPick(i), true))
                    .collect();
                if matches!(target, MenuTarget::ConnectionGroupPicker) {
                    entries.push(MenuEntry::Separator);
                    entries.push(MenuEntry::Item(
                        MenuCommand::ConnectionGroupNewInPicker,
                        true,
                    ));
                }
                entries
            }
            _ => Vec::new(),
        }
    }

    /// 执行连接视图菜单里的命令。
    pub(in crate::app) fn run_connection_menu_command(
        &mut self,
        target: &MenuTarget,
        command: MenuCommand,
    ) {
        match target {
            MenuTarget::Connection(id) => match command {
                MenuCommand::ConnectionOpen => self.open_connection_terminal(id),
                MenuCommand::ConnectionSftp => self.open_connection_sftp(id),
                MenuCommand::ConnectionEdit => self.open_connection_dialog(Some(id), None),
                MenuCommand::ConnectionDelete => self.ask_delete_connection(id),
                _ => {}
            },
            MenuTarget::ConnectionGroup(id) => match command {
                MenuCommand::ConnectionNewInGroup => self.open_connection_dialog(None, Some(id)),
                MenuCommand::ConnectionNewSubgroup => {
                    self.open_connection_group_dialog(None, Some(id))
                }
                MenuCommand::ConnectionEditGroup => {
                    self.open_connection_group_dialog(Some(id), None)
                }
                MenuCommand::ConnectionDeleteGroup => self.ask_delete_connection_group(id),
                _ => {}
            },
            MenuTarget::ConnectionGroupPicker | MenuTarget::ConnectionGroupParentPicker => {
                match command {
                    MenuCommand::ConnectionGroupPick(i) => self.choose_connection_group(i),
                    MenuCommand::ConnectionGroupNewInPicker => {
                        self.new_connection_group_from_picker()
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// 删除连接前先确认：移出地址簿、删掉以连接标识保存的密码；已打开的终端不受影响。
    fn ask_delete_connection(&mut self, id: &str) {
        let Some(record) = self.connections.connection(id).cloned() else {
            return;
        };
        let title = t!("connections-delete-title", name = record.name.as_str());
        let detail = address_of(&record);
        let id = record.id.clone();
        self.show_confirm(&title, &detail, t!("connections-delete"), move |yes| {
            yes.then(|| UserEvent::ConnectionDelete(id.clone()))
        });
    }

    /// 删除分组前先确认：成员移到顶层，子分组也变成顶层分组。
    fn ask_delete_connection_group(&mut self, id: &str) {
        let Some(group) = self.connections.group(id).cloned() else {
            return;
        };
        let members = self
            .connections
            .connections
            .iter()
            .filter(|record| record.group.as_deref() == Some(id))
            .count();
        let children = self
            .connections
            .groups
            .iter()
            .filter(|group| group.parent.as_deref() == Some(id))
            .count();
        let title = t!("connections-group-delete-title", name = group.name);
        let detail = t!(
            "connections-group-delete-detail",
            connections = members,
            groups = children
        );
        let id = group.id.clone();
        self.show_confirm(&title, &detail, t!("connections-delete"), move |yes| {
            yes.then(|| UserEvent::ConnectionGroupDelete(id.clone()))
        });
    }

    /// 用户确认后删除连接。
    pub(in crate::app) fn confirm_delete_connection(&mut self, id: &str) {
        let Some(record) = self.connections.remove_connection(id) else {
            return;
        };
        crate::credentials::forget_ssh(&record.id);
        forget_ssh_passphrase(record.id.clone());
        if self
            .terminal_password
            .as_ref()
            .is_some_and(|pending| pending.connection == record.id)
        {
            self.terminal_password = None;
        }
        if self
            .terminal_passphrase
            .as_ref()
            .is_some_and(|pending| pending.connection == record.id)
        {
            self.terminal_passphrase = None;
        }
        if let Err(problem) = self.save_connections() {
            self.connection_ui.message = Some(problem);
            return;
        }
        self.connection_ui.message = Some(t!("connections-deleted", name = record.name).to_owned());
    }

    /// 用户确认后删除分组。
    pub(in crate::app) fn confirm_delete_connection_group(&mut self, id: &str) {
        if !self.connections.remove_group(id) {
            return;
        }
        self.connection_ui.collapsed.remove(id);
        if let Err(problem) = self.save_connections() {
            self.connection_ui.message = Some(problem);
            return;
        }
        self.connection_ui.message = Some(t!("connections-group-deleted").to_owned());
    }

    /// 在当前编辑器窗格为连接 `id` 新建一个 SSH 终端标签。
    fn open_connection_terminal(&mut self, id: &str) {
        self.ensure_connections_loaded();
        let Some(record) = self.connections.connection(id).cloned() else {
            return;
        };
        let Some(target) = connection_target(&record) else {
            self.flash(t!("connections-error-target"));
            return;
        };
        let cwd = winc_backend::virtual_path(&target, b"/")
            .into_os_string()
            .into_encoded_bytes();
        if !self.terminal_enabled() {
            self.flash(t!("terminal-module-disabled"));
            return;
        }
        let args = connection_ssh_args(&record);
        let mut env: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        // 给这个终端的 `ssh` 一个只属于它的 askpass 端点：密码、口令和主机密钥的询问都经
        // 本窗口的询问表单答复，不再在终端里直接输入（见 `poll_terminal_questions`）。
        if let Some(proxy) = self.link.proxy.clone() {
            let asker = self.terminal_asker_next;
            let questions = self.terminal_questions.0.clone();
            let connection = record.id.clone();
            if let Some(listener) = Listener::bind(false, move |question| {
                let _ = questions.send(TerminalQuestion { asker, question });
                let _ = proxy.send_event(UserEvent::TerminalQuestion);
            }) && let Some(askpass) = listener.askpass()
            {
                env.push((
                    b"SSH_ASKPASS".to_vec(),
                    os_bytes(askpass.program.as_os_str()),
                ));
                env.push((b"SSH_ASKPASS_REQUIRE".to_vec(), b"force".to_vec()));
                env.push((
                    ASKPASS_ENDPOINT.as_bytes().to_vec(),
                    os_bytes(askpass.endpoint.as_os_str()),
                ));
                self.terminal_asker_next += 1;
                self.terminal_askers.insert(asker, connection);
                self.terminal_askpass.push(listener);
            }
        }
        self.new_editor_terminal_ssh(cwd, args, record.name.clone(), env);
    }

    /// 处理连接终端的 `ssh` 送来的输入请求：先试保存的登录密码，其余交给询问表单。
    pub(in crate::app) fn poll_terminal_questions(&mut self) {
        while let Ok(item) = self.terminal_questions.1.try_recv() {
            if self.terminal_declined.contains(&item.asker) {
                continue;
            }
            self.open_terminal_question(item);
        }
    }

    fn open_terminal_question(&mut self, item: TerminalQuestion) {
        let TerminalQuestion {
            asker,
            mut question,
        } = item;
        let mut identity_matched = false;
        if let Prompt::Passphrase { key } = &question.prompt {
            // 再次询问口令：之前勾选「记住密码」的答复被拒绝了，不再保存。
            if self
                .terminal_passphrase
                .as_ref()
                .is_some_and(|pending| pending.asker == asker)
            {
                self.terminal_passphrase = None;
            }
            if let Some(connection) = self.terminal_askers.get(&asker).cloned()
                && let Some(expected) = self
                    .connections
                    .connection(&connection)
                    .and_then(|record| record.identity_file.clone())
                && same_identity(key, &expected)
            {
                identity_matched = true;
                if self.terminal_passphrase_filled.contains(&asker) {
                    // 已保存的口令只自动填一次：再次询问说明它不对，删掉以后交给用户。
                    crate::credentials::forget_ssh_passphrase(&connection);
                } else if let Some(saved) = crate::credentials::find_ssh_passphrase(&connection) {
                    self.terminal_passphrase_filled.insert(asker);
                    let _ = question.reply.send(saved);
                    return;
                }
            }
        }
        if let Prompt::SshPassword { account, host } = &question.prompt {
            let login = format!("{account}@{host}");
            // 再次询问登录密码：之前勾选「记住密码」的答复被服务器拒绝了，不再保存。
            if self
                .terminal_password
                .as_ref()
                .is_some_and(|pending| pending.asker == asker)
            {
                self.terminal_password = None;
            }
            // 已保存的密码只自动填一次：再次询问说明服务器拒绝了它，删掉以后交给用户。
            if let Some(connection) = self.terminal_askers.get(&asker).cloned() {
                if self.terminal_filled.contains(&asker) {
                    crate::credentials::forget_ssh(&connection);
                } else if let Some(saved) =
                    saved_terminal_password(&self.connections, &connection, &login)
                {
                    self.terminal_filled.insert(asker);
                    let _ = question.reply.send(saved);
                    return;
                }
            }
        }
        let remembers = match question.prompt {
            Prompt::SshPassword { .. } => true,
            Prompt::Passphrase { .. } => identity_matched,
            _ => false,
        };
        if remembers && crate::credentials::available() {
            question.remember = Some(Arc::new(AtomicBool::new(false)));
        }
        self.open_question(Asker::Terminal(asker), question);
    }

    /// 用户在连接终端的密码询问中答复了：勾选了「记住密码」时先记下，稍后确认登录成功再保存。
    pub(in crate::app) fn keep_terminal_password(
        &mut self,
        asker: u64,
        login: String,
        password: &str,
        chosen: bool,
    ) {
        let Some(connection) = self.terminal_askers.get(&asker).cloned() else {
            return;
        };
        if !chosen {
            if self
                .terminal_password
                .as_ref()
                .is_some_and(|pending| pending.asker == asker)
            {
                self.terminal_password = None;
            }
            return;
        }
        let ticket = self.terminal_password_ticket;
        self.terminal_password_ticket += 1;
        self.terminal_password = Some(TerminalPassword {
            ticket,
            asker,
            connection,
            login,
            password: password.to_owned(),
        });
        self.spawn_blocking_then(UserEvent::TerminalPasswordSettled(ticket), || {
            std::thread::sleep(TERMINAL_PASSWORD_WAIT);
        });
    }

    /// 用户在连接私钥的口令询问中答复了：勾选了「记住密码」时先记下，稍后确认口令正确再保存。
    pub(in crate::app) fn keep_terminal_passphrase(
        &mut self,
        asker: u64,
        passphrase: &str,
        chosen: bool,
    ) {
        let Some(connection) = self.terminal_askers.get(&asker).cloned() else {
            return;
        };
        if !chosen {
            if self
                .terminal_passphrase
                .as_ref()
                .is_some_and(|pending| pending.asker == asker)
            {
                self.terminal_passphrase = None;
            }
            return;
        }
        let ticket = self.terminal_password_ticket;
        self.terminal_password_ticket += 1;
        self.terminal_passphrase = Some(TerminalPassphrase {
            ticket,
            asker,
            connection,
            passphrase: passphrase.to_owned(),
        });
        self.spawn_blocking_then(UserEvent::TerminalPasswordSettled(ticket), || {
            std::thread::sleep(TERMINAL_PASSWORD_WAIT);
        });
    }

    /// 等待时限到了：没有被之后的再次询问取消的终端密码，现在确认登录成功并保存。
    pub(in crate::app) fn settle_terminal_password(&mut self, ticket: u64) {
        let Some(pending) = self
            .terminal_password
            .take_if(|pending| pending.ticket == ticket)
        else {
            if let Some(pending) = self
                .terminal_passphrase
                .take_if(|pending| pending.ticket == ticket)
            {
                self.terminal_passphrase_filled.remove(&pending.asker);
                save_terminal_passphrase(pending.connection, pending.passphrase);
            }
            return;
        };
        self.terminal_filled.remove(&pending.asker);
        save_terminal_password(pending.connection, pending.login, pending.password);
    }
}

/// 从连接记录得到终端虚拟路径用的目标：导入的别名能作目标时用别名，否则用保存的地址。
fn connection_target(record: &ConnectionRecord) -> Option<Target> {
    if let Some(alias) = record.alias.as_deref()
        && let Some(target) = Target::new(alias)
    {
        return Some(target);
    }
    Target::with_port(&format!("{}@{}", record.user, record.host), record.port)
}

/// 为保存的连接运行 `ssh` 的参数。
///
/// 导入的连接保留原别名作 `ssh` 的主机参数，以继续匹配 `~/.ssh/config` 里的 `Host` 段
/// （`ProxyJump`、`IdentityFile` 等），命令行上的 `HostName`、`User` 和 `-p` 用保存的值覆盖地址。
/// 密码不放在参数里，`ssh` 在终端中自行询问。
pub(crate) fn connection_ssh_args(record: &ConnectionRecord) -> Vec<String> {
    let mut args: Vec<String> = ["-t", "-o", "RemoteCommand=none"].map(str::to_owned).into();
    let destination = match record.alias.as_deref().filter(|alias| !alias.is_empty()) {
        Some(alias) => {
            args.extend(["-o".to_owned(), format!("HostName={}", record.host)]);
            args.extend(["-o".to_owned(), format!("User={}", record.user)]);
            alias.to_owned()
        }
        None => format!("{}@{}", record.user, record.host),
    };
    if let Some(port) = record.port {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    args.extend(identity_file_args(record));
    args.extend([destination, "--".to_owned(), "exec $SHELL -l".to_owned()]);
    args
}

/// 深度优先列出分组 `(id, 名称, 深度)`；`exclude` 及其后代不列出。
fn ordered_groups(
    groups: &[ConnectionGroup],
    exclude: Option<&str>,
) -> Vec<(String, String, usize)> {
    let mut excluded: HashSet<String> = HashSet::new();
    if let Some(root) = exclude {
        excluded.insert(root.to_owned());
        loop {
            let before = excluded.len();
            for group in groups {
                if group
                    .parent
                    .as_deref()
                    .is_some_and(|parent| excluded.contains(parent))
                {
                    excluded.insert(group.id.clone());
                }
            }
            if excluded.len() == before {
                break;
            }
        }
    }
    fn walk(
        groups: &[ConnectionGroup],
        parent: Option<&str>,
        depth: usize,
        excluded: &HashSet<String>,
        seen: &mut HashSet<String>,
        out: &mut Vec<(String, String, usize)>,
    ) {
        for group in groups {
            let known_parent = group
                .parent
                .as_deref()
                .filter(|parent| groups.iter().any(|known| known.id == *parent));
            let matches = match parent {
                Some(parent) => group.parent.as_deref() == Some(parent),
                None => known_parent.is_none(),
            };
            if !matches || excluded.contains(&group.id) || !seen.insert(group.id.clone()) {
                continue;
            }
            out.push((group.id.clone(), group.name.clone(), depth));
            walk(groups, Some(&group.id), depth + 1, excluded, seen, out);
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk(groups, None, 0, &excluded, &mut seen, &mut out);
    out
}

/// 找连接 `connection` 已保存的登录密码：按连接稳定 ID 索引；旧版按目标字符串保存的也读。
fn saved_terminal_password(
    connections: &Connections,
    connection: &str,
    login: &str,
) -> Option<String> {
    let record = connections.connection(connection)?;
    let mut keys = vec![connection.to_owned()];
    let legacy = address_of(record);
    if legacy != connection {
        keys.push(legacy);
    }
    keys.iter()
        .filter_map(|key| crate::credentials::find_ssh(key))
        .find(|saved| saved.username == login)
        .map(|saved| saved.password)
}

/// 在后台线程把终端登录密码按连接 ID 保存到系统凭据管理器。
fn save_terminal_password(connection: String, login: String, password: String) {
    let _ = std::thread::Builder::new()
        .name("winc-credentials".into())
        .spawn(move || {
            crate::credentials::save_ssh(&connection, &login, &password);
        });
}

/// 在后台线程把连接私钥口令按连接 ID 保存到系统凭据管理器。
fn save_terminal_passphrase(connection: String, passphrase: String) {
    let _ = std::thread::Builder::new()
        .name("winc-credentials".into())
        .spawn(move || {
            crate::credentials::save_ssh_passphrase(&connection, &passphrase);
        });
}

/// 在后台线程删除连接保存的私钥口令。
pub(crate) fn forget_ssh_passphrase(connection: String) {
    let _ = std::thread::Builder::new()
        .name("winc-credentials".into())
        .spawn(move || {
            crate::credentials::forget_ssh_passphrase(&connection);
        });
}

/// 路径、环境变量按原样的字节传给终端辅助进程。
#[cfg(unix)]
fn os_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn os_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    s.to_string_lossy().into_owned().into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(alias: Option<&str>, host: &str, user: &str, port: Option<u16>) -> ConnectionRecord {
        ConnectionRecord {
            id: "c1".to_owned(),
            name: "测试".to_owned(),
            host: host.to_owned(),
            user: user.to_owned(),
            port,
            alias: alias.map(str::to_owned),
            identity_file: None,
            group: None,
        }
    }

    #[test]
    fn address_accepts_user_host_and_port() {
        assert_eq!(
            parse_address("ops01@192.168.222.132"),
            Some(("ops01".to_owned(), "192.168.222.132".to_owned(), None))
        );
        assert_eq!(
            parse_address("ops01@192.168.222.132:2222"),
            Some(("ops01".to_owned(), "192.168.222.132".to_owned(), Some(2222)))
        );
        assert_eq!(parse_address("ops01"), None);
        assert_eq!(parse_address("@host"), None);
        assert_eq!(parse_address("ops01@host:notaport"), None);
    }

    #[test]
    fn ssh_config_imports_concrete_hosts_and_keeps_first_values() {
        let text = "\
Host web
  HostName 10.0.0.5
  User deploy
  Port 2222
Host db
  HostName 10.0.0.6
Host *.example.com
  User nobody
Host web other
  HostName ignored
";
        let candidates = parse_ssh_config(text, "fallback");
        // `Host web other` 的两个别名各自成为候选；重复的 `web` 仍用第一次出现的段。
        assert_eq!(candidates.len(), 3);
        assert_eq!(
            candidates[0],
            ImportCandidate {
                alias: "web".to_owned(),
                host: "10.0.0.5".to_owned(),
                user: "deploy".to_owned(),
                port: Some(2222),
            }
        );
        assert_eq!(
            candidates[1],
            ImportCandidate {
                alias: "db".to_owned(),
                host: "10.0.0.6".to_owned(),
                user: "fallback".to_owned(),
                port: None,
            }
        );
        assert_eq!(candidates[2].alias, "other");
        assert_eq!(candidates[2].host, "ignored");
    }

    #[test]
    fn imported_alias_keeps_its_ssh_config_match_while_address_is_overridden() {
        let args = connection_ssh_args(&record(Some("web"), "10.0.0.99", "deploy", Some(2200)));
        assert_eq!(
            args,
            vec![
                "-t",
                "-o",
                "RemoteCommand=none",
                "-o",
                "HostName=10.0.0.99",
                "-o",
                "User=deploy",
                "-p",
                "2200",
                "web",
                "--",
                "exec $SHELL -l",
            ]
        );
        assert!(
            connection_ssh_args(&record(None, "10.0.0.5", "deploy", Some(22)))
                .contains(&"deploy@10.0.0.5".to_owned())
        );
    }

    #[test]
    fn target_prefers_the_alias_and_falls_back_to_the_saved_address() {
        assert_eq!(
            connection_target(&record(Some("web"), "10.0.0.99", "deploy", Some(2200)))
                .as_ref()
                .map(Target::as_str),
            Some("web")
        );
        assert_eq!(
            connection_target(&record(None, "10.0.0.99", "deploy", Some(2200)))
                .as_ref()
                .map(Target::as_str),
            Some("deploy@10.0.0.99:2200")
        );
    }

    #[test]
    fn identity_file_validation_accepts_absolute_and_home_paths() {
        let dir = std::env::temp_dir();
        let path = dir.join("winc-identity-validation.txt");
        std::fs::write(&path, "not a real key").unwrap();
        let text = path.to_string_lossy().into_owned();
        assert_eq!(identity_file_problem(""), None);
        assert!(identity_file_problem("id_ed25519").is_some());
        assert!(identity_file_problem(&format!("{text}-missing")).is_some());
        assert!(identity_file_problem(&dir.to_string_lossy()).is_some());
        assert_eq!(identity_file_problem(&text), None);
        assert!(identity_file_problem("~/definitely-missing-winc-key").is_some());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn identity_file_adds_identity_flag_and_identities_only() {
        let mut c = record(None, "10.0.0.5", "deploy", None);
        c.identity_file = Some("~/keys/id_ed25519".to_owned());
        let expected = expand_identity_file("~/keys/id_ed25519").unwrap();
        let args = connection_ssh_args(&c);
        let pos = args.iter().position(|a| a == "-i").expect("identity flag");
        assert_eq!(std::path::Path::new(&args[pos + 1]), expected.as_path());
        assert_eq!(args.get(pos + 2).map(String::as_str), Some("-o"));
        assert_eq!(
            args.get(pos + 3).map(String::as_str),
            Some("IdentitiesOnly=yes")
        );
        assert_eq!(
            args.get(pos + 4).map(String::as_str),
            Some("deploy@10.0.0.5")
        );
        let plain = record(None, "10.0.0.5", "deploy", None);
        assert!(!connection_ssh_args(&plain).iter().any(|a| a == "-i"));
        assert!(
            !connection_ssh_args(&plain)
                .iter()
                .any(|a| a == "IdentitiesOnly=yes")
        );
    }

    #[test]
    fn passphrase_prompt_matches_its_identity_file() {
        let dir = std::env::temp_dir();
        let path = dir.join("winc-identity-match.txt");
        std::fs::write(&path, "x").unwrap();
        let text = path.to_string_lossy().into_owned();
        assert!(same_identity(&text, &text));
        let other = dir.join("winc-identity-other.txt");
        assert!(!same_identity(&other.to_string_lossy(), &text));
        let _ = std::fs::remove_file(&path);
    }
}
