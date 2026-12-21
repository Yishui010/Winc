//! 密码生成器属性与错误处理测试。

use std::collections::HashSet;

use winc_vault::{
    DEFAULT_PASSWORD_LENGTH, MAX_PASSWORD_LENGTH, MIN_PASSWORD_LENGTH, PasswordError,
    PasswordOptions, generate_password,
};

const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?/";

/// 返回出现过的字符类别位掩码：大写 1、小写 2、数字 4、符号 8。
fn class_mask(value: &str) -> u8 {
    value.chars().fold(0, |mask, ch| {
        let bit = if ch.is_ascii_uppercase() {
            1
        } else if ch.is_ascii_lowercase() {
            2
        } else if ch.is_ascii_digit() {
            4
        } else if SYMBOLS.contains(ch) {
            8
        } else {
            0
        };
        mask | bit
    })
}

/// 所有字符都属于已知四类字符。
fn only_known_characters(value: &str) -> bool {
    value.chars().all(|ch| {
        ch.is_ascii_uppercase()
            || ch.is_ascii_lowercase()
            || ch.is_ascii_digit()
            || SYMBOLS.contains(ch)
    })
}

fn only(uppercase: bool, lowercase: bool, digits: bool, symbols: bool) -> PasswordOptions {
    PasswordOptions {
        length: 8,
        uppercase,
        lowercase,
        digits,
        symbols,
    }
}

#[test]
fn defaults_produce_twenty_characters_with_all_four_classes() {
    assert_eq!(MIN_PASSWORD_LENGTH, 8);
    assert_eq!(MAX_PASSWORD_LENGTH, 64);
    assert_eq!(DEFAULT_PASSWORD_LENGTH, 20);
    let options = PasswordOptions::default();
    assert_eq!(options.length, 20);
    assert!(options.uppercase && options.lowercase && options.digits && options.symbols);
    let first = generate_password(&options).unwrap();
    let second = generate_password(&options).unwrap();
    assert_eq!(first.chars().count(), 20);
    assert_eq!(second.chars().count(), 20);
    assert_eq!(class_mask(&first), 0b1111);
    assert_eq!(class_mask(&second), 0b1111);
    assert!(only_known_characters(&first) && only_known_characters(&second));
    assert_ne!(first, second, "两次生成不应相同");
}

#[test]
fn length_range_is_enforced_and_every_class_is_present() {
    for length in [8, 9, 20, 63, 64] {
        let options = PasswordOptions {
            length,
            ..PasswordOptions::default()
        };
        for _ in 0..8 {
            let password = generate_password(&options).unwrap();
            assert_eq!(password.chars().count(), length);
            assert_eq!(class_mask(&password), 0b1111);
            assert!(only_known_characters(&password));
        }
    }
    for length in [0, 7, 65, usize::MAX] {
        let options = PasswordOptions {
            length,
            ..PasswordOptions::default()
        };
        assert_eq!(
            generate_password(&options),
            Err(PasswordError::LengthOutOfRange)
        );
    }
}

#[test]
fn disabled_classes_never_appear() {
    let cases = [
        (only(true, false, false, false), 0b0001),
        (only(false, true, false, false), 0b0010),
        (only(false, false, true, false), 0b0100),
        (only(false, false, false, true), 0b1000),
        (only(true, true, false, false), 0b0011),
        (only(true, false, true, false), 0b0101),
        (only(false, true, false, true), 0b1010),
        (only(true, false, false, true), 0b1001),
        (only(true, true, true, false), 0b0111),
    ];
    for (options, expected_mask) in cases {
        for _ in 0..30 {
            let password = generate_password(&options).unwrap();
            assert_eq!(password.chars().count(), options.length);
            assert_eq!(class_mask(&password), expected_mask);
            assert!(only_known_characters(&password));
        }
    }
    let none = only(false, false, false, false);
    assert_eq!(
        generate_password(&none),
        Err(PasswordError::NoCharacterClasses)
    );
}

#[test]
fn generated_passwords_are_unique_and_respect_requested_lengths() {
    let mut seen = HashSet::new();
    for _ in 0..64 {
        let password = generate_password(&PasswordOptions::default()).unwrap();
        assert_eq!(password.chars().count(), 20);
        assert_eq!(class_mask(&password), 0b1111);
        assert!(only_known_characters(&password));
        assert!(seen.insert(password), "随机生成结果不应重复");
    }
}
