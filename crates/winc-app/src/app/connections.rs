//! 连接地址簿：侧栏「连接」视图、保存的 SSH 连接与分组、从 `~/.ssh/config` 导入。
//!
//! 地址簿的数据是 [`winc_config::connections::Connections`]，用户级、跨工作区和窗口共用。
//! 这里只管本窗口的界面状态和操作：折叠了哪些分组、每帧画出的点击区域，以及打开和提交表单。
//! 单击一条连接就在当前编辑器窗格新建一个 SSH 终端标签；每次打开都另起一个终端。

use std::collections::HashSet;

use winc_backend::Target;
use winc_config::connections::{ConnectionGroup, ConnectionRecord, Connections};
use winc_i18n::t;

use crate::app::git::form::FormKind;
use crate::app::{App, Focus, TextField};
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
    EditConnection(String),
    DeleteConnection(String),
    EditGroup(String),
    DeleteGroup(String),
}

/// 本窗口「连接」视图的状态。
#[derive(Default)]
pub(crate) struct ConnectionUi {
    /// 绘制时记下的点击区域；按绘制顺序，后画的在上面。
    pub(crate) hits: Vec<(Rect, ConnectionHit)>,
    /// 折叠起来的分组。
    pub(crate) collapsed: HashSet<String>,
    /// 上一次操作的结果提示。
    pub(crate) message: Option<String>,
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

/// 返回用户的 `~/.ssh/config` 路径。
fn ssh_config_path() -> Option<std::path::PathBuf> {
    let home = crate::app::workspace::picker::home_dir()?;
    Some(home.join(".ssh").join("config"))
}

/// 读取并解析 `~/.ssh/config` 中可导入的具体主机。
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
    /// 切到侧栏的「连接」视图。
    pub(in crate::app) fn show_connections(&mut self) {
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
            ConnectionHit::New => self.open_connection_dialog(None),
            ConnectionHit::NewGroup => self.open_connection_group_dialog(None),
            ConnectionHit::Import => self.open_import_connections_dialog(),
            ConnectionHit::Toggle(id) => {
                if !self.connection_ui.collapsed.remove(&id) {
                    self.connection_ui.collapsed.insert(id);
                }
            }
            ConnectionHit::Open(id) => self.open_connection_terminal(&id),
            ConnectionHit::EditConnection(id) => self.open_connection_dialog(Some(&id)),
            ConnectionHit::DeleteConnection(id) => self.delete_connection(&id),
            ConnectionHit::EditGroup(id) => self.open_connection_group_dialog(Some(&id)),
            ConnectionHit::DeleteGroup(id) => self.delete_connection_group(&id),
        }
        self.request_redraw();
        true
    }

    /// 打开新建（`editing` 为 `None`）或编辑连接的对话框。
    fn open_connection_dialog(&mut self, editing: Option<&str>) {
        let record = editing
            .and_then(|id| self.connections.connection(id))
            .cloned();
        if editing.is_some() && record.is_none() {
            return;
        }
        let editing = record.as_ref().map(|record| record.id.clone());
        let (name_text, address, group) = match &record {
            Some(record) => (
                record.name.clone(),
                address_of(record),
                record
                    .group
                    .as_deref()
                    .and_then(|id| self.connections.group(id))
                    .map(|group| group.name.clone())
                    .unwrap_or_default(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        let mut name = TextField::default();
        name.set_text(&name_text);
        self.show_form_dialog(FormKind::Connection { editing }, name, DialogPart::Branch);
        if let Some(dialog) = self.overlays.form_dialog.as_mut() {
            dialog.second.set_text(&address);
            dialog.third.set_text(&group);
        }
        self.request_redraw();
    }

    /// 打开新建（`editing` 为 `None`）或编辑分组的对话框。
    fn open_connection_group_dialog(&mut self, editing: Option<&str>) {
        let group = editing.and_then(|id| self.connections.group(id)).cloned();
        if editing.is_some() && group.is_none() {
            return;
        }
        let editing = group.as_ref().map(|group| group.id.clone());
        let (name_text, parent) = match &group {
            Some(group) => (
                group.name.clone(),
                group
                    .parent
                    .as_deref()
                    .and_then(|id| self.connections.group(id))
                    .map(|parent| parent.name.clone())
                    .unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        let mut name = TextField::default();
        name.set_text(&name_text);
        self.show_form_dialog(
            FormKind::ConnectionGroup { editing },
            name,
            DialogPart::Branch,
        );
        if let Some(dialog) = self.overlays.form_dialog.as_mut() {
            dialog.second.set_text(&parent);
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

    /// 保存连接地址簿；失败时返回提示文字。
    fn save_connections(&mut self) -> Result<(), String> {
        let path = Connections::path().ok_or_else(|| t!("connections-error-path").to_owned())?;
        self.connections
            .save_to(&path)
            .map_err(|error| t!("connections-error-save", error = error.to_string()).to_owned())
    }

    /// 「新建/编辑连接」表单的主按钮。
    pub(in crate::app) fn submit_connection(&mut self) {
        let (editing, name_text, address, group_name) = {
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
        let group = match group_name.is_empty() {
            true => None,
            false => match self
                .connections
                .groups
                .iter()
                .find(|group| group.name == group_name)
            {
                Some(group) => Some(group.id.clone()),
                None => {
                    self.flash(t!("connections-group-missing", name = group_name));
                    return;
                }
            },
        };
        let existing = editing
            .as_deref()
            .and_then(|id| self.connections.connection(id))
            .cloned();
        if editing.is_some() && existing.is_none() {
            return;
        }
        let record = match existing {
            Some(mut record) => {
                record.name = name_text;
                record.host = host;
                record.user = user;
                record.port = port;
                record.group = group;
                record
            }
            None => ConnectionRecord {
                id: self.connections.new_connection_id(),
                name: name_text,
                host,
                user,
                port,
                alias: None,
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
        self.close_form_dialog();
        self.flash(t!("connections-saved"));
    }

    /// 「新建/编辑分组」表单的主按钮。
    pub(in crate::app) fn submit_connection_group(&mut self) {
        let (editing, name_text, parent_name) = {
            let Some(dialog) = self.overlays.form_dialog.as_ref() else {
                return;
            };
            let FormKind::ConnectionGroup { editing } = &dialog.kind else {
                return;
            };
            (
                editing.clone(),
                dialog.name.text().trim().to_owned(),
                dialog.second.text().trim().to_owned(),
            )
        };
        if name_text.is_empty() {
            self.flash(t!("connections-name-required"));
            return;
        }
        let parent = match parent_name.is_empty() {
            true => None,
            false => match self
                .connections
                .groups
                .iter()
                .find(|group| group.name == parent_name)
            {
                Some(group) => Some(group.id.clone()),
                None => {
                    self.flash(t!("connections-group-missing", name = parent_name));
                    return;
                }
            },
        };
        let existing = editing
            .as_deref()
            .and_then(|id| self.connections.group(id))
            .cloned();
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
                    id,
                    name: name_text,
                    parent,
                });
            }
        }
        if let Err(problem) = self.save_connections() {
            self.flash(problem);
            return;
        }
        self.close_form_dialog();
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

    /// 删除连接：移出地址簿、删掉以连接标识保存的密码；已打开的终端不受影响。
    fn delete_connection(&mut self, id: &str) {
        let Some(record) = self.connections.remove_connection(id) else {
            return;
        };
        crate::credentials::forget_ssh(&record.id);
        if let Err(problem) = self.save_connections() {
            self.connection_ui.message = Some(problem);
            return;
        }
        self.connection_ui.message = Some(t!("connections-deleted", name = record.name).to_owned());
    }

    /// 删除分组：成员移到顶层，子分组也变成顶层分组。
    fn delete_connection_group(&mut self, id: &str) {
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
        let args = connection_ssh_args(&record);
        self.new_editor_terminal_ssh(cwd, args, record.name.clone());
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
    args.extend([destination, "--".to_owned(), "exec $SHELL -l".to_owned()]);
    args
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
}
