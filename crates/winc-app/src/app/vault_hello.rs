//! Windows Hello 解锁：随机解锁材料保存在系统凭据管理器，经系统验证身份后才取用。
//!
//! 核心库只认识一段高熵秘密；本模块负责向 Windows 要确认，并把随机秘密存入或移出
//! `Winc Vault` 凭据条目。其他系统上该功能不可用，调用方会禁用入口。

use crate::credentials;
use winc_i18n::t;
use winc_vault::{Vault, VaultSession};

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

/// 系统确认当前用户后读取解锁秘密并打开密码库。
pub(super) fn open(vault: &Vault) -> Result<VaultSession, String> {
    if !available() {
        return Err(t!("vault-hello-unsupported-unlock").to_owned());
    }
    let Some(secret) = credentials::find_vault_hello_secret() else {
        return Err(t!("vault-hello-not-enabled").to_owned());
    };
    if !confirm() {
        return Err(t!("vault-hello-verification-failed").to_owned());
    }
    vault
        .open_with_hello(secret.as_bytes())
        .map_err(|_| t!("vault-hello-unlock-failed").to_owned())
}

/// 验证并启用 Windows Hello，返回失败原因。写入凭据存储失败时不留下新的槽。
pub(super) fn enable(session: &mut VaultSession) -> Result<(), String> {
    if !available() {
        return Err(t!("vault-hello-unsupported").to_owned());
    }
    if !confirm() {
        return Err(t!("vault-hello-verification-failed").to_owned());
    }
    let secret = fresh_secret()?;
    if credentials::find_vault_hello_secret().is_some() {
        credentials::forget_vault_hello_secret();
    }
    session
        .enable_hello(secret.as_bytes())
        .map_err(|_| t!("vault-hello-enable-failed").to_owned())?;
    if !credentials::save_vault_hello_secret(&secret) {
        session.disable_hello();
        return Err(t!("vault-hello-save-credential-failed").to_owned());
    }
    Ok(())
}

/// 关闭 Windows Hello：清掉密码库里的槽和系统凭据管理器里的解锁材料。
pub(super) fn disable(session: &mut VaultSession) {
    session.disable_hello();
    credentials::forget_vault_hello_secret();
}

/// 向 Windows 请求验证当前用户。用户取消、设备未配置或调用失败都返回 `false`。
#[cfg(windows)]
fn confirm() -> bool {
    use std::future::IntoFuture;
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::core::HSTRING;

    let message = HSTRING::from(t!("vault-hello-prompt"));
    let Ok(operation) = UserConsentVerifier::RequestVerificationAsync(&message) else {
        return false;
    };
    matches!(
        block_on(operation.into_future()),
        Ok(UserConsentVerificationResult::Verified)
    )
}

/// 等待 Windows 的异步验证。调用发生在界面线程，等待期间只需定期让出 CPU。
#[cfg(windows)]
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};

    let mut context = Context::from_waker(Waker::noop());
    let mut future = Box::pin(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
}

/// 非 Windows 系统没有 Windows Hello 接入。
#[cfg(not(windows))]
fn confirm() -> bool {
    false
}
