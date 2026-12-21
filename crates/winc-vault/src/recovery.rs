//! 恢复密钥的生成、格式化与解析。

use zeroize::Zeroizing;

use crate::base32;
use crate::error::VaultError;

/// 恢复密钥的随机字节数。
pub(crate) const RECOVERY_KEY_BYTES: usize = 20;
/// 恢复密钥的固定前缀（含分隔符）。
const PREFIX: &str = "WINC-";
/// 显示时固定分成 8 组。
const GROUPS: usize = 8;
/// 每组 4 个 `Base32` 字符，合计 32 个字符。
const GROUP_LEN: usize = 4;

/// 生成 20 字节随机恢复密钥。
pub(crate) fn generate() -> Result<Zeroizing<[u8; RECOVERY_KEY_BYTES]>, VaultError> {
    let mut key = Zeroizing::new([0u8; RECOVERY_KEY_BYTES]);
    getrandom::fill(&mut *key).map_err(|_| VaultError::RandomnessUnavailable)?;
    Ok(key)
}

/// 格式化为 `WINC-XXXX-XXXX-...`（8 组，每组 4 个 `Base32` 字符）。
pub(crate) fn format_key(key: &[u8; RECOVERY_KEY_BYTES]) -> Zeroizing<String> {
    let encoded = base32::encode(key);
    let mut out = String::with_capacity(PREFIX.len() + encoded.len() + GROUPS - 1);
    out.push_str(PREFIX);
    for (index, chunk) in encoded.as_bytes().chunks(GROUP_LEN).enumerate() {
        if index > 0 {
            out.push('-');
        }
        for byte in chunk {
            out.push(char::from(*byte));
        }
    }
    Zeroizing::new(out)
}

/// 解析恢复密钥：前缀与 `Base32` 大小写不限，分组之间可用 `-` 或 `ASCII` 空白。
///
/// 不接受填充符、其他字符或不足/超过 20 字节的密钥。
pub(crate) fn parse_key(input: &str) -> Result<Zeroizing<[u8; RECOVERY_KEY_BYTES]>, VaultError> {
    let trimmed = input.trim();
    let prefix = trimmed
        .get(..PREFIX.len() - 1)
        .ok_or(VaultError::InvalidRecoveryKeyFormat)?;
    if !prefix.eq_ignore_ascii_case(&PREFIX[..PREFIX.len() - 1]) {
        return Err(VaultError::InvalidRecoveryKeyFormat);
    }
    let rest = &trimmed[PREFIX.len() - 1..];
    let separated = rest
        .as_bytes()
        .first()
        .is_some_and(|byte| *byte == b'-' || byte.is_ascii_whitespace());
    if !separated || rest.bytes().any(|byte| byte == b'=') {
        return Err(VaultError::InvalidRecoveryKeyFormat);
    }
    let decoded = base32::decode_lenient(rest).ok_or(VaultError::InvalidRecoveryKeyFormat)?;
    if decoded.len() != RECOVERY_KEY_BYTES {
        return Err(VaultError::InvalidRecoveryKeyFormat);
    }
    let mut key = Zeroizing::new([0u8; RECOVERY_KEY_BYTES]);
    key.copy_from_slice(&decoded);
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_parse_roundtrip() {
        let key = [0xABu8; RECOVERY_KEY_BYTES];
        let text = format_key(&key);
        assert_eq!(text.len(), 44);
        let mut parts = text.split('-');
        assert_eq!(parts.next(), Some("WINC"));
        assert_eq!(parts.clone().count(), 8);
        assert!(parts.all(|group| group.len() == 4));
        let parsed = parse_key(&text.to_lowercase()).unwrap();
        assert_eq!(parsed.as_ref(), &key);
        let spaced = text.replace('-', "  ");
        assert_eq!(parse_key(&spaced).unwrap().as_ref(), &key);
    }

    #[test]
    fn rejects_malformed_keys() {
        let key = [0xABu8; RECOVERY_KEY_BYTES];
        let text = format_key(&key);
        assert_eq!(
            parse_key(&text[5..]),
            Err(VaultError::InvalidRecoveryKeyFormat)
        );
        assert_eq!(
            parse_key(&format!("{}=", text.as_str())),
            Err(VaultError::InvalidRecoveryKeyFormat)
        );
        assert_eq!(
            parse_key("WINC-"),
            Err(VaultError::InvalidRecoveryKeyFormat)
        );
        let short = &text[..text.len() - 1];
        assert_eq!(parse_key(short), Err(VaultError::InvalidRecoveryKeyFormat));
    }
}
