//! 数据模型、关联语义、聚合与搜索的集成测试。

use winc_vault::{Credential, ModelError, Target, VaultData, VaultQuery};

struct Fixture {
    data: VaultData,
    github: String,
    gitlab: String,
    primary: String,
    deploy: String,
}

/// 两个目标、两条凭据：GitHub Prod 关联两条凭据，GitLab 只关联主账号。
fn fixture() -> Fixture {
    let mut data = VaultData::new();
    let github = data.add_target(" GitHub Prod ").unwrap();
    let mut target = data.target(&github).unwrap().clone();
    target.addresses = vec![
        " https://github.com/acme ".into(),
        "ssh://git@github.com".into(),
        "https://github.com/acme".into(),
    ];
    target.environment = " Production ".into();
    target.platform = " Linux ".into();
    target.notes = " 主代码仓库 ".into();
    target.tags = vec!["Work".into(), " work ".into(), "git".into(), "".into()];
    data.upsert_target(target).unwrap();

    let gitlab = data.add_target("GitLab").unwrap();
    let mut target = data.target(&gitlab).unwrap().clone();
    target.addresses = vec!["https://gitlab.com/team".into()];
    target.environment = "Staging".into();
    target.platform = "Windows".into();
    target.notes = "备用仓库".into();
    target.tags = vec!["work".into(), "backup".into()];
    data.upsert_target(target).unwrap();

    let primary = data.add_credential().unwrap();
    let mut cred = data.credential(&primary).unwrap().clone();
    cred.name = "主账号".into();
    cred.username = "Alice.Admin".into();
    cred.password = "P@ssw0rd-秘密".into();
    cred.totp = "JBSWY3DPEHPK3PXP".into();
    cred.api_token = "api-token-secret-xyz".into();
    cred.notes = "部署密钥".into();
    cred.tags = vec!["Work".into(), "critical".into()];
    cred.ssh_key_path = r"C:\Users\Alice\.ssh\id_ed25519".into();
    cred.cert_path = "/etc/ssl/private/deploy.pem".into();
    data.upsert_credential(cred).unwrap();

    let deploy = data.add_credential().unwrap();
    let mut cred = data.credential(&deploy).unwrap().clone();
    cred.name = "部署机器人".into();
    cred.username = "deploy-bot".into();
    cred.password = "DeployBotSecret".into();
    cred.notes = "仅用于自动发布".into();
    cred.tags = vec!["ci".into()];
    data.upsert_credential(cred).unwrap();

    assert!(data.link_credential(&github, &primary).unwrap());
    assert!(data.link_credential(&github, &deploy).unwrap());
    assert!(data.link_credential(&gitlab, &primary).unwrap());
    Fixture {
        data,
        github,
        gitlab,
        primary,
        deploy,
    }
}

#[test]
fn fields_are_normalized_and_aggregates_are_sorted() {
    let f = fixture();
    let github = f.data.target(&f.github).unwrap();
    assert_eq!(github.name, "GitHub Prod");
    assert_eq!(
        github.addresses,
        vec!["https://github.com/acme", "ssh://git@github.com"]
    );
    assert_eq!(github.environment, "Production");
    assert_eq!(github.platform, "Linux");
    assert_eq!(github.notes, "主代码仓库");
    assert_eq!(github.tags, vec!["Work", "git"]);
    assert_eq!(
        github.credential_ids,
        vec![f.primary.clone(), f.deploy.clone()]
    );
    let primary = f.data.credential(&f.primary).unwrap();
    assert_eq!(primary.tags, vec!["Work", "critical"]);

    assert_eq!(
        f.data.tags(),
        vec!["backup", "ci", "critical", "git", "Work"]
    );
    assert_eq!(f.data.environments(), vec!["Production", "Staging"]);
    assert_eq!(f.data.platforms(), vec!["Linux", "Windows"]);

    let owners = f.data.targets_for_credential(&f.primary);
    let owner_names: Vec<&str> = owners.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(owner_names, ["GitHub Prod", "GitLab"]);
    let deploy_owners = f.data.targets_for_credential(&f.deploy);
    let deploy_names: Vec<&str> = deploy_owners.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(deploy_names, ["GitHub Prod"]);
    let linked = f.data.credentials_for_target(&f.github);
    let linked_names: Vec<&str> = linked.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(linked_names, ["主账号", "部署机器人"]);
    assert!(f.data.credentials_for_target("missing").is_empty());
}

#[test]
fn many_to_many_links_and_delete_semantics() {
    let mut f = fixture();
    let Fixture {
        data,
        github,
        gitlab,
        primary,
        deploy,
    } = &mut f;
    assert!(!data.link_credential(gitlab, primary).unwrap());
    assert!(data.link_credential(gitlab, deploy).unwrap());
    assert_eq!(
        data.link_credential("missing", primary),
        Err(ModelError::TargetNotFound)
    );
    assert_eq!(
        data.link_credential(gitlab, "missing"),
        Err(ModelError::CredentialNotFound)
    );
    assert_eq!(
        data.unlink_credential("missing", primary),
        Err(ModelError::TargetNotFound)
    );
    assert!(!data.unlink_credential(gitlab, "missing").unwrap());
    assert!(data.unlink_credential(gitlab, deploy).unwrap());
    assert!(!data.unlink_credential(gitlab, deploy).unwrap());
    assert!(data.link_credential(gitlab, deploy).unwrap());

    assert!(data.delete_target(github));
    assert!(!data.delete_target(github));
    assert!(data.target(github).is_none());
    assert!(data.credential(primary).is_some());
    assert!(data.credential(deploy).is_some());
    let owners = data.targets_for_credential(primary);
    let owner_names: Vec<&str> = owners.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(owner_names, ["GitLab"]);
    assert!(data.credentials_for_target(github).is_empty());

    let mut bad = Target::new("Bad").unwrap();
    bad.credential_ids.push("nope".into());
    let before = data.targets.len();
    assert_eq!(data.upsert_target(bad), Err(ModelError::MissingCredential));
    assert_eq!(data.targets.len(), before);
    assert!(data.delete_credential(deploy));
    assert!(!data.delete_credential(deploy));
    assert!(data.credential(deploy).is_none());
    assert_eq!(
        data.target(gitlab).unwrap().credential_ids,
        vec![primary.clone()]
    );
    assert!(data.delete_credential(primary));
    assert!(data.target(gitlab).unwrap().credential_ids.is_empty());
    assert!(data.target(gitlab).is_some());
}

#[test]
fn credential_normalization_validation_and_display() {
    let mut data = VaultData::new();
    let mut cred = Credential::new().unwrap();
    cred.id = "  custom-cred  ".into();
    cred.name = "  名称  ".into();
    cred.username = "  alice  ".into();
    cred.password = "  keep spaces  ".into();
    cred.totp = "  jbsw y3dp ehpk 3pxp  ".into();
    cred.api_token = "  keep token  ".into();
    cred.notes = "  备注  ".into();
    cred.tags = vec!["  Tag ".into(), "tag".into(), "TAG".into(), "".into()];
    cred.ssh_key_path = "  ~/.ssh/id_rsa  ".into();
    cred.cert_path = "  /tmp/cert.pem  ".into();
    data.upsert_credential(cred).unwrap();
    let stored = data.credential("custom-cred").unwrap();
    assert_eq!(stored.id, "custom-cred");
    assert_eq!(stored.name, "名称");
    assert_eq!(stored.username, "alice");
    assert_eq!(stored.notes, "备注");
    assert_eq!(stored.tags, ["Tag"]);
    assert_eq!(stored.ssh_key_path, "~/.ssh/id_rsa");
    assert_eq!(stored.cert_path, "/tmp/cert.pem");
    assert_eq!(stored.password, "  keep spaces  ");
    assert_eq!(stored.api_token, "  keep token  ");
    assert_eq!(stored.totp, "jbsw y3dp ehpk 3pxp");

    let debug = format!("{stored:?}");
    assert!(debug.contains("<已脱敏>"));
    for secret in [&stored.password, &stored.totp, &stored.api_token] {
        assert!(!debug.contains(secret.as_str()));
    }
    let data_debug = format!("{data:?}");
    assert!(!data_debug.contains("keep spaces"));
    assert!(!data_debug.contains("keep token"));
    assert!(!data_debug.contains("jbsw y3dp"));

    let mut no_id = Credential::new().unwrap();
    no_id.id = "   ".into();
    assert_eq!(data.upsert_credential(no_id), Err(ModelError::EmptyId));
    let mut bad_totp = Credential::new().unwrap();
    bad_totp.totp = "not valid!!!".into();
    assert_eq!(
        data.upsert_credential(bad_totp),
        Err(ModelError::InvalidTotp)
    );
    assert_eq!(Credential::default().validate(), Err(ModelError::EmptyId));
    assert_eq!(Target::new("   "), Err(ModelError::TargetNameEmpty));
    assert_eq!(data.add_target("   "), Err(ModelError::TargetNameEmpty));
    let mut target = Target::new("ok").unwrap();
    target.id = " ".into();
    assert_eq!(target.validate(), Err(ModelError::EmptyId));

    let mut dup = VaultData::new();
    let target = Target::new("A").unwrap();
    dup.targets.push(target.clone());
    dup.targets.push(target);
    assert_eq!(dup.validate(), Err(ModelError::DuplicateTargetId));
    let mut dup = VaultData::new();
    let cred = Credential::new().unwrap();
    dup.credentials.push(cred.clone());
    dup.credentials.push(cred);
    assert_eq!(dup.validate(), Err(ModelError::DuplicateCredentialId));
    let mut dangling = VaultData::new();
    let mut target = Target::new("A").unwrap();
    target.credential_ids.push("ghost".into());
    dangling.targets.push(target);
    assert_eq!(dangling.validate(), Err(ModelError::MissingCredential));
}

#[test]
fn serde_defaults_and_roundtrip() {
    let mut legacy: Credential =
        serde_json::from_str(r#"{"id":"c1","username":"bob","password":"pw"}"#).unwrap();
    assert_eq!(legacy.id, "c1");
    assert_eq!(legacy.username, "bob");
    assert_eq!(legacy.password, "pw");
    assert!(legacy.name.is_empty() && legacy.totp.is_empty() && legacy.tags.is_empty());
    assert!(legacy.api_token.is_empty() && legacy.ssh_key_path.is_empty());
    legacy.password = "changed".into();
    assert_eq!(legacy.password, "changed");
    let target: Target =
        serde_json::from_str(r#"{"id":"t1","name":"主机","tags":["a"," a "]}"#).unwrap();
    assert!(target.addresses.is_empty() && target.environment.is_empty());
    assert!(target.platform.is_empty() && target.credential_ids.is_empty());
    let empty: VaultData = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, VaultData::new());

    let data = fixture().data;
    let json = serde_json::to_string(&data).unwrap();
    let decoded: VaultData = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, data);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(value["credentials"][0].get("password").is_some());
    assert!(value["credentials"][0].get("api_token").is_some());
    assert!(value["credentials"][0].get("totp").is_some());
    assert!(value["targets"][0]["credential_ids"].is_array());
}

fn target_ids<'a>(targets: &[&'a Target]) -> Vec<&'a str> {
    targets.iter().map(|t| t.id.as_str()).collect()
}

fn credential_ids<'a>(credentials: &[&'a Credential]) -> Vec<&'a str> {
    credentials.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn target_text_search_is_case_insensitive_and_all_tokens_must_match() {
    let f = fixture();
    let data = &f.data;
    let both = vec![f.github.as_str(), f.gitlab.as_str()];
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("   "))),
        both
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("GITHUB"))),
        [f.github.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("github 主代码"))),
        [f.github.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("STAGING backup"))),
        [f.gitlab.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("production linux"))),
        [f.github.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("github.com/acme"))),
        [f.github.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("ssh://git@github.com"))),
        [f.github.as_str()]
    );
    assert_eq!(
        target_ids(&data.find_targets(&VaultQuery::new("work"))),
        both
    );
    assert!(
        data.find_targets(&VaultQuery::new("github nonexistent"))
            .is_empty()
    );
    assert!(
        data.find_targets(&VaultQuery::new("github staging"))
            .is_empty()
    );
}

#[test]
fn target_filters_combine_environment_platform_and_all_tags() {
    let f = fixture();
    let data = &f.data;
    let by_environment = VaultQuery {
        environment: Some(" production ".into()),
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&by_environment)),
        [f.github.as_str()]
    );
    let by_platform = VaultQuery {
        platform: Some("WINDOWS".into()),
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&by_platform)),
        [f.gitlab.as_str()]
    );
    let work = VaultQuery {
        tags: vec!["WORK".into()],
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&work)),
        [f.github.as_str(), f.gitlab.as_str()]
    );
    let work_git = VaultQuery {
        tags: vec![" Work ".into(), "GIT".into()],
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&work_git)),
        [f.github.as_str()]
    );
    let work_backup = VaultQuery {
        tags: vec!["work".into(), "BACKUP".into()],
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&work_backup)),
        [f.gitlab.as_str()]
    );
    let blank = VaultQuery {
        environment: Some("   ".into()),
        platform: Some(String::new()),
        tags: vec!["  ".into()],
        ..VaultQuery::default()
    };
    assert_eq!(
        target_ids(&data.find_targets(&blank)),
        [f.github.as_str(), f.gitlab.as_str()]
    );
    let impossible = VaultQuery {
        environment: Some("production".into()),
        platform: Some("windows".into()),
        ..VaultQuery::default()
    };
    assert!(data.find_targets(&impossible).is_empty());
    let with_text = VaultQuery {
        text: "github".into(),
        environment: Some("staging".into()),
        ..VaultQuery::default()
    };
    assert!(data.find_targets(&with_text).is_empty());
}

#[test]
fn credential_text_search_uses_own_and_owner_fields() {
    let f = fixture();
    let data = &f.data;
    let check = |text: &str, expected: &[&str]| {
        let found = data.find_credentials(&VaultQuery::new(text));
        assert_eq!(
            credential_ids(&found).as_slice(),
            expected,
            "关键词：{text}"
        );
    };
    let p = f.primary.as_str();
    let d = f.deploy.as_str();
    check("alice.admin", &[p]);
    check("ALICE", &[p]);
    check("部署密钥", &[p]);
    check("critical", &[p]);
    check("id_ed25519", &[p]);
    check("deploy.pem", &[p]);
    check("gitlab", &[p]);
    check("deploy-bot", &[d]);
    check("部署机器人", &[d]);
    check("ci", &[d]);
    check("github prod", &[p, d]);
    check("backup", &[p]);
    check("alice github", &[p]);
    check("git", &[p, d]);
    check("机器人 gitlab", &[]);
    check("   ", &[p, d]);
    check("nonexistent", &[]);
}

#[test]
fn credential_filters_require_one_owner_satisfying_all_target_conditions() {
    let mut f = fixture();
    let orphan = f.data.add_credential().unwrap();
    let mut cred = f.data.credential(&orphan).unwrap().clone();
    cred.name = "孤立账号".into();
    cred.username = "orphan-user".into();
    cred.notes = "未关联条目".into();
    cred.tags = vec!["orphan-tag".into()];
    cred.password = "orphan-secret-pw".into();
    cred.api_token = "orphan-token".into();
    cred.totp = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    f.data.upsert_credential(cred).unwrap();
    let data = &f.data;
    let p = f.primary.as_str();
    let d = f.deploy.as_str();
    let o = orphan.as_str();
    let check = |query: &VaultQuery, expected: &[&str]| {
        let found = data.find_credentials(query);
        assert_eq!(credential_ids(&found).as_slice(), expected);
    };
    check(&VaultQuery::default(), &[p, d, o]);
    let production = VaultQuery {
        environment: Some("Production".into()),
        ..VaultQuery::default()
    };
    check(&production, &[p, d]);
    let staging = VaultQuery {
        environment: Some("staging".into()),
        ..VaultQuery::default()
    };
    check(&staging, &[p]);
    let windows_backup = VaultQuery {
        platform: Some("WINDOWS".into()),
        tags: vec!["backup".into()],
        ..VaultQuery::default()
    };
    check(&windows_backup, &[p]);
    let split_owner = VaultQuery {
        environment: Some("staging".into()),
        platform: Some("Linux".into()),
        ..VaultQuery::default()
    };
    check(&split_owner, &[]);
    let credential_tag_only = VaultQuery {
        tags: vec!["CRITICAL".into()],
        ..VaultQuery::default()
    };
    check(&credential_tag_only, &[]);
    let production_ci = VaultQuery {
        environment: Some("production".into()),
        tags: vec!["ci".into()],
        ..VaultQuery::default()
    };
    check(&production_ci, &[]);
    let gitlab_alice = VaultQuery {
        text: "alice".into(),
        environment: Some("staging".into()),
        ..VaultQuery::default()
    };
    check(&gitlab_alice, &[p]);
    let gitlab_bot = VaultQuery {
        text: "deploy-bot".into(),
        environment: Some("staging".into()),
        ..VaultQuery::default()
    };
    check(&gitlab_bot, &[]);
    check(&VaultQuery::new("github"), &[p, d]);
    check(&VaultQuery::new("orphan-user"), &[o]);
    check(&VaultQuery::new("未关联条目"), &[o]);
    let orphan_filtered = VaultQuery {
        text: "orphan-user".into(),
        environment: Some("Production".into()),
        ..VaultQuery::default()
    };
    check(&orphan_filtered, &[]);
}

#[test]
fn secret_fields_are_never_searched() {
    let f = fixture();
    let data = &f.data;
    for secret in [
        "P@ssw0rd-秘密",
        "p@ssw0rd",
        "秘密",
        "JBSWY3DPEHPK3PXP",
        "jbswy3dpehpk3pxp",
        "api-token-secret-xyz",
        "token-secret",
        "DeployBotSecret",
        "deploybotsecret",
    ] {
        assert!(
            data.find_credentials(&VaultQuery::new(secret)).is_empty(),
            "不应命中秘密：{secret}"
        );
        assert!(
            data.find_targets(&VaultQuery::new(secret)).is_empty(),
            "目标不应命中秘密：{secret}"
        );
        let filtered = VaultQuery {
            text: secret.into(),
            environment: Some("Production".into()),
            ..VaultQuery::default()
        };
        assert!(data.find_credentials(&filtered).is_empty());
    }
    let found = data.find_credentials(&VaultQuery::new("alice"));
    assert_eq!(credential_ids(&found), [f.primary.as_str()]);
}
