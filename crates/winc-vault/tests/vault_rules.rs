//! KDF 参数、主密码长度与模型校验等规则测试。

mod common;

use common::{FAST_KDF, PASSWORD, expect_err, sample_data};
use serde_json::Value;
use winc_vault::{Credential, KdfParams, ModelError, Target, Vault, VaultData, VaultError};

#[test]
fn default_kdf_parameters_are_strong_and_invalid_ones_are_rejected() {
    let defaults = KdfParams::default();
    assert_eq!(defaults.memory_kib, 65536);
    assert_eq!(defaults.iterations, 3);
    assert_eq!(defaults.parallelism, 1);
    assert_eq!(defaults.validate(), Ok(()));
    let invalid = [
        KdfParams {
            memory_kib: 7,
            ..FAST_KDF
        },
        KdfParams {
            memory_kib: 16,
            parallelism: 3,
            ..FAST_KDF
        },
        KdfParams {
            memory_kib: 262145,
            ..FAST_KDF
        },
        KdfParams {
            iterations: 0,
            ..FAST_KDF
        },
        KdfParams {
            iterations: 17,
            ..FAST_KDF
        },
        KdfParams {
            parallelism: 0,
            ..FAST_KDF
        },
        KdfParams {
            parallelism: 9,
            ..FAST_KDF
        },
    ];
    for params in invalid {
        assert_eq!(
            params.validate(),
            Err(VaultError::InvalidKdfParameters),
            "{params:?}"
        );
        assert_eq!(
            expect_err(Vault::create(PASSWORD, &VaultData::new(), &params)),
            VaultError::InvalidKdfParameters
        );
    }
}

#[test]
fn custom_kdf_parameters_are_preserved_and_used_for_unlock() {
    let params = KdfParams {
        memory_kib: 128,
        iterations: 2,
        parallelism: 2,
    };
    let created = Vault::create(PASSWORD, &sample_data(), &params).unwrap();
    let json = created.session.vault().to_json().unwrap();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["kdf"]["memory_kib"], 128);
    assert_eq!(value["kdf"]["iterations"], 2);
    assert_eq!(value["kdf"]["parallelism"], 2);
    let opened = Vault::from_json(&json)
        .unwrap()
        .open_with_password(PASSWORD)
        .unwrap();
    assert_eq!(opened.data(), &sample_data());
}

#[test]
fn master_password_minimum_counts_unicode_scalar_values() {
    assert_eq!(
        expect_err(Vault::create("1234567", &VaultData::new(), &FAST_KDF)),
        VaultError::WeakMasterPassword
    );
    // 6 个汉字、18 个 UTF-8 字节，仍不足 8 个 Unicode 字符。
    assert_eq!(
        expect_err(Vault::create("密码只有六字", &VaultData::new(), &FAST_KDF)),
        VaultError::WeakMasterPassword
    );
    let created = Vault::create("12345678", &VaultData::new(), &FAST_KDF).unwrap();
    assert_eq!(created.session.data(), &VaultData::new());
    // 8 个汉字、24 个 UTF-8 字节，恰好达到下限。
    let created = Vault::create("密码密码密码密码", &VaultData::new(), &FAST_KDF).unwrap();
    let json = created.session.vault().to_json().unwrap();
    let opened = Vault::from_json(&json)
        .unwrap()
        .open_with_password("密码密码密码密码")
        .unwrap();
    assert_eq!(opened.data(), &VaultData::new());
    assert_eq!(
        expect_err(Vault::create_empty("短密码")),
        VaultError::WeakMasterPassword
    );
}

#[test]
fn create_normalizes_a_clone_and_rejects_invalid_models() {
    let mut data = VaultData::new();
    let mut target = Target::new("GitHub").unwrap();
    target.name = "  GitHub  ".into();
    target.environment = "  Production  ".into();
    target.tags = vec![" Work ".into(), "work".into(), "".into()];
    target.addresses = vec![" https://a.example ".into(), " https://a.example ".into()];
    data.targets.push(target);

    let mut credential = Credential::new().unwrap();
    credential.name = "  主账号  ".into();
    credential.password = "  keep spaces  ".into();
    credential.totp = "  JBSWY3DPEHPK3PXP  ".into();
    data.credentials.push(credential);
    let target_id = data.targets[0].id.clone();
    let credential_id = data.credentials[0].id.clone();
    data.link_credential(&target_id, &credential_id).unwrap();

    let created = Vault::create(PASSWORD, &data, &FAST_KDF).unwrap();
    let normalized = created.session.data();
    assert_eq!(normalized.targets[0].name, "GitHub");
    assert_eq!(normalized.targets[0].environment, "Production");
    assert_eq!(normalized.targets[0].tags, ["Work"]);
    assert_eq!(normalized.targets[0].addresses, ["https://a.example"]);
    assert_eq!(normalized.credentials[0].name, "主账号");
    assert_eq!(normalized.credentials[0].totp, "JBSWY3DPEHPK3PXP");
    assert_eq!(normalized.credentials[0].password, "  keep spaces  ");
    // 调用方传入的数据不被修改。
    assert_eq!(data.targets[0].name, "  GitHub  ");
    assert_eq!(data.credentials[0].name, "  主账号  ");
    assert_eq!(data.targets[0].tags, vec![" Work ", "work", ""]);
    assert_eq!(data.credentials[0].password, "  keep spaces  ");

    // 无效目标名。
    let mut bad = VaultData::new();
    let mut target = Target::new("X").unwrap();
    target.name = "  ".into();
    bad.targets.push(target);
    assert_eq!(
        expect_err(Vault::create(PASSWORD, &bad, &FAST_KDF)),
        VaultError::InvalidModel(ModelError::TargetNameEmpty)
    );

    // 重复目标 id。
    let mut duplicate = VaultData::new();
    let target = Target::new("X").unwrap();
    duplicate.targets.push(target.clone());
    duplicate.targets.push(target);
    assert_eq!(
        expect_err(Vault::create(PASSWORD, &duplicate, &FAST_KDF)),
        VaultError::InvalidModel(ModelError::DuplicateTargetId)
    );

    // 非法 TOTP 在创建时就被拒绝。
    let mut bad_totp = VaultData::new();
    let mut credential = Credential::new().unwrap();
    credential.totp = "!!!".into();
    bad_totp.credentials.push(credential);
    assert_eq!(
        expect_err(Vault::create(PASSWORD, &bad_totp, &FAST_KDF)),
        VaultError::InvalidModel(ModelError::InvalidTotp)
    );
}
