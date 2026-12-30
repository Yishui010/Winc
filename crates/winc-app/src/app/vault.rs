//! 密码工具箱：凭据库状态、解锁与加锁、编辑对话框和加密文件。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cpui_render::Rect;
use winc_i18n::t;
use winc_vault::{Credential, PasswordOptions, Target, Vault, VaultQuery, VaultSession};

use super::{App, Focus};
use crate::field::TextField;

pub(crate) use super::vault_forms::vault_credential_label;

/// 无操作达到该时长后自动锁定。
pub(crate) const IDLE_LOCK: Duration = Duration::from_secs(5 * 60);
/// 复制的秘密在剪贴板中保留的最长时间。
pub(crate) const COPY_CLEAR: Duration = Duration::from_secs(30);

pub(crate) const MIN_PASSWORD: usize = 8;

const ALL_FIELDS: &[VaultField] = &[
    VaultField::UnlockPassword,
    VaultField::SetupPassword,
    VaultField::SetupConfirm,
    VaultField::ResetRecovery,
    VaultField::ResetPassword,
    VaultField::ResetConfirm,
    VaultField::Search,
    VaultField::TargetName,
    VaultField::TargetAddresses,
    VaultField::TargetEnvironment,
    VaultField::TargetPlatform,
    VaultField::TargetNotes,
    VaultField::TargetTags,
    VaultField::CredName,
    VaultField::CredUsername,
    VaultField::CredPassword,
    VaultField::CredApiToken,
    VaultField::CredTotp,
    VaultField::CredNotes,
    VaultField::CredTags,
    VaultField::CredSshKey,
    VaultField::CredCert,
    VaultField::ChangeCurrent,
    VaultField::ChangeNew,
    VaultField::ChangeConfirm,
    VaultField::GeneratorLength,
];

/// 当前显示在工具箱里的页面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    /// 首次创建凭据库。
    Setup,
    /// 输入主密码解锁。
    Locked,
    /// 已解锁的工作台。
    Main,
    /// 展示一次性的离线恢复密钥。
    Recovery,
    /// 用恢复密钥重置主密码。
    Reset,
}

/// 凭据库自己的字段标识；`TextField` 保存在状态里，焦点进入 `Focus::Vault`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum VaultField {
    UnlockPassword,
    SetupPassword,
    SetupConfirm,
    ResetRecovery,
    ResetPassword,
    ResetConfirm,
    Search,
    TargetName,
    TargetAddresses,
    TargetEnvironment,
    TargetPlatform,
    TargetNotes,
    TargetTags,
    CredName,
    CredUsername,
    CredPassword,
    CredApiToken,
    CredTotp,
    CredNotes,
    CredTags,
    CredSshKey,
    CredCert,
    ChangeCurrent,
    ChangeNew,
    ChangeConfirm,
    GeneratorLength,
}

/// 卡片中可以被显示或复制的一类秘密。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SecretKind {
    Password,
    ApiToken,
    Totp,
}

/// 顶部切换的两种浏览方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Targets,
    Credentials,
}

/// 需要确认的操作及其对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    DeleteTarget(String),
    DeleteCredential(String),
    RotateRecovery,
    EnableHello,
    DisableHello,
}

/// 主区域当前打开的编辑对话框。
#[derive(Debug, Clone)]
pub(crate) enum VaultDialog {
    Target {
        id: Option<String>,
    },
    Credential {
        id: Option<String>,
        target_id: Option<String>,
    },
    Password,
    Confirm {
        kind: ConfirmKind,
        title: String,
        message: String,
        confirm: String,
    },
}

/// 不依赖记录 id 的按钮动作；涉及记录的操作由 [`VaultHit`] 携带 id。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VaultButton {
    Open,
    Unlock,
    UnlockHello,
    ShowSetup,
    ShowReset,
    BackToLock,
    CreateVault,
    ToggleAck,
    RecoveryDone,
    CopyRecovery,
    ResetMaster,
    Lock,
    Settings,
    CloseDialog,
    NewTarget,
    EditTarget,
    DeleteTarget,
    NewCredential,
    SaveTarget,
    SaveCredential,
    SavePassword,
    Confirm,
    Cancel,
    View(ViewMode),
    ClearFilters,
    CycleEnvironment,
    CyclePlatform,
    CycleTag,
    GeneratorOpen,
    GeneratorAgain,
    GeneratorApply,
    GeneratorClose,
    GeneratorToggle(u8),
    ChangeMaster,
    RotateRecovery,
    HelloEnable,
    HelloDisable,
    Backup,
    Restore,
}

/// 绘制时记录、鼠标点击时按最新区域分派的可点击目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VaultHit {
    Focus(VaultField),
    Action(VaultButton),
    SelectTarget(String),
    Reveal(String, SecretKind),
    Copy(String, SecretKind),
    CopyUsername(String),
    FilterTag(String),
    LinkToggle(String),
    EditCredential(String),
    DeleteCredential(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelloKind {
    Enable,
    Unlock,
}

/// 正在等待 Windows 系统确认的操作；完成事件按票据与此对应。
#[derive(Debug)]
pub(crate) struct PendingHello {
    pub(crate) ticket: u64,
    pub(crate) kind: HelloKind,
}

/// 密码工具箱在 `App` 内的全部界面状态；明文只在已解锁会话存在期间保留。
pub(crate) struct VaultState {
    /// 磁盘上的加密信封；未创建时为空。
    pub vault: Option<Vault>,
    /// 已解锁的明文会话。
    pub session: Option<VaultSession>,
    /// 当前页面。
    pub screen: Screen,
    /// 已打开的编辑对话框。
    pub dialog: Option<VaultDialog>,
    /// 所有可编辑文本（含筛选搜索框）。只有当前页面的字段会显示。
    pub fields: HashMap<VaultField, TextField>,
    /// 当前获得文本焦点的字段；不是任何字段时为 `None`。
    pub focus: Option<VaultField>,
    /// 顶部视图：按目标浏览，或直接看全部凭据。
    pub view: ViewMode,
    /// 当前选中的目标。
    pub target_id: Option<String>,
    /// 环境、系统平台和标签筛选，空表示全部。
    pub env: Option<String>,
    pub platform: Option<String>,
    pub tag: Option<String>,
    /// 显式显示某个秘密的集合（默认全部隐藏）。
    pub reveal: HashSet<(String, SecretKind)>,
    /// 本帧的命中区域，由视图层每次重绘前清空并重新填入。
    pub hits: Vec<(Rect, VaultHit)>,
    /// 指针下的命中目标；由鼠标移动时按上一帧的命中区域更新。
    pub hovered: Option<VaultHit>,
    /// 已按下、尚未松开的命中目标。
    pub pressed: Option<VaultHit>,
    /// 左列表与右详情的视口及内容高度，用于滚轮滚动。
    pub targets_viewport: Option<Rect>,
    pub detail_viewport: Option<Rect>,
    pub targets_content_h: f32,
    pub detail_content_h: f32,
    pub targets_scroll: f32,
    pub detail_scroll: f32,
    /// 凭据对话框里勾选的关联目标。
    pub links: HashSet<String>,
    /// 创建或重置后的恢复密钥确认勾选。
    pub ack: bool,
    /// 仅显示一次的新恢复密钥。
    pub recovery_key: Option<String>,
    /// 生成器当前选项及未保存的结果。
    pub generator: PasswordOptions,
    pub generated: Option<String>,
    pub generator_open: bool,
    /// 短暂显示在窗口底部的提示。
    pub toast: Option<(String, Instant)>,
    /// 待自动清除的剪贴板内容及截止时间。
    pub copy: Option<(String, Instant)>,
    /// 空闲锁定计时基准。
    pub last_activity: Instant,
    /// 打开时读取/校验失败的信息；此时仍可尝试从加密备份恢复。
    pub load_error: Option<String>,
    /// 这个会话使用的密码库文件路径；测试可覆盖为临时文件，避免写到用户目录。
    pub path: Option<PathBuf>,
    /// 是否已经从磁盘读取过凭据库；启动时不读取，首次打开密码工具箱时才读取。
    pub loaded: bool,
    /// 当前对话框或解锁页的行内错误。
    pub error: Option<String>,
    /// 当前对话框正文的滚动偏移、内容高度与视口。
    pub dialog_scroll: f32,
    pub dialog_content_h: f32,
    pub dialog_viewport: Option<Rect>,
    /// 等待 Windows Hello 系统确认及后台完成的操作。
    pub pending_hello: Option<PendingHello>,
    /// 下一次 Windows Hello 操作的票据。
    pub next_hello_ticket: u64,
}

impl VaultState {
    /// 建立一个未连接磁盘文件的初始状态（测试和单元状态也走这里）。
    pub(crate) fn new() -> Self {
        let mut fields = HashMap::new();
        for &field in ALL_FIELDS {
            let input = match field {
                VaultField::UnlockPassword
                | VaultField::SetupPassword
                | VaultField::SetupConfirm
                | VaultField::ResetPassword
                | VaultField::ResetConfirm
                | VaultField::CredPassword
                | VaultField::CredApiToken
                | VaultField::CredTotp
                | VaultField::ChangeCurrent
                | VaultField::ChangeNew
                | VaultField::ChangeConfirm => TextField::masked(),
                VaultField::TargetAddresses | VaultField::TargetNotes | VaultField::CredNotes => {
                    TextField::multiline()
                }
                _ => TextField::default(),
            };
            fields.insert(field, input);
        }
        Self {
            vault: None,
            session: None,
            screen: Screen::Setup,
            dialog: None,
            fields,
            focus: None,
            view: ViewMode::Targets,
            target_id: None,
            env: None,
            platform: None,
            tag: None,
            reveal: HashSet::new(),
            hits: Vec::new(),
            hovered: None,
            pressed: None,
            targets_viewport: None,
            detail_viewport: None,
            targets_content_h: 0.0,
            detail_content_h: 0.0,
            targets_scroll: 0.0,
            detail_scroll: 0.0,
            links: HashSet::new(),
            ack: false,
            recovery_key: None,
            generator: PasswordOptions::default(),
            generated: None,
            generator_open: false,
            toast: None,
            copy: None,
            last_activity: Instant::now(),
            load_error: None,
            path: None,
            loaded: true,
            error: None,
            dialog_scroll: 0.0,
            dialog_content_h: 0.0,
            dialog_viewport: None,
            pending_hello: None,
            next_hello_ticket: 0,
        }
    }

    /// 建立一个尚未读取磁盘的惰性状态；启动时使用，首次打开密码工具箱时才调用
    /// [`VaultState::load`]。
    pub(crate) fn lazy() -> Self {
        let mut state = Self::new();
        state.loaded = false;
        state
    }

    /// 读取磁盘上的密码库；首次没有文件时进入创建页。
    #[allow(
        clippy::disallowed_methods,
        reason = "只访问本机：密码工具箱文件位于本机状态目录"
    )]
    pub(crate) fn load() -> Self {
        let mut state = Self::new();
        if cfg!(test) {
            return state;
        }
        let Some(path) = winc_config::vault_path() else {
            state.load_error = Some(t!("vault-load-no-state-dir").into());
            state.screen = Screen::Locked;
            return state;
        };
        state.path = Some(path.clone());
        match std::fs::read_to_string(&path) {
            Ok(text) => match Vault::from_json(&text) {
                Ok(vault) => {
                    state.vault = Some(vault);
                    state.screen = Screen::Locked;
                }
                Err(error) => {
                    state.load_error =
                        Some(t!("vault-load-invalid-file", error = error.to_string()));
                    state.screen = Screen::Locked;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                state.screen = Screen::Setup;
            }
            Err(error) => {
                state.load_error = Some(t!("vault-load-read-failed", error = error.to_string()));
                state.screen = Screen::Locked;
            }
        }
        state
    }

    /// 返回字段的可写引用；字段表在构造时已填满。
    pub(crate) fn field(&self, field: VaultField) -> &TextField {
        self.fields.get(&field).expect("密码工具箱字段表完整")
    }

    /// 返回字段的可写引用。
    pub(crate) fn field_mut(&mut self, field: VaultField) -> &mut TextField {
        self.fields.get_mut(&field).expect("密码工具箱字段表完整")
    }

    /// 返回当前持有文本焦点的输入框，供通用字段编辑入口使用。
    pub(crate) fn focused_field_mut(&mut self) -> Option<&mut TextField> {
        let field = self.focus?;
        self.fields.get_mut(&field)
    }

    /// 把筛选框和三个筛选项组成搜索条件；搜索永不包含秘密字段。
    pub(crate) fn query(&self) -> VaultQuery {
        VaultQuery {
            text: self.field(VaultField::Search).text().to_owned(),
            environment: self.env.clone(),
            platform: self.platform.clone(),
            tags: self.tag.iter().cloned().collect(),
        }
    }

    /// 当前筛选条件下可见的目标。
    pub(crate) fn filtered_targets(&self) -> Vec<&Target> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let data = session.data();
        let query = self.query();
        let tokens: Vec<String> = query
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        // 环境、平台、标签只筛选目标本身；文本条件还可以命中该目标关联的凭据
        // 非秘密字段（用户名、备注、标签和路径文本）。
        let filter_only = VaultQuery {
            text: String::new(),
            ..query.clone()
        };
        let filtered: HashSet<String> = data
            .find_targets(&filter_only)
            .into_iter()
            .map(|target| target.id.clone())
            .collect();
        data.targets
            .iter()
            .filter(|target| {
                if !filtered.contains(&target.id) {
                    return false;
                }
                if tokens.is_empty() {
                    return true;
                }
                let mut fields: Vec<&str> = vec![
                    target.name.as_str(),
                    target.environment.as_str(),
                    target.platform.as_str(),
                    target.notes.as_str(),
                ];
                fields.extend(target.addresses.iter().map(String::as_str));
                fields.extend(target.tags.iter().map(String::as_str));
                for credential in data.credentials_for_target(&target.id) {
                    fields.extend([
                        credential.name.as_str(),
                        credential.username.as_str(),
                        credential.notes.as_str(),
                        credential.ssh_key_path.as_str(),
                        credential.cert_path.as_str(),
                    ]);
                    fields.extend(credential.tags.iter().map(String::as_str));
                }
                tokens.iter().all(|token| {
                    fields
                        .iter()
                        .any(|field| field.to_lowercase().contains(token))
                })
            })
            .collect()
    }

    /// 当前筛选条件下可见的凭据。
    pub(crate) fn filtered_credentials(&self) -> Vec<&Credential> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        session.data().find_credentials(&self.query())
    }

    /// 当前目标被筛选条件排除或删除后，选出第一个可见目标。
    pub(crate) fn normalize_selection(&mut self) {
        let selected_ok = self
            .target_id
            .as_ref()
            .is_some_and(|id| self.filtered_targets().iter().any(|t| &t.id == id));
        if !selected_ok {
            self.target_id = self.filtered_targets().first().map(|t| t.id.clone());
        }
    }

    /// 标记有一次用户操作；空闲锁定从此刻重新计时。
    pub(crate) fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    /// 显示一条短暂提示。
    pub(crate) fn say(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Instant::now() + Duration::from_secs(6)));
    }
}

impl App {
    /// 当前主编辑区是否显示密码工具箱标签。
    pub(crate) fn vault_tab_active(&self) -> bool {
        self.editor.active().is_some_and(|doc| doc.vault)
    }

    /// 首次使用密码工具箱时读取磁盘上的凭据库；启动时不读取密钥文件，避免增加启动开销。
    pub(crate) fn ensure_vault_loaded(&mut self) {
        if !self.vault.loaded {
            self.vault = VaultState::load();
        }
    }

    /// 打开密码工具箱，已经在主编辑区打开时直接切换过去。
    pub(crate) fn show_vault(&mut self) {
        self.ensure_vault_loaded();
        if let Some(index) = self.editor.documents.iter().position(|doc| doc.vault) {
            self.editor.active = Some(index);
        } else {
            self.editor.new_vault(t!("vault-title"));
        }
        self.set_sidebar_view(crate::layout::SidebarView::Vault);
        if !self.panels.sidebar.visible {
            self.set_sidebar(true);
        }
        self.vault.normalize_selection();
        self.set_focus(Focus::Vault);
        self.vault.touch();
        self.request_redraw();
    }

    /// 清空指定字段，不改变其他对话框内容。
    pub(super) fn vault_clear(&mut self, fields: &[VaultField]) {
        for &field in fields {
            self.vault.field_mut(field).set_text("");
        }
    }

    /// 设置或清除提示，并请求重绘。
    pub(super) fn vault_toast(&mut self, message: impl Into<String>) {
        self.vault.say(message);
        self.request_redraw();
    }

    /// 把当前加密信封写到状态目录；成功才返回 `true`。
    #[allow(
        clippy::disallowed_methods,
        reason = "只访问本机：密码工具箱文件位于本机状态目录"
    )]
    pub(super) fn vault_write_json(&mut self, json: &str) -> bool {
        let path = self.vault.path.clone().or_else(winc_config::vault_path);
        let Some(path) = path else {
            self.vault_toast(t!("vault-save-no-state-dir"));
            return false;
        };
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            self.vault_toast(t!(
                "vault-save-create-dir-failed",
                error = error.to_string()
            ));
            return false;
        }
        match winc_config::files::write_private(&path, json.as_bytes()) {
            Ok(()) => true,
            Err(error) => {
                self.vault_toast(t!("vault-save-failed", error = error.to_string()));
                false
            }
        }
    }

    /// 重新封装并写入磁盘；修改数据、主密码、恢复密钥或 Hello 之后调用。
    pub(super) fn vault_persist(&mut self) -> bool {
        let json = match self.vault.session.as_mut() {
            Some(session) => match session.to_json() {
                Ok(json) => json,
                Err(error) => {
                    self.vault_toast(t!("vault-save-failed", error = error.to_string()));
                    return false;
                }
            },
            None => return false,
        };
        if !self.vault_write_json(&json) {
            return false;
        }
        self.vault.vault = self
            .vault
            .session
            .as_ref()
            .map(|session| session.vault().clone());
        true
    }

    /// 锁定凭据库，清除会话、显示的秘密、对话框和输入内容。
    pub(crate) fn lock_vault(&mut self, message: &str) {
        if self.vault.session.is_none() {
            return;
        }
        if let Some((expected, _)) = self.vault.copy.take()
            && self.clipboard_text().as_deref() == Some(expected.as_str())
        {
            self.set_clipboard(String::new(), false);
        }
        self.vault.session = None;
        self.vault.pending_hello = None;
        self.vault.screen = Screen::Locked;
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.reveal.clear();
        self.vault.hovered = None;
        self.vault.pressed = None;
        self.vault.links.clear();
        self.vault.generated = None;
        self.vault.generator_open = false;
        self.vault.recovery_key = None;
        self.vault.ack = false;
        for field in ALL_FIELDS {
            self.vault.field_mut(*field).set_text("");
        }
        self.vault.env = None;
        self.vault.platform = None;
        self.vault.tag = None;
        self.vault.targets_scroll = 0.0;
        self.vault.detail_scroll = 0.0;
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.vault_toast(message);
    }

    /// 处理自动锁定、剪贴板清除和提示到期；返回下一个需要唤醒的时刻。
    pub(crate) fn vault_tick(&mut self, now: Instant) -> Option<Instant> {
        let mut wake: Option<Instant> = None;

        #[cfg(windows)]
        {
            let probe = self.window.handle.is_some() && self.vault.session.is_some();
            if probe && crate::windows::session_locked() {
                self.lock_vault(t!("vault-locked-windows"));
            }
            if probe && self.vault.session.is_some() {
                let next_check = now + Duration::from_secs(2);
                wake = Some(next_check);
            }
        }

        if let Some((expected, until)) = self.vault.copy.clone() {
            if now >= until {
                self.vault.copy = None;
                if self.clipboard_text().as_deref() == Some(expected.as_str()) {
                    self.set_clipboard(String::new(), false);
                    self.vault_toast(t!("vault-clipboard-cleared"));
                }
            } else {
                wake = Some(wake.map_or(until, |next| next.min(until)));
            }
        }

        if let Some((_, until)) = self.vault.toast
            && now >= until
        {
            self.vault.toast = None;
            self.request_redraw();
        }

        if self.vault.screen == Screen::Main && self.vault.session.is_some() {
            let due = self.vault.last_activity + IDLE_LOCK;
            if now >= due {
                let message = t!("vault-locked-idle", minutes = IDLE_LOCK.as_secs() / 60);
                self.lock_vault(&message);
            } else {
                wake = Some(wake.map_or(due, |next| next.min(due)));
            }
            let has_totp = self.vault.session.as_ref().is_some_and(|session| {
                session
                    .data()
                    .credentials
                    .iter()
                    .any(|credential| !credential.totp.is_empty())
            });
            if has_totp {
                let next_second = now + Duration::from_secs(1);
                wake = Some(wake.map_or(next_second, |next| next.min(next_second)));
                self.request_redraw();
            }
        }

        if let Some((_, until)) = self.vault.toast {
            wake = Some(wake.map_or(until, |next| next.min(until)));
        }
        if let Some((_, until)) = &self.vault.copy {
            wake = Some(wake.map_or(*until, |next| next.min(*until)));
        }
        wake
    }
}
