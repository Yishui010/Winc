//! Winc 密码工具箱的纯数据与密码学核心。
//!
//! 本 crate 不依赖 GUI，不直接读写磁盘，也不调用 Windows Hello 或系统凭据接口；
//! 调用方负责持久化 [`Vault::to_json`] 返回的加密信封，并把 [`Vault::from_json`]
//! 交给解锁方法。错误文本与 `Debug` 输出不包含主密码、恢复密钥、Hello 秘密或
//! 任何凭据内容。
//!
//! # 主要入口
//!
//! - 数据模型：[`VaultData`]、[`Target`]、[`Credential`]、[`ModelError`]；
//! - 搜索：[`VaultQuery`] 与 [`VaultData::find_targets`]、[`VaultData::find_credentials`]；
//! - 加密信封：[`Vault`]、[`VaultSession`]、[`CreatedVault`]、[`KdfParams`]、
//!   [`VaultError`]；
//! - `TOTP`：[`Totp`]、[`TotpAlgorithm`]、[`TotpError`]、[`validate_totp`]、
//!   [`totp_code`]、[`totp_remaining`]；
//! - 密码生成：[`PasswordOptions`]、[`generate_password`]、[`PasswordError`]；
//! - 恢复密钥显示格式由 [`Vault::create`] 与轮换方法返回。
//!
//! # 最短使用示例
//!
//! ```
//! use winc_vault::{KdfParams, Vault, VaultData, VaultError};
//!
//! # fn main() -> Result<(), VaultError> {
//! // 测试或文档示例使用小内存参数；生产环境请使用 `KdfParams::default()`。
//! let params = KdfParams {
//!     memory_kib: 64,
//!     iterations: 1,
//!     parallelism: 1,
//! };
//! let mut created = Vault::create("correct horse battery", &VaultData::new(), &params)?;
//! let recovery_key = created.recovery_key.clone();
//! let json = created.session.to_json()?;
//!
//! let mut session = Vault::from_json(&json)?.open_with_password("correct horse battery")?;
//! session.data_mut().add_target("GitHub")?;
//! let json = session.to_json()?;
//!
//! let reopened = Vault::from_json(&json)?;
//! let session = reopened.open_with_recovery_key(&recovery_key)?;
//! assert_eq!(session.data().targets.len(), 1);
//! # Ok(())
//! # }
//! ```

mod base32;
mod crypto;
mod envelope;
mod error;
mod generator;
mod model;
mod recovery;
mod search;
mod totp;
mod vault;

pub use crypto::KdfParams;
pub use error::VaultError;
pub use generator::{
    DEFAULT_PASSWORD_LENGTH, MAX_PASSWORD_LENGTH, MIN_PASSWORD_LENGTH, PasswordError,
    PasswordOptions, generate_password,
};
pub use model::{Credential, ModelError, Target, VaultData};
pub use search::VaultQuery;
pub use totp::{Totp, TotpAlgorithm, TotpError, totp_code, totp_remaining, validate_totp};
pub use vault::{
    CreatedVault, MIN_HELLO_SECRET_LEN, MIN_MASTER_PASSWORD_CHARS, Vault, VaultSession,
};
