//! 密码工具箱在 Winc 设置中的项目。

use super::*;

use winc_i18n::t;

/// 密码工具箱设置页中的一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultSetting {
    /// 更换主密码。
    MasterPassword,
    /// 设置或关闭 Windows Hello。
    WindowsHello,
    /// 重新生成离线恢复密钥。
    RecoveryKey,
    /// 自动锁定策略（只读说明）。
    AutoLock,
    /// 剪贴板秘密清除策略（只读说明）。
    Clipboard,
    /// 保存加密备份。
    Backup,
    /// 从加密备份恢复。
    Restore,
}

impl VaultSetting {
    /// 返回行名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::MasterPassword => t!("vault-label-master-password"),
            Self::WindowsHello => t!("vault-settings-hello-title"),
            Self::RecoveryKey => t!("vault-label-recovery-key"),
            Self::AutoLock => t!("vault-setting-auto-lock"),
            Self::Clipboard => t!("vault-setting-clipboard"),
            Self::Backup => t!("vault-setting-encrypted-backup"),
            Self::Restore => t!("vault-settings-restore-title"),
        }
    }

    /// 返回行说明。
    pub fn description(self) -> &'static str {
        match self {
            Self::MasterPassword => t!("vault-settings-master-desc"),
            Self::WindowsHello => t!("vault-settings-hello-desc"),
            Self::RecoveryKey => t!("vault-settings-recovery-desc"),
            Self::AutoLock => t!("vault-setting-auto-lock-desc"),
            Self::Clipboard => t!("vault-setting-clipboard-desc"),
            Self::Backup => t!("vault-settings-backup-desc"),
            Self::Restore => t!("vault-settings-restore-desc"),
        }
    }

    /// 返回右侧控件种类。
    pub fn control(self) -> SettingControl {
        match self {
            Self::AutoLock | Self::Clipboard => SettingControl::Info,
            _ => SettingControl::Button,
        }
    }

    /// 返回右侧按钮的文字。
    pub fn button_label(self) -> &'static str {
        match self {
            Self::MasterPassword => t!("vault-change-master-button"),
            Self::WindowsHello => t!("vault-settings-hello-button"),
            Self::RecoveryKey => t!("vault-rotate-recovery-button"),
            Self::Backup => t!("vault-create-backup-button"),
            Self::Restore => t!("vault-restore-button"),
            Self::AutoLock | Self::Clipboard => "",
        }
    }
}
