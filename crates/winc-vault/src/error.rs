//! 密码库操作可能返回的错误。

use std::fmt;

/// 密码库操作错误。
///
/// 错误只携带类别，不包含主密码、恢复密钥、Hello 秘密或任何凭据内容。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VaultError {
    /// 主密码错误（主密钥槽的认证解密失败）。
    InvalidMasterPassword,
    /// 恢复密钥格式正确，但无法解开恢复槽。
    InvalidRecoveryKey,
    /// 恢复密钥格式不正确（缺少前缀、分组或含非法字符）。
    InvalidRecoveryKeyFormat,
    /// Hello 秘密无法解开 Hello 槽。
    InvalidHelloSecret,
    /// 当前信封没有启用 Hello 槽。
    HelloNotConfigured,
    /// 新主密码不足 [`crate::MIN_MASTER_PASSWORD_CHARS`] 个 Unicode 字符。
    WeakMasterPassword,
    /// 启用 Hello 时提供的秘密不足 [`crate::MIN_HELLO_SECRET_LEN`] 字节。
    WeakHelloSecret,
    /// 不是合法信封：JSON 无法解析、`format` 不是 `winc-vault`，或字段缺失/类型错误。
    InvalidFormat,
    /// 信封版本不受支持。
    UnsupportedVersion(u32),
    /// 信封结构损坏：`base64`、长度、KDF 参数等不合规范。
    Corrupted,
    /// 数据密文的认证标签校验失败（文件损坏或被篡改）。
    IntegrityCheckFailed,
    /// KDF 算法或参数不受支持、超出允许范围。
    InvalidKdfParameters,
    /// 明文数据不符合模型约束（字段缺失、重复 `id`、关联不存在等）。
    InvalidModel(crate::model::ModelError),
    /// 系统随机数源不可用。
    RandomnessUnavailable,
    /// 加密封装、序列化等内部处理失败；正常使用不应出现。
    Internal,
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMasterPassword => f.write_str("主密码错误"),
            Self::InvalidRecoveryKey => f.write_str("恢复密钥错误"),
            Self::InvalidRecoveryKeyFormat => f.write_str("恢复密钥格式不正确"),
            Self::InvalidHelloSecret => f.write_str("Hello 解锁秘密无效"),
            Self::HelloNotConfigured => f.write_str("尚未启用 Hello 解锁"),
            Self::WeakMasterPassword => {
                write!(
                    f,
                    "主密码至少需要 {} 个 Unicode 字符",
                    crate::MIN_MASTER_PASSWORD_CHARS
                )
            }
            Self::WeakHelloSecret => {
                write!(
                    f,
                    "Hello 解锁秘密至少需要 {} 字节",
                    crate::MIN_HELLO_SECRET_LEN
                )
            }
            Self::InvalidFormat => f.write_str("密码库文件格式无效"),
            Self::UnsupportedVersion(version) => {
                write!(f, "不支持的密码库版本：{version}")
            }
            Self::Corrupted => f.write_str("密码库文件已损坏或字段不完整"),
            Self::IntegrityCheckFailed => f.write_str("密码库数据完整性校验失败"),
            Self::InvalidKdfParameters => f.write_str("密钥派生参数无效或不受支持"),
            Self::InvalidModel(error) => write!(f, "数据无效：{error}"),
            Self::RandomnessUnavailable => f.write_str("系统随机数源不可用"),
            Self::Internal => f.write_str("密码库内部处理失败"),
        }
    }
}

impl std::error::Error for VaultError {}

impl From<crate::model::ModelError> for VaultError {
    fn from(error: crate::model::ModelError) -> Self {
        Self::InvalidModel(error)
    }
}
