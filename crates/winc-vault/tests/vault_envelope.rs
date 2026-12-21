//! 信封格式、篡改认证与解锁错误分类的集成测试。

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{FAST_KDF, HELLO_SECRET, OTHER_HELLO_SECRET, PASSWORD, expect_err, sample_data};
use serde_json::{Value, json};
use winc_vault::{Vault, VaultError};

fn sample_json() -> String {
    let mut created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).unwrap();
    created.session.to_json().unwrap()
}

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn flip_b64(encoded: &str) -> String {
    let mut bytes = STANDARD.decode(encoded).unwrap();
    bytes[0] ^= 0x01;
    STANDARD.encode(bytes)
}

fn flip_last_b64(encoded: &str) -> String {
    let mut bytes = STANDARD.decode(encoded).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    STANDARD.encode(bytes)
}

fn with_path(mut value: Value, path: &[&str], replacement: Value) -> Value {
    let pointer = format!("/{}", path.join("/"));
    if let Some(slot) = value.pointer_mut(&pointer) {
        *slot = replacement;
        return value;
    }
    let (last, parents) = path.split_last().expect("路径不能为空");
    let parent_pointer = format!("/{}", parents.join("/"));
    let parent = if parents.is_empty() {
        &mut value
    } else {
        value.pointer_mut(&parent_pointer).expect("父路径必须存在")
    };
    parent
        .as_object_mut()
        .expect("父节点必须是对象")
        .insert((*last).to_owned(), replacement);
    value
}

#[test]
fn from_json_rejects_malformed_envelopes_and_unsupported_versions() {
    for bad in ["", "not json", "{}", "[]", "null"] {
        assert_eq!(expect_err(Vault::from_json(bad)), VaultError::InvalidFormat);
    }
    let base = sample_json();
    for (path, replacement, expected) in [
        ("/format", json!("other-vault"), VaultError::InvalidFormat),
        ("/version", json!(2), VaultError::UnsupportedVersion(2)),
        ("/version", json!(0), VaultError::UnsupportedVersion(0)),
        ("/version", json!("1"), VaultError::InvalidFormat),
        ("/updated_at", json!("now"), VaultError::InvalidFormat),
        ("/kdf/salt", json!(123), VaultError::InvalidFormat),
    ] {
        let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let value = with_path(serde_json::from_str(&base).unwrap(), &path, replacement);
        assert_eq!(expect_err(Vault::from_json(&value.to_string())), expected);
    }

    let mut unknown = serde_json::from_str::<Value>(&base).unwrap();
    unknown["unexpected"] = json!(true);
    assert_eq!(
        expect_err(Vault::from_json(&unknown.to_string())),
        VaultError::InvalidFormat
    );
    for field in ["updated_at", "recovery_slot", "data", "kdf"] {
        let mut missing = serde_json::from_str::<Value>(&base).unwrap();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            expect_err(Vault::from_json(&missing.to_string())),
            VaultError::InvalidFormat
        );
    }
    let unknown_slot = json!({"algorithm": "hkdf-sha256", "salt": "AAAA", "nonce": "AAAA", "wrapped_key": "AAAA", "extra": 1});
    let value = with_path(
        serde_json::from_str(&base).unwrap(),
        &["hello_slot"],
        unknown_slot,
    );
    assert_eq!(
        expect_err(Vault::from_json(&value.to_string())),
        VaultError::InvalidFormat
    );
}

#[test]
fn from_json_reports_corrupted_structure_and_invalid_kdf_parameters() {
    let base = sample_json();
    let parsed: Value = serde_json::from_str(&base).unwrap();

    // KDF 语义无效时报告专门的错误。
    for (path, replacement) in [
        ("/kdf/algorithm", json!("scrypt")),
        ("/kdf/memory_kib", json!(7)),
        ("/kdf/parallelism", json!(9)),
        ("/kdf/iterations", json!(0)),
    ] {
        let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let value = with_path(parsed.clone(), &path, replacement);
        assert_eq!(
            expect_err(Vault::from_json(&value.to_string())),
            VaultError::InvalidKdfParameters
        );
    }

    // 结构损坏、Base64 非法或定长字段长度不正确 → Corrupted。
    let mut hello = json!({
        "algorithm": "hkdf-sha256",
        "salt": b64(&[7; 16]),
        "nonce": b64(&[8; 24]),
        "wrapped_key": b64(&[9; 48]),
    });
    hello["algorithm"] = json!("argon2id");
    let mut corrupted = vec![
        with_path(parsed.clone(), &["kdf", "salt"], json!("!!!!")),
        with_path(parsed.clone(), &["kdf", "salt"], json!(b64(&[1; 8]))),
        with_path(parsed.clone(), &["nonce"], json!(b64(&[2; 12]))),
        with_path(parsed.clone(), &["wrapped_key"], json!(b64(&[3; 24]))),
        with_path(parsed.clone(), &["data", "nonce"], json!("!!!!")),
        with_path(parsed.clone(), &["data", "ciphertext"], json!("!!!!")),
        with_path(parsed.clone(), &["data", "ciphertext"], json!(b64(&[4; 4]))),
        with_path(
            parsed.clone(),
            &["recovery_slot", "algorithm"],
            json!("argon2id"),
        ),
        with_path(
            parsed.clone(),
            &["recovery_slot", "salt"],
            json!(b64(&[5; 2])),
        ),
        with_path(parsed.clone(), &["recovery_slot", "nonce"], json!("!!!!")),
        with_path(
            parsed.clone(),
            &["recovery_slot", "wrapped_key"],
            json!(b64(&[6; 47])),
        ),
        with_path(parsed.clone(), &["hello_slot"], hello),
    ];
    corrupted.push(with_path(
        parsed.clone(),
        &["hello_slot"],
        json!({
            "algorithm": "hkdf-sha256",
            "salt": b64(&[7; 16]),
            "nonce": b64(&[8; 24]),
            "wrapped_key": b64(&[9; 47]),
        }),
    ));
    for bad in corrupted {
        assert_eq!(
            expect_err(Vault::from_json(&bad.to_string())),
            VaultError::Corrupted,
            "结构损坏应报告 Corrupted"
        );
    }
}

#[test]
fn tampered_master_slot_or_wrong_password_is_reported_as_invalid_master_password() {
    let base = sample_json();
    let parsed: Value = serde_json::from_str(&base).unwrap();
    let other: Value = serde_json::from_str(&sample_json()).unwrap();
    let wrapped = parsed["wrapped_key"].as_str().unwrap();
    let nonce = parsed["nonce"].as_str().unwrap();
    let salt = parsed["kdf"]["salt"].as_str().unwrap();
    let cases = vec![
        with_path(parsed.clone(), &["wrapped_key"], json!(flip_b64(wrapped))),
        with_path(
            parsed.clone(),
            &["wrapped_key"],
            json!(flip_last_b64(wrapped)),
        ),
        with_path(parsed.clone(), &["nonce"], json!(flip_b64(nonce))),
        with_path(parsed.clone(), &["kdf", "salt"], json!(flip_b64(salt))),
        with_path(
            parsed.clone(),
            &["wrapped_key"],
            other["wrapped_key"].clone(),
        ),
        with_path(parsed.clone(), &["nonce"], other["nonce"].clone()),
        with_path(
            parsed.clone(),
            &["kdf", "salt"],
            other["kdf"]["salt"].clone(),
        ),
    ];
    for tampered in cases {
        let vault = Vault::from_json(&tampered.to_string()).expect("修改主密码槽后仍应能解析信封");
        assert_eq!(
            expect_err(vault.open_with_password(PASSWORD)),
            VaultError::InvalidMasterPassword
        );
    }
    let vault = Vault::from_json(&base).unwrap();
    assert_eq!(
        expect_err(vault.open_with_password("wrong password!")),
        VaultError::InvalidMasterPassword
    );
    assert_eq!(
        expect_err(vault.open_with_password("")),
        VaultError::InvalidMasterPassword
    );
}

#[test]
fn tampered_recovery_slot_is_reported_as_invalid_recovery_key() {
    let mut created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).unwrap();
    let recovery_key = created.recovery_key.clone();
    let base = created.session.to_json().unwrap();
    let parsed: Value = serde_json::from_str(&base).unwrap();
    let other: Value = serde_json::from_str(&sample_json()).unwrap();
    let slot = parsed["recovery_slot"].clone();
    let cases = vec![
        with_path(
            parsed.clone(),
            &["recovery_slot", "wrapped_key"],
            json!(flip_b64(slot["wrapped_key"].as_str().unwrap())),
        ),
        with_path(
            parsed.clone(),
            &["recovery_slot", "nonce"],
            json!(flip_b64(slot["nonce"].as_str().unwrap())),
        ),
        with_path(
            parsed.clone(),
            &["recovery_slot", "salt"],
            json!(flip_b64(slot["salt"].as_str().unwrap())),
        ),
        with_path(
            parsed.clone(),
            &["recovery_slot", "wrapped_key"],
            other["recovery_slot"]["wrapped_key"].clone(),
        ),
        with_path(
            parsed.clone(),
            &["recovery_slot"],
            other["recovery_slot"].clone(),
        ),
    ];
    for tampered in cases {
        let vault = Vault::from_json(&tampered.to_string()).expect("修改恢复槽后仍应能解析信封");
        assert_eq!(
            expect_err(vault.open_with_recovery_key(&recovery_key)),
            VaultError::InvalidRecoveryKey
        );
        let random_key = "WINC-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA";
        assert_eq!(
            expect_err(vault.open_with_recovery_key(random_key)),
            VaultError::InvalidRecoveryKey
        );
        let malformed = &recovery_key[..recovery_key.len() - 1];
        assert_eq!(
            expect_err(vault.open_with_recovery_key(malformed)),
            VaultError::InvalidRecoveryKeyFormat
        );
        assert_eq!(
            vault.open_with_password(PASSWORD).unwrap().data(),
            &sample_data()
        );
    }
}

#[test]
fn tampered_ciphertext_or_data_nonce_fails_integrity_after_slot_unlock() {
    let mut created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).unwrap();
    let recovery_key = created.recovery_key.clone();
    created.session.enable_hello(&HELLO_SECRET).unwrap();
    let base = created.session.to_json().unwrap();
    let parsed: Value = serde_json::from_str(&base).unwrap();
    let other: Value = serde_json::from_str(&sample_json()).unwrap();
    let ciphertext = parsed["data"]["ciphertext"].as_str().unwrap();
    let data_nonce = parsed["data"]["nonce"].as_str().unwrap();
    let cases = vec![
        with_path(
            parsed.clone(),
            &["data", "ciphertext"],
            json!(flip_b64(ciphertext)),
        ),
        with_path(
            parsed.clone(),
            &["data", "ciphertext"],
            json!(flip_last_b64(ciphertext)),
        ),
        with_path(
            parsed.clone(),
            &["data", "ciphertext"],
            json!(b64(&[0u8; 16])),
        ),
        with_path(
            parsed.clone(),
            &["data", "nonce"],
            json!(flip_b64(data_nonce)),
        ),
        with_path(
            parsed.clone(),
            &["data", "nonce"],
            other["data"]["nonce"].clone(),
        ),
        with_path(parsed.clone(), &["data"], other["data"].clone()),
    ];
    for tampered in cases {
        let vault = Vault::from_json(&tampered.to_string()).expect("密文篡改仍应能解析信封");
        assert_eq!(
            expect_err(vault.open_with_password(PASSWORD)),
            VaultError::IntegrityCheckFailed
        );
        assert_eq!(
            expect_err(vault.open_with_recovery_key(&recovery_key)),
            VaultError::IntegrityCheckFailed
        );
        assert_eq!(
            expect_err(vault.open_with_hello(&HELLO_SECRET)),
            VaultError::IntegrityCheckFailed
        );
        // 主密码槽未被篡改时，错误密码仍先报主密码错误。
        assert_eq!(
            expect_err(vault.open_with_password("wrong password!")),
            VaultError::InvalidMasterPassword
        );
    }
}

#[test]
fn hello_slot_errors_distinguish_missing_wrong_secret_and_tampering() {
    let mut created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).unwrap();
    let recovery_key = created.recovery_key.clone();
    let no_hello = created.session.to_json().unwrap();
    let without = Vault::from_json(&no_hello).unwrap();
    assert_eq!(
        expect_err(without.open_with_hello(&HELLO_SECRET)),
        VaultError::HelloNotConfigured
    );
    assert_eq!(
        without.open_with_password(PASSWORD).unwrap().data(),
        &sample_data()
    );

    created.session.enable_hello(&HELLO_SECRET).unwrap();
    let base = created.session.to_json().unwrap();
    let parsed: Value = serde_json::from_str(&base).unwrap();
    let slot = parsed["hello_slot"].clone();
    let cases = vec![
        with_path(
            parsed.clone(),
            &["hello_slot", "wrapped_key"],
            json!(flip_b64(slot["wrapped_key"].as_str().unwrap())),
        ),
        with_path(
            parsed.clone(),
            &["hello_slot", "nonce"],
            json!(flip_b64(slot["nonce"].as_str().unwrap())),
        ),
        with_path(
            parsed.clone(),
            &["hello_slot", "salt"],
            json!(flip_b64(slot["salt"].as_str().unwrap())),
        ),
    ];
    for tampered in cases {
        let vault = Vault::from_json(&tampered.to_string()).expect("Hello 槽篡改仍应能解析信封");
        assert_eq!(
            expect_err(vault.open_with_hello(&HELLO_SECRET)),
            VaultError::InvalidHelloSecret
        );
        assert_eq!(
            expect_err(vault.open_with_hello(&OTHER_HELLO_SECRET)),
            VaultError::InvalidHelloSecret
        );
        assert_eq!(
            vault.open_with_password(PASSWORD).unwrap().data(),
            &sample_data()
        );
        assert_eq!(
            vault.open_with_recovery_key(&recovery_key).unwrap().data(),
            &sample_data()
        );
    }

    // 替换为另一密码库的合法 Hello 槽：原秘密解不开槽；对方的秘密能解出对方的 DEK，
    // 但无法认证本库数据区。
    let mut other_created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).unwrap();
    other_created
        .session
        .enable_hello(&OTHER_HELLO_SECRET)
        .unwrap();
    let other: Value = serde_json::from_str(&other_created.session.to_json().unwrap()).unwrap();
    let replaced = with_path(parsed.clone(), &["hello_slot"], other["hello_slot"].clone());
    let vault = Vault::from_json(&replaced.to_string()).unwrap();
    assert_eq!(
        expect_err(vault.open_with_hello(&HELLO_SECRET)),
        VaultError::InvalidHelloSecret
    );
    assert_eq!(
        expect_err(vault.open_with_hello(&OTHER_HELLO_SECRET)),
        VaultError::IntegrityCheckFailed
    );
    assert_eq!(
        vault.open_with_password(PASSWORD).unwrap().data(),
        &sample_data()
    );

    // 有效 Hello 槽配错秘密。
    let vault = Vault::from_json(&base).unwrap();
    assert_eq!(
        expect_err(vault.open_with_hello(&OTHER_HELLO_SECRET)),
        VaultError::InvalidHelloSecret
    );
    assert_eq!(
        vault.open_with_hello(&HELLO_SECRET).unwrap().data(),
        &sample_data()
    );
}
