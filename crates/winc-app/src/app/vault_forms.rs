//! 密码工具箱的表单动作：解锁、创建、恢复密钥、设置、备份恢复与目标/凭据编辑。

use winc_i18n::t;
use winc_vault::{Credential, KdfParams, Target, Vault, VaultData, VaultSession, validate_totp};

use super::vault::*;
use super::{App, Focus, UserEvent};

impl App {
    fn vault_auth_error(&mut self, message: impl Into<String>) {
        self.vault.error = Some(message.into());
        self.request_redraw();
    }

    fn vault_unlocked(&mut self, session: VaultSession) {
        self.vault.session = Some(session);
        self.vault.pending_hello = None;
        self.vault.screen = Screen::Main;
        self.vault.error = None;
        self.vault.focus = None;
        self.vault
            .field_mut(VaultField::UnlockPassword)
            .set_text("");
        self.vault.touch();
        self.vault.normalize_selection();
        self.set_focus(Focus::Vault);
        self.vault_toast(t!("vault-unlocked-toast"));
    }

    pub(super) fn vault_unlock(&mut self) {
        self.vault.error = None;
        let Some(vault) = self.vault.vault.clone() else {
            self.vault_auth_error(t!("vault-not-created"));
            return;
        };
        let password = self
            .vault
            .field(VaultField::UnlockPassword)
            .text()
            .to_owned();
        if password.is_empty() {
            self.vault.focus = Some(VaultField::UnlockPassword);
            self.set_focus(Focus::Vault);
            self.vault_auth_error(t!("vault-enter-master"));
            return;
        }
        match vault.open_with_password(&password) {
            Ok(session) => self.vault_unlocked(session),
            Err(error) => {
                self.vault.focus = Some(VaultField::UnlockPassword);
                self.set_focus(Focus::Vault);
                self.vault_auth_error(t!("vault-unlock-failed", error = error.to_string()));
            }
        }
    }

    pub(super) fn vault_unlock_hello(&mut self) {
        let Some(vault) = self.vault.vault.clone() else {
            self.vault.error = None;
            self.vault_auth_error(t!("vault-not-created"));
            return;
        };
        if self.vault.pending_hello.is_some() {
            return;
        }
        if let Err(message) = super::vault_hello::ready(HelloKind::Unlock) {
            self.vault.error = None;
            self.vault_auth_error(message);
            return;
        }
        self.vault.error = None;
        self.vault_start_hello(
            HelloKind::Unlock,
            super::vault_hello::Job::Unlock(Box::new(vault)),
        );
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    fn vault_start_hello(&mut self, kind: HelloKind, job: super::vault_hello::Job) {
        let ticket = self.vault.next_hello_ticket;
        self.vault.next_hello_ticket = ticket.wrapping_add(1);
        self.vault.pending_hello = Some(PendingHello { ticket, kind });
        let Some(proxy) = self.link.proxy.clone() else {
            return;
        };
        super::vault_hello::prompt(move |verified| {
            let proxy = proxy.clone();
            winc_editor::background::spawn_blocking(move || {
                let result = super::vault_hello::finish(job, verified);
                let _ = proxy.send_event(UserEvent::VaultHello(Box::new(
                    super::vault_hello::Finished { ticket, result },
                )));
            });
        });
    }

    pub(super) fn vault_show_setup(&mut self) {
        if self.vault.vault.is_some() {
            self.vault_auth_error(t!("vault-already-exists"));
            return;
        }
        self.vault.screen = Screen::Setup;
        self.vault.pending_hello = None;
        self.vault.error = None;
        self.vault.ack = false;
        self.vault_clear(&[VaultField::SetupPassword, VaultField::SetupConfirm]);
        self.vault.focus = Some(VaultField::SetupPassword);
        self.set_focus(Focus::Vault);
    }

    pub(super) fn vault_show_reset(&mut self) {
        self.vault.screen = Screen::Reset;
        self.vault.pending_hello = None;
        self.vault.error = None;
        self.vault.ack = false;
        self.vault_clear(&[
            VaultField::ResetRecovery,
            VaultField::ResetPassword,
            VaultField::ResetConfirm,
        ]);
        self.vault.focus = Some(VaultField::ResetRecovery);
        self.set_focus(Focus::Vault);
    }

    pub(super) fn vault_back_to_lock(&mut self) {
        self.vault.screen = Screen::Locked;
        self.vault.pending_hello = None;
        self.vault.error = None;
        self.vault_clear(&[
            VaultField::UnlockPassword,
            VaultField::SetupPassword,
            VaultField::SetupConfirm,
            VaultField::ResetRecovery,
            VaultField::ResetPassword,
            VaultField::ResetConfirm,
        ]);
        self.vault.focus = None;
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    pub(super) fn vault_create(&mut self) {
        self.vault.error = None;
        if self.vault.vault.is_some() {
            self.vault_auth_error(t!("vault-already-exists"));
            return;
        }
        let password = self
            .vault
            .field(VaultField::SetupPassword)
            .text()
            .to_owned();
        let confirm = self.vault.field(VaultField::SetupConfirm).text().to_owned();
        if password.chars().count() < MIN_PASSWORD {
            self.vault_auth_error(t!("vault-master-too-short"));
            self.vault.focus = Some(VaultField::SetupPassword);
            self.set_focus(Focus::Vault);
            return;
        }
        if password != confirm {
            self.vault_auth_error(t!("vault-master-mismatch"));
            self.vault.focus = Some(VaultField::SetupConfirm);
            self.set_focus(Focus::Vault);
            return;
        }
        if !self.vault.ack {
            self.vault_auth_error(t!("vault-setup-ack-required"));
            return;
        }
        let created = match Vault::create(&password, &VaultData::new(), &KdfParams::default()) {
            Ok(created) => created,
            Err(error) => {
                self.vault_auth_error(t!("vault-create-failed", error = error.to_string()));
                return;
            }
        };
        let recovery_key = created.recovery_key.as_str().to_owned();
        self.vault.session = Some(created.session);
        if !self.vault_persist() {
            self.vault.session = None;
            self.vault_auth_error(t!("vault-create-write-failed"));
            return;
        }
        self.vault.screen = Screen::Recovery;
        self.vault.recovery_key = Some(recovery_key);
        self.vault.ack = false;
        self.vault.error = None;
        self.vault.focus = None;
        self.vault_clear(&[
            VaultField::SetupPassword,
            VaultField::SetupConfirm,
            VaultField::UnlockPassword,
        ]);
        self.vault.touch();
        self.vault_toast(t!("vault-created-toast"));
    }

    pub(super) fn vault_recovery_done(&mut self) {
        if self.vault.session.is_none() {
            return;
        }
        if !self.vault.ack {
            self.vault_auth_error(t!("vault-recovery-ack-required"));
            return;
        }
        self.vault.screen = Screen::Main;
        self.vault.ack = false;
        self.vault.recovery_key = None;
        self.vault.error = None;
        self.vault.focus = None;
        self.vault.touch();
        self.vault.normalize_selection();
        self.set_focus(Focus::Vault);
        self.vault_toast(t!("vault-recovery-done-toast"));
    }
}

impl App {
    pub(super) fn vault_reset_master(&mut self) {
        self.vault.error = None;
        let Some(vault) = self.vault.vault.clone() else {
            self.vault_auth_error(t!("vault-not-resettable"));
            return;
        };
        let recovery = self
            .vault
            .field(VaultField::ResetRecovery)
            .text()
            .to_owned();
        let password = self
            .vault
            .field(VaultField::ResetPassword)
            .text()
            .to_owned();
        let confirm = self.vault.field(VaultField::ResetConfirm).text().to_owned();
        if recovery.trim().is_empty() {
            self.vault.focus = Some(VaultField::ResetRecovery);
            self.set_focus(Focus::Vault);
            self.vault_auth_error(t!("vault-enter-recovery-key"));
            return;
        }
        if password.chars().count() < MIN_PASSWORD {
            self.vault.focus = Some(VaultField::ResetPassword);
            self.set_focus(Focus::Vault);
            self.vault_auth_error(t!("vault-new-master-too-short"));
            return;
        }
        if password != confirm {
            self.vault.focus = Some(VaultField::ResetConfirm);
            self.set_focus(Focus::Vault);
            self.vault_auth_error(t!("vault-new-master-mismatch"));
            return;
        }
        let mut session = match vault.open_with_recovery_key(&recovery) {
            Ok(session) => session,
            Err(error) => {
                self.vault.focus = Some(VaultField::ResetRecovery);
                self.set_focus(Focus::Vault);
                self.vault_auth_error(t!(
                    "vault-recovery-unlock-failed",
                    error = error.to_string()
                ));
                return;
            }
        };
        let new_key = match session.reset_master_password_with_recovery(&recovery, &password) {
            Ok(key) => key.as_str().to_owned(),
            Err(error) => {
                self.vault_auth_error(t!("vault-reset-failed", error = error.to_string()));
                return;
            }
        };
        self.vault.session = Some(session);
        if !self.vault_persist() {
            self.vault.session = None;
            self.vault_auth_error(t!("vault-reset-write-failed"));
            return;
        }
        self.vault.screen = Screen::Recovery;
        self.vault.recovery_key = Some(new_key);
        self.vault.ack = false;
        self.vault.error = None;
        self.vault.focus = None;
        self.vault_clear(&[
            VaultField::ResetRecovery,
            VaultField::ResetPassword,
            VaultField::ResetConfirm,
        ]);
        self.vault.touch();
        self.vault_toast(t!("vault-reset-toast"));
    }
}

impl App {
    pub(super) fn vault_open_settings(&mut self) {
        if self.vault.session.is_none() {
            return;
        }
        self.vault.error = None;
        self.vault.focus = None;
        self.vault.touch();
        self.open_settings_target(crate::winc::SettingsTarget::Page(
            crate::layout::SettingsPage::Vault,
        ));
    }

    pub(super) fn vault_close_dialog(&mut self) {
        if matches!(self.vault.dialog, Some(VaultDialog::Credential { .. })) {
            self.vault_clear_credential_fields();
        }
        self.vault.dialog = None;
        self.vault.error = None;
        self.vault.generator_open = false;
        self.vault.generated = None;
        self.vault.focus = None;
        self.vault.links.clear();
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    pub(super) fn open_password_dialog(&mut self) {
        if self.vault.session.is_none() {
            return;
        }
        self.vault.dialog = Some(VaultDialog::Password);
        self.vault.error = None;
        self.vault.focus = Some(VaultField::ChangeCurrent);
        self.vault_clear(&[
            VaultField::ChangeCurrent,
            VaultField::ChangeNew,
            VaultField::ChangeConfirm,
        ]);
        self.set_focus(Focus::Vault);
        self.vault.touch();
        self.request_redraw();
    }

    pub(super) fn vault_save_password(&mut self) {
        self.vault.error = None;
        let current = self
            .vault
            .field(VaultField::ChangeCurrent)
            .text()
            .to_owned();
        let new = self.vault.field(VaultField::ChangeNew).text().to_owned();
        let confirm = self
            .vault
            .field(VaultField::ChangeConfirm)
            .text()
            .to_owned();
        if current.is_empty() {
            self.vault.error = Some(t!("vault-enter-current-master").into());
            self.vault.focus = Some(VaultField::ChangeCurrent);
            return;
        }
        if new.chars().count() < MIN_PASSWORD {
            self.vault.error = Some(t!("vault-new-master-too-short").into());
            self.vault.focus = Some(VaultField::ChangeNew);
            return;
        }
        if new != confirm {
            self.vault.error = Some(t!("vault-new-master-mismatch").into());
            self.vault.focus = Some(VaultField::ChangeConfirm);
            return;
        }
        let result = match self.vault.session.as_mut() {
            Some(session) => session
                .change_master_password(&current, &new)
                .map_err(|error| error.to_string()),
            None => Err(t!("vault-vault-locked").to_owned()),
        };
        if let Err(error) = result {
            self.vault.error = Some(t!("vault-change-master-failed", error = error.to_string()));
            self.vault.focus = Some(VaultField::ChangeCurrent);
            return;
        }
        let saved = self.vault_persist();
        self.vault.vault = self
            .vault
            .session
            .as_ref()
            .map(|session| session.vault().clone());
        self.vault_clear(&[
            VaultField::ChangeCurrent,
            VaultField::ChangeNew,
            VaultField::ChangeConfirm,
        ]);
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.touch();
        if saved {
            self.vault_toast(t!("vault-master-changed-toast"));
        } else {
            self.vault.error = Some(t!("vault-master-change-write-failed").into());
            self.request_redraw();
        }
    }
}

impl App {
    #[allow(
        clippy::disallowed_methods,
        reason = "只访问本机：凭据库备份写入用户在本机选择的路径"
    )]
    pub(super) fn vault_backup(&mut self) {
        if self.vault.session.is_none() {
            return;
        }
        if !self.vault_persist() {
            return;
        }
        let json = match self.vault.session.as_mut().map(VaultSession::to_json) {
            Some(Ok(json)) => json,
            _ => {
                self.vault.error = Some(t!("vault-backup-serialize-failed").into());
                self.request_redraw();
                return;
            }
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title(t!("vault-backup-save-title"))
            .set_file_name("winc-vault-backup.json")
            .add_filter(t!("vault-backup-filter"), &["json"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, json.as_bytes()) {
            Ok(()) => self.vault_toast(t!("vault-backup-saved-toast")),
            Err(error) => {
                self.vault.error = Some(t!("vault-backup-write-failed", error = error.to_string()));
                self.request_redraw();
            }
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "只访问本机：读取用户在本机选择的凭据库备份"
    )]
    pub(super) fn vault_restore(&mut self) {
        self.vault.error = None;
        let Some(path) = rfd::FileDialog::new()
            .set_title(t!("vault-backup-open-title"))
            .add_filter(t!("vault-backup-filter"), &["json"])
            .pick_file()
        else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.vault.error = Some(t!("vault-backup-read-failed", error = error.to_string()));
                self.request_redraw();
                return;
            }
        };
        let vault = match Vault::from_json(&text) {
            Ok(vault) => vault,
            Err(error) => {
                self.vault.error = Some(t!("vault-backup-invalid", error = error.to_string()));
                self.request_redraw();
                return;
            }
        };
        if !self.vault_write_json(&text) {
            self.vault.error = Some(t!("vault-restore-write-failed").into());
            self.request_redraw();
            return;
        }
        if let Some((expected, _)) = self.vault.copy.take()
            && self.clipboard_text().as_deref() == Some(expected.as_str())
        {
            self.set_clipboard(String::new(), false);
        }
        let mut fresh = VaultState::new();
        fresh.vault = Some(vault);
        fresh.screen = Screen::Locked;
        self.vault = fresh;
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.vault_toast(t!("vault-restored-toast"));
    }
}

impl App {
    pub(super) fn open_target_dialog(&mut self, id: Option<String>) {
        let editing = id
            .as_deref()
            .and_then(|id| self.vault.session.as_ref()?.data().target(id).cloned());
        if id.is_some() && editing.is_none() {
            self.vault_toast(t!("vault-target-not-found-edit"));
            return;
        }
        let target = editing.unwrap_or_default();
        self.vault
            .field_mut(VaultField::TargetName)
            .set_text(&target.name);
        self.vault
            .field_mut(VaultField::TargetAddresses)
            .set_text(&target.addresses.join("\n"));
        self.vault
            .field_mut(VaultField::TargetEnvironment)
            .set_text(&target.environment);
        self.vault
            .field_mut(VaultField::TargetPlatform)
            .set_text(&target.platform);
        self.vault
            .field_mut(VaultField::TargetNotes)
            .set_text(&target.notes);
        self.vault
            .field_mut(VaultField::TargetTags)
            .set_text(&target.tags.join(t!("vault-list-separator")));
        self.vault.dialog = Some(VaultDialog::Target { id });
        self.vault.error = None;
        self.vault.links.clear();
        self.vault.focus = Some(VaultField::TargetName);
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    pub(super) fn open_credential_dialog(&mut self, id: Option<String>, target_id: Option<String>) {
        let editing = id
            .as_deref()
            .and_then(|id| self.vault.session.as_ref()?.data().credential(id).cloned());
        if id.is_some() && editing.is_none() {
            self.vault_toast(t!("vault-credential-not-found-edit"));
            return;
        }
        let credential = editing.clone().unwrap_or_default();
        let links = match &editing {
            Some(credential) => self
                .vault
                .session
                .as_ref()
                .map(|session| {
                    session
                        .data()
                        .targets
                        .iter()
                        .filter(|target| target.credential_ids.contains(&credential.id))
                        .map(|target| target.id.clone())
                        .collect()
                })
                .unwrap_or_default(),
            None => target_id
                .clone()
                .filter(|id| {
                    self.vault
                        .session
                        .as_ref()
                        .is_some_and(|session| session.data().target(id).is_some())
                })
                .into_iter()
                .collect(),
        };
        self.vault
            .field_mut(VaultField::CredName)
            .set_text(&credential.name);
        self.vault
            .field_mut(VaultField::CredUsername)
            .set_text(&credential.username);
        self.vault
            .field_mut(VaultField::CredPassword)
            .set_text(&credential.password);
        self.vault
            .field_mut(VaultField::CredApiToken)
            .set_text(&credential.api_token);
        self.vault
            .field_mut(VaultField::CredTotp)
            .set_text(&credential.totp);
        self.vault
            .field_mut(VaultField::CredNotes)
            .set_text(&credential.notes);
        self.vault
            .field_mut(VaultField::CredTags)
            .set_text(&credential.tags.join(t!("vault-list-separator")));
        self.vault
            .field_mut(VaultField::CredSshKey)
            .set_text(&credential.ssh_key_path);
        self.vault
            .field_mut(VaultField::CredCert)
            .set_text(&credential.cert_path);
        self.vault.links = links;
        self.vault.generator_open = false;
        self.vault.generated = None;
        self.vault.dialog = Some(VaultDialog::Credential { id, target_id });
        self.vault.error = None;
        self.vault.focus = Some(VaultField::CredName);
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    pub(super) fn vault_save_target(&mut self) {
        self.vault.error = None;
        let name = self
            .vault
            .field(VaultField::TargetName)
            .text()
            .trim()
            .to_owned();
        if name.is_empty() {
            self.vault.error = Some(t!("vault-target-name-required").into());
            self.vault.focus = Some(VaultField::TargetName);
            self.set_focus(Focus::Vault);
            return;
        }
        let Some(VaultDialog::Target { id }) = self.vault.dialog.clone() else {
            return;
        };
        let addresses = vault_lines(self.vault.field(VaultField::TargetAddresses).text());
        let environment = self
            .vault
            .field(VaultField::TargetEnvironment)
            .text()
            .trim()
            .to_owned();
        let platform = self
            .vault
            .field(VaultField::TargetPlatform)
            .text()
            .trim()
            .to_owned();
        let notes = self
            .vault
            .field(VaultField::TargetNotes)
            .text()
            .trim()
            .to_owned();
        let tags = vault_tags(self.vault.field(VaultField::TargetTags).text());
        let editing = id.is_some();
        let target = match id.as_deref() {
            Some(target_id) => match self
                .vault
                .session
                .as_ref()
                .and_then(|session| session.data().target(target_id))
                .cloned()
            {
                Some(mut target) => {
                    target.name = name;
                    target.addresses = addresses;
                    target.environment = environment;
                    target.platform = platform;
                    target.notes = notes;
                    target.tags = tags;
                    target
                }
                None => {
                    self.vault.error = Some(t!("vault-target-not-found-edit").into());
                    return;
                }
            },
            None => match Target::new(name) {
                Ok(mut target) => {
                    target.addresses = addresses;
                    target.environment = environment;
                    target.platform = platform;
                    target.notes = notes;
                    target.tags = tags;
                    target
                }
                Err(error) => {
                    self.vault.error =
                        Some(t!("vault-target-create-failed", error = error.to_string()));
                    return;
                }
            },
        };
        let before = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().clone());
        let saved = match self.vault.session.as_mut() {
            Some(session) => session.data_mut().upsert_target(target.clone()),
            None => return,
        };
        if let Err(error) = saved {
            self.vault.error = Some(t!("vault-target-save-failed", error = error.to_string()));
            return;
        }
        if !self.vault_persist() {
            if let (Some(session), Some(before)) = (self.vault.session.as_mut(), before) {
                *session.data_mut() = before;
            }
            return;
        }
        self.vault.target_id = Some(target.id);
        self.vault.view = ViewMode::Targets;
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.error = None;
        self.vault.links.clear();
        self.vault.touch();
        self.vault_toast(if editing {
            t!("vault-target-updated-toast")
        } else {
            t!("vault-target-created-toast")
        });
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    pub(super) fn vault_save_credential(&mut self) {
        self.vault.error = None;
        let Some(VaultDialog::Credential { id, .. }) = self.vault.dialog.clone() else {
            return;
        };
        let totp = self
            .vault
            .field(VaultField::CredTotp)
            .text()
            .trim()
            .to_owned();
        if !totp.is_empty() && validate_totp(&totp).is_err() {
            self.vault.error = Some(t!("vault-totp-invalid").into());
            self.vault.focus = Some(VaultField::CredTotp);
            self.set_focus(Focus::Vault);
            return;
        }
        let editing = id.is_some();
        let mut credential = match id.as_deref() {
            Some(credential_id) => match self
                .vault
                .session
                .as_ref()
                .and_then(|session| session.data().credential(credential_id))
                .cloned()
            {
                Some(credential) => credential,
                None => {
                    self.vault.error = Some(t!("vault-credential-not-found-edit").into());
                    return;
                }
            },
            None => match Credential::new() {
                Ok(credential) => credential,
                Err(error) => {
                    self.vault.error = Some(t!(
                        "vault-credential-create-failed",
                        error = error.to_string()
                    ));
                    return;
                }
            },
        };
        credential.name = self
            .vault
            .field(VaultField::CredName)
            .text()
            .trim()
            .to_owned();
        credential.username = self
            .vault
            .field(VaultField::CredUsername)
            .text()
            .trim()
            .to_owned();
        credential.password = self.vault.field(VaultField::CredPassword).text().to_owned();
        credential.api_token = self.vault.field(VaultField::CredApiToken).text().to_owned();
        credential.totp = totp;
        credential.notes = self
            .vault
            .field(VaultField::CredNotes)
            .text()
            .trim()
            .to_owned();
        credential.tags = vault_tags(self.vault.field(VaultField::CredTags).text());
        credential.ssh_key_path = self
            .vault
            .field(VaultField::CredSshKey)
            .text()
            .trim()
            .to_owned();
        credential.cert_path = self
            .vault
            .field(VaultField::CredCert)
            .text()
            .trim()
            .to_owned();
        let links = self.vault.links.clone();
        let before = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().clone());
        let (saved, link_error) = match self.vault.session.as_mut() {
            Some(session) => {
                let result = session.data_mut().upsert_credential(credential.clone());
                let mut link_error = None;
                if result.is_ok() {
                    let target_ids: Vec<String> = session
                        .data()
                        .targets
                        .iter()
                        .map(|target| target.id.clone())
                        .collect();
                    for target_id in target_ids {
                        let outcome = if links.contains(&target_id) {
                            session
                                .data_mut()
                                .link_credential(&target_id, &credential.id)
                        } else {
                            session
                                .data_mut()
                                .unlink_credential(&target_id, &credential.id)
                        };
                        if let Err(error) = outcome {
                            link_error = Some(error);
                            break;
                        }
                    }
                }
                (result, link_error)
            }
            None => return,
        };
        if let Err(error) = saved {
            self.vault.error = Some(t!(
                "vault-credential-save-failed",
                error = error.to_string()
            ));
            return;
        }
        if let Some(error) = link_error {
            if let (Some(session), Some(before)) = (self.vault.session.as_mut(), before) {
                *session.data_mut() = before;
            }
            self.vault.error = Some(t!(
                "vault-credential-link-failed",
                error = error.to_string()
            ));
            return;
        }
        if !self.vault_persist() {
            if let (Some(session), Some(before)) = (self.vault.session.as_mut(), before) {
                *session.data_mut() = before;
            }
            return;
        }
        self.vault_clear_credential_fields();
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.links.clear();
        self.vault.generator_open = false;
        self.vault.generated = None;
        self.vault.touch();
        self.vault.normalize_selection();
        self.vault_toast(if editing {
            t!("vault-credential-updated-toast")
        } else {
            t!("vault-credential-created-toast")
        });
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    pub(super) fn open_delete_target_dialog(&mut self) {
        let target = self
            .vault
            .target_id
            .as_deref()
            .and_then(|id| self.vault.session.as_ref()?.data().target(id))
            .cloned();
        let Some(target) = target else {
            self.vault_toast(t!("vault-select-target-first"));
            return;
        };
        let count = target.credential_ids.len();
        let message = t!(
            "vault-delete-target-message",
            name = target.name.as_str(),
            count = count
        );
        self.open_confirm(
            ConfirmKind::DeleteTarget(target.id),
            t!("vault-delete-target-title"),
            &message,
            t!("vault-delete-target-confirm"),
        );
    }

    pub(super) fn open_delete_credential_dialog(&mut self, id: &str) {
        let credential = self
            .vault
            .session
            .as_ref()
            .and_then(|session| session.data().credential(id))
            .cloned();
        let Some(credential) = credential else {
            self.vault_toast(t!("vault-credential-not-found-delete"));
            return;
        };
        let name = vault_credential_label(&credential);
        let count = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().targets_for_credential(id).len())
            .unwrap_or(0);
        let message = t!(
            "vault-delete-credential-message",
            name = name.as_str(),
            count = count
        );
        self.open_confirm(
            ConfirmKind::DeleteCredential(id.to_owned()),
            t!("vault-delete-credential-title"),
            &message,
            t!("vault-delete-credential-confirm"),
        );
    }

    pub(super) fn open_confirm(
        &mut self,
        kind: ConfirmKind,
        title: &str,
        message: &str,
        confirm: &str,
    ) {
        self.vault.dialog = Some(VaultDialog::Confirm {
            kind,
            title: title.to_owned(),
            message: message.to_owned(),
            confirm: confirm.to_owned(),
        });
        self.vault.error = None;
        self.vault.focus = None;
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    pub(super) fn vault_confirm(&mut self) {
        let Some(VaultDialog::Confirm { kind, .. }) = self.vault.dialog.clone() else {
            return;
        };
        match kind {
            ConfirmKind::DeleteTarget(id) => self.vault_confirm_delete_target(&id),
            ConfirmKind::DeleteCredential(id) => self.vault_confirm_delete_credential(&id),
            ConfirmKind::RotateRecovery => self.vault_confirm_rotate_recovery(),
            ConfirmKind::EnableHello => self.vault_confirm_enable_hello(),
            ConfirmKind::DisableHello => self.vault_confirm_disable_hello(),
        }
    }

    fn vault_confirm_delete_target(&mut self, id: &str) {
        let before = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().clone());
        let removed = match self.vault.session.as_mut() {
            Some(session) => session.data_mut().delete_target(id),
            None => return,
        };
        if !removed {
            self.vault.dialog = None;
            self.vault.error = Some(t!("vault-target-gone").into());
            self.request_redraw();
            return;
        }
        if !self.vault_persist() {
            if let (Some(session), Some(before)) = (self.vault.session.as_mut(), before) {
                *session.data_mut() = before;
            }
            return;
        }
        if self.vault.target_id.as_deref() == Some(id) {
            self.vault.target_id = None;
        }
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.reveal.clear();
        self.vault.links.clear();
        self.vault.normalize_selection();
        self.vault.touch();
        self.vault_toast(t!("vault-target-deleted-toast"));
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    fn vault_confirm_delete_credential(&mut self, id: &str) {
        let before = self
            .vault
            .session
            .as_ref()
            .map(|session| session.data().clone());
        let removed = match self.vault.session.as_mut() {
            Some(session) => session.data_mut().delete_credential(id),
            None => return,
        };
        if !removed {
            self.vault.dialog = None;
            self.vault.error = Some(t!("vault-credential-gone").into());
            self.request_redraw();
            return;
        }
        if !self.vault_persist() {
            if let (Some(session), Some(before)) = (self.vault.session.as_mut(), before) {
                *session.data_mut() = before;
            }
            return;
        }
        self.vault.reveal.retain(|(credential, _)| credential != id);
        self.vault.links.remove(id);
        self.vault.dialog = None;
        self.vault.focus = None;
        self.vault.normalize_selection();
        self.vault.touch();
        self.vault_toast(t!("vault-credential-deleted-toast"));
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }
}

impl App {
    fn vault_confirm_rotate_recovery(&mut self) {
        let result = match self.vault.session.as_mut() {
            Some(session) => session
                .rotate_recovery_key()
                .map(|key| key.as_str().to_owned())
                .map_err(|error| error.to_string()),
            None => Err(t!("vault-vault-locked").to_owned()),
        };
        match result {
            Ok(key) => {
                let saved = self.vault_persist();
                self.vault.vault = self
                    .vault
                    .session
                    .as_ref()
                    .map(|session| session.vault().clone());
                self.vault.dialog = None;
                self.vault.screen = Screen::Recovery;
                self.vault.recovery_key = Some(key);
                self.vault.ack = false;
                self.vault.error = None;
                self.vault.focus = None;
                self.vault.reveal.clear();
                self.vault.touch();
                if saved {
                    self.vault_toast(t!("vault-recovery-rotate-toast"));
                } else {
                    self.vault.error = Some(t!("vault-recovery-rotate-write-failed").into());
                    self.request_redraw();
                }
            }
            Err(error) => {
                self.vault.dialog = None;
                self.vault_toast(t!(
                    "vault-recovery-rotate-failed",
                    error = error.to_string()
                ));
            }
        }
        self.set_focus(Focus::Vault);
    }

    fn vault_confirm_enable_hello(&mut self) {
        self.vault.dialog = None;
        if self.vault.session.is_none() {
            self.vault_toast(t!("vault-vault-locked"));
            self.vault.touch();
            self.set_focus(Focus::Vault);
            return;
        }
        if self.vault.pending_hello.is_some() {
            return;
        }
        if let Err(message) = super::vault_hello::ready(HelloKind::Enable) {
            self.vault_toast(message);
            self.vault.touch();
            self.set_focus(Focus::Vault);
            return;
        }
        self.vault.error = None;
        self.vault_start_hello(HelloKind::Enable, super::vault_hello::Job::Enable);
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    pub(super) fn vault_hello_finished(&mut self, finished: super::vault_hello::Finished) {
        if self
            .vault
            .pending_hello
            .as_ref()
            .map(|pending| pending.ticket)
            != Some(finished.ticket)
        {
            return;
        }
        let Some(pending) = self.vault.pending_hello.take() else {
            return;
        };
        match (pending.kind, finished.result) {
            (HelloKind::Enable, Ok(super::vault_hello::Completed::Enabled(secret))) => {
                self.vault_apply_hello_enabled(&secret);
            }
            (HelloKind::Unlock, Ok(super::vault_hello::Completed::Unlocked(session))) => {
                self.vault_unlocked(*session);
            }
            (HelloKind::Enable, Err(message)) => {
                self.vault_toast(message);
                self.vault.touch();
                self.set_focus(Focus::Vault);
            }
            (HelloKind::Unlock, Err(message)) => self.vault_auth_error(message),
            _ => self.request_redraw(),
        }
    }

    fn vault_apply_hello_enabled(&mut self, secret: &str) {
        if self.vault.session.is_none() {
            self.vault_toast(t!("vault-vault-locked"));
            self.vault.touch();
            self.set_focus(Focus::Vault);
            return;
        }
        if let Err(message) = super::vault_hello::save_enable_secret(secret) {
            self.vault_toast(message);
            self.vault.touch();
            self.set_focus(Focus::Vault);
            return;
        }
        let enabled = self
            .vault
            .session
            .as_mut()
            .is_some_and(|session| session.enable_hello(secret.as_bytes()).is_ok());
        if !enabled {
            super::vault_hello::forget_enable_secret();
            self.vault_toast(t!("vault-hello-enable-failed"));
        } else if self.vault_persist() {
            self.vault.error = None;
            self.vault_toast(t!("vault-hello-enabled-toast"));
        } else {
            if let Some(session) = self.vault.session.as_mut() {
                session.disable_hello();
            }
            super::vault_hello::forget_enable_secret();
            self.vault_toast(t!("vault-hello-enable-write-failed"));
        }
        self.vault.touch();
        self.set_focus(Focus::Vault);
        self.request_redraw();
    }

    fn vault_confirm_disable_hello(&mut self) {
        let Some(session) = self.vault.session.as_mut() else {
            return;
        };
        super::vault_hello::disable(session);
        let saved = self.vault_persist();
        self.vault.dialog = None;
        self.vault.error = None;
        self.vault.touch();
        if saved {
            self.vault_toast(t!("vault-hello-disabled-toast"));
        } else {
            self.vault_toast(t!("vault-hello-disable-write-failed"));
        }
        self.set_focus(Focus::Vault);
    }

    fn vault_clear_credential_fields(&mut self) {
        self.vault_clear(&[
            VaultField::CredName,
            VaultField::CredUsername,
            VaultField::CredPassword,
            VaultField::CredApiToken,
            VaultField::CredTotp,
            VaultField::CredNotes,
            VaultField::CredTags,
            VaultField::CredSshKey,
            VaultField::CredCert,
            VaultField::GeneratorLength,
        ]);
    }
}

/// 凭据在列表和确认框中的显示名。
pub(crate) fn vault_credential_label(credential: &Credential) -> String {
    if !credential.name.trim().is_empty() {
        credential.name.trim().to_owned()
    } else if !credential.username.trim().is_empty() {
        credential.username.trim().to_owned()
    } else if !credential.api_token.is_empty() {
        t!("vault-label-api-token").to_owned()
    } else {
        t!("vault-credential-unnamed").to_owned()
    }
}

/// 把多行输入拆为去掉首尾空白、忽略空行的列表。
pub(crate) fn vault_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 把逗号、分号或空白分隔的标签输入规范成去重后的列表。
pub(crate) fn vault_tags(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    text.split(|c: char| c.is_whitespace() || ",，;；".contains(c))
        .map(|tag| tag.trim().trim_start_matches('#'))
        .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
        .map(str::to_owned)
        .collect()
}
