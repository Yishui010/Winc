//! 加密生命周期与信封测试共用的非生产 KDF 参数与样例数据。

#![allow(dead_code)]

use winc_vault::{Credential, KdfParams, Target, VaultData, VaultError};

/// 用于测试的小内存 KDF 参数；生产默认见 `KdfParams::default()`。
pub const FAST_KDF: KdfParams = KdfParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

pub const PASSWORD: &str = "correct horse 密码";
pub const NEW_PASSWORD: &str = "新的主密码-2026";
pub const THIRD_PASSWORD: &str = "a third master pass!";
pub const HELLO_SECRET: [u8; 32] = [0x5A; 32];
pub const OTHER_HELLO_SECRET: [u8; 32] = [0xA5; 32];

/// 一个目标、一条凭据、一条关联，字段均已规范化；`id` 固定以保证可重复比较。
pub fn sample_data() -> VaultData {
    let mut data = VaultData::new();
    let target_id = "tgt_sample_github".to_owned();
    let mut target = Target::new("GitHub Prod").unwrap();
    target.id = target_id.clone();
    target.addresses = vec!["https://github.com/acme".into()];
    target.environment = "Production".into();
    target.platform = "Web".into();
    target.notes = "主代码仓库".into();
    target.tags = vec!["Work".into(), "git".into()];
    data.upsert_target(target).unwrap();

    let credential_id = "cred_sample_login".to_owned();
    let mut credential = Credential::new().unwrap();
    credential.id = credential_id.clone();
    credential.name = "主账号".into();
    credential.username = "alice".into();
    credential.password = "s3cret-密码".into();
    credential.totp = "JBSWY3DPEHPK3PXP".into();
    credential.api_token = "tok-abc-123".into();
    credential.notes = "部署备注".into();
    credential.tags = vec!["work".into(), "critical".into()];
    credential.ssh_key_path = "~/.ssh/id_ed25519".into();
    credential.cert_path = "/etc/ssl/test.pem".into();
    data.upsert_credential(credential).unwrap();
    data.link_credential(&target_id, &credential_id).unwrap();
    data
}

/// 断言操作失败并取出错误；不要求成功类型实现 `Debug`（会话故意不实现）。
pub fn expect_err<T>(result: Result<T, VaultError>) -> VaultError {
    match result {
        Ok(_) => panic!("预期操作失败，但返回成功"),
        Err(error) => error,
    }
}

/// 断言恢复密钥为 `WINC-XXXX-...` 的 8 组 Base32 形式，不回显密钥内容。
pub fn assert_valid_recovery_key_format(key: &str) {
    let groups: Vec<&str> = key.split('-').collect();
    assert_eq!(groups.len(), 9, "恢复密钥应为首段加 8 组");
    assert_eq!(groups[0], "WINC");
    for group in &groups[1..] {
        assert_eq!(group.len(), 4, "每组应为 4 个 Base32 字符");
        assert!(
            group
                .chars()
                .all(|c| c.is_ascii_uppercase() || ('2'..='7').contains(&c)),
            "恢复密钥组含非 Base32 大写字符"
        );
    }
}
