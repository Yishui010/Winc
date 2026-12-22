//! 密码工具箱的点击分派、表单校验、持久化和系统能力。

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use winc_i18n::t;
use winc_vault::{Totp, generate_password};
use winit::event::{KeyEvent, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey};

use super::vault::*;
use super::{App, Focus};

impl App {
    /// 处理密码工具箱内的点击。只在主编辑区当前确实是工具箱标签时分派。
    pub(crate) fn vault_click(&mut self, x: f32, y: f32) -> bool {
        let sidebar = self.panels.sidebar.visible
            && self.panels.sidebar.view == crate::layout::SidebarView::Vault;
        if !self.vault_tab_active() && !sidebar {
            return false;
        }
        let hit = self
            .vault
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit.clone());
        let Some(hit) = hit else {
            return false;
        };
        self.vault.touch();
        match hit {
            VaultHit::Focus(field) => self.set_vault_focus(Some(field)),
            VaultHit::Action(action) => self.vault_action(action),
            VaultHit::SelectTarget(id) => self.select_vault_target(id),
            VaultHit::Reveal(id, kind) => {
                let key = (id, kind);
                if !self.vault.reveal.remove(&key) {
                    self.vault.reveal.insert(key);
                }
            }
            VaultHit::Copy(id, kind) => self.vault_copy_secret(&id, kind),
            VaultHit::CopyUsername(id) => self.vault_copy_username(&id),
            VaultHit::FilterTag(tag) => self.toggle_tag_filter(&tag),
            VaultHit::LinkToggle(id) => {
                if !self.vault.links.remove(&id) {
                    self.vault.links.insert(id);
                }
            }
            VaultHit::EditCredential(id) => self.open_credential_dialog(Some(id), None),
            VaultHit::DeleteCredential(id) => self.open_delete_credential_dialog(&id),
        }
        self.request_redraw();
        true
    }

    /// 设置工具箱文本焦点；`None` 只清除字段焦点，通用焦点仍在工具箱。
    fn set_vault_focus(&mut self, field: Option<VaultField>) {
        self.vault.focus = field;
        self.set_focus(Focus::Vault);
        self.reset_blink();
        self.request_redraw();
    }

    /// 无输入焦点时的按钮动作。
    fn vault_action(&mut self, action: VaultButton) {
        use VaultButton::*;
        match action {
            Open => self.show_vault(),
            Unlock => self.vault_unlock(),
            UnlockHello => self.vault_unlock_hello(),
            ShowSetup => self.vault_show_setup(),
            ShowReset => self.vault_show_reset(),
            BackToLock => self.vault_back_to_lock(),
            CreateVault => self.vault_create(),
            ToggleAck => self.vault.ack = !self.vault.ack,
            RecoveryDone => self.vault_recovery_done(),
            CopyRecovery => self.vault_copy_recovery(),
            ResetMaster => self.vault_reset_master(),
            Lock => self.lock_vault(t!("vault-locked-manual")),
            Settings => self.vault_open_settings(),
            CloseDialog => self.vault_close_dialog(),
            Backup => self.vault_backup(),
            Restore => self.vault_restore(),
            _ => self.vault_content_action(action),
        }
    }

    /// 从 Winc 设置中执行工具箱设置项；独立设置窗口把它交给主编辑窗口。
    pub(super) fn vault_setting_action(&mut self, setting: crate::layout::VaultSetting) {
        use VaultButton::*;
        if self.is_settings_window() {
            self.hand_to_editor(crate::winc::EditorRequest::Vault(setting));
            return;
        }
        self.close_settings();
        self.show_vault();
        let Some(_) = self.vault.session else {
            return;
        };
        let action = match setting {
            crate::layout::VaultSetting::MasterPassword => Some(ChangeMaster),
            crate::layout::VaultSetting::WindowsHello => Some(
                if self
                    .vault
                    .session
                    .as_ref()
                    .is_some_and(|session| session.vault().has_hello())
                {
                    HelloDisable
                } else {
                    HelloEnable
                },
            ),
            crate::layout::VaultSetting::RecoveryKey => Some(RotateRecovery),
            crate::layout::VaultSetting::Backup => Some(Backup),
            crate::layout::VaultSetting::Restore => Some(Restore),
            crate::layout::VaultSetting::AutoLock | crate::layout::VaultSetting::Clipboard => None,
        };
        if let Some(action) = action {
            self.vault_action(action);
        }
    }

    fn select_vault_target(&mut self, id: String) {
        if self.vault.target_id.as_deref() != Some(id.as_str()) {
            self.vault.target_id = Some(id);
            self.vault.detail_scroll = 0.0;
            self.vault.reveal.clear();
        }
        self.vault.view = ViewMode::Targets;
    }

    fn toggle_tag_filter(&mut self, value: &str) {
        self.vault.tag = toggle_choice(self.vault.tag.as_deref(), value);
        self.vault_after_filter_change();
    }

    fn vault_after_filter_change(&mut self) {
        self.vault.normalize_selection();
        self.vault.targets_scroll = 0.0;
        self.vault.detail_scroll = 0.0;
    }

    /// 复制一条实际保存的秘密；剪贴板计时只对秘密启用。
    fn vault_copy_secret(&mut self, id: &str, kind: SecretKind) {
        let Some(session) = &self.vault.session else {
            return;
        };
        let Some(credential) = session.data().credential(id) else {
            return;
        };
        let (value, label) = match kind {
            SecretKind::Password => (credential.password.clone(), t!("vault-secret-password")),
            SecretKind::ApiToken => (credential.api_token.clone(), t!("vault-secret-api-token")),
            SecretKind::Totp => {
                let value = Totp::parse(&credential.totp)
                    .and_then(|totp| totp.code(unix_now()))
                    .unwrap_or_default();
                (value, t!("vault-secret-totp"))
            }
        };
        if value.is_empty() {
            self.vault_toast(t!("vault-copy-missing-secret", kind = label));
            return;
        }
        self.vault.touch();
        self.set_clipboard(value.clone(), false);
        #[cfg(windows)]
        crate::windows::mark_secret_clipboard();
        self.vault.copy = Some((value, Instant::now() + COPY_CLEAR));
        self.vault_toast(t!(
            "vault-copy-secret-toast",
            kind = label,
            seconds = COPY_CLEAR.as_secs()
        ));
    }

    /// 用户名属于可公开的检索信息，复制后不启动秘密的自动清除计时。
    fn vault_copy_username(&mut self, id: &str) {
        let Some(username) = self
            .vault
            .session
            .as_ref()
            .and_then(|session| session.data().credential(id))
            .map(|credential| credential.username.clone())
        else {
            return;
        };
        if username.is_empty() {
            self.vault_toast(t!("vault-copy-missing-username"));
            return;
        }
        self.set_clipboard(username, false);
        self.vault_toast(t!("vault-copy-username-toast"));
    }

    /// 复制当前正在显示的离线恢复密钥；这是秘密，同样启用 30 秒清除计时。
    fn vault_copy_recovery(&mut self) {
        let Some(key) = self.vault.recovery_key.clone() else {
            return;
        };
        self.set_clipboard(key.clone(), false);
        #[cfg(windows)]
        crate::windows::mark_secret_clipboard();
        self.vault.copy = Some((key, Instant::now() + COPY_CLEAR));
        self.vault_toast(t!(
            "vault-copy-recovery-toast",
            seconds = COPY_CLEAR.as_secs()
        ));
        self.request_redraw();
    }

    /// 工作台、编辑器对话框和筛选条的按钮动作。
    fn vault_content_action(&mut self, action: VaultButton) {
        use VaultButton::*;
        match action {
            NewTarget => self.open_target_dialog(None),
            EditTarget => self.open_target_dialog(self.vault.target_id.clone()),
            DeleteTarget => self.open_delete_target_dialog(),
            NewCredential => self.open_credential_dialog(None, self.vault.target_id.clone()),
            SaveTarget => self.vault_save_target(),
            SaveCredential => self.vault_save_credential(),
            SavePassword => self.vault_save_password(),
            Confirm => self.vault_confirm(),
            Cancel => self.vault_close_dialog(),
            View(mode) => {
                self.vault.view = mode;
                if mode == ViewMode::Credentials {
                    self.vault.detail_scroll = 0.0;
                } else {
                    self.vault.normalize_selection();
                }
            }
            ClearFilters => {
                self.vault.env = None;
                self.vault.platform = None;
                self.vault.tag = None;
                self.vault_after_filter_change();
            }
            CycleEnvironment => self.cycle_environment_filter(),
            CyclePlatform => self.cycle_platform_filter(),
            CycleTag => self.cycle_tag_filter(),
            GeneratorOpen => self.open_generator(),
            GeneratorAgain => self.vault_regenerate(),
            GeneratorApply => self.vault_apply_generated(),
            GeneratorClose => {
                self.vault.generator_open = false;
                self.vault.generated = None;
            }
            GeneratorToggle(index) => self.vault_toggle_generator(index),
            ChangeMaster => self.open_password_dialog(),
            RotateRecovery => self.open_confirm(
                ConfirmKind::RotateRecovery,
                t!("vault-confirm-rotate-title"),
                t!("vault-confirm-rotate-message"),
                t!("vault-confirm-rotate-confirm"),
            ),
            HelloEnable => self.open_confirm(
                ConfirmKind::EnableHello,
                t!("vault-confirm-hello-enable-title"),
                t!("vault-confirm-hello-enable-message"),
                t!("vault-confirm-hello-enable-confirm"),
            ),
            HelloDisable => self.open_confirm(
                ConfirmKind::DisableHello,
                t!("vault-confirm-hello-disable-title"),
                t!("vault-confirm-hello-disable-message"),
                t!("vault-confirm-hello-disable-confirm"),
            ),
            _ => {}
        }
    }

    fn open_generator(&mut self) {
        if !matches!(self.vault.dialog, Some(VaultDialog::Credential { .. })) {
            return;
        }
        self.vault.generator_open = !self.vault.generator_open;
        if self.vault.generator_open {
            let length = self.vault.generator.length.to_string();
            self.vault
                .field_mut(VaultField::GeneratorLength)
                .set_text(&length);
            self.vault.generated = None;
            self.vault_regenerate();
        } else {
            self.vault.generated = None;
        }
    }

    fn cycle_environment_filter(&mut self) {
        let options = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().environments())
            .unwrap_or_default();
        self.vault.env = next_choice(self.vault.env.as_deref(), &options);
        self.vault_after_filter_change();
    }

    fn cycle_platform_filter(&mut self) {
        let options = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().platforms())
            .unwrap_or_default();
        self.vault.platform = next_choice(self.vault.platform.as_deref(), &options);
        self.vault_after_filter_change();
    }

    fn cycle_tag_filter(&mut self) {
        let options = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().tags())
            .unwrap_or_default();
        self.vault.tag = next_choice(self.vault.tag.as_deref(), &options);
        self.vault_after_filter_change();
    }

    /// 按当前选项生成一条新密码；它只进入尚未保存的表单。
    fn vault_regenerate(&mut self) {
        let length = self
            .vault
            .field(VaultField::GeneratorLength)
            .text()
            .trim()
            .parse::<usize>();
        match length {
            Ok(value) if (8..=64).contains(&value) => self.vault.generator.length = value,
            _ => {
                self.vault_toast(t!("vault-generator-length-invalid"));
                return;
            }
        }
        match generate_password(&self.vault.generator) {
            Ok(password) => self.vault.generated = Some(password),
            Err(error) => self.vault_toast(t!("vault-generator-failed", error = error.to_string())),
        }
    }

    fn vault_apply_generated(&mut self) {
        let Some(password) = self.vault.generated.clone() else {
            return;
        };
        self.vault
            .field_mut(VaultField::CredPassword)
            .set_text(&password);
        self.vault.generator_open = false;
        self.vault.generated = None;
        self.vault.focus = Some(VaultField::CredPassword);
        self.set_focus(Focus::Vault);
        self.vault_toast(t!("vault-generator-applied"));
    }

    fn vault_toggle_generator(&mut self, index: u8) {
        let options = &mut self.vault.generator;
        let flags = [
            options.uppercase,
            options.lowercase,
            options.digits,
            options.symbols,
        ];
        let at = usize::from(index);
        if at >= flags.len() {
            return;
        }
        if flags[at] && flags.iter().filter(|enabled| **enabled).count() <= 1 {
            self.vault_toast(t!("vault-generator-keep-one"));
            return;
        }
        match at {
            0 => options.uppercase = !options.uppercase,
            1 => options.lowercase = !options.lowercase,
            2 => options.digits = !options.digits,
            _ => options.symbols = !options.symbols,
        }
    }
}

fn next_choice(current: Option<&str>, options: &[String]) -> Option<String> {
    let first = options.first()?;
    let Some(current) = current else {
        return Some(first.clone());
    };
    match options.iter().position(|option| option == current) {
        Some(index) if index + 1 < options.len() => Some(options[index + 1].clone()),
        Some(_) => None,
        None => Some(first.clone()),
    }
}

fn toggle_choice(current: Option<&str>, value: &str) -> Option<String> {
    (current != Some(value)).then(|| value.to_owned())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl App {
    /// 工具箱当前是否正拦着键盘：有对话框，或还在解锁、首次设置、恢复等页面。
    pub(crate) fn vault_keyboard_modal(&self) -> bool {
        self.vault_tab_active()
            && (self.vault.dialog.is_some() || self.vault.screen != Screen::Main)
    }

    /// 当前文本焦点是否是多行字段；多行字段的普通回车应换行。
    fn vault_focus_is_multiline(&self) -> bool {
        matches!(
            self.vault.focus,
            Some(VaultField::TargetAddresses | VaultField::TargetNotes | VaultField::CredNotes)
        )
    }

    fn vault_insert_newline(&mut self) {
        self.edit_field(|field| field.insert("\n"));
    }

    /// 处理工具箱页面和对话框的按键，返回这次按键是否已经归工具箱处理。
    ///
    /// 对话框和解锁页是模态的：除 Enter/Esc 与输入编辑外不改动底层界面。主页面只有文本
    /// 输入框获得焦点时取键，其余快捷键留给键位表。
    pub(crate) fn on_key_vault(&mut self, event: &KeyEvent, base: &str, cmd: bool) -> bool {
        if !self.vault_tab_active() {
            return false;
        }
        let dialog = self.vault.dialog.clone();
        let modal = self.vault_keyboard_modal();
        self.vault.touch();
        let enter = matches!(event.logical_key, Key::Named(NamedKey::Enter));
        let escape = matches!(event.logical_key, Key::Named(NamedKey::Escape));

        if enter {
            if let Some(dialog) = &dialog {
                match dialog {
                    // 确认框默认走取消，避免回车误删。
                    VaultDialog::Confirm { .. } => {
                        self.vault_action(VaultButton::Cancel);
                    }
                    VaultDialog::Target { .. } => {
                        if cmd || !self.vault_focus_is_multiline() {
                            self.vault_save_target();
                        } else {
                            self.vault_insert_newline();
                        }
                    }
                    VaultDialog::Credential { .. } => {
                        if cmd || !self.vault_focus_is_multiline() {
                            self.vault_save_credential();
                        } else {
                            self.vault_insert_newline();
                        }
                    }
                    VaultDialog::Password => self.vault_save_password(),
                }
                return true;
            }
            match self.vault.screen {
                Screen::Locked => self.vault_unlock(),
                Screen::Setup => self.vault_create(),
                Screen::Reset => self.vault_reset_master(),
                Screen::Recovery => self.vault_recovery_done(),
                Screen::Main => {}
            }
            return true;
        }

        if escape {
            if self.vault.generator_open && matches!(dialog, Some(VaultDialog::Credential { .. })) {
                self.vault.generator_open = false;
                self.request_redraw();
                return true;
            }
            if dialog.is_some() {
                self.vault_close_dialog();
                return true;
            }
            if matches!(self.vault.screen, Screen::Setup | Screen::Reset) {
                self.vault_back_to_lock();
                return true;
            }
            if self.vault.screen == Screen::Main && self.vault.focus.is_some() {
                self.set_vault_focus(None);
                return true;
            }
            return modal;
        }

        if cmd && base.eq_ignore_ascii_case("v") {
            if self.vault.focus.is_some() {
                self.paste();
            }
            return modal || self.vault.focus.is_some();
        }

        if self.vault.focus.is_some() {
            self.on_key_field(event, base, cmd);
            if !modal {
                let before = self.vault.target_id.clone();
                self.vault.normalize_selection();
                if before != self.vault.target_id {
                    self.vault.detail_scroll = 0.0;
                    self.vault.reveal.clear();
                }
            }
            return true;
        }
        modal
    }

    /// 返回窗口坐标处当前的工具箱命中目标；只应按最新一帧的命中区域调用。
    fn vault_hit_at(&self, x: f32, y: f32) -> Option<VaultHit> {
        self.vault
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit.clone())
    }

    /// 按当前指针更新工具箱悬停项；离开工具箱或侧栏被模态框覆盖时清空。
    pub(crate) fn vault_pointer_move(&mut self, x: f32, y: f32) {
        let tab = self.vault_tab_active();
        let sidebar = self.panels.sidebar.visible
            && self.panels.sidebar.view == crate::layout::SidebarView::Vault;
        let in_editor = tab && self.layout.editor.contains(x, y);
        let in_sidebar = sidebar && self.layout.tree.contains(x, y);
        let hit = if in_editor || (in_sidebar && !self.vault_keyboard_modal()) {
            self.vault_hit_at(x, y)
        } else {
            None
        };
        if self.vault.hovered != hit {
            self.vault.hovered = hit;
            self.request_redraw();
        }
        if self.vault.pressed.is_some() && !in_editor && !in_sidebar {
            self.vault.pressed = None;
            self.request_redraw();
        }
    }

    /// 松开鼠标时结束按钮按压，并按当前命中刷新悬停。
    pub(crate) fn vault_pointer_up(&mut self) {
        let pressed = self.vault.pressed.take().is_some();
        let (x, y) = self.pointer.mouse;
        self.vault_pointer_move(x, y);
        if pressed {
            self.request_redraw();
        }
    }

    /// 工具箱区域应显示的鼠标指针；不在区域内或正在拖其他部件时返回 `None`。
    pub(crate) fn vault_cursor_icon(&self, x: f32, y: f32) -> Option<winit::window::CursorIcon> {
        if !matches!(self.pointer.drag, crate::app::Drag::None) {
            return None;
        }
        let tab = self.vault_tab_active();
        let sidebar = self.panels.sidebar.visible
            && self.panels.sidebar.view == crate::layout::SidebarView::Vault;
        let in_editor = tab && self.layout.editor.contains(x, y);
        let in_sidebar = sidebar && self.layout.tree.contains(x, y);
        if !in_editor && !in_sidebar {
            return None;
        }
        if in_sidebar && self.vault_keyboard_modal() {
            return Some(winit::window::CursorIcon::Default);
        }
        Some(match self.vault_hit_at(x, y) {
            Some(VaultHit::Focus(_)) => winit::window::CursorIcon::Text,
            Some(_) => winit::window::CursorIcon::Pointer,
            None => winit::window::CursorIcon::Default,
        })
    }

    /// 在工具箱的编辑区或侧栏内容区内占用鼠标按下；模态时吞掉侧栏的点击。
    pub(crate) fn vault_mouse_down(&mut self, button: MouseButton, x: f32, y: f32) -> bool {
        let tab = self.vault_tab_active();
        let sidebar = self.panels.sidebar.visible
            && self.panels.sidebar.view == crate::layout::SidebarView::Vault;
        let in_editor = tab && self.layout.editor.contains(x, y);
        let in_sidebar = sidebar && self.layout.tree.contains(x, y);
        if !in_editor && !in_sidebar {
            return false;
        }
        let modal = self.vault_keyboard_modal();
        if modal && in_sidebar {
            return true;
        }
        self.vault.touch();
        if button == MouseButton::Left && (!modal || in_editor) {
            self.vault.pressed = self.vault_hit_at(x, y);
            self.vault_click(x, y);
        }
        self.request_redraw();
        true
    }

    /// 在工具箱的主列表或详情视口里滚动；返回事件是否已归工具箱。
    pub(crate) fn vault_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        let tab = self.vault_tab_active();
        let sidebar = self.panels.sidebar.visible
            && self.panels.sidebar.view == crate::layout::SidebarView::Vault;
        if !tab && !sidebar {
            return false;
        }
        let (x, y) = self.pointer.mouse;
        let in_editor = tab && self.layout.editor.contains(x, y);
        let in_sidebar = sidebar && self.layout.tree.contains(x, y);
        if !in_editor && !in_sidebar {
            return false;
        }
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, lines) => lines * 48.0,
            MouseScrollDelta::PixelDelta(point) => point.y as f32,
        };
        if self.vault_keyboard_modal() {
            if in_editor && let Some(viewport) = self.vault.dialog_viewport {
                let max = (self.vault.dialog_content_h - viewport.h).max(0.0);
                self.vault.dialog_scroll = (self.vault.dialog_scroll - dy).clamp(0.0, max);
                self.request_redraw();
            }
            return true;
        }
        if dy == 0.0 || !in_editor {
            return true;
        }
        let mut changed = false;
        if let Some(rect) = self.vault.targets_viewport
            && rect.contains(x, y)
        {
            let max = (self.vault.targets_content_h - rect.h).max(0.0);
            let next = (self.vault.targets_scroll - dy).clamp(0.0, max);
            changed = next != self.vault.targets_scroll;
            self.vault.targets_scroll = next;
        }
        if let Some(rect) = self.vault.detail_viewport
            && rect.contains(x, y)
        {
            let max = (self.vault.detail_content_h - rect.h).max(0.0);
            let next = (self.vault.detail_scroll - dy).clamp(0.0, max);
            changed |= next != self.vault.detail_scroll;
            self.vault.detail_scroll = next;
        }
        if changed {
            self.vault.touch();
            self.request_redraw();
        }
        true
    }
}
