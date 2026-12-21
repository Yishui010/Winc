//! 本地凭据库的数据模型与无密码辅助方法。
//!
//! 数据模型只保存明文结构，由上层通过 [`crate::Vault`] 加密后写入磁盘。
//! 密码、`TOTP` 密钥与 `API` 令牌不会出现在 [`std::fmt::Debug`] 输出中，并在
//! [`Credential`] 被释放时清零；其余字段按搜索需求保持可读。

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// 数据模型校验或关联操作失败的原因。
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelError {
    /// 目标或凭据的 `id` 为空。
    EmptyId,
    /// 目标名称去掉首尾空白后为空。
    TargetNameEmpty,
    /// 存在重复的目标 `id`。
    DuplicateTargetId,
    /// 存在重复的凭据 `id`。
    DuplicateCredentialId,
    /// 目标关联了不存在的凭据。
    MissingCredential,
    /// 凭据的 `TOTP` 字段不是合法的 `Base32` 密钥或 `otpauth` URI。
    InvalidTotp,
    /// 找不到指定 `id` 的目标。
    TargetNotFound,
    /// 找不到指定 `id` 的凭据。
    CredentialNotFound,
    /// 系统随机数源不可用。
    RandomnessUnavailable,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => f.write_str("id 不能为空"),
            Self::TargetNameEmpty => f.write_str("目标名称不能为空"),
            Self::DuplicateTargetId => f.write_str("目标 id 重复"),
            Self::DuplicateCredentialId => f.write_str("凭据 id 重复"),
            Self::MissingCredential => f.write_str("目标关联了不存在的凭据"),
            Self::InvalidTotp => f.write_str("TOTP 密钥或 otpauth URI 不合法"),
            Self::TargetNotFound => f.write_str("找不到指定的目标"),
            Self::CredentialNotFound => f.write_str("找不到指定的凭据"),
            Self::RandomnessUnavailable => f.write_str("系统随机数源不可用"),
        }
    }
}

impl std::error::Error for ModelError {}

/// 用系统随机数生成带前缀的 32 位十六进制 `id`。
fn random_id(prefix: &str) -> Result<String, ModelError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| ModelError::RandomnessUnavailable)?;
    let mut id = String::with_capacity(prefix.len() + 32);
    id.push_str(prefix);
    for byte in bytes {
        id.push(char::from(HEX[usize::from(byte >> 4)]));
        id.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    Ok(id)
}

/// 去掉字符串首尾空白。
fn trim_in_place(value: &mut String) {
    *value = value.trim().to_owned();
}

/// 清洗字符串列表：去首尾空白、丢弃空项、按首次出现顺序去重。
///
/// `ignore_case` 为 `true` 时大小写折叠后比较，保留首次出现的写法。
fn normalize_unique(values: &mut Vec<String>, ignore_case: bool) {
    let mut seen: Vec<String> = Vec::new();
    values.retain_mut(|value| {
        *value = value.trim().to_owned();
        if value.is_empty() {
            return false;
        }
        let key = if ignore_case {
            value.to_lowercase()
        } else {
            value.clone()
        };
        if seen.contains(&key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

/// 目标（例如某个服务、主机或账号用途），通过 `id` 聚合标签、环境和平台。
///
/// `name` 必填，其余字段可缺省。`credential_ids` 保存与凭据的多对多关联，
/// 本类型不复制凭据内容。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    /// 稳定且唯一的标识，默认由 [`Target::new`] 随机生成。
    pub id: String,
    /// 目标显示名称，去掉首尾空白后不能为空。
    pub name: String,
    /// 地址或 `URL` 列表，按首次出现顺序保留并去重。
    pub addresses: Vec<String>,
    /// 单个自由文本环境（如生产、测试）；空字符串表示未设置。
    pub environment: String,
    /// 单个自由文本系统或平台（如 `Windows`、`Linux`）；空字符串表示未设置。
    pub platform: String,
    /// 备注。
    pub notes: String,
    /// 标签列表，按首次出现顺序保留，大小写不敏感去重。
    pub tags: Vec<String>,
    /// 关联凭据的 `id` 列表，按首次关联顺序保留并去重。
    pub credential_ids: Vec<String>,
}

impl Target {
    /// 用给定名称创建目标，`id` 由系统 CSPRNG 生成，其余字段为空。
    ///
    /// # Errors
    ///
    /// 名称为空时返回 [`ModelError::TargetNameEmpty`]；随机数源不可用时返回
    /// [`ModelError::RandomnessUnavailable`]。
    pub fn new(name: impl Into<String>) -> Result<Self, ModelError> {
        let mut target = Self {
            id: random_id("tgt_")?,
            name: name.into(),
            ..Self::default()
        };
        target.normalize();
        target.validate()?;
        Ok(target)
    }

    /// 清洗字段：各文本字段去首尾空白，地址、标签、关联去空项并去重。
    ///
    /// 标签大小写不敏感去重并保留首次写法；地址和关联按精确文本去重。
    pub fn normalize(&mut self) {
        trim_in_place(&mut self.id);
        trim_in_place(&mut self.name);
        normalize_unique(&mut self.addresses, false);
        trim_in_place(&mut self.environment);
        trim_in_place(&mut self.platform);
        trim_in_place(&mut self.notes);
        normalize_unique(&mut self.tags, true);
        normalize_unique(&mut self.credential_ids, false);
    }

    /// 校验 `id` 非空、名称非空（去掉首尾空白后）。
    ///
    /// # Errors
    ///
    /// `id` 为空返回 [`ModelError::EmptyId`]，名称为空返回 [`ModelError::TargetNameEmpty`]。
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.id.trim().is_empty() {
            return Err(ModelError::EmptyId);
        }
        if self.name.trim().is_empty() {
            return Err(ModelError::TargetNameEmpty);
        }
        Ok(())
    }
}

/// 凭据，可同时关联多个目标。
///
/// 空字符串表示未设置。`password`、`totp` 与 `api_token` 是秘密字段：不参与搜索，
/// `Debug` 输出脱敏，并在释放时清零。`username`、`ssh_key_path`、`cert_path` 等
/// 只作为普通文本保存，核心不会读取或验证任何文件。
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    /// 稳定且唯一的标识，默认由 [`Credential::new`] 随机生成。
    #[serde(default)]
    pub id: String,
    /// 可选显示名。
    #[serde(default)]
    pub name: String,
    /// 可选用户名。
    #[serde(default)]
    pub username: String,
    /// 可选密码；按原样保存，不去首尾空白。
    #[serde(default)]
    pub password: String,
    /// 可选 `TOTP`：`Base32` 密钥或 `otpauth://totp/...` URI。
    #[serde(default)]
    pub totp: String,
    /// 可选 `API` 令牌；按原样保存，不去首尾空白。
    #[serde(default)]
    pub api_token: String,
    /// 备注。
    #[serde(default)]
    pub notes: String,
    /// 标签列表，按首次出现顺序保留，大小写不敏感去重。
    #[serde(default)]
    pub tags: Vec<String>,
    /// `SSH` 密钥文件路径的纯文本记录，核心不访问该文件。
    #[serde(default)]
    pub ssh_key_path: String,
    /// 证书文件路径的纯文本记录，核心不访问该文件。
    #[serde(default)]
    pub cert_path: String,
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credential")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("username", &self.username)
            .field("password", &"<已脱敏>")
            .field("totp", &"<已脱敏>")
            .field("api_token", &"<已脱敏>")
            .field("notes", &self.notes)
            .field("tags", &self.tags)
            .field("ssh_key_path", &self.ssh_key_path)
            .field("cert_path", &self.cert_path)
            .finish()
    }
}

impl Drop for Credential {
    fn drop(&mut self) {
        self.password.zeroize();
        self.totp.zeroize();
        self.api_token.zeroize();
    }
}

impl Credential {
    /// 创建所有字段为空的凭据，`id` 由系统 CSPRNG 生成。
    ///
    /// # Errors
    ///
    /// 随机数源不可用时返回 [`ModelError::RandomnessUnavailable`]。
    pub fn new() -> Result<Self, ModelError> {
        let mut credential = Self::default();
        credential.id = random_id("cred_")?;
        Ok(credential)
    }

    /// 清洗字段：文本字段去首尾空白，标签去空项并大小写不敏感去重。
    ///
    /// `password` 与 `api_token` 按原样保留；`totp` 只去掉首尾空白，内部格式
    /// 由 [`Credential::validate`] 校验。
    pub fn normalize(&mut self) {
        trim_in_place(&mut self.id);
        trim_in_place(&mut self.name);
        trim_in_place(&mut self.username);
        trim_in_place(&mut self.notes);
        trim_in_place(&mut self.ssh_key_path);
        trim_in_place(&mut self.cert_path);
        normalize_unique(&mut self.tags, true);
        let totp = self.totp.trim().to_owned();
        self.totp.zeroize();
        self.totp = totp;
    }

    /// 校验 `id` 非空；若 `totp` 非空则用 [`crate::validate_totp`] 校验其格式。
    ///
    /// # Errors
    ///
    /// `id` 为空返回 [`ModelError::EmptyId`]；`totp` 不合法返回 [`ModelError::InvalidTotp`]。
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.id.trim().is_empty() {
            return Err(ModelError::EmptyId);
        }
        if !self.totp.trim().is_empty() && crate::totp::validate_totp(&self.totp).is_err() {
            return Err(ModelError::InvalidTotp);
        }
        Ok(())
    }
}

/// 单个本地凭据库的明文内容：目标与凭据两个有序列表。
///
/// 关联以目标上的 [`Target::credential_ids`] 为唯一事实来源。目标被删除时其关联
/// 一并消失并保留凭据；凭据被删除时同步从所有目标中移除其 `id`。`Debug` 输出因
/// [`Credential`] 的脱敏实现而不包含秘密字段。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultData {
    /// 目标列表，按创建或替换顺序保存。
    pub targets: Vec<Target>,
    /// 凭据列表，按创建或替换顺序保存。
    pub credentials: Vec<Credential>,
}

impl VaultData {
    /// 创建空密码库数据。
    pub fn new() -> Self {
        Self::default()
    }

    /// 按 `id` 查找目标。
    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.id == id)
    }

    /// 按 `id` 查找凭据。
    pub fn credential(&self, id: &str) -> Option<&Credential> {
        self.credentials
            .iter()
            .find(|credential| credential.id == id)
    }

    /// 清洗所有目标与凭据的字段；不删除悬空关联，悬空关联由 [`VaultData::validate`] 报告。
    pub fn normalize(&mut self) {
        for target in &mut self.targets {
            target.normalize();
        }
        for credential in &mut self.credentials {
            credential.normalize();
        }
    }

    /// 校验结构完整性：`id` 非空且不重复、目标名非空、`TOTP` 合法、关联的凭据存在。
    ///
    /// 不做清洗；调用前可先执行 [`VaultData::normalize`]。
    ///
    /// # Errors
    ///
    /// 返回首个发现的问题：[`ModelError::EmptyId`]、[`ModelError::TargetNameEmpty`]、
    /// [`ModelError::DuplicateTargetId`]、[`ModelError::DuplicateCredentialId`]、
    /// [`ModelError::InvalidTotp`] 或 [`ModelError::MissingCredential`]。
    pub fn validate(&self) -> Result<(), ModelError> {
        let mut target_ids = HashSet::new();
        for target in &self.targets {
            target.validate()?;
            if !target_ids.insert(target.id.as_str()) {
                return Err(ModelError::DuplicateTargetId);
            }
        }
        let mut credential_ids = HashSet::new();
        for credential in &self.credentials {
            credential.validate()?;
            if !credential_ids.insert(credential.id.as_str()) {
                return Err(ModelError::DuplicateCredentialId);
            }
        }
        for target in &self.targets {
            for credential_id in &target.credential_ids {
                if !credential_ids.contains(credential_id.as_str()) {
                    return Err(ModelError::MissingCredential);
                }
            }
        }
        Ok(())
    }

    /// 生成新目标并插入，返回其 `id`。
    ///
    /// # Errors
    ///
    /// 名称为空返回 [`ModelError::TargetNameEmpty`]；随机数源不可用时返回
    /// [`ModelError::RandomnessUnavailable`]。
    pub fn add_target(&mut self, name: impl Into<String>) -> Result<String, ModelError> {
        let target = Target::new(name)?;
        let id = target.id.clone();
        self.upsert_target(target)?;
        Ok(id)
    }

    /// 生成新凭据（所有字段为空）并插入，返回其 `id`。
    ///
    /// # Errors
    ///
    /// 随机数源不可用时返回 [`ModelError::RandomnessUnavailable`]。
    pub fn add_credential(&mut self) -> Result<String, ModelError> {
        let credential = Credential::new()?;
        let id = credential.id.clone();
        self.upsert_credential(credential)?;
        Ok(id)
    }

    /// 按 `id` 新增或整体替换目标。
    ///
    /// 先规范化再校验；`credential_ids` 引用的凭据必须已经存在。替换已有目标时保留
    /// 凭据内容，只更新目标字段和关联。
    ///
    /// # Errors
    ///
    /// 目标校验失败返回对应 [`ModelError`]；引用了不存在的凭据返回
    /// [`ModelError::MissingCredential`]。
    pub fn upsert_target(&mut self, mut target: Target) -> Result<(), ModelError> {
        target.normalize();
        target.validate()?;
        for credential_id in &target.credential_ids {
            if !self
                .credentials
                .iter()
                .any(|c| c.id.as_str() == credential_id)
            {
                return Err(ModelError::MissingCredential);
            }
        }
        match self
            .targets
            .iter_mut()
            .find(|existing| existing.id == target.id)
        {
            Some(existing) => *existing = target,
            None => self.targets.push(target),
        }
        Ok(())
    }

    /// 按 `id` 新增或整体替换凭据。
    ///
    /// 先规范化（`password` 与 `api_token` 原样保留）再校验，`totp` 非空时必须是合法
    /// 的 `Base32` 密钥或 `otpauth` URI。替换不会改变任何目标上的关联。
    ///
    /// # Errors
    ///
    /// `id` 为空返回 [`ModelError::EmptyId`]；`totp` 不合法返回 [`ModelError::InvalidTotp`]。
    pub fn upsert_credential(&mut self, mut credential: Credential) -> Result<(), ModelError> {
        credential.normalize();
        credential.validate()?;
        match self
            .credentials
            .iter_mut()
            .find(|existing| existing.id == credential.id)
        {
            Some(existing) => *existing = credential,
            None => self.credentials.push(credential),
        }
        Ok(())
    }

    /// 删除目标并返回其是否存在。
    ///
    /// 只移除目标本身（连同它的关联列表），不会删除任何凭据；凭据保留并失去这条关联。
    pub fn delete_target(&mut self, id: &str) -> bool {
        let before = self.targets.len();
        self.targets.retain(|target| target.id != id);
        self.targets.len() != before
    }

    /// 删除凭据并返回其是否存在。
    ///
    /// 同步从所有目标的 `credential_ids` 移除其 `id`，不会删除任何目标；被移除的
    /// 凭据释放时清零秘密字段。即使凭据原本不存在，也会清理悬空关联。
    pub fn delete_credential(&mut self, id: &str) -> bool {
        let before = self.credentials.len();
        self.credentials.retain(|credential| credential.id != id);
        for target in &mut self.targets {
            target.credential_ids.retain(|existing| existing != id);
        }
        self.credentials.len() != before
    }

    /// 把已存在的凭据关联到目标；已关联时返回 `Ok(false)`，新增关联返回 `Ok(true)`。
    ///
    /// # Errors
    ///
    /// 目标不存在返回 [`ModelError::TargetNotFound`]，凭据不存在返回
    /// [`ModelError::CredentialNotFound`]。
    pub fn link_credential(
        &mut self,
        target_id: &str,
        credential_id: &str,
    ) -> Result<bool, ModelError> {
        let target = self
            .targets
            .iter_mut()
            .find(|target| target.id == target_id)
            .ok_or(ModelError::TargetNotFound)?;
        if !self
            .credentials
            .iter()
            .any(|credential| credential.id == credential_id)
        {
            return Err(ModelError::CredentialNotFound);
        }
        if target
            .credential_ids
            .iter()
            .any(|existing| existing == credential_id)
        {
            return Ok(false);
        }
        target.credential_ids.push(credential_id.to_owned());
        Ok(true)
    }

    /// 解除目标与某凭据的关联；原本未关联时返回 `Ok(false)`，移除成功返回 `Ok(true)`。
    ///
    /// 不要求凭据仍然存在（可用于清理悬空关联），但目标必须存在。
    ///
    /// # Errors
    ///
    /// 目标不存在返回 [`ModelError::TargetNotFound`]。
    pub fn unlink_credential(
        &mut self,
        target_id: &str,
        credential_id: &str,
    ) -> Result<bool, ModelError> {
        let target = self
            .targets
            .iter_mut()
            .find(|target| target.id == target_id)
            .ok_or(ModelError::TargetNotFound)?;
        let before = target.credential_ids.len();
        target
            .credential_ids
            .retain(|existing| existing != credential_id);
        Ok(target.credential_ids.len() != before)
    }

    /// 返回目标关联的凭据（按关联顺序）；目标不存在时返回空列表。
    pub fn credentials_for_target(&self, target_id: &str) -> Vec<&Credential> {
        match self.target(target_id) {
            Some(target) => target
                .credential_ids
                .iter()
                .filter_map(|id| self.credential(id))
                .collect(),
            None => Vec::new(),
        }
    }

    /// 返回关联了指定凭据的目标（按目标顺序）。
    pub fn targets_for_credential(&self, credential_id: &str) -> Vec<&Target> {
        self.targets
            .iter()
            .filter(|target| {
                target
                    .credential_ids
                    .iter()
                    .any(|existing| existing == credential_id)
            })
            .collect()
    }

    /// 聚合所有目标与凭据的标签（并集）。
    ///
    /// 去首尾空白、丢弃空标签、大小写不敏感去重，按小写形式升序排列并保留首次写法。
    pub fn tags(&self) -> Vec<String> {
        let target_tags = self
            .targets
            .iter()
            .flat_map(|target| target.tags.iter().map(String::as_str));
        let credential_tags = self
            .credentials
            .iter()
            .flat_map(|credential| credential.tags.iter().map(String::as_str));
        unique_sorted(target_tags.chain(credential_tags))
    }

    /// 聚合所有目标的非空环境，按小写形式升序排列并保留首次写法。
    pub fn environments(&self) -> Vec<String> {
        unique_sorted(
            self.targets
                .iter()
                .map(|target| target.environment.as_str()),
        )
    }

    /// 聚合所有目标的非空系统平台，按小写形式升序排列并保留首次写法。
    pub fn platforms(&self) -> Vec<String> {
        unique_sorted(self.targets.iter().map(|target| target.platform.as_str()))
    }
}

/// 清洗并大小写不敏感去重，按小写形式排序，保留首次出现的写法。
fn unique_sorted<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        map.entry(trimmed.to_lowercase())
            .or_insert_with(|| trimmed.to_owned());
    }
    map.into_values().collect()
}
