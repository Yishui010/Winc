//! 加密信封 [`Vault`] 与解锁后的 [`VaultSession`]。

use std::time::{SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::crypto::{
    DATA_AAD, HELLO_KDF_INFO, HELLO_KEY_AAD, KEY_LEN, KdfParams, MASTER_KEY_AAD, NONCE_LEN,
    RECOVERY_KDF_INFO, RECOVERY_KEY_AAD, SALT_LEN, decrypt, derive_hkdf_key, encrypt, generate_dek,
    random_bytes, unwrap_key, wrap_key,
};
use crate::envelope::{
    DataBlock, DecodedEnvelope, FORMAT_NAME, FORMAT_VERSION, KdfBlock, SealedKeySlot,
    VaultEnvelope, encode,
};
use crate::error::VaultError;
use crate::model::VaultData;
use crate::recovery;

/// 主密码最少 Unicode 字符数（按 `char` 计数，不裁剪首尾空白）。
pub const MIN_MASTER_PASSWORD_CHARS: usize = 8;
/// 启用 `Hello` 解锁时秘密的最少字节数；调用方仍须提供高熵随机秘密。
pub const MIN_HELLO_SECRET_LEN: usize = 16;

/// 已加密的密码库信封。
///
/// 其中只有密文与 KDF 元数据；解锁请调用 `open_with_*` 获取 [`VaultSession`]。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vault {
    /// 磁盘信封的内存表示。
    envelope: VaultEnvelope,
}

impl Vault {
    /// 从 JSON 解析并检查信封格式、版本、`base64` 与字段长度，不执行密钥派生。
    ///
    /// # Errors
    ///
    /// - 格式标识或结构不对： [`VaultError::InvalidFormat`]；
    /// - 版本不支持： [`VaultError::UnsupportedVersion`]；
    /// - KDF 参数不受支持： [`VaultError::InvalidKdfParameters`]；
    /// - 编码或字段长度损坏： [`VaultError::Corrupted`]。
    pub fn from_json(json: &str) -> Result<Self, VaultError> {
        let envelope = VaultEnvelope::from_json(json)?;
        envelope.decode()?;
        Ok(Self { envelope })
    }

    /// 序列化为带缩进的 JSON 字符串。
    ///
    /// # Errors
    ///
    /// 信封序列化失败时返回 [`VaultError::Internal`]。
    pub fn to_json(&self) -> Result<String, VaultError> {
        self.envelope.to_json()
    }

    /// 最近一次修改信封时记录的 Unix 秒时间戳。
    pub fn updated_at(&self) -> u64 {
        self.envelope.updated_at
    }

    /// 当前是否写有 `Hello` 槽。
    pub fn has_hello(&self) -> bool {
        self.envelope.hello_slot.is_some()
    }

    /// 用主密码解锁并返回会话。
    ///
    /// 主密钥槽的 AEAD 校验失败一律返回 [`VaultError::InvalidMasterPassword`]；
    /// 解锁成功后还要通过数据密文的完整性校验，失败返回
    /// [`VaultError::IntegrityCheckFailed`]。
    ///
    /// # Errors
    ///
    /// 除上述两类错误外，信封损坏、KDF 参数无效、明文模型无效或随机数源不可用时
    /// 返回对应 [`VaultError`]。
    pub fn open_with_password(&self, password: &str) -> Result<VaultSession, VaultError> {
        let decoded = self.envelope.decode()?;
        let kek = decoded
            .kdf_params
            .derive_kek(password, &decoded.master_salt)?;
        let dek = unwrap_key(
            &kek,
            &decoded.master_nonce,
            &decoded.master_wrapped_key,
            MASTER_KEY_AAD,
        )
        .ok_or(VaultError::InvalidMasterPassword)?;
        self.finish_open(&decoded, dek)
    }

    /// 用恢复密钥解锁并返回会话。
    ///
    /// 显示串格式错误返回 [`VaultError::InvalidRecoveryKeyFormat`]；格式正确但
    /// 解不开恢复槽返回 [`VaultError::InvalidRecoveryKey`]。
    ///
    /// # Errors
    ///
    /// 除上述两类错误外，信封损坏、KDF 参数无效、数据完整性校验失败或明文模型
    /// 无效时返回对应 [`VaultError`]。
    pub fn open_with_recovery_key(&self, recovery_key: &str) -> Result<VaultSession, VaultError> {
        let decoded = self.envelope.decode()?;
        let key = recovery::parse_key(recovery_key)?;
        let kek = derive_hkdf_key(&key[..], &decoded.recovery.salt, RECOVERY_KDF_INFO)?;
        let dek = unwrap_key(
            &kek,
            &decoded.recovery.nonce,
            &decoded.recovery.wrapped_key,
            RECOVERY_KEY_AAD,
        )
        .ok_or(VaultError::InvalidRecoveryKey)?;
        self.finish_open(&decoded, dek)
    }

    /// 用 `Hello` 槽解锁并返回会话。
    ///
    /// 未启用 `Hello` 返回 [`VaultError::HelloNotConfigured`]；秘密与槽不匹配返回
    /// [`VaultError::InvalidHelloSecret`]。`secret` 应来自调用方的系统凭据接口。
    ///
    /// # Errors
    ///
    /// `Hello` 槽不存在、秘密不匹配、信封损坏或数据完整性校验失败等返回对应
    /// [`VaultError`]。
    pub fn open_with_hello(&self, secret: &[u8]) -> Result<VaultSession, VaultError> {
        let decoded = self.envelope.decode()?;
        let slot = decoded
            .hello
            .as_ref()
            .ok_or(VaultError::HelloNotConfigured)?;
        let kek = derive_hkdf_key(secret, &slot.salt, HELLO_KDF_INFO)?;
        let dek = unwrap_key(&kek, &slot.nonce, &slot.wrapped_key, HELLO_KEY_AAD)
            .ok_or(VaultError::InvalidHelloSecret)?;
        self.finish_open(&decoded, dek)
    }

    /// 校验数据密文并组装已解锁会话；信封使用当前 `Vault` 的副本。
    fn finish_open(
        &self,
        decoded: &DecodedEnvelope,
        dek: Zeroizing<[u8; KEY_LEN]>,
    ) -> Result<VaultSession, VaultError> {
        let plaintext = decrypt(
            &dek,
            &decoded.data_nonce,
            &decoded.data_ciphertext,
            DATA_AAD,
        )
        .ok_or(VaultError::IntegrityCheckFailed)?;
        let plaintext = Zeroizing::new(plaintext);
        let data: VaultData =
            serde_json::from_slice(plaintext.as_slice()).map_err(|_| VaultError::Corrupted)?;
        data.validate()?;
        Ok(VaultSession {
            vault: self.clone(),
            data,
            dek,
        })
    }

    /// 用主密码与指定 KDF 参数创建新库，生成随机 DEK 与恢复密钥。
    ///
    /// `data` 会被克隆、规范化（去空白、tags 去重）并校验，不会修改调用方数据。
    /// 成功返回已解锁会话和仅此一次显示的恢复密钥；测试可传入较小的
    /// [`KdfParams`] 以缩短耗时，生产环境请使用默认强参数。
    ///
    /// # Errors
    ///
    /// 密码不足 8 个 Unicode 字符、KDF 参数不合法、数据校验失败或随机数源不可用。
    pub fn create(
        password: &str,
        data: &VaultData,
        params: &KdfParams,
    ) -> Result<CreatedVault, VaultError> {
        validate_master_password(password)?;
        params.validate()?;
        let mut data = data.clone();
        data.normalize();
        data.validate()?;
        let dek = generate_dek()?;
        let master_salt = random_bytes::<SALT_LEN>()?;
        let kek = params.derive_kek(password, &master_salt)?;
        let (master_nonce, master_wrapped_key) = wrap_key(&kek, &dek, MASTER_KEY_AAD)?;
        let (recovery_key, recovery_slot) = make_recovery_slot(&dek)?;
        let (data_nonce, data_ciphertext) = seal_data(&dek, &data)?;
        let envelope = VaultEnvelope {
            format: FORMAT_NAME.to_owned(),
            version: FORMAT_VERSION,
            kdf: KdfBlock::new(params, &master_salt),
            nonce: encode(&master_nonce),
            wrapped_key: encode(&master_wrapped_key),
            data: DataBlock::new(&data_nonce, &data_ciphertext),
            recovery_slot,
            hello_slot: None,
            updated_at: now_unix_secs(),
        };
        Ok(CreatedVault {
            session: VaultSession {
                vault: Vault { envelope },
                data,
                dek,
            },
            recovery_key,
        })
    }

    /// 以默认 KDF 参数和空数据创建新库。
    ///
    /// 等价于 `create(password, &VaultData::new(), &KdfParams::default())`。
    ///
    /// # Errors
    ///
    /// 主密码不足 8 个 Unicode 字符、KDF 参数无效、随机数源不可用或数据序列化
    /// 失败时返回对应 [`VaultError`]。
    pub fn create_empty(password: &str) -> Result<CreatedVault, VaultError> {
        Self::create(password, &VaultData::new(), &KdfParams::default())
    }
}

/// 检查主密码长度：按 Unicode 标量值计数，至少 8 个，不裁剪空白。
fn validate_master_password(password: &str) -> Result<(), VaultError> {
    if password.chars().count() < MIN_MASTER_PASSWORD_CHARS {
        return Err(VaultError::WeakMasterPassword);
    }
    Ok(())
}

/// 当前 Unix 秒时间戳；系统时钟早于纪元时记为 0。
fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// 将明文数据序列化并加密为 `(nonce, ciphertext)`，明文缓冲用后清零。
fn seal_data(
    dek: &[u8; KEY_LEN],
    data: &VaultData,
) -> Result<([u8; NONCE_LEN], Vec<u8>), VaultError> {
    let plaintext = Zeroizing::new(serde_json::to_vec(data).map_err(|_| VaultError::Internal)?);
    encrypt(dek, plaintext.as_slice(), DATA_AAD)
}

/// 生成新的恢复密钥显示串与其槽（新 salt、新 nonce，包裹传入的 DEK）。
fn make_recovery_slot(
    dek: &[u8; KEY_LEN],
) -> Result<(Zeroizing<String>, SealedKeySlot), VaultError> {
    let raw_key = recovery::generate()?;
    let display = recovery::format_key(&raw_key);
    let salt = random_bytes::<SALT_LEN>()?;
    let kek = derive_hkdf_key(&raw_key[..], &salt, RECOVERY_KDF_INFO)?;
    let (nonce, wrapped_key) = wrap_key(&kek, dek, RECOVERY_KEY_AAD)?;
    Ok((
        display,
        SealedKeySlot::from_parts(&salt, &nonce, &wrapped_key),
    ))
}

/// 新建密码库的结果：已解锁会话与一次性显示的恢复密钥。
///
/// 本类型不实现 `Debug`，避免恢复密钥或会话状态被意外打印。
pub struct CreatedVault {
    /// 已解锁的会话，可直接编辑数据并通过 [`VaultSession::to_json`] 取得信封。
    pub session: VaultSession,
    /// 生成时的一次性恢复密钥显示串；请交给用户妥善保存，不要写入日志。
    pub recovery_key: Zeroizing<String>,
}

/// 已解锁的密码库会话：持有明文数据与 DEK。
///
/// 不实现 `Debug`；DEK 在会话释放时清零，凭据秘密随 [`VaultData`] 一并清零。
/// 修改数据或密钥槽后调用 [`VaultSession::to_json`] 或 [`VaultSession::into_vault`]
/// 才能得到更新后的加密信封。
pub struct VaultSession {
    /// 打开或新建时的信封副本，密钥槽变更会立即反映在这里。
    vault: Vault,
    /// 已解密的明文数据。
    data: VaultData,
    /// 数据加密密钥，释放时清零。
    dek: Zeroizing<[u8; KEY_LEN]>,
}

impl VaultSession {
    /// 借用明文数据。
    pub fn data(&self) -> &VaultData {
        &self.data
    }

    /// 可变借用明文数据；修改后需 `to_json`/`seal` 才会写入密文。
    pub fn data_mut(&mut self) -> &mut VaultData {
        &mut self.data
    }

    /// 查看当前会话持有的信封（含最新密钥槽与数据密文）。
    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// 规范化并校验明文，再用同一 DEK 与全新随机 nonce 重新加密数据块。
    ///
    /// 不改变主密码、恢复密钥或 `Hello` 槽；成功后更新 `updated_at`。
    /// 校验失败时信封保持不变（内存中的数据可能已规范化）。
    ///
    /// # Errors
    ///
    /// 明文数据校验失败（如空目标名、无效 TOTP 或悬空关联）、序列化或加密失败、
    /// 随机数源不可用时返回对应 [`VaultError`]。
    pub fn seal(&mut self) -> Result<(), VaultError> {
        self.data.normalize();
        self.data.validate()?;
        let (nonce, ciphertext) = seal_data(&self.dek, &self.data)?;
        self.vault.envelope.data = DataBlock::new(&nonce, &ciphertext);
        self.vault.envelope.updated_at = now_unix_secs();
        Ok(())
    }

    /// 先 [`VaultSession::seal`]，再序列化当前信封为 JSON。
    ///
    /// # Errors
    ///
    /// `seal` 失败或信封序列化失败时返回对应 [`VaultError`]。
    pub fn to_json(&mut self) -> Result<String, VaultError> {
        self.seal()?;
        self.vault.to_json()
    }

    /// 先 [`VaultSession::seal`]，再返回已加锁的 [`Vault`] 信封。
    ///
    /// # Errors
    ///
    /// `seal` 失败时返回对应 [`VaultError`]。
    pub fn into_vault(mut self) -> Result<Vault, VaultError> {
        self.seal()?;
        Ok(self.vault)
    }

    /// 校验当前主密码后，用新密码与全新 salt/nonce 重新包裹同一个 DEK。
    ///
    /// 只替换主密码槽（`kdf.salt`、`nonce`、`wrapped_key`），不触碰数据密文、
    /// 恢复密钥槽或 `Hello` 槽；完成后旧主密码立即失效，旧恢复密钥仍可使用。
    ///
    /// # Errors
    ///
    /// - 当前密码不对： [`VaultError::InvalidMasterPassword`]；
    /// - 新密码不足 8 个 Unicode 字符： [`VaultError::WeakMasterPassword`]；
    /// - 信封损坏或随机数源不可用等。
    pub fn change_master_password(
        &mut self,
        current_password: &str,
        new_password: &str,
    ) -> Result<(), VaultError> {
        let decoded = self.vault.envelope.decode()?;
        let current_kek = decoded
            .kdf_params
            .derive_kek(current_password, &decoded.master_salt)?;
        let dek = unwrap_key(
            &current_kek,
            &decoded.master_nonce,
            &decoded.master_wrapped_key,
            MASTER_KEY_AAD,
        )
        .ok_or(VaultError::InvalidMasterPassword)?;
        if *dek != *self.dek {
            return Err(VaultError::Internal);
        }
        validate_master_password(new_password)?;
        let new_salt = random_bytes::<SALT_LEN>()?;
        let new_kek = decoded.kdf_params.derive_kek(new_password, &new_salt)?;
        let (new_nonce, new_wrapped_key) = wrap_key(&new_kek, &dek, MASTER_KEY_AAD)?;
        self.vault.envelope.kdf.salt = encode(&new_salt);
        self.vault.envelope.nonce = encode(&new_nonce);
        self.vault.envelope.wrapped_key = encode(&new_wrapped_key);
        self.vault.envelope.updated_at = now_unix_secs();
        Ok(())
    }

    /// 用恢复密钥重置主密码，并立即轮换恢复密钥。
    ///
    /// 先校验恢复密钥能解开恢复槽，再校验新主密码长度；两者都通过后才改动信封，
    /// 因此失败不会使旧恢复密钥或旧主密码失效。成功时：
    ///
    /// - 主密码槽换成新密码、新 salt、新 nonce，仍包裹同一个 DEK；
    /// - 恢复槽换成全新随机恢复密钥、新 salt、新 nonce；
    /// - 数据密文、`KdfParams` 与 `Hello` 槽不变；旧主密码与旧恢复密钥立即失效。
    ///
    /// 返回新恢复密钥显示串（`WINC-XXXX-...`），仅此一次显示，请提示用户保存。
    ///
    /// # Errors
    ///
    /// - 恢复密钥格式不对： [`VaultError::InvalidRecoveryKeyFormat`]；
    /// - 恢复密钥错误： [`VaultError::InvalidRecoveryKey`]；
    /// - 新主密码不足 8 个 Unicode 字符： [`VaultError::WeakMasterPassword`]。
    pub fn reset_master_password_with_recovery(
        &mut self,
        recovery_key: &str,
        new_password: &str,
    ) -> Result<Zeroizing<String>, VaultError> {
        let decoded = self.vault.envelope.decode()?;
        let key = recovery::parse_key(recovery_key)?;
        let recovery_kek = derive_hkdf_key(&key[..], &decoded.recovery.salt, RECOVERY_KDF_INFO)?;
        let dek = unwrap_key(
            &recovery_kek,
            &decoded.recovery.nonce,
            &decoded.recovery.wrapped_key,
            RECOVERY_KEY_AAD,
        )
        .ok_or(VaultError::InvalidRecoveryKey)?;
        if *dek != *self.dek {
            return Err(VaultError::Internal);
        }
        validate_master_password(new_password)?;
        let new_master_salt = random_bytes::<SALT_LEN>()?;
        let new_master_kek = decoded
            .kdf_params
            .derive_kek(new_password, &new_master_salt)?;
        let (new_master_nonce, new_master_wrapped_key) =
            wrap_key(&new_master_kek, &dek, MASTER_KEY_AAD)?;
        let (new_recovery_key, new_recovery_slot) = make_recovery_slot(&dek)?;
        self.vault.envelope.kdf.salt = encode(&new_master_salt);
        self.vault.envelope.nonce = encode(&new_master_nonce);
        self.vault.envelope.wrapped_key = encode(&new_master_wrapped_key);
        self.vault.envelope.recovery_slot = new_recovery_slot;
        self.vault.envelope.updated_at = now_unix_secs();
        Ok(new_recovery_key)
    }

    /// 生成新的恢复密钥并替换恢复槽，使旧恢复密钥立即失效。
    ///
    /// 会话已解锁，因此无需再次提供主密码；主密码槽、数据密文与 `Hello` 槽不变。
    /// 返回新的恢复密钥显示串（`WINC-XXXX-...`），仅此一次显示。
    ///
    /// # Errors
    ///
    /// 随机数源不可用、HKDF 或 AEAD 包裹失败等返回对应 [`VaultError`]；失败时旧
    /// 恢复槽保持不变。
    pub fn rotate_recovery_key(&mut self) -> Result<Zeroizing<String>, VaultError> {
        let (display, slot) = make_recovery_slot(&self.dek)?;
        self.vault.envelope.recovery_slot = slot;
        self.vault.envelope.updated_at = now_unix_secs();
        Ok(display)
    }

    /// 启用或更新 Windows Hello 解锁槽。
    ///
    /// `secret` 由调用方从系统凭据接口取得，必须是至少 16 字节的高熵随机秘密；
    /// 本库仅用 `HKDF-SHA256` 与独立随机 salt/nonce 的 `XChaCha20-Poly1305`
    /// 包裹当前 DEK，不调用系统 API。再次调用会覆盖旧槽，旧秘密立即失效。
    ///
    /// # Errors
    ///
    /// `secret` 不足 16 字节返回 [`VaultError::WeakHelloSecret`]；信封损坏或随机数
    /// 源不可用等返回对应错误，失败时旧槽保持不变。
    pub fn enable_hello(&mut self, secret: &[u8]) -> Result<(), VaultError> {
        if secret.len() < MIN_HELLO_SECRET_LEN {
            return Err(VaultError::WeakHelloSecret);
        }
        let salt = random_bytes::<SALT_LEN>()?;
        let kek = derive_hkdf_key(secret, &salt, HELLO_KDF_INFO)?;
        let (nonce, wrapped_key) = wrap_key(&kek, &self.dek, HELLO_KEY_AAD)?;
        self.vault.envelope.hello_slot =
            Some(SealedKeySlot::from_parts(&salt, &nonce, &wrapped_key));
        self.vault.envelope.updated_at = now_unix_secs();
        Ok(())
    }

    /// 清除 `Hello` 槽，使 `open_with_hello` 返回 [`VaultError::HelloNotConfigured`]。
    ///
    /// 返回之前是否存在槽；只有确实移除时才更新 `updated_at`。主密码、恢复密钥
    /// 与数据密文不受影响。
    pub fn disable_hello(&mut self) -> bool {
        let removed = self.vault.envelope.hello_slot.take().is_some();
        if removed {
            self.vault.envelope.updated_at = now_unix_secs();
        }
        removed
    }
}
