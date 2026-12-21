//! `TOTP` 密钥解析与 `RFC 6238` 动态码计算。
//!
//! 本模块只做纯计算，不读取系统时钟；调用方传入 Unix 秒。

use std::fmt;

use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use crate::base32;

/// 默认验证码位数。
const DEFAULT_DIGITS: u32 = 6;
/// 默认时间步长（秒）。
const DEFAULT_PERIOD: u64 = 30;
/// 允许的最大时间步长（秒）。
const MAX_PERIOD: u64 = 3600;

/// `TOTP` 哈希算法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TotpAlgorithm {
    /// `HMAC-SHA1`（`RFC 6238` 默认，兼容性最好）。
    Sha1,
    /// `HMAC-SHA256`。
    Sha256,
    /// `HMAC-SHA512`。
    Sha512,
}

/// `TOTP` 解析或校验失败的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TotpError {
    /// 不是合法的 `Base32` 密钥，也不是结构正确的 `otpauth` URI（含缺失 `secret`）。
    InvalidFormat,
    /// `otpauth` URI 的类型不是 `totp`（例如 `hotp`）。
    UnsupportedType,
    /// `digits` 不是 6 到 8 之间的整数。
    InvalidDigits,
    /// `period` 不是 1 到 3600 之间的整数秒。
    InvalidPeriod,
    /// `algorithm` 不是 `SHA1`、`SHA256` 或 `SHA512`。
    UnsupportedAlgorithm,
}

impl fmt::Display for TotpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat => {
                f.write_str("TOTP 格式不合法：需要 Base32 密钥或 otpauth://totp/... URI")
            }
            Self::UnsupportedType => f.write_str("仅支持 totp 类型的 otpauth URI"),
            Self::InvalidDigits => f.write_str("TOTP 位数必须在 6 到 8 之间"),
            Self::InvalidPeriod => f.write_str("TOTP 周期必须在 1 到 3600 秒之间"),
            Self::UnsupportedAlgorithm => {
                f.write_str("不支持的 TOTP 算法，仅支持 SHA1、SHA256、SHA512")
            }
        }
    }
}

impl std::error::Error for TotpError {}

/// 解析并校验后的 `TOTP` 参数。
///
/// `Debug` 输出隐藏密钥；密钥保存在 [`Zeroizing`] 中，释放时清零。
#[derive(Clone, PartialEq, Eq)]
pub struct Totp {
    secret: Zeroizing<Vec<u8>>,
    algorithm: TotpAlgorithm,
    digits: u32,
    period: u64,
    issuer: Option<String>,
    account: Option<String>,
}

impl fmt::Debug for Totp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Totp")
            .field("secret", &"<已脱敏>")
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("issuer", &self.issuer)
            .field("account", &self.account)
            .finish()
    }
}

/// 解析一个十六进制字符。
fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 百分号解码；`plus_as_space` 为真时（查询串）把 `+` 当作空格。
fn percent_decode(input: &str, plus_as_space: bool) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let high = hex_value(*bytes.get(index + 1)?)?;
                let low = hex_value(*bytes.get(index + 2)?)?;
                out.push((high << 4) | low);
                index += 3;
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// 解析 `otpauth://totp/...` URI；调用方已确认前缀（大小写不限）为 `otpauth:`。
fn parse_otpauth(input: &str) -> Result<Totp, TotpError> {
    let rest = input.get(8..).ok_or(TotpError::InvalidFormat)?;
    let rest = rest.strip_prefix("//").ok_or(TotpError::InvalidFormat)?;
    let (kind, after) = rest.split_once('/').ok_or(TotpError::InvalidFormat)?;
    if !kind.eq_ignore_ascii_case("totp") {
        return Err(TotpError::UnsupportedType);
    }
    let (label_raw, query_raw) = after.split_once('?').ok_or(TotpError::InvalidFormat)?;
    let label = percent_decode(label_raw, false).ok_or(TotpError::InvalidFormat)?;
    let mut secret: Option<Zeroizing<Vec<u8>>> = None;
    let mut algorithm = TotpAlgorithm::Sha1;
    let mut digits = DEFAULT_DIGITS;
    let mut period = DEFAULT_PERIOD;
    let mut issuer: Option<String> = None;
    for pair in query_raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key_raw, value_raw) = pair.split_once('=').ok_or(TotpError::InvalidFormat)?;
        let key = percent_decode(key_raw, true)
            .ok_or(TotpError::InvalidFormat)?
            .to_ascii_lowercase();
        let value = percent_decode(value_raw, true).ok_or(TotpError::InvalidFormat)?;
        match key.as_str() {
            "secret" => {
                let decoded = base32::decode_lenient(&value)
                    .filter(|bytes| !bytes.is_empty())
                    .ok_or(TotpError::InvalidFormat)?;
                secret = Some(Zeroizing::new(decoded));
            }
            "digits" => {
                digits = value
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| TotpError::InvalidDigits)?;
                if !(6..=8).contains(&digits) {
                    return Err(TotpError::InvalidDigits);
                }
            }
            "period" => {
                period = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| TotpError::InvalidPeriod)?;
                if !(1..=MAX_PERIOD).contains(&period) {
                    return Err(TotpError::InvalidPeriod);
                }
            }
            "algorithm" => {
                algorithm = match value.trim().to_ascii_uppercase().as_str() {
                    "SHA1" => TotpAlgorithm::Sha1,
                    "SHA256" => TotpAlgorithm::Sha256,
                    "SHA512" => TotpAlgorithm::Sha512,
                    _ => return Err(TotpError::UnsupportedAlgorithm),
                };
            }
            "issuer" => {
                let issuer_value = value.trim();
                issuer = (!issuer_value.is_empty()).then(|| issuer_value.to_owned());
            }
            _ => {}
        }
    }
    let secret = secret.ok_or(TotpError::InvalidFormat)?;
    let (label_issuer, account) = match label.split_once(':') {
        Some((label_issuer, account)) => (Some(label_issuer.trim()), account.trim()),
        None => (None, label.trim()),
    };
    let issuer = issuer.or_else(|| {
        label_issuer
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    });
    let account = (!account.is_empty()).then(|| account.to_owned());
    Ok(Totp {
        secret,
        algorithm,
        digits,
        period,
        issuer,
        account,
    })
}

impl Totp {
    /// 解析 `Base32` 密钥或 `otpauth://totp/...` URI，并校验参数。
    ///
    /// - 纯 `Base32`：大小写不限，忽略空格与连字符，允许规范尾部填充；使用默认的
    ///   `SHA1`、6 位、30 秒，没有 `issuer`/`account`。
    /// - `otpauth://`：scheme、类型、参数名与 `algorithm` 值大小写不敏感；`secret`
    ///   必填。`algorithm` 支持 `SHA1`/`SHA256`/`SHA512`（默认 `SHA1`），`digits`
    ///   为 6..=8（默认 6），`period` 为 1..=3600 秒（默认 30）。未知参数忽略；
    ///   `issuer` 参数缺失时回退到标签中 `issuer:account` 的前缀。
    ///
    /// # Errors
    ///
    /// 密钥或 URI 结构不合法返回 [`TotpError::InvalidFormat`]；类型不是 `totp`
    /// 返回 [`TotpError::UnsupportedType`]；其余参数不合法返回对应变体。
    pub fn parse(input: &str) -> Result<Self, TotpError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(TotpError::InvalidFormat);
        }
        let is_uri = trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("otpauth:"));
        if is_uri {
            return parse_otpauth(trimmed);
        }
        let secret = base32::decode_lenient(trimmed)
            .filter(|bytes| !bytes.is_empty())
            .ok_or(TotpError::InvalidFormat)?;
        Ok(Self {
            secret: Zeroizing::new(secret),
            algorithm: TotpAlgorithm::Sha1,
            digits: DEFAULT_DIGITS,
            period: DEFAULT_PERIOD,
            issuer: None,
            account: None,
        })
    }

    /// 哈希算法，默认 [`TotpAlgorithm::Sha1`]。
    pub fn algorithm(&self) -> TotpAlgorithm {
        self.algorithm
    }

    /// 验证码位数，默认 6。
    pub fn digits(&self) -> u32 {
        self.digits
    }

    /// 时间步长（秒），默认 30。
    pub fn period(&self) -> u64 {
        self.period
    }

    /// URI 中的发行方；纯 `Base32` 输入或未提供时为 `None`。
    pub fn issuer(&self) -> Option<&str> {
        self.issuer.as_deref()
    }

    /// URI 标签中的账号部分（去除发行方前缀）；纯 `Base32` 输入或标签为空时为 `None`。
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    /// 计算 `unix_secs` 所在时间步的动态码，返回补零到 `digits` 位的十进制字符串。
    ///
    /// 遵循 `RFC 6238`：`counter = floor(unix_secs / period)`，以 8 字节大端表示作为
    /// 消息做 `HMAC`，再按 `RFC 4226` 动态截断并对 `10^digits` 取模。
    ///
    /// # Errors
    ///
    /// 仅当 `HMAC` 初始化失败时返回 [`TotpError::InvalidFormat`]；对已解析的参数
    /// 该路径实际不可达。
    pub fn code(&self, unix_secs: u64) -> Result<String, TotpError> {
        let message = (unix_secs / self.period).to_be_bytes();
        let digest = match self.algorithm {
            TotpAlgorithm::Sha1 => {
                let mut mac = Hmac::<Sha1>::new_from_slice(self.secret.as_slice())
                    .map_err(|_| TotpError::InvalidFormat)?;
                mac.update(&message);
                mac.finalize().into_bytes().to_vec()
            }
            TotpAlgorithm::Sha256 => {
                let mut mac = Hmac::<Sha256>::new_from_slice(self.secret.as_slice())
                    .map_err(|_| TotpError::InvalidFormat)?;
                mac.update(&message);
                mac.finalize().into_bytes().to_vec()
            }
            TotpAlgorithm::Sha512 => {
                let mut mac = Hmac::<Sha512>::new_from_slice(self.secret.as_slice())
                    .map_err(|_| TotpError::InvalidFormat)?;
                mac.update(&message);
                mac.finalize().into_bytes().to_vec()
            }
        };
        let offset = usize::from(digest[digest.len() - 1] & 0x0f);
        let bytes = [
            digest[offset],
            digest[offset + 1],
            digest[offset + 2],
            digest[offset + 3],
        ];
        let binary = u32::from_be_bytes(bytes) & 0x7fff_ffff;
        let modulus = 10u32.pow(self.digits);
        Ok(format!(
            "{:0width$}",
            binary % modulus,
            width = self.digits as usize
        ))
    }

    /// 返回 `unix_secs` 所在时间步的剩余秒数，范围 1..=period。
    ///
    /// 时间步起点（如 30 秒周期的 `unix_secs = 30`）返回完整周期长度，不返回 0。
    pub fn remaining(&self, unix_secs: u64) -> u64 {
        self.period - (unix_secs % self.period)
    }
}

/// 校验字符串是否为合法 `TOTP` 输入（`Base32` 密钥或 `otpauth://totp/...` URI）。
///
/// # Errors
///
/// 返回 [`Totp::parse`] 的错误。
pub fn validate_totp(input: &str) -> Result<(), TotpError> {
    Totp::parse(input).map(|_| ())
}

/// 从 `Base32` 密钥或 `otpauth` URI 计算 `unix_secs` 时刻的 `TOTP` 动态码。
///
/// # Errors
///
/// 输入不合法时返回 [`Totp::parse`] 的错误。
pub fn totp_code(input: &str, unix_secs: u64) -> Result<String, TotpError> {
    Totp::parse(input)?.code(unix_secs)
}

/// 返回 `unix_secs` 时刻当前 `TOTP` 时间步的剩余秒数（1..=period）。
///
/// # Errors
///
/// 输入不合法时返回 [`Totp::parse`] 的错误。
pub fn totp_remaining(input: &str, unix_secs: u64) -> Result<u64, TotpError> {
    Ok(Totp::parse(input)?.remaining(unix_secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base32;

    /// 按 RFC 6238 附录 B 的密钥构造 8 位验证码 URI。
    fn rfc_uri(secret: &[u8], algorithm: &str) -> String {
        format!(
            "otpauth://totp/RFC%20Test?secret={}&digits=8&period=30&algorithm={algorithm}",
            base32::encode(secret)
        )
    }

    #[test]
    fn rfc6238_vectors_cover_all_hash_algorithms() {
        let cases: [(&[u8], &str, [&str; 6]); 3] = [
            (
                b"12345678901234567890",
                "SHA1",
                [
                    "94287082", "07081804", "14050471", "89005924", "69279037", "65353130",
                ],
            ),
            (
                b"12345678901234567890123456789012",
                "SHA256",
                [
                    "46119246", "68084774", "67062674", "91819424", "90698825", "77737706",
                ],
            ),
            (
                b"1234567890123456789012345678901234567890123456789012345678901234",
                "SHA512",
                [
                    "90693936", "25091201", "99943326", "93441116", "38618901", "47863826",
                ],
            ),
        ];
        let times = [
            59_u64,
            1_111_111_109,
            1_111_111_111,
            1_234_567_890,
            2_000_000_000,
            20_000_000_000,
        ];
        for (secret, algorithm, expected) in cases {
            let input = rfc_uri(secret, algorithm);
            let totp = Totp::parse(&input).expect("RFC 测试向量应为合法 URI");
            assert_eq!(totp.digits(), 8);
            for (time, code) in times.iter().zip(expected) {
                let actual = totp.code(*time).expect("计算动态码");
                assert_eq!(actual, code, "{algorithm} t={time}");
                assert_eq!(totp_code(&input, *time).expect("便捷函数"), code);
            }
        }
    }
}
