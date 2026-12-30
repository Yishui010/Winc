//! 标准 SFTP 双栏面板：每个标签一个工作线程，独占一条 `ssh -T -s ... sftp` 会话。
//!
//! 面板状态在 UI 线程；文件读写和远程目录列表都在工作线程里做，结果通过 [`SftpEvent`]
//! 送回（`UserEvent::Sftp` 唤醒窗口）。密码、口令和主机密钥的询问仍交给窗口的询问表单
//! （与连接终端共用 askpass 机制，见 `app::connections`）。

#![allow(
    clippy::disallowed_methods,
    reason = "只访问本机：SFTP 面板的本地栏与本地临时文件"
)]

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use cpui_render::Rect;
use winc_backend::sftp::{P_CREAT, P_READ, P_TRUNC, P_WRITE, SftpSession};
use winc_config::connections::ConnectionRecord;
use winc_editor::DocumentId;
use winc_editor::git::ASKPASS_ENDPOINT;
use winc_i18n::t;

use super::connections::TerminalQuestion;
use super::{App, TextField, UserEvent};
use crate::app::git::form::FormKind;
use crate::askpass::Listener;
use crate::layout::DialogPart;

/// 每次读写的字节数。
const CHUNK: usize = 64 * 1024;

/// 列表里的一项（本地与远程共用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SftpEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// 一次传输的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskState {
    Running,
    Cancelling,
    Done,
    Failed,
    Cancelled,
}

/// 底部传输进度条里的一项。
pub(crate) struct SftpTask {
    pub id: u64,
    pub upload: bool,
    pub name: String,
    pub total: u64,
    pub done: u64,
    pub state: TaskState,
    pub error: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

/// 等待面板内确认栏确认的操作。
pub(crate) enum SftpAction {
    Upload {
        paths: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        names: Vec<String>,
        remote_dir: String,
        local_dir: PathBuf,
    },
    Delete {
        names: Vec<String>,
    },
}

pub(crate) struct SftpConfirm {
    pub message: String,
    pub label: String,
    pub action: SftpAction,
}

/// 面板按键与背景反馈记录下的点击区域。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SftpHit {
    LocalUp,
    LocalRefresh,
    LocalUpload,
    RemoteUp,
    RemoteRefresh,
    RemoteMkdir,
    RemoteRename,
    RemoteDelete,
    RemoteDownload,
    LocalRow(usize),
    RemoteRow(usize),
    LocalCheck(usize),
    RemoteCheck(usize),
    TaskCancel(u64),
    ConfirmYes,
    ConfirmNo,
}

/// 面板发给工作线程的请求。
pub(crate) enum SftpCommand {
    List {
        path: String,
    },
    Upload {
        jobs: Vec<UploadJob>,
        remote_dir: String,
    },
    Download {
        jobs: Vec<DownloadJob>,
        remote_dir: String,
        local_dir: PathBuf,
    },
    Mkdir {
        parent: String,
        name: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Delete {
        names: Vec<String>,
    },
}

pub(crate) struct UploadJob {
    pub id: u64,
    pub path: PathBuf,
    pub cancel: Arc<AtomicBool>,
}

pub(crate) struct DownloadJob {
    pub id: u64,
    pub name: String,
    pub cancel: Arc<AtomicBool>,
}

/// 工作线程送回的事件。
pub(crate) enum SftpEventKind {
    Connected {
        home: String,
    },
    Listed {
        path: String,
        entries: Vec<SftpEntry>,
    },
    ListError {
        message: String,
    },
    Progress {
        task: u64,
        done: u64,
        total: u64,
    },
    TaskEnd {
        task: u64,
        state: TaskState,
        error: Option<String>,
    },
    FolderMade {
        parent: String,
        error: Option<String>,
    },
    Renamed {
        error: Option<String>,
    },
    Deleted {
        error: Option<String>,
    },
    Closed(String),
}

pub(crate) struct SftpEvent {
    pub tab: DocumentId,
    pub kind: SftpEventKind,
}

/// 一个 SFTP 标签的全部界面状态。
pub(crate) struct SftpTab {
    pub local_dir: PathBuf,
    pub remote_dir: String,
    pub local_entries: Vec<SftpEntry>,
    pub remote_entries: Vec<SftpEntry>,
    pub local_sel: HashSet<String>,
    pub remote_sel: HashSet<String>,
    pub message: Option<String>,
    pub connected: bool,
    pub tasks: Vec<SftpTask>,
    pub next_task: u64,
    pub confirm: Option<SftpConfirm>,
    /// 每帧绘制时记下的点击区域，点击按它分派。
    pub hits: Vec<(Rect, SftpHit)>,
    pub commands: Sender<SftpCommand>,
}

/// 本窗口所有 SFTP 标签与后台反馈通道。
pub(crate) struct SftpState {
    pub tabs: HashMap<DocumentId, SftpTab>,
    pub events: (Sender<SftpEvent>, Receiver<SftpEvent>),
}

impl Default for SftpState {
    fn default() -> Self {
        Self {
            tabs: HashMap::new(),
            events: mpsc::channel(),
        }
    }
}

/// 为保存的连接运行 `ssh -s` 的参数：地址覆盖与终端相同，只是请求子系统 `sftp`。
fn sftp_ssh_args(record: &ConnectionRecord) -> Vec<String> {
    let mut args: Vec<String> = ["-T", "-s"].map(str::to_owned).into();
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
    args.extend(super::connections::identity_file_args(record));
    args.extend([destination, "sftp".to_owned()]);
    args
}

impl App {
    /// 右键菜单「打开 SFTP」：在主编辑区新建一个 SFTP 双栏面板标签。
    pub(in crate::app) fn open_connection_sftp(&mut self, id: &str) {
        self.ensure_connections_loaded();
        let Some(record) = self.connections.connection(id).cloned() else {
            return;
        };
        let Some(program) = winc_backend::sftp::system_ssh() else {
            self.flash(t!("sftp-no-ssh"));
            return;
        };
        let mut env: Vec<(OsString, OsString)> = Vec::new();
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
                    OsString::from("SSH_ASKPASS"),
                    askpass.program.into_os_string(),
                ));
                env.push((
                    OsString::from("SSH_ASKPASS_REQUIRE"),
                    OsString::from("force"),
                ));
                env.push((OsString::from(ASKPASS_ENDPOINT), askpass.endpoint));
                self.terminal_asker_next += 1;
                self.terminal_askers.insert(asker, connection);
                self.terminal_askpass.push(listener);
            }
        }
        let args: Vec<OsString> = sftp_ssh_args(&record)
            .into_iter()
            .map(OsString::from)
            .collect();
        let local_dir = self.sftp_local_root();
        let title = format!("SFTP · {}", record.name);
        self.make_room_for_editor();
        let index = self.editor.new_sftp(&title);
        let doc = self.editor.documents[index].id;
        let (commands, queue) = mpsc::channel();
        let events = self.sftp.events.0.clone();
        let redraw = self.link.proxy.clone();
        std::thread::spawn(move || sftp_worker(doc, program, args, env, queue, events, redraw));
        let local_entries = list_local(&local_dir).unwrap_or_default();
        self.sftp.tabs.insert(
            doc,
            SftpTab {
                local_dir,
                remote_dir: String::new(),
                local_entries,
                remote_entries: Vec::new(),
                local_sel: HashSet::new(),
                remote_sel: HashSet::new(),
                message: None,
                connected: false,
                tasks: Vec::new(),
                next_task: 1,
                confirm: None,
                hits: Vec::new(),
                commands,
            },
        );
        self.relayout();
        self.request_redraw();
    }

    /// 当前打开目录或用户主目录：SFTP 面板本地栏的起始位置。
    fn sftp_local_root(&self) -> PathBuf {
        self.editor
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
            .or_else(crate::app::workspace::picker::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// 处理 SFTP 工作线程送回的事件。
    pub(in crate::app) fn poll_sftp(&mut self) {
        let mut refresh_local: Vec<DocumentId> = Vec::new();
        let mut refresh_remote: Vec<DocumentId> = Vec::new();
        while let Ok(event) = self.sftp.events.1.try_recv() {
            let SftpEvent { tab: doc, kind } = event;
            let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
                continue;
            };
            match kind {
                SftpEventKind::Connected { home } => {
                    tab.connected = true;
                    tab.remote_dir = home.clone();
                    let _ = tab.commands.send(SftpCommand::List { path: home });
                }
                SftpEventKind::Listed { path, mut entries } => {
                    sort_entries(&mut entries);
                    if tab.remote_dir != path {
                        tab.remote_sel.clear();
                    }
                    tab.remote_dir = path;
                    tab.remote_entries = entries;
                    let entries = &tab.remote_entries;
                    tab.remote_sel
                        .retain(|name| entries.iter().any(|entry| &entry.name == name));
                    tab.message = None;
                }
                SftpEventKind::ListError { message } => tab.message = Some(message),
                SftpEventKind::Progress { task, done, total } => {
                    if let Some(item) = tab.tasks.iter_mut().find(|item| item.id == task) {
                        item.done = done;
                        if total > 0 {
                            item.total = total;
                        }
                    }
                }
                SftpEventKind::TaskEnd { task, state, error } => {
                    let mut uploaded = false;
                    let mut downloaded = false;
                    if let Some(item) = tab.tasks.iter_mut().find(|item| item.id == task) {
                        item.state = state;
                        item.error = error;
                        if state == TaskState::Done {
                            item.done = item.total;
                            if item.upload {
                                uploaded = true;
                            } else {
                                downloaded = true;
                            }
                        }
                    }
                    if uploaded {
                        refresh_remote.push(doc);
                    }
                    if downloaded {
                        refresh_local.push(doc);
                    }
                }
                SftpEventKind::FolderMade { parent, error } => match error {
                    Some(message) => tab.message = Some(message),
                    None => {
                        let _ = tab.commands.send(SftpCommand::List { path: parent });
                    }
                },
                SftpEventKind::Renamed { error } | SftpEventKind::Deleted { error } => {
                    match error {
                        Some(message) => tab.message = Some(message),
                        None => {
                            let path = tab.remote_dir.clone();
                            let _ = tab.commands.send(SftpCommand::List { path });
                        }
                    }
                }
                SftpEventKind::Closed(message) => {
                    tab.connected = false;
                    tab.message = Some(message);
                }
            }
        }
        for doc in refresh_remote {
            if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
                let path = tab.remote_dir.clone();
                let _ = tab.commands.send(SftpCommand::List { path });
            }
        }
        for doc in refresh_local {
            self.sftp_local_list(doc, None);
        }
        self.prune_sftp();
        self.request_redraw();
    }

    /// 标签页已经关闭的 SFTP 面板：丢掉状态，工作线程随请求通道关闭而退出、结束 ssh 进程。
    fn prune_sftp(&mut self) {
        let gone: Vec<DocumentId> = self
            .sftp
            .tabs
            .keys()
            .filter(|id| self.editor.index_of(**id).is_none())
            .copied()
            .collect();
        for id in gone {
            self.sftp.tabs.remove(&id);
        }
    }

    /// 当前标签是 SFTP 面板时返回它的文档 ID。
    pub(in crate::app) fn active_sftp(&self) -> Option<DocumentId> {
        let doc = self.editor.active()?;
        (doc.sftp && self.sftp.tabs.contains_key(&doc.id)).then_some(doc.id)
    }

    /// 点击 SFTP 面板：按上一帧记下的区域分派。
    pub(in crate::app) fn click_sftp(&mut self, x: f32, y: f32) {
        let Some(doc) = self.active_sftp() else {
            return;
        };
        self.set_focus(super::Focus::Editor);
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        let hit = tab
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit.clone());
        let Some(hit) = hit else { return };
        match hit {
            SftpHit::LocalUp => {
                if let Some(tab) = self.sftp.tabs.get(&doc)
                    && let Some(parent) = tab.local_dir.parent().map(Path::to_path_buf)
                {
                    self.sftp_local_list(doc, Some(parent));
                }
            }
            SftpHit::LocalRefresh => self.sftp_local_list(doc, None),
            SftpHit::LocalUpload => self.sftp_start_upload(doc),
            SftpHit::RemoteUp => {
                if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
                    let path = remote_parent(&tab.remote_dir);
                    let _ = tab.commands.send(SftpCommand::List { path });
                }
            }
            SftpHit::RemoteRefresh => self.sftp_remote_refresh(doc),
            SftpHit::RemoteMkdir => self.open_sftp_folder_dialog(doc),
            SftpHit::RemoteRename => self.open_sftp_rename_dialog(doc),
            SftpHit::RemoteDelete => self.sftp_ask_delete(doc),
            SftpHit::RemoteDownload => self.sftp_start_download(doc),
            SftpHit::LocalRow(index) => self.sftp_local_row(doc, index),
            SftpHit::RemoteRow(index) => self.sftp_remote_row(doc, index),
            SftpHit::LocalCheck(index) => self.sftp_check(doc, index, false),
            SftpHit::RemoteCheck(index) => self.sftp_check(doc, index, true),
            SftpHit::TaskCancel(id) => {
                if let Some(tab) = self.sftp.tabs.get_mut(&doc)
                    && let Some(task) = tab.tasks.iter_mut().find(|task| task.id == id)
                    && task.state == TaskState::Running
                {
                    task.cancel.store(true, Ordering::Relaxed);
                    task.state = TaskState::Cancelling;
                }
            }
            SftpHit::ConfirmYes => self.sftp_confirm_yes(doc),
            SftpHit::ConfirmNo => {
                if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
                    tab.confirm = None;
                }
            }
        }
        self.request_redraw();
    }

    /// 重新读取本地栏的某个目录（`dir` 为空时读当前目录）。
    fn sftp_local_list(&mut self, doc: DocumentId, dir: Option<PathBuf>) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        let dir = dir.unwrap_or_else(|| tab.local_dir.clone());
        match list_local(&dir) {
            Ok(entries) => {
                tab.local_dir = dir;
                tab.local_entries = entries;
                tab.local_sel.clear();
                tab.message = None;
            }
            Err(message) => tab.message = Some(message),
        }
    }

    /// 请工作线程重新列出远端当前目录。
    fn sftp_remote_refresh(&mut self, doc: DocumentId) {
        if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
            let path = tab.remote_dir.clone();
            let _ = tab.commands.send(SftpCommand::List { path });
        }
    }

    /// 点本地栏的一项：目录进入，文件切换选中。
    fn sftp_local_row(&mut self, doc: DocumentId, index: usize) {
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        let Some(entry) = tab.local_entries.get(index).cloned() else {
            return;
        };
        if entry.is_dir {
            let dir = tab.local_dir.join(&entry.name);
            self.sftp_local_list(doc, Some(dir));
        } else if let Some(tab) = self.sftp.tabs.get_mut(&doc)
            && !tab.local_sel.remove(&entry.name)
        {
            tab.local_sel.insert(entry.name);
        }
    }

    /// 点远端栏的一项：目录进入，文件切换选中。
    fn sftp_remote_row(&mut self, doc: DocumentId, index: usize) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        let Some(entry) = tab.remote_entries.get(index).cloned() else {
            return;
        };
        if entry.is_dir {
            let path = remote_join(&tab.remote_dir, &entry.name);
            let _ = tab.commands.send(SftpCommand::List { path });
        } else if !tab.remote_sel.remove(&entry.name) {
            tab.remote_sel.insert(entry.name);
        }
    }

    /// 点勾选框：只切换选中，不进入目录。
    fn sftp_check(&mut self, doc: DocumentId, index: usize, remote: bool) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        let entry = if remote {
            tab.remote_entries.get(index)
        } else {
            tab.local_entries.get(index)
        }
        .cloned();
        let Some(entry) = entry else {
            return;
        };
        let selected = if remote {
            &mut tab.remote_sel
        } else {
            &mut tab.local_sel
        };
        if !selected.remove(&entry.name) {
            selected.insert(entry.name);
        }
    }

    /// 本地栏「上传」：把选中的文件送到远端当前目录；同名文件先经确认栏确认覆盖。
    fn sftp_start_upload(&mut self, doc: DocumentId) {
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        if !tab.connected {
            self.sftp_message(doc, t!("sftp-not-connected"));
            return;
        }
        let files: Vec<PathBuf> = tab
            .local_sel
            .iter()
            .filter(|name| {
                tab.local_entries
                    .iter()
                    .any(|e| &e.name == *name && !e.is_dir)
            })
            .map(|name| tab.local_dir.join(name))
            .collect();
        if files.is_empty() {
            self.sftp_message(doc, t!("sftp-nothing-upload"));
            return;
        }
        let remote_dir = tab.remote_dir.clone();
        let conflicts: Vec<String> = files
            .iter()
            .filter_map(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .filter(|name| {
                tab.remote_entries
                    .iter()
                    .any(|e| e.name == *name && !e.is_dir)
            })
            .collect();
        if conflicts.is_empty() {
            self.sftp_begin_upload(doc, files, remote_dir);
        } else if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
            let names = conflicts.join("、");
            tab.confirm = Some(SftpConfirm {
                message: t!("sftp-overwrite-confirm", names = names.as_str()).to_owned(),
                label: t!("sftp-overwrite").to_owned(),
                action: SftpAction::Upload {
                    paths: files,
                    remote_dir,
                },
            });
        }
    }

    /// 创建上传任务并交给工作线程。
    fn sftp_begin_upload(&mut self, doc: DocumentId, files: Vec<PathBuf>, remote_dir: String) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        let mut jobs = Vec::new();
        for path in files {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            let id = tab.next_task;
            tab.next_task += 1;
            let cancel = Arc::new(AtomicBool::new(false));
            tab.tasks.push(SftpTask {
                id,
                upload: true,
                name: name.clone(),
                total: size,
                done: 0,
                state: TaskState::Running,
                error: None,
                cancel: cancel.clone(),
            });
            jobs.push(UploadJob { id, path, cancel });
        }
        tab.confirm = None;
        let _ = tab.commands.send(SftpCommand::Upload { jobs, remote_dir });
    }

    /// 远端栏「下载」：把选中的文件取回本地当前目录；同名文件先经确认栏确认覆盖。
    fn sftp_start_download(&mut self, doc: DocumentId) {
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        if !tab.connected {
            self.sftp_message(doc, t!("sftp-not-connected"));
            return;
        }
        let picks: Vec<(String, u64)> = tab
            .remote_sel
            .iter()
            .filter_map(|name| {
                tab.remote_entries
                    .iter()
                    .find(|e| &e.name == name && !e.is_dir)
                    .map(|e| (e.name.clone(), e.size))
            })
            .collect();
        if picks.is_empty() {
            self.sftp_message(doc, t!("sftp-nothing-download"));
            return;
        }
        let local_dir = tab.local_dir.clone();
        let remote_dir = tab.remote_dir.clone();
        let conflicts: Vec<String> = picks
            .iter()
            .filter(|(name, _)| tab.local_entries.iter().any(|e| &e.name == name))
            .map(|(name, _)| name.clone())
            .collect();
        if conflicts.is_empty() {
            self.sftp_begin_download(doc, picks, remote_dir, local_dir);
        } else if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
            let display = conflicts.join("、");
            let names: Vec<String> = picks.iter().map(|(name, _)| name.clone()).collect();
            tab.confirm = Some(SftpConfirm {
                message: t!("sftp-overwrite-confirm", names = display.as_str()).to_owned(),
                label: t!("sftp-overwrite").to_owned(),
                action: SftpAction::Download {
                    names,
                    remote_dir,
                    local_dir,
                },
            });
        }
    }

    /// 创建下载任务并交给工作线程。
    fn sftp_begin_download(
        &mut self,
        doc: DocumentId,
        picks: Vec<(String, u64)>,
        remote_dir: String,
        local_dir: PathBuf,
    ) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        let mut jobs = Vec::new();
        for (name, size) in picks {
            if !valid_sftp_name(&name) {
                continue;
            }
            let id = tab.next_task;
            tab.next_task += 1;
            let cancel = Arc::new(AtomicBool::new(false));
            tab.tasks.push(SftpTask {
                id,
                upload: false,
                name: name.clone(),
                total: size,
                done: 0,
                state: TaskState::Running,
                error: None,
                cancel: cancel.clone(),
            });
            jobs.push(DownloadJob { id, name, cancel });
        }
        tab.confirm = None;
        let _ = tab.commands.send(SftpCommand::Download {
            jobs,
            remote_dir,
            local_dir,
        });
    }

    /// 删除选中的远端项前，在面板内显示确认栏。
    fn sftp_ask_delete(&mut self, doc: DocumentId) {
        let Some(tab) = self.sftp.tabs.get_mut(&doc) else {
            return;
        };
        if tab.remote_sel.is_empty() {
            tab.message = Some(t!("sftp-nothing-delete").to_owned());
            return;
        }
        let names: Vec<String> = tab.remote_sel.iter().cloned().collect();
        let display = names.join("、");
        let paths: Vec<String> = names
            .iter()
            .map(|name| remote_join(&tab.remote_dir, name))
            .collect();
        tab.confirm = Some(SftpConfirm {
            message: t!("sftp-delete-confirm", names = display.as_str()).to_owned(),
            label: t!("sftp-delete").to_owned(),
            action: SftpAction::Delete { names: paths },
        });
    }

    /// 确认栏里的主按钮：执行被确认的操作。
    fn sftp_confirm_yes(&mut self, doc: DocumentId) {
        let Some(action) = self
            .sftp
            .tabs
            .get_mut(&doc)
            .and_then(|tab| tab.confirm.take())
            .map(|confirm| confirm.action)
        else {
            return;
        };
        match action {
            SftpAction::Upload { paths, remote_dir } => {
                self.sftp_begin_upload(doc, paths, remote_dir);
            }
            SftpAction::Download {
                names,
                remote_dir,
                local_dir,
            } => {
                let Some(tab) = self.sftp.tabs.get(&doc) else {
                    return;
                };
                let picks: Vec<(String, u64)> = names
                    .into_iter()
                    .map(|name| {
                        let size = tab
                            .remote_entries
                            .iter()
                            .find(|e| e.name == name)
                            .map(|e| e.size)
                            .unwrap_or(0);
                        (name, size)
                    })
                    .collect();
                self.sftp_begin_download(doc, picks, remote_dir, local_dir);
            }
            SftpAction::Delete { names } => {
                if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
                    let _ = tab.commands.send(SftpCommand::Delete { names });
                }
            }
        }
    }

    /// 在面板提示区显示一条文字。
    fn sftp_message(&mut self, doc: DocumentId, text: impl AsRef<str>) {
        if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
            tab.message = Some(text.as_ref().to_owned());
        }
    }

    /// 打开「新建文件夹」对话框：在远端当前目录下创建。
    pub(in crate::app) fn open_sftp_folder_dialog(&mut self, doc: DocumentId) {
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        if !tab.connected {
            self.flash(t!("sftp-not-connected"));
            return;
        }
        let name = TextField::default();
        self.show_form_dialog(FormKind::SftpNewFolder(doc), name, DialogPart::Branch);
    }

    /// 打开「重命名」对话框：只能对恰好选中的一个远端条目操作。
    pub(in crate::app) fn open_sftp_rename_dialog(&mut self, doc: DocumentId) {
        let Some(tab) = self.sftp.tabs.get(&doc) else {
            return;
        };
        if !tab.connected {
            self.flash(t!("sftp-not-connected"));
            return;
        }
        if tab.remote_sel.len() != 1 {
            return;
        }
        let Some(name) = tab.remote_sel.iter().next().cloned() else {
            return;
        };
        let from = remote_join(&tab.remote_dir, &name);
        let mut field = TextField::default();
        field.set_text(&name);
        field.select_all();
        self.show_form_dialog(
            FormKind::SftpRename {
                document: doc,
                from,
            },
            field,
            DialogPart::Branch,
        );
    }

    /// 提交「新建文件夹」或「重命名」对话框。
    pub(in crate::app) fn submit_sftp_dialog(&mut self) {
        let Some(dialog) = self.overlays.form_dialog.as_ref() else {
            return;
        };
        let name = dialog.name.text().trim().to_owned();
        let kind = dialog.kind.clone();
        if !valid_sftp_name(&name) {
            self.flash(t!("sftp-name-invalid"));
            return;
        }
        match kind {
            FormKind::SftpNewFolder(doc) => {
                let Some(tab) = self.sftp.tabs.get(&doc) else {
                    return;
                };
                if tab.remote_entries.iter().any(|entry| entry.name == name) {
                    self.flash(t!("sftp-name-taken"));
                    return;
                }
                let parent = tab.remote_dir.clone();
                if let Some(tab) = self.sftp.tabs.get_mut(&doc) {
                    let _ = tab.commands.send(SftpCommand::Mkdir {
                        parent,
                        name: name.clone(),
                    });
                }
            }
            FormKind::SftpRename { document, from } => {
                let parent = remote_parent(&from);
                let to = remote_join(&parent, &name);
                if to == from {
                    self.close_form_dialog();
                    self.request_redraw();
                    return;
                }
                let Some(tab) = self.sftp.tabs.get(&document) else {
                    return;
                };
                if tab.remote_entries.iter().any(|entry| entry.name == name) {
                    self.flash(t!("sftp-name-taken"));
                    return;
                }
                if let Some(tab) = self.sftp.tabs.get_mut(&document) {
                    let _ = tab.commands.send(SftpCommand::Rename { from, to });
                }
            }
            _ => return,
        }
        self.close_form_dialog();
        self.request_redraw();
    }
}

/// 单个远端文件名的合法性：非空、不是 `.`/`..`、不含路径分隔符与控制字符。
fn valid_sftp_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

/// 工作线程：建立 SFTP 会话，然后顺序处理目录列表、传输与远端文件操作。
fn sftp_worker(
    doc: DocumentId,
    program: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    queue: Receiver<SftpCommand>,
    events: Sender<SftpEvent>,
    redraw: Option<crate::winc::WindowProxy>,
) {
    let send = |kind: SftpEventKind| {
        let _ = events.send(SftpEvent { tab: doc, kind });
        if let Some(proxy) = &redraw {
            let _ = proxy.send_event(UserEvent::Sftp);
        }
    };
    let mut session = match SftpSession::connect(program.as_os_str(), &args, &env) {
        Ok(session) => session,
        Err(error) => {
            let message = error.to_string();
            send(SftpEventKind::Closed(
                t!("sftp-connect-failed", error = message.as_str()).to_owned(),
            ));
            return;
        }
    };
    let home = session.realpath(b".").unwrap_or_else(|_| "/".to_owned());
    send(SftpEventKind::Connected { home });
    while let Ok(command) = queue.recv() {
        match command {
            SftpCommand::List { path } => match session.list_dir(path.as_bytes()) {
                Ok(entries) => send(SftpEventKind::Listed {
                    path,
                    entries: entries.into_iter().map(to_entry).collect(),
                }),
                Err(error) => {
                    let error = error.to_string();
                    let message = t!(
                        "sftp-list-failed",
                        path = path.as_str(),
                        error = error.as_str()
                    );
                    send(SftpEventKind::ListError {
                        message: message.to_owned(),
                    });
                }
            },
            SftpCommand::Upload { jobs, remote_dir } => {
                for job in jobs {
                    upload_one(&mut session, &job, &remote_dir, &send);
                }
            }
            SftpCommand::Download {
                jobs,
                remote_dir,
                local_dir,
            } => {
                for job in jobs {
                    download_one(&mut session, &job, &remote_dir, &local_dir, &send);
                }
            }
            SftpCommand::Mkdir { parent, name } => {
                let path = remote_join(&parent, name.trim());
                let error = session.mkdir(path.as_bytes()).err().map(|e| e.to_string());
                send(SftpEventKind::FolderMade { parent, error });
            }
            SftpCommand::Rename { from, to } => {
                let error = session
                    .rename(from.as_bytes(), to.as_bytes())
                    .err()
                    .map(|e| e.to_string());
                send(SftpEventKind::Renamed { error });
            }
            SftpCommand::Delete { names } => {
                let mut error = None;
                for path in names {
                    let result = match session.stat(path.as_bytes()) {
                        Ok(attrs) if attrs.is_dir() => session.rmdir(path.as_bytes()),
                        _ => session.remove(path.as_bytes()),
                    };
                    if let Err(problem) = result {
                        error = Some(problem.to_string());
                        break;
                    }
                }
                send(SftpEventKind::Deleted { error });
            }
        }
    }
}

fn to_entry(entry: winc_backend::sftp::DirEntry) -> SftpEntry {
    SftpEntry {
        name: entry.lossy_name(),
        is_dir: entry.is_dir(),
        size: entry.attrs.size.unwrap_or(0),
    }
}

enum RunOutcome {
    Done,
    Cancelled,
    Failed(String),
}

/// 上传一个本地文件到远端目录：新建/截断远端文件，分块写到 EOF 后检查 CLOSE。
fn upload_one(
    session: &mut SftpSession,
    job: &UploadJob,
    remote_dir: &str,
    send: &impl Fn(SftpEventKind),
) {
    let name = job
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let total = std::fs::metadata(&job.path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let remote = remote_join(remote_dir, &name);
    let tmp = remote_join(remote_dir, &format!(".{name}.winc-sftp-part-{}", job.id));
    let outcome = (|| -> RunOutcome {
        let mut file = match File::open(&job.path) {
            Ok(file) => file,
            Err(error) => return RunOutcome::Failed(format!("{name}: {error}")),
        };
        let handle = match session.open(tmp.as_bytes(), P_WRITE | P_CREAT | P_TRUNC) {
            Ok(handle) => handle,
            Err(error) => return RunOutcome::Failed(format!("{name}: {error}")),
        };
        let mut offset = 0u64;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            if job.cancel.load(Ordering::Relaxed) {
                let _ = session.close(&handle);
                let _ = session.remove(tmp.as_bytes());
                return RunOutcome::Cancelled;
            }
            let read = match file.read(&mut buffer) {
                Ok(read) => read,
                Err(error) => {
                    let _ = session.close(&handle);
                    let _ = session.remove(tmp.as_bytes());
                    return RunOutcome::Failed(error.to_string());
                }
            };
            if read == 0 {
                break;
            }
            if let Err(error) = session.write(&handle, offset, &buffer[..read]) {
                let _ = session.close(&handle);
                let _ = session.remove(tmp.as_bytes());
                return RunOutcome::Failed(error.to_string());
            }
            offset += read as u64;
            send(SftpEventKind::Progress {
                task: job.id,
                done: offset,
                total,
            });
        }
        if let Err(error) = session.close(&handle) {
            let _ = session.remove(tmp.as_bytes());
            return RunOutcome::Failed(error.to_string());
        }
        if let Err(error) = session.rename(tmp.as_bytes(), remote.as_bytes()) {
            let _ = session.remove(tmp.as_bytes());
            return RunOutcome::Failed(format!("{name}: {error}"));
        }
        RunOutcome::Done
    })();
    match outcome {
        RunOutcome::Done => {
            send(SftpEventKind::Progress {
                task: job.id,
                done: total,
                total,
            });
            send(SftpEventKind::TaskEnd {
                task: job.id,
                state: TaskState::Done,
                error: None,
            });
        }
        RunOutcome::Cancelled => send(SftpEventKind::TaskEnd {
            task: job.id,
            state: TaskState::Cancelled,
            error: None,
        }),
        RunOutcome::Failed(message) => send(SftpEventKind::TaskEnd {
            task: job.id,
            state: TaskState::Failed,
            error: Some(message),
        }),
    }
}

/// 下载一个远端文件：先写同目录临时文件，CLOSE 和本地替换都成功才算完成。
fn download_one(
    session: &mut SftpSession,
    job: &DownloadJob,
    remote_dir: &str,
    local_dir: &Path,
    send: &impl Fn(SftpEventKind),
) {
    let remote = remote_join(remote_dir, &job.name);
    let dest = local_dir.join(&job.name);
    let tmp = local_dir.join(format!(".{}.winc-sftp-part-{}", job.name, job.id));
    let mut total = 0u64;
    let outcome = (|| -> RunOutcome {
        let handle = match session.open(remote.as_bytes(), P_READ) {
            Ok(handle) => handle,
            Err(error) => return RunOutcome::Failed(format!("{}: {error}", job.name)),
        };
        total = session
            .fstat(&handle)
            .ok()
            .and_then(|attrs| attrs.size)
            .unwrap_or(0);
        send(SftpEventKind::Progress {
            task: job.id,
            done: 0,
            total,
        });
        let mut file = match File::create(&tmp) {
            Ok(file) => file,
            Err(error) => {
                let _ = session.close(&handle);
                return RunOutcome::Failed(format!("{}: {error}", tmp.display()));
            }
        };
        let mut offset = 0u64;
        let mut failure: Option<String> = None;
        let mut cancelled = false;
        loop {
            if job.cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            match session.read(&handle, offset, CHUNK as u32) {
                Ok(Some(data)) if data.is_empty() => break,
                Ok(Some(data)) => {
                    if let Err(error) = file.write_all(&data) {
                        failure = Some(error.to_string());
                        break;
                    }
                    offset += data.len() as u64;
                    send(SftpEventKind::Progress {
                        task: job.id,
                        done: offset,
                        total,
                    });
                }
                Ok(None) => break,
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
        drop(file);
        if cancelled || failure.is_some() {
            let _ = session.close(&handle);
            let _ = std::fs::remove_file(&tmp);
            return if cancelled {
                RunOutcome::Cancelled
            } else {
                RunOutcome::Failed(failure.unwrap_or_default())
            };
        }
        if let Err(error) = session.close(&handle) {
            let _ = std::fs::remove_file(&tmp);
            return RunOutcome::Failed(error.to_string());
        }
        if let Err(error) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&tmp);
            return RunOutcome::Failed(format!("{}: {error}", dest.display()));
        }
        RunOutcome::Done
    })();
    match outcome {
        RunOutcome::Done => {
            send(SftpEventKind::Progress {
                task: job.id,
                done: total,
                total,
            });
            send(SftpEventKind::TaskEnd {
                task: job.id,
                state: TaskState::Done,
                error: None,
            });
        }
        RunOutcome::Cancelled => send(SftpEventKind::TaskEnd {
            task: job.id,
            state: TaskState::Cancelled,
            error: None,
        }),
        RunOutcome::Failed(message) => send(SftpEventKind::TaskEnd {
            task: job.id,
            state: TaskState::Failed,
            error: Some(message),
        }),
    }
}

/// 目录项排序：目录在前，其余按名称不区分大小写。
fn sort_entries(entries: &mut [SftpEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// 远端路径拼接。
fn remote_join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// 远端的上一级目录；已经在根上时仍是 `/`。
fn remote_parent(dir: &str) -> String {
    match dir.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) => "/".to_owned(),
        Some((parent, _)) => parent.to_owned(),
        None => "/".to_owned(),
    }
}

/// 读一个本地目录。
fn list_local(dir: &Path) -> Result<Vec<SftpEntry>, String> {
    let read = std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut entries = Vec::new();
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let meta = item.metadata().ok();
        entries.push(SftpEntry {
            is_dir: meta.as_ref().is_some_and(|meta| meta.is_dir()),
            size: meta.as_ref().map(|meta| meta.len()).unwrap_or(0),
            name,
        });
    }
    sort_entries(&mut entries);
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> SftpEntry {
        SftpEntry {
            name: name.to_owned(),
            is_dir,
            size: 0,
        }
    }

    #[test]
    fn remote_names_refuse_paths_and_dots() {
        assert!(valid_sftp_name("report.txt"));
        assert!(valid_sftp_name("目录"));
        assert!(!valid_sftp_name(""));
        assert!(!valid_sftp_name("."));
        assert!(!valid_sftp_name(".."));
        assert!(!valid_sftp_name("a/b"));
        assert!(!valid_sftp_name("a\\b"));
        assert!(!valid_sftp_name("a\nb"));
    }

    #[test]
    fn remote_paths_join_and_climb_to_root() {
        assert_eq!(
            remote_join("/home/ops01", "notes.txt"),
            "/home/ops01/notes.txt"
        );
        assert_eq!(
            remote_join("/home/ops01/", "notes.txt"),
            "/home/ops01/notes.txt"
        );
        assert_eq!(remote_parent("/home/ops01/notes.txt"), "/home/ops01");
        assert_eq!(remote_parent("/home"), "/");
        assert_eq!(remote_parent("/"), "/");
    }

    #[test]
    fn listing_puts_directories_first_ignoring_case() {
        let mut entries = vec![
            entry("b.txt", false),
            entry("Docs", true),
            entry("A.txt", false),
            entry("a", true),
        ];
        sort_entries(&mut entries);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a", "Docs", "A.txt", "b.txt"]);
    }
}
