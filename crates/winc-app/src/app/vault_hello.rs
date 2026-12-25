//! Windows Hello 解锁：随机解锁材料保存在系统凭据管理器，经系统验证身份后才取用。
//!
//! 核心库只认识一段高熵秘密；本模块负责向 Windows 要确认，并把随机秘密存入或移出
//! `Winc Vault` 凭据条目。其他系统上该功能不可用，调用方会禁用入口。

use std::fmt;

use crate::credentials;
use winc_i18n::t;
use winc_vault::{Vault, VaultSession};

use super::vault::HelloKind;

/// 当前系统是否提供本模块接入的 Windows Hello 验证。
pub(super) fn available() -> bool {
    cfg!(windows)
}

/// 生成一段 32 字节的随机解锁材料，以十六进制交给系统凭据管理器保存。
fn fresh_secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| t!("vault-hello-random-unavailable").to_owned())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// 发起系统确认前检查可用性和解锁材料，但不读取需要系统确认的秘密。
pub(super) fn ready(kind: HelloKind) -> Result<(), String> {
    if !available() {
        let message = match kind {
            HelloKind::Enable => t!("vault-hello-unsupported"),
            HelloKind::Unlock => t!("vault-hello-unsupported-unlock"),
        };
        return Err(message.to_owned());
    }
    if kind == HelloKind::Unlock && credentials::find_vault_hello_secret().is_none() {
        return Err(t!("vault-hello-not-enabled").to_owned());
    }
    Ok(())
}

/// 等待系统确认期间持有的工作；解锁使用发起时的密码库快照。
pub(super) enum Job {
    Enable,
    Unlock(Box<Vault>),
}

/// 系统确认完成后送回界面线程的结果。秘密和会话只以不透明负载携带。
pub(crate) enum Completed {
    Enabled(String),
    Unlocked(Box<VaultSession>),
}

impl fmt::Debug for Completed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Enabled(_) => "Enabled(..)",
            Self::Unlocked(_) => "Unlocked(..)",
        })
    }
}

/// 后台完成 Windows Hello 操作后送回窗口的事件负载。
#[derive(Debug)]
pub(crate) struct Finished {
    pub(crate) ticket: u64,
    pub(crate) result: Result<Completed, String>,
}

/// 在后台完成系统确认之后的秘密材料操作，不接触界面状态。
pub(super) fn finish(job: Job, verified: bool) -> Result<Completed, String> {
    if !verified {
        return Err(t!("vault-hello-verification-failed").to_owned());
    }
    match job {
        Job::Enable => {
            let secret = fresh_secret()?;
            Ok(Completed::Enabled(secret))
        }
        Job::Unlock(vault) => {
            let Some(secret) = credentials::find_vault_hello_secret() else {
                return Err(t!("vault-hello-not-enabled").to_owned());
            };
            vault
                .open_with_hello(secret.as_bytes())
                .map(|session| Completed::Unlocked(Box::new(session)))
                .map_err(|_| t!("vault-hello-unlock-failed").to_owned())
        }
    }
}

/// 界面确认结果仍是当前操作后，才把启用解锁的秘密写入系统凭据存储。
pub(super) fn save_enable_secret(secret: &str) -> Result<(), String> {
    if credentials::find_vault_hello_secret().is_some() {
        credentials::forget_vault_hello_secret();
    }
    if credentials::save_vault_hello_secret(secret) {
        Ok(())
    } else {
        Err(t!("vault-hello-save-credential-failed").to_owned())
    }
}

/// 撤销尚未落盘到密码库的启用结果。
pub(super) fn forget_enable_secret() {
    credentials::forget_vault_hello_secret();
}

/// 关闭 Windows Hello：清掉密码库里的槽和系统凭据管理器里的解锁材料。
pub(super) fn disable(session: &mut VaultSession) {
    session.disable_hello();
    credentials::forget_vault_hello_secret();
}

/// 发起系统验证，异步报告用户是否确认。取消、设备未配置或调用失败都报告 `false`。
pub(super) fn prompt(on_result: impl FnOnce(bool) + Send + 'static) {
    #[cfg(windows)]
    {
        use std::sync::{Arc, Mutex};
        use windows::Security::Credentials::UI::{
            UserConsentVerificationResult, UserConsentVerifier,
        };
        use windows::core::HSTRING;

        let callback = Arc::new(Mutex::new(Some(on_result)));
        let complete = Arc::clone(&callback);
        let message = HSTRING::from(t!("vault-hello-prompt"));
        let Ok(operation) = UserConsentVerifier::RequestVerificationAsync(&message) else {
            if let Some(done) = callback.lock().unwrap_or_else(|e| e.into_inner()).take() {
                done(false);
            }
            return;
        };
        let registered = operation.when(move |result| {
            let verified = matches!(result, Ok(UserConsentVerificationResult::Verified));
            if let Some(done) = complete.lock().unwrap_or_else(|e| e.into_inner()).take() {
                done(verified);
            }
        });
        if registered.is_err()
            && let Some(done) = callback.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            done(false);
        }
    }
    #[cfg(not(windows))]
    on_result(false);
}
