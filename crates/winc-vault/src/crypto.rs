//! 密码学原语：`Argon2id`、`HKDF-SHA256` 与 `XChaCha20-Poly1305`。
//!
//! 本模块只做本地纯计算，不访问系统 `Hello` 或凭据管理器。

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::VaultError;

/// 密钥长度（字节）。
pub(crate) const KEY_LEN: usize = 32;
/// 随机 salt 长度（字节）。
pub(crate) const SALT_LEN: usize = 16;
/// `XChaCha20-Poly1305` nonce 长度（字节）。
pub(crate) const NONCE_LEN: usize = 24;
/// 认证标签长度（字节）。
const TAG_LEN: usize = 16;
/// 被包裹密钥的密文长度：32 字节密钥加 16 字节标签。
pub(crate) const WRAPPED_KEY_LEN: usize = KEY_LEN + TAG_LEN;

/// 主密码包裹 DEK 时使用的关联数据。
pub(crate) const MASTER_KEY_AAD: &[u8] = b"winc-vault|v1|master-key";
/// 加密凭据数据时使用的关联数据。
pub(crate) const DATA_AAD: &[u8] = b"winc-vault|v1|data";
/// 恢复密钥槽包裹 DEK 时使用的关联数据。
pub(crate) const RECOVERY_KEY_AAD: &[u8] = b"winc-vault|v1|recovery-key";
/// `Hello` 槽包裹 DEK 时使用的关联数据。
pub(crate) const HELLO_KEY_AAD: &[u8] = b"winc-vault|v1|hello-key";
/// 从恢复密钥派生 KEK 时的 `HKDF` 用途标签。
pub(crate) const RECOVERY_KDF_INFO: &[u8] = b"winc-vault|v1|recovery-kek";
/// 从 `Hello` 秘密派生 KEK 时的 `HKDF` 用途标签。
pub(crate) const HELLO_KDF_INFO: &[u8] = b"winc-vault|v1|hello-kek";

/// `Argon2id` 密钥派生参数（不含随机 salt）。
///
/// 默认值为 65536 KiB 内存、3 次迭代、1 路并行（`OWASP` 推荐的 `Argon2id`
/// 最低配置之一）。测试可以传入更小的合法值来加快速度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    /// 内存开销，单位 KiB，范围 8..=262144，且不小于 8 × `parallelism`。
    pub memory_kib: u32,
    /// 迭代次数，范围 1..=16。
    pub iterations: u32,
    /// 并行度（通道数），范围 1..=8。
    pub parallelism: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            memory_kib: 65_536,
            iterations: 3,
            parallelism: 1,
        }
    }
}

impl KdfParams {
    /// 校验参数范围；默认参数总是合法。
    ///
    /// # Errors
    ///
    /// 任一参数超出文档范围或内存不足以容纳并行度时返回
    /// [`VaultError::InvalidKdfParameters`]。
    pub fn validate(&self) -> Result<(), VaultError> {
        let memory_ok =
            (8..=262_144).contains(&self.memory_kib) && self.memory_kib >= 8 * self.parallelism;
        let iterations_ok = (1..=16).contains(&self.iterations);
        let parallelism_ok = (1..=8).contains(&self.parallelism);
        if memory_ok && iterations_ok && parallelism_ok {
            Ok(())
        } else {
            Err(VaultError::InvalidKdfParameters)
        }
    }

    /// 用 `Argon2id`（v0x13，输出 32 字节）从主密码与 salt 派生 KEK。
    pub(crate) fn derive_kek(
        &self,
        password: &str,
        salt: &[u8; SALT_LEN],
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
        self.validate()?;
        let params = Params::new(
            self.memory_kib,
            self.iterations,
            self.parallelism,
            Some(KEY_LEN),
        )
        .map_err(|_| VaultError::InvalidKdfParameters)?;
        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut kek = Zeroizing::new([0u8; KEY_LEN]);
        argon2
            .hash_password_into(password.as_bytes(), salt, &mut *kek)
            .map_err(|_| VaultError::Internal)?;
        Ok(kek)
    }
}

/// 从系统随机数源取 `N` 个字节。
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| VaultError::RandomnessUnavailable)?;
    Ok(bytes)
}

/// 生成随机 32 字节 DEK。
pub(crate) fn generate_dek() -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
    Ok(Zeroizing::new(random_bytes::<KEY_LEN>()?))
}

/// 用随机 nonce 以 `XChaCha20-Poly1305` 加密；返回 `(nonce, 含标签的密文)`。
pub(crate) fn encrypt(
    key: &[u8; KEY_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), VaultError> {
    let nonce = random_bytes::<NONCE_LEN>()?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::Internal)?;
    Ok((nonce, ciphertext))
}

/// 用 `XChaCha20-Poly1305` 解密；认证失败（错误密钥、篡改或长度不符）返回 `None`。
pub(crate) fn decrypt(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8],
    aad: &[u8],
) -> Option<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .ok()
}

/// 用 KEK 包裹 32 字节 DEK；返回新随机 nonce 与 48 字节密文（含标签）。
pub(crate) fn wrap_key(
    kek: &[u8; KEY_LEN],
    dek: &[u8; KEY_LEN],
    aad: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), VaultError> {
    let (nonce, wrapped_key) = encrypt(kek, dek, aad)?;
    debug_assert_eq!(wrapped_key.len(), WRAPPED_KEY_LEN);
    Ok((nonce, wrapped_key))
}

/// 用 KEK 解包 DEK；认证失败或明文长度不是 32 字节时返回 `None`。
pub(crate) fn unwrap_key(
    kek: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    wrapped_key: &[u8],
    aad: &[u8],
) -> Option<Zeroizing<[u8; KEY_LEN]>> {
    let plaintext = Zeroizing::new(decrypt(kek, nonce, wrapped_key, aad)?);
    if plaintext.len() != KEY_LEN {
        return None;
    }
    let mut dek = Zeroizing::new([0u8; KEY_LEN]);
    dek.copy_from_slice(&plaintext);
    Some(dek)
}

/// 用 `HKDF-SHA256` 从非密码秘密（恢复密钥或 `Hello` 秘密）与独立 salt 派生 KEK。
pub(crate) fn derive_hkdf_key(
    secret: &[u8],
    salt: &[u8; SALT_LEN],
    info: &[u8],
) -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
    let hkdf = Hkdf::<Sha256>::new(Some(salt), secret);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    hkdf.expand(info, &mut *key)
        .map_err(|_| VaultError::Internal)?;
    Ok(key)
}
