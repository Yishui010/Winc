//! TOTP 字符串解析、参数校验与时间步长的集成测试。
//! RFC 6238 的 SHA1/SHA256/SHA512 已知答案向量在 `src/totp.rs` 的单元测试中。

use winc_vault::{Totp, TotpAlgorithm, TotpError, totp_code, totp_remaining, validate_totp};

#[test]
fn base32_accepts_case_separators_and_padding() {
    let canonical = "JBSWY3DPEHPK3PXP";
    let mixed = "  jbsw y3dp-ehpk3 pxp  ";
    let parsed = Totp::parse(canonical).unwrap();
    assert_eq!(parsed, Totp::parse(mixed).unwrap());
    assert_eq!(parsed.algorithm(), TotpAlgorithm::Sha1);
    assert_eq!(parsed.digits(), 6);
    assert_eq!(parsed.period(), 30);
    assert_eq!(parsed.issuer(), None);
    assert_eq!(parsed.account(), None);
    assert!(validate_totp(canonical).is_ok());
    assert!(validate_totp(mixed).is_ok());

    let padded = Totp::parse("mfrgg===").unwrap();
    assert_eq!(padded, Totp::parse("MFRGG").unwrap());
    let code = totp_code(canonical, 59).unwrap();
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|ch| ch.is_ascii_digit()));
    assert_eq!(code, totp_code(mixed, 59).unwrap());
}

#[test]
fn uri_parameters_and_defaults_are_parsed() {
    let full = "otpauth://totp/ACME%20Co:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60";
    let parsed = Totp::parse(full).unwrap();
    assert_eq!(parsed.algorithm(), TotpAlgorithm::Sha256);
    assert_eq!(parsed.digits(), 8);
    assert_eq!(parsed.period(), 60);
    assert_eq!(parsed.issuer(), Some("ACME Co"));
    assert_eq!(parsed.account(), Some("alice@example.com"));
    assert_eq!(totp_code(full, 59).unwrap().len(), 8);
    assert!(validate_totp(full).is_ok());

    let minimal = Totp::parse("otpauth://totp/alice?secret=jbsw-y3dp-ehpk3pxp").unwrap();
    assert_eq!(minimal.algorithm(), TotpAlgorithm::Sha1);
    assert_eq!(minimal.digits(), 6);
    assert_eq!(minimal.period(), 30);
    assert_eq!(minimal.issuer(), None);
    assert_eq!(minimal.account(), Some("alice"));

    let fallback = Totp::parse("OTPAUTH://TOTP/Example:alice?secret=JBSWY3DPEHPK3PXP").unwrap();
    assert_eq!(fallback.issuer(), Some("Example"));
    assert_eq!(fallback.account(), Some("alice"));
    let override_issuer =
        Totp::parse("otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Other&foo=bar")
            .unwrap();
    assert_eq!(override_issuer.issuer(), Some("Other"));
    assert_eq!(override_issuer.account(), Some("alice"));
    let sha512 = Totp::parse("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=sha512").unwrap();
    assert_eq!(sha512.algorithm(), TotpAlgorithm::Sha512);
}

#[test]
fn invalid_inputs_return_specific_errors() {
    for input in ["", "   ", "not-base32!", "otpauth://totp/alice"] {
        assert_eq!(
            Totp::parse(input).unwrap_err(),
            TotpError::InvalidFormat,
            "{input}"
        );
    }
    assert_eq!(validate_totp(""), Err(TotpError::InvalidFormat));
    let hotp = "otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1";
    assert_eq!(Totp::parse(hotp).unwrap_err(), TotpError::UnsupportedType);
    assert_eq!(
        Totp::parse("otpauth://totp/x?issuer=foo").unwrap_err(),
        TotpError::InvalidFormat
    );
    assert_eq!(
        Totp::parse("otpauth://totp/x?secret=%ZZ").unwrap_err(),
        TotpError::InvalidFormat
    );
    for digits in ["5", "9", "abc"] {
        let uri = format!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits={digits}");
        assert_eq!(Totp::parse(&uri).unwrap_err(), TotpError::InvalidDigits);
    }
    for period in ["0", "3601", "abc"] {
        let uri = format!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period={period}");
        assert_eq!(Totp::parse(&uri).unwrap_err(), TotpError::InvalidPeriod);
    }
    let md5 = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5";
    assert_eq!(
        Totp::parse(md5).unwrap_err(),
        TotpError::UnsupportedAlgorithm
    );
    assert!(Totp::parse("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=8&period=3600").is_ok());
}

#[test]
fn remaining_and_codes_follow_the_time_step() {
    let base = "JBSWY3DPEHPK3PXP";
    for (time, expected) in [(0, 30), (1, 29), (29, 1), (30, 30), (59, 1), (60, 30)] {
        assert_eq!(totp_remaining(base, time).unwrap(), expected, "t={time}");
    }
    let sixty = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=60";
    assert_eq!(totp_remaining(sixty, 0).unwrap(), 60);
    assert_eq!(totp_remaining(sixty, 59).unwrap(), 1);
    assert_eq!(totp_remaining(sixty, 60).unwrap(), 60);
    assert_eq!(totp_remaining(sixty, 61).unwrap(), 59);

    let code0 = totp_code(base, 0).unwrap();
    assert_eq!(code0.len(), 6);
    assert_eq!(code0, totp_code(base, 29).unwrap());
    assert_ne!(code0, totp_code(base, 30).unwrap());
    let code60 = totp_code(sixty, 0).unwrap();
    assert_eq!(code60, totp_code(sixty, 59).unwrap());
    assert_ne!(code60, totp_code(sixty, 60).unwrap());
    assert_eq!(totp_code(base, 30).unwrap(), totp_code(sixty, 60).unwrap());
    assert!(totp_code("not-base32!", 0).is_err());
    assert!(totp_remaining("", 0).is_err());
}

#[test]
fn debug_output_redacts_the_secret() {
    let totp =
        Totp::parse("otpauth://totp/ACME:alice?secret=JBSWY3DPEHPK3PXP&issuer=ACME").unwrap();
    let debug = format!("{totp:?}");
    assert!(debug.contains("<已脱敏>"));
    assert!(!debug.to_ascii_uppercase().contains("JBSWY3DPEHPK3PXP"));
    assert!(debug.contains("ACME"));
    assert!(debug.contains("alice"));
}
