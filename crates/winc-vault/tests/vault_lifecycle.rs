//! 加密生命周期集成测试：创建、解锁、主密码变更、恢复密钥轮换与 Hello 槽。

mod common;

use common::{
    FAST_KDF, HELLO_SECRET, NEW_PASSWORD, OTHER_HELLO_SECRET, PASSWORD, THIRD_PASSWORD,
    assert_valid_recovery_key_format, expect_err, sample_data,
};
use serde_json::Value;
use winc_vault::{
    MIN_HELLO_SECRET_LEN, MIN_MASTER_PASSWORD_CHARS, ModelError, Vault, VaultError, VaultSession,
};
use zeroize::Zeroizing;

fn create_sample() -> (VaultSession, Zeroizing<String>) {
    let created = Vault::create(PASSWORD, &sample_data(), &FAST_KDF).expect("创建测试密码库");
    (created.session, created.recovery_key)
}

#[test]
fn create_roundtrip_envelope_shape_and_privacy() {
    assert_eq!(MIN_MASTER_PASSWORD_CHARS, 8);
    assert_eq!(MIN_HELLO_SECRET_LEN, 16);
    let (mut session, recovery_key) = create_sample();
    let original = sample_data();
    assert_eq!(session.data(), &original);
    assert_valid_recovery_key_format(&recovery_key);

    let json_text = session.to_json().expect("序列化信封");
    let envelope: Value = serde_json::from_str(&json_text).expect("应为合法 JSON");
    assert_eq!(envelope["format"], "winc-vault");
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kdf"]["algorithm"], "argon2id");
    assert_eq!(envelope["kdf"]["memory_kib"], FAST_KDF.memory_kib);
    assert_eq!(envelope["kdf"]["iterations"], FAST_KDF.iterations);
    assert_eq!(envelope["kdf"]["parallelism"], FAST_KDF.parallelism);
    assert_eq!(envelope["kdf"]["salt"].as_str().map(str::len), Some(24));
    assert_eq!(envelope["nonce"].as_str().map(str::len), Some(32));
    assert_eq!(envelope["wrapped_key"].as_str().map(str::len), Some(64));
    assert_eq!(envelope["data"]["nonce"].as_str().map(str::len), Some(32));
    assert!(!envelope["data"]["ciphertext"].as_str().unwrap().is_empty());
    assert_eq!(envelope["recovery_slot"]["algorithm"], "hkdf-sha256");
    assert_eq!(
        envelope["recovery_slot"]["salt"].as_str().map(str::len),
        Some(24)
    );
    assert_eq!(
        envelope["recovery_slot"]["nonce"].as_str().map(str::len),
        Some(32)
    );
    assert_eq!(
        envelope["recovery_slot"]["wrapped_key"]
            .as_str()
            .map(str::len),
        Some(64)
    );
    assert!(envelope.get("hello_slot").is_none());
    assert!(envelope["updated_at"].as_u64().unwrap() > 0);

    // 整个数据区应被加密：密码、TOTP、API token 与恢复密钥都不应出现在 JSON 明文中。
    for secret in [
        PASSWORD,
        "s3cret-密码",
        "JBSWY3DPEHPK3PXP",
        "tok-abc-123",
        recovery_key.as_str(),
    ] {
        assert!(!json_text.contains(secret), "信封 JSON 不应包含秘密明文");
    }

    let locked = Vault::from_json(&json_text).expect("解析信封");
    assert_eq!(
        locked.updated_at(),
        envelope["updated_at"].as_u64().unwrap()
    );
    assert!(!locked.has_hello());
    assert_eq!(
        locked.open_with_password(PASSWORD).unwrap().data(),
        &original
    );
    let wrong = "wrong password!";
    let error = expect_err(locked.open_with_password(wrong));
    assert_eq!(error, VaultError::InvalidMasterPassword);
    assert!(!format!("{error} {error:?}").contains(wrong));
    let opened = locked
        .open_with_recovery_key(&recovery_key)
        .expect("恢复密钥解锁");
    assert_eq!(opened.data(), &original);
    let friendly = recovery_key.to_lowercase().replace('-', " ");
    assert_eq!(
        locked.open_with_recovery_key(&friendly).unwrap().data(),
        &original
    );
    let (_, foreign_key) = create_sample();
    let error = expect_err(locked.open_with_recovery_key(&foreign_key));
    assert_eq!(error, VaultError::InvalidRecoveryKey);
    assert!(!format!("{error} {error:?}").contains(foreign_key.as_str()));
    assert_eq!(
        expect_err(locked.open_with_recovery_key("not-a-key")),
        VaultError::InvalidRecoveryKeyFormat
    );
    assert_eq!(
        expect_err(locked.open_with_hello(&HELLO_SECRET)),
        VaultError::HelloNotConfigured
    );

    // 重新打开后再次封存只重新加密数据区，恢复槽与主密码包裹保持不变。
    let mut reopened = locked.open_with_password(PASSWORD).unwrap();
    let first_text = reopened.to_json().unwrap();
    let first: Value = serde_json::from_str(&first_text).unwrap();
    let second_text = reopened.to_json().unwrap();
    let second: Value = serde_json::from_str(&second_text).unwrap();
    assert_ne!(first["data"]["nonce"], second["data"]["nonce"]);
    assert_ne!(first["data"]["ciphertext"], second["data"]["ciphertext"]);
    assert_eq!(first["recovery_slot"], second["recovery_slot"]);
    assert_eq!(first["wrapped_key"], second["wrapped_key"]);
    assert_eq!(first["kdf"]["salt"], second["kdf"]["salt"]);
    let opened_first = Vault::from_json(&first_text).unwrap();
    let opened_second = Vault::from_json(&second_text).unwrap();
    assert_eq!(
        opened_first.open_with_password(PASSWORD).unwrap().data(),
        &original
    );
    assert_eq!(
        opened_second.open_with_password(PASSWORD).unwrap().data(),
        &original
    );
}

#[test]
fn master_password_change_rewraps_only_master_slot() {
    let (mut session, recovery_key) = create_sample();
    session.enable_hello(&HELLO_SECRET).unwrap();
    let before_text = session.vault().to_json().unwrap();
    let before: Value = serde_json::from_str(&before_text).unwrap();

    assert_eq!(
        expect_err(session.change_master_password("wrong password!", NEW_PASSWORD)),
        VaultError::InvalidMasterPassword
    );
    assert_eq!(
        expect_err(session.change_master_password(PASSWORD, "短密码")),
        VaultError::WeakMasterPassword
    );
    assert_eq!(
        session.vault().to_json().unwrap(),
        before_text,
        "失败的变更不应改动信封"
    );

    session
        .change_master_password(PASSWORD, NEW_PASSWORD)
        .unwrap();
    assert_eq!(session.data(), &sample_data());
    let after_text = session.vault().to_json().unwrap();
    let after: Value = serde_json::from_str(&after_text).unwrap();
    assert_eq!(after["data"], before["data"]);
    assert_eq!(after["recovery_slot"], before["recovery_slot"]);
    assert_eq!(after["hello_slot"], before["hello_slot"]);
    for field in ["algorithm", "memory_kib", "iterations", "parallelism"] {
        assert_eq!(after["kdf"][field], before["kdf"][field]);
    }
    assert_ne!(after["kdf"]["salt"], before["kdf"]["salt"]);
    assert_ne!(after["nonce"], before["nonce"]);
    assert_ne!(after["wrapped_key"], before["wrapped_key"]);
    assert!(after["updated_at"].as_u64().unwrap() >= before["updated_at"].as_u64().unwrap());

    let locked = Vault::from_json(&after_text).unwrap();
    assert_eq!(
        expect_err(locked.open_with_password(PASSWORD)),
        VaultError::InvalidMasterPassword
    );
    assert_eq!(
        locked.open_with_password(NEW_PASSWORD).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked.open_with_recovery_key(&recovery_key).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked.open_with_hello(&HELLO_SECRET).unwrap().data(),
        &sample_data()
    );

    // 变更后新封存的数据也使用新主密码包裹同一 DEK。
    session.data_mut().add_target("新目标").unwrap();
    let expected = session.data().clone();
    let new_text = session.to_json().unwrap();
    let relocked = Vault::from_json(&new_text).unwrap();
    assert_eq!(
        expect_err(relocked.open_with_password(PASSWORD)),
        VaultError::InvalidMasterPassword
    );
    assert_eq!(
        relocked.open_with_password(NEW_PASSWORD).unwrap().data(),
        &expected
    );
    assert!(relocked.open_with_recovery_key(&recovery_key).is_ok());
}

#[test]
fn recovery_reset_rotates_recovery_and_preserves_other_slots() {
    let (mut session, recovery_1) = create_sample();
    session.enable_hello(&HELLO_SECRET).unwrap();
    let before_text = session.vault().to_json().unwrap();
    let before: Value = serde_json::from_str(&before_text).unwrap();
    let (_, foreign_recovery) = create_sample();

    assert_eq!(
        expect_err(session.reset_master_password_with_recovery(&foreign_recovery, THIRD_PASSWORD)),
        VaultError::InvalidRecoveryKey
    );
    assert_eq!(
        expect_err(session.reset_master_password_with_recovery("bad key", THIRD_PASSWORD)),
        VaultError::InvalidRecoveryKeyFormat
    );
    assert_eq!(
        expect_err(session.reset_master_password_with_recovery(&recovery_1, "短密码")),
        VaultError::WeakMasterPassword
    );
    assert_eq!(
        session.vault().to_json().unwrap(),
        before_text,
        "失败的重置不应改动信封"
    );

    let recovery_2 = session
        .reset_master_password_with_recovery(&recovery_1, NEW_PASSWORD)
        .expect("用恢复密钥重置主密码");
    assert_valid_recovery_key_format(&recovery_2);
    assert_ne!(recovery_2.as_str(), recovery_1.as_str());
    assert_eq!(session.data(), &sample_data());
    let after_text = session.vault().to_json().unwrap();
    let after: Value = serde_json::from_str(&after_text).unwrap();
    assert_eq!(after["data"], before["data"]);
    assert_eq!(after["hello_slot"], before["hello_slot"]);
    for field in ["algorithm", "memory_kib", "iterations", "parallelism"] {
        assert_eq!(after["kdf"][field], before["kdf"][field]);
    }
    assert_ne!(after["kdf"]["salt"], before["kdf"]["salt"]);
    assert_ne!(after["nonce"], before["nonce"]);
    assert_ne!(after["wrapped_key"], before["wrapped_key"]);
    assert_ne!(after["recovery_slot"], before["recovery_slot"]);

    let locked = Vault::from_json(&after_text).unwrap();
    assert_eq!(
        expect_err(locked.open_with_password(PASSWORD)),
        VaultError::InvalidMasterPassword
    );
    assert_eq!(
        expect_err(locked.open_with_recovery_key(&recovery_1)),
        VaultError::InvalidRecoveryKey
    );
    assert_eq!(
        locked.open_with_password(NEW_PASSWORD).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked.open_with_recovery_key(&recovery_2).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked.open_with_hello(&HELLO_SECRET).unwrap().data(),
        &sample_data()
    );

    // 单独轮换恢复密钥：只替换恢复槽，主密码槽与数据区保持不变。
    let before_rotate_text = session.vault().to_json().unwrap();
    let before_rotate: Value = serde_json::from_str(&before_rotate_text).unwrap();
    let recovery_3 = session.rotate_recovery_key().expect("轮换恢复密钥");
    assert_valid_recovery_key_format(&recovery_3);
    assert_ne!(recovery_3.as_str(), recovery_2.as_str());
    let after_rotate_text = session.vault().to_json().unwrap();
    let after_rotate: Value = serde_json::from_str(&after_rotate_text).unwrap();
    assert_eq!(after_rotate["data"], before_rotate["data"]);
    assert_eq!(after_rotate["hello_slot"], before_rotate["hello_slot"]);
    for field in ["algorithm", "memory_kib", "iterations", "parallelism"] {
        assert_eq!(after_rotate["kdf"][field], before_rotate["kdf"][field]);
    }
    assert_eq!(after_rotate["kdf"]["salt"], before_rotate["kdf"]["salt"]);
    assert_eq!(after_rotate["nonce"], before_rotate["nonce"]);
    assert_eq!(after_rotate["wrapped_key"], before_rotate["wrapped_key"]);
    assert_ne!(
        after_rotate["recovery_slot"],
        before_rotate["recovery_slot"]
    );

    let locked2 = Vault::from_json(&after_rotate_text).unwrap();
    assert_eq!(
        expect_err(locked2.open_with_recovery_key(&recovery_2)),
        VaultError::InvalidRecoveryKey
    );
    assert_eq!(
        locked2.open_with_recovery_key(&recovery_3).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked2.open_with_password(NEW_PASSWORD).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked2.open_with_hello(&HELLO_SECRET).unwrap().data(),
        &sample_data()
    );
}

#[test]
fn hello_slot_lifecycle_and_secret_replacement() {
    let (mut session, recovery_key) = create_sample();
    let initial_text = session.vault().to_json().unwrap();
    let initial: Value = serde_json::from_str(&initial_text).unwrap();
    assert_eq!(
        expect_err(session.vault().open_with_hello(&HELLO_SECRET)),
        VaultError::HelloNotConfigured
    );
    let too_short = [0x11u8; MIN_HELLO_SECRET_LEN - 1];
    assert_eq!(
        expect_err(session.enable_hello(&too_short)),
        VaultError::WeakHelloSecret
    );
    assert_eq!(session.vault().to_json().unwrap(), initial_text);
    assert!(!session.vault().has_hello());

    session.enable_hello(&HELLO_SECRET).unwrap();
    assert!(session.vault().has_hello());
    let enabled_text = session.vault().to_json().unwrap();
    let enabled: Value = serde_json::from_str(&enabled_text).unwrap();
    assert_eq!(enabled["hello_slot"]["algorithm"], "hkdf-sha256");
    for field in ["salt", "nonce", "wrapped_key"] {
        assert!(enabled["hello_slot"][field].is_string());
    }
    for field in ["data", "recovery_slot", "kdf", "nonce", "wrapped_key"] {
        assert_eq!(enabled[field], initial[field]);
    }
    let locked = Vault::from_json(&enabled_text).unwrap();
    assert!(locked.has_hello());
    assert_eq!(
        locked.open_with_hello(&HELLO_SECRET).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        expect_err(locked.open_with_hello(&OTHER_HELLO_SECRET)),
        VaultError::InvalidHelloSecret
    );
    assert_eq!(
        expect_err(locked.open_with_hello(b"short")),
        VaultError::InvalidHelloSecret
    );
    assert_eq!(
        locked.open_with_password(PASSWORD).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked.open_with_recovery_key(&recovery_key).unwrap().data(),
        &sample_data()
    );

    // 用另一个秘密重新启用时覆盖旧槽，旧秘密立即失效。
    session.enable_hello(&OTHER_HELLO_SECRET).unwrap();
    let replaced_text = session.vault().to_json().unwrap();
    let replaced: Value = serde_json::from_str(&replaced_text).unwrap();
    assert_ne!(replaced["hello_slot"], enabled["hello_slot"]);
    let locked_replaced = Vault::from_json(&replaced_text).unwrap();
    assert_eq!(
        expect_err(locked_replaced.open_with_hello(&HELLO_SECRET)),
        VaultError::InvalidHelloSecret
    );
    assert_eq!(
        locked_replaced
            .open_with_hello(&OTHER_HELLO_SECRET)
            .unwrap()
            .data(),
        &sample_data()
    );

    // 禁用后移除槽，所有 Hello 秘密都不再可解锁；主密码与恢复密钥仍有效。
    assert!(session.disable_hello());
    assert!(!session.disable_hello());
    assert!(!session.vault().has_hello());
    let disabled_text = session.vault().to_json().unwrap();
    let disabled: Value = serde_json::from_str(&disabled_text).unwrap();
    assert!(disabled.get("hello_slot").is_none());
    assert_eq!(disabled["data"], replaced["data"]);
    let locked_disabled = Vault::from_json(&disabled_text).unwrap();
    assert!(!locked_disabled.has_hello());
    assert_eq!(
        expect_err(locked_disabled.open_with_hello(&OTHER_HELLO_SECRET)),
        VaultError::HelloNotConfigured
    );
    assert_eq!(
        locked_disabled.open_with_password(PASSWORD).unwrap().data(),
        &sample_data()
    );
    assert_eq!(
        locked_disabled
            .open_with_recovery_key(&recovery_key)
            .unwrap()
            .data(),
        &sample_data()
    );

    // 恰好达到最小长度的非零秘密可以重新启用并解锁。
    let boundary_secret = [7u8; MIN_HELLO_SECRET_LEN];
    session.enable_hello(&boundary_secret).unwrap();
    let boundary_text = session.vault().to_json().unwrap();
    let boundary = Vault::from_json(&boundary_text).unwrap();
    assert_eq!(
        boundary.open_with_hello(&boundary_secret).unwrap().data(),
        &sample_data()
    );
}

#[test]
fn seal_validates_models_and_refreshes_data_nonce_without_other_changes() {
    let (mut session, _recovery_key) = create_sample();
    let envelope_before = session.vault().clone();

    session.data_mut().targets[0].name = "   ".into();
    assert_eq!(
        expect_err(session.seal()),
        VaultError::InvalidModel(ModelError::TargetNameEmpty)
    );
    assert_eq!(session.vault(), &envelope_before, "校验失败不应改动信封");

    session.data_mut().targets[0].name = "  Renamed  ".into();
    session.data_mut().targets[0].tags = vec![" New ".into(), "new".into(), "".into()];
    let added_id = session.data_mut().add_target("  added  ").unwrap();
    let json_text = session.to_json().unwrap();
    let opened = Vault::from_json(&json_text)
        .unwrap()
        .open_with_password(PASSWORD)
        .unwrap();
    assert_eq!(opened.data().targets.len(), 2);
    assert_eq!(opened.data().targets[0].name, "Renamed");
    assert_eq!(opened.data().targets[0].tags, ["New"]);
    assert_eq!(opened.data().targets[1].name, "added");
    assert_eq!(opened.data().targets[1].id, added_id);

    // 每次 to_json 都用同一 DEK 和新随机 nonce 重新加密数据区。
    let first_text = session.to_json().unwrap();
    let first: Value = serde_json::from_str(&first_text).unwrap();
    let second_text = session.to_json().unwrap();
    let second: Value = serde_json::from_str(&second_text).unwrap();
    assert_ne!(first["data"]["nonce"], second["data"]["nonce"]);
    assert_ne!(first["data"]["ciphertext"], second["data"]["ciphertext"]);
    assert_eq!(first["recovery_slot"], second["recovery_slot"]);
    assert_eq!(first["wrapped_key"], second["wrapped_key"]);
    assert_eq!(first["kdf"]["salt"], second["kdf"]["salt"]);
    let first_data = Vault::from_json(&first_text)
        .unwrap()
        .open_with_password(PASSWORD)
        .unwrap();
    let second_data = Vault::from_json(&second_text)
        .unwrap()
        .open_with_password(PASSWORD)
        .unwrap();
    assert_eq!(first_data.data(), second_data.data());

    // into_vault 也会先封存最新数据。
    session.data_mut().add_target("最后一个目标").unwrap();
    let expected = session.data().clone();
    let sealed = session.into_vault().unwrap();
    let final_text = sealed.to_json().unwrap();
    let final_session = Vault::from_json(&final_text)
        .unwrap()
        .open_with_password(PASSWORD)
        .unwrap();
    assert_eq!(final_session.data(), &expected);

    // 悬空关联也被 seal 拒绝，且不会污染已有信封。
    let locked_final = Vault::from_json(&final_text).unwrap();
    let mut broken = locked_final.open_with_password(PASSWORD).unwrap();
    let before_broken = broken.vault().clone();
    broken.data_mut().targets[0]
        .credential_ids
        .push("ghost".into());
    assert_eq!(
        expect_err(broken.seal()),
        VaultError::InvalidModel(ModelError::MissingCredential)
    );
    assert_eq!(broken.vault(), &before_broken);
}
