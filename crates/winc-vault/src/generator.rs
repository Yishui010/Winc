//! 基于系统 CSPRNG 的随机密码生成器。

use std::fmt;

use zeroize::Zeroize;

/// 默认生成的密码长度。
pub const DEFAULT_PASSWORD_LENGTH: usize = 20;
/// 允许的最小密码长度。
pub const MIN_PASSWORD_LENGTH: usize = 8;
/// 允许的最大密码长度。
pub const MAX_PASSWORD_LENGTH: usize = 64;

/// 大写字母集合。
const UPPERCASE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// 小写字母集合。
const LOWERCASE: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
/// 数字集合。
const DIGITS: &[u8] = b"0123456789";
/// 符号集合（均为单字节 `ASCII` 字符，互不重复）。
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?/";

/// 密码生成选项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordOptions {
    /// 密码长度，必须在 8..=64 之间。
    pub length: usize,
    /// 是否包含大写字母 `A-Z`。
    pub uppercase: bool,
    /// 是否包含小写字母 `a-z`。
    pub lowercase: bool,
    /// 是否包含数字 `0-9`。
    pub digits: bool,
    /// 是否包含 `!@#$%^&*()-_=+[]{};:,.?/` 中的符号。
    pub symbols: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        Self {
            length: DEFAULT_PASSWORD_LENGTH,
            uppercase: true,
            lowercase: true,
            digits: true,
            symbols: true,
        }
    }
}

/// 密码生成错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PasswordError {
    /// 长度不在 8..=64 之间。
    LengthOutOfRange,
    /// 四类字符全部关闭，或长度不足以容纳所有开启的类别。
    NoCharacterClasses,
    /// 系统随机数源不可用。
    RandomnessUnavailable,
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthOutOfRange => {
                write!(
                    f,
                    "密码长度必须在 {MIN_PASSWORD_LENGTH} 到 {MAX_PASSWORD_LENGTH} 之间"
                )
            }
            Self::NoCharacterClasses => f.write_str("至少需要选择一类字符"),
            Self::RandomnessUnavailable => f.write_str("系统随机数源不可用"),
        }
    }
}

impl std::error::Error for PasswordError {}

/// 生成满足选项的随机密码。
///
/// 从系统 CSPRNG 读取随机字节，用拒绝采样消除取模偏差；在所有包含每个已启用类别
/// 至少一个字符的等长字符串上均匀抽取（先均匀抽整串，再拒绝缺少类别的结果）。
/// 关闭的类别绝不会出现。返回值由调用方持有，用完后应自行清零。
///
/// # Errors
///
/// - [`PasswordError::LengthOutOfRange`]：长度不在 8..=64 之间；
/// - [`PasswordError::NoCharacterClasses`]：没有启用任何类别，或长度小于启用的类别数；
/// - [`PasswordError::RandomnessUnavailable`]：系统随机数源不可用。
pub fn generate_password(options: &PasswordOptions) -> Result<String, PasswordError> {
    if !(MIN_PASSWORD_LENGTH..=MAX_PASSWORD_LENGTH).contains(&options.length) {
        return Err(PasswordError::LengthOutOfRange);
    }
    let classes = [
        (options.uppercase, UPPERCASE),
        (options.lowercase, LOWERCASE),
        (options.digits, DIGITS),
        (options.symbols, SYMBOLS),
    ];
    let enabled = classes.iter().filter(|(enabled, _)| *enabled).count();
    if enabled == 0 || options.length < enabled {
        return Err(PasswordError::NoCharacterClasses);
    }
    let mut alphabet = Vec::new();
    let mut masks = Vec::new();
    for (index, (enabled, chars)) in classes.iter().enumerate() {
        if *enabled {
            alphabet.extend_from_slice(chars);
            masks.extend(std::iter::repeat_n(1u8 << index, chars.len()));
        }
    }
    let required_mask = classes
        .iter()
        .enumerate()
        .filter(|(_, (enabled, _))| *enabled)
        .fold(0u8, |mask, (index, _)| mask | (1u8 << index));
    loop {
        let mut candidate = String::with_capacity(options.length);
        let mut present_mask = 0u8;
        for _ in 0..options.length {
            let index = random_index(alphabet.len())?;
            present_mask |= masks[index];
            candidate.push(char::from(alphabet[index]));
        }
        if present_mask == required_mask {
            return Ok(candidate);
        }
        candidate.zeroize();
    }
}

/// 用拒绝采样从 `0..limit` 均匀选一个下标；`limit` 必须在 1..=256 之间。
fn random_index(limit: usize) -> Result<usize, PasswordError> {
    debug_assert!((1..=256).contains(&limit));
    let zone = (256 / limit) * limit;
    let mut byte = [0u8; 1];
    loop {
        getrandom::fill(&mut byte).map_err(|_| PasswordError::RandomnessUnavailable)?;
        let value = usize::from(byte[0]);
        if value < zone {
            return Ok(value % limit);
        }
    }
}
