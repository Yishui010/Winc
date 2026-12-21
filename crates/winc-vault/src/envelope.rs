//! 磁盘 JSON 信封的结构、严格校验与 `base64` 编解码。

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::crypto::{KdfParams, NONCE_LEN, SALT_LEN, WRAPPED_KEY_LEN};
use crate::error::VaultError;

/// 信封格式标识。
pub(crate) const FORMAT_NAME: &str = "winc-vault";
/// 当前信封版本。
pub(crate) const FORMAT_VERSION: u32 = 1;
/// 主密码 KDF 算法标识。
const KDF_ALGORITHM: &str = "argon2id";
/// 恢复/Hello 槽 KDF 算法标识。
const SLOT_KDF_ALGORITHM: &str = "hkdf-sha256";
/// `Poly1305` 认证标签长度（字节）。
const TAG_LEN: usize = 16;

/// 标准 `base64`（带填充）编码。
pub(crate) fn encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// 严格标准 `base64` 解码；非法编码返回 `None`。
fn decode(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text).ok()
}

/// 解码为定长字节数组；非法编码或长度不符统一视为损坏。
fn decode_array<const N: usize>(text: &str) -> Result<[u8; N], VaultError> {
    decode(text)
        .ok_or(VaultError::Corrupted)?
        .try_into()
        .map_err(|_| VaultError::Corrupted)
}

/// `HKDF-SHA256` 槽（恢复密钥槽或 `Hello` 槽）的解码结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DecodedSlot {
    /// 独立随机 salt。
    pub(crate) salt: [u8; SALT_LEN],
    /// 独立随机 nonce。
    pub(crate) nonce: [u8; NONCE_LEN],
    /// 含认证标签的包裹后 DEK，固定 48 字节。
    pub(crate) wrapped_key: Vec<u8>,
}

/// JSON 中的恢复密钥槽或 `Hello` 槽。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SealedKeySlot {
    /// 固定为 `hkdf-sha256`。
    pub(crate) algorithm: String,
    /// `base64` 编码的 16 字节 salt。
    pub(crate) salt: String,
    /// `base64` 编码的 24 字节 nonce。
    pub(crate) nonce: String,
    /// `base64` 编码的 48 字节包裹后密钥。
    pub(crate) wrapped_key: String,
}

impl SealedKeySlot {
    /// 由原始字节构造 `HKDF` 槽。
    pub(crate) fn from_parts(
        salt: &[u8; SALT_LEN],
        nonce: &[u8; NONCE_LEN],
        wrapped_key: &[u8],
    ) -> Self {
        Self {
            algorithm: SLOT_KDF_ALGORITHM.to_owned(),
            salt: encode(salt),
            nonce: encode(nonce),
            wrapped_key: encode(wrapped_key),
        }
    }

    /// 校验算法标识、`base64` 与长度，返回解码后的原始材料。
    ///
    /// 任何不一致都视为文件损坏并返回 [`VaultError::Corrupted`]。
    pub(crate) fn decode(&self) -> Result<DecodedSlot, VaultError> {
        if self.algorithm != SLOT_KDF_ALGORITHM {
            return Err(VaultError::Corrupted);
        }
        let salt = decode_array::<SALT_LEN>(&self.salt)?;
        let nonce = decode_array::<NONCE_LEN>(&self.nonce)?;
        let wrapped_key = decode(&self.wrapped_key).ok_or(VaultError::Corrupted)?;
        if wrapped_key.len() != WRAPPED_KEY_LEN {
            return Err(VaultError::Corrupted);
        }
        Ok(DecodedSlot {
            salt,
            nonce,
            wrapped_key,
        })
    }
}

/// JSON 中的主密码 `Argon2id` 参数与 salt。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KdfBlock {
    /// 固定为 `argon2id`。
    pub(crate) algorithm: String,
    /// 内存开销，单位 KiB。
    pub(crate) memory_kib: u32,
    /// 迭代次数。
    pub(crate) iterations: u32,
    /// 并行度。
    pub(crate) parallelism: u32,
    /// `base64` 编码的 16 字节 salt。
    pub(crate) salt: String,
}

impl KdfBlock {
    /// 由参数与 salt 构造 KDF 块。
    pub(crate) fn new(params: &KdfParams, salt: &[u8; SALT_LEN]) -> Self {
        Self {
            algorithm: KDF_ALGORITHM.to_owned(),
            memory_kib: params.memory_kib,
            iterations: params.iterations,
            parallelism: params.parallelism,
            salt: encode(salt),
        }
    }
}

/// JSON 中经 `XChaCha20-Poly1305` 加密的凭据数据块。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DataBlock {
    /// `base64` 编码的 24 字节 nonce。
    pub(crate) nonce: String,
    /// `base64` 编码的密文（含 16 字节认证标签）。
    pub(crate) ciphertext: String,
}

impl DataBlock {
    /// 由随机 nonce 与密文构造数据块。
    pub(crate) fn new(nonce: &[u8; NONCE_LEN], ciphertext: &[u8]) -> Self {
        Self {
            nonce: encode(nonce),
            ciphertext: encode(ciphertext),
        }
    }
}

/// 密码库 JSON 信封。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VaultEnvelope {
    /// 格式标识，必须是 `winc-vault`。
    pub(crate) format: String,
    /// 格式版本，当前只支持 1。
    pub(crate) version: u32,
    /// 主密码 KDF 参数与 salt。
    pub(crate) kdf: KdfBlock,
    /// `base64` 编码的 24 字节主密码槽 nonce。
    pub(crate) nonce: String,
    /// `base64` 编码的 48 字节主密码槽包裹后 DEK。
    pub(crate) wrapped_key: String,
    /// 凭据数据密文。
    pub(crate) data: DataBlock,
    /// 恢复密钥槽（必需）。
    pub(crate) recovery_slot: SealedKeySlot,
    /// 可选的 `Hello` 槽；未启用时省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hello_slot: Option<SealedKeySlot>,
    /// 最近一次信封修改的 Unix 秒时间戳，由本库维护。
    pub(crate) updated_at: u64,
}

/// 已解码并完成结构校验的信封材料。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DecodedEnvelope {
    /// 主密码 `Argon2id` 参数。
    pub(crate) kdf_params: KdfParams,
    /// 主密码槽 salt。
    pub(crate) master_salt: [u8; SALT_LEN],
    /// 主密码槽 nonce。
    pub(crate) master_nonce: [u8; NONCE_LEN],
    /// 主密码槽包裹后 DEK。
    pub(crate) master_wrapped_key: Vec<u8>,
    /// 数据密文 nonce。
    pub(crate) data_nonce: [u8; NONCE_LEN],
    /// 数据密文（含认证标签）。
    pub(crate) data_ciphertext: Vec<u8>,
    /// 恢复密钥槽。
    pub(crate) recovery: DecodedSlot,
    /// 可选的 `Hello` 槽。
    pub(crate) hello: Option<DecodedSlot>,
}

/// 只解析格式标识与版本，便于在完整结构校验前区分未来版本。
#[derive(Deserialize)]
struct EnvelopeHeader {
    /// 格式标识。
    format: String,
    /// 版本号。
    version: u32,
}

impl VaultEnvelope {
    /// 解析并检查格式标识与版本，未知字段会被拒绝。
    ///
    /// 格式标识不是 `winc-vault` 或结构不符时返回 [`VaultError::InvalidFormat`]；
    /// 版本不是 1 时返回 [`VaultError::UnsupportedVersion`]。
    pub(crate) fn from_json(input: &str) -> Result<Self, VaultError> {
        let header: EnvelopeHeader =
            serde_json::from_str(input).map_err(|_| VaultError::InvalidFormat)?;
        if header.format != FORMAT_NAME {
            return Err(VaultError::InvalidFormat);
        }
        if header.version != FORMAT_VERSION {
            return Err(VaultError::UnsupportedVersion(header.version));
        }
        serde_json::from_str(input).map_err(|_| VaultError::InvalidFormat)
    }

    /// 校验并解码全部加密材料，不执行任何密钥派生。
    ///
    /// KDF 算法或参数不受支持时返回 [`VaultError::InvalidKdfParameters`]；
    /// 其余编码、长度或算法标识问题返回 [`VaultError::Corrupted`]。
    pub(crate) fn decode(&self) -> Result<DecodedEnvelope, VaultError> {
        if self.kdf.algorithm != KDF_ALGORITHM {
            return Err(VaultError::InvalidKdfParameters);
        }
        let kdf_params = KdfParams {
            memory_kib: self.kdf.memory_kib,
            iterations: self.kdf.iterations,
            parallelism: self.kdf.parallelism,
        };
        kdf_params.validate()?;
        let master_salt = decode_array::<SALT_LEN>(&self.kdf.salt)?;
        let master_nonce = decode_array::<NONCE_LEN>(&self.nonce)?;
        let master_wrapped_key = decode(&self.wrapped_key).ok_or(VaultError::Corrupted)?;
        if master_wrapped_key.len() != WRAPPED_KEY_LEN {
            return Err(VaultError::Corrupted);
        }
        let data_nonce = decode_array::<NONCE_LEN>(&self.data.nonce)?;
        let data_ciphertext = decode(&self.data.ciphertext).ok_or(VaultError::Corrupted)?;
        if data_ciphertext.len() < TAG_LEN {
            return Err(VaultError::Corrupted);
        }
        let recovery = self.recovery_slot.decode()?;
        let hello = self
            .hello_slot
            .as_ref()
            .map(SealedKeySlot::decode)
            .transpose()?;
        Ok(DecodedEnvelope {
            kdf_params,
            master_salt,
            master_nonce,
            master_wrapped_key,
            data_nonce,
            data_ciphertext,
            recovery,
            hello,
        })
    }

    /// 序列化为带缩进的 JSON；失败只可能是内部错误。
    pub(crate) fn to_json(&self) -> Result<String, VaultError> {
        serde_json::to_string_pretty(self).map_err(|_| VaultError::Internal)
    }
}
