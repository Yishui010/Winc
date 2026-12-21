//! 无填充的 `Base32` 编码与解码。

/// `RFC 4648` 的 `Base32` 字母表。
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// 把一个字节的 `Base32` 字符转成 0..=31 的数值。
fn value_of(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a'),
        b'2'..=b'7' => Some(byte - b'2' + 26),
        _ => None,
    }
}

/// 编码为大写、无填充的 `Base32`。
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 0x1f) as usize]));
            buffer &= (1u32 << bits) - 1;
        }
    }
    if bits > 0 {
        out.push(char::from(
            ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize],
        ));
    }
    out
}

/// 解码 `Base32`：大小写不限，可带规范的尾部填充，其余位必须为零。
///
/// 长度不合法（余 1、3、6 个字符）、出现字母表之外的字符或非零填充位时返回 `None`。
fn decode_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b'=' {
        end -= 1;
    }
    let padding = bytes.len() - end;
    let data = &bytes[..end];
    if data.contains(&b'=') {
        return None;
    }
    if padding > 0 && (padding > 6 || !bytes.len().is_multiple_of(8)) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() * 5 / 8);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in data {
        buffer = (buffer << 5) | u32::from(value_of(byte)?);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1u32 << bits) - 1;
        }
    }
    // 余 5..=7 位说明字符数只可能是 1、3、6（模 8），无法构成完整字节。
    if bits >= 5 || buffer != 0 {
        return None;
    }
    Some(out)
}

/// 解码严格 `Base32`（只允许大小写与尾部填充）；仅测试用于对照宽松解码。
#[cfg(test)]
pub(crate) fn decode(input: &str) -> Option<Vec<u8>> {
    decode_bytes(input.as_bytes())
}

/// 解码宽松 `Base32`：忽略 `-` 与 `ASCII` 空白，其余规则同严格解码。
///
/// 用于保存的 `TOTP` 密钥和用户粘贴的恢复密钥。
pub(crate) fn decode_lenient(input: &str) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| *byte != b'-' && !byte.is_ascii_whitespace())
        .collect();
    decode_bytes(&cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_vectors_roundtrip() {
        let cases = [
            ("", ""),
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ];
        for (plain, encoded) in cases {
            assert_eq!(encode(plain.as_bytes()), encoded);
            assert_eq!(decode(encoded).as_deref(), Some(plain.as_bytes()));
        }
    }

    #[test]
    fn decode_is_lenient_only_where_documented() {
        assert_eq!(
            decode_lenient("mzxw6-ytb oi").as_deref(),
            Some(&b"foobar"[..])
        );
        assert_eq!(decode("mzxw6ytboi").as_deref(), Some(&b"foobar"[..]));
        assert_eq!(decode("MY======").as_deref(), Some(&b"f"[..]));
        assert!(decode("M-Y").is_none());
        assert!(decode("MZ").is_none(), "非零填充位必须拒绝");
        assert!(decode("M").is_none());
        assert!(decode("MZX").is_none());
        assert!(decode("MZXW6Y").is_none());
        assert!(decode("M=Y").is_none());
        assert!(decode("MZXW6YTBOI=").is_none());
        assert!(decode("MZ1").is_none());
        assert!(decode("MZé").is_none());
    }
}
