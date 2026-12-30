//! 密码工具箱的离屏界面测试与截图。

use super::*;
use crate::app::vault::{
    Screen, SecretKind, VaultButton, VaultField, VaultHit, VaultState, ViewMode,
};
use crate::app::workspace::files::Pick;
use crate::layout::{Setting, SettingsPage, VaultSetting};
use crate::winc::SettingsTarget;
use winc_vault::{Credential, KdfParams, Target, Vault, VaultData};

fn kdf() -> KdfParams {
    KdfParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    }
}

#[cfg(windows)]
static HELLO_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
fn reset_hello_credentials() {
    crate::credentials::forget_vault_hello_secret();
}

/// 两个目标、两个凭据，覆盖共享凭据、标签、TOTP 和只作文本记录的私钥路径。
fn demo_data() -> (VaultData, String, String) {
    let mut data = VaultData::new();
    let mut web = Target::new("prod-web-01").unwrap();
    web.addresses = vec![
        "10.20.3.11".into(),
        "https://ops.example.internal/web".into(),
    ];
    web.environment = "生产".into();
    web.platform = "Linux".into();
    web.notes = "Web 前端集群入口（经堡垒机）。".into();
    web.tags = vec!["核心业务".into(), "SSH".into()];

    let mut db = Target::new("prod-db-01").unwrap();
    db.addresses = vec!["10.20.3.21".into()];
    db.environment = "生产".into();
    db.platform = "Linux".into();
    db.notes = "主库；数据库管理员与跳板机共享账号。".into();
    db.tags = vec!["数据库".into(), "核心业务".into()];

    let mut admin = Credential::new().unwrap();
    admin.name = "Web 运维管理员".into();
    admin.username = "ops_admin".into();
    admin.password = "admin-demo-password".into();
    admin.totp = "JBSWY3DPEHPK3PXP".into();
    admin.notes = "日常发布、日志查看；登录后跳板机二次认证。".into();
    admin.tags = vec!["运维".into(), "SSH".into()];
    admin.ssh_key_path = r"C:\Users\you\.ssh\id_ed25519".into();
    admin.api_token = "demo-api-token".into();

    let mut deploy = Credential::new().unwrap();
    deploy.name = "发布账号".into();
    deploy.username = "deploy_web".into();
    deploy.password = "deploy-demo-password".into();
    deploy.notes = "仅用于发布流水线与回滚。".into();
    deploy.tags = vec!["发布".into()];

    let (web_id, admin_id) = (web.id.clone(), admin.id.clone());
    web.credential_ids = vec![admin_id.clone()];
    db.credential_ids = vec![admin_id.clone()];
    let _ = &deploy.id;
    data.targets = vec![web, db];
    data.credentials = vec![admin, deploy];
    (data, web_id, admin_id)
}

fn vault_app(dark: bool) -> (App, String, String) {
    let (data, target_id, credential_id) = demo_data();
    let created = Vault::create("correct horse battery", &data, &kdf()).unwrap();
    let vault = created.session.vault().clone();
    let mut app = blank_app(dark);
    let mut state = VaultState::new();
    state.session = Some(created.session);
    state.vault = Some(vault);
    state.screen = Screen::Main;
    state.target_id = Some(target_id.clone());
    app.vault = state;
    app.show_vault();
    (app, target_id, credential_id)
}

/// 重绘一帧，并按命中类型点击第一个匹配的可点击区域。
fn click_hit(app: &mut App, matches: impl Fn(&VaultHit) -> bool) -> bool {
    paint(app);
    let Some((x, y)) = app.vault.hits.iter().find_map(|(rect, hit)| {
        matches(hit).then_some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
    }) else {
        return false;
    };
    click(app, (x, y));
    true
}

/// 返回一个测试专用的临时密码库文件路径。
fn temp_vault_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("winc-vault-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("vault.json")
}

/// 点击字段并通过输入法提交文字，覆盖真实焦点与插入链路。
fn enter(app: &mut App, field: VaultField, text: &str) {
    assert!(
        click_hit(app, |hit| matches!(
            hit,
            VaultHit::Focus(actual) if *actual == field
        )),
        "找不到字段 {field:?}"
    );
    app.on_ime(winit::event::Ime::Commit(text.to_owned()));
}

#[test]
fn vault_is_loaded_lazily_when_opened() {
    let mut app = blank_app(false);
    assert!(!app.vault.loaded, "启动时不应读取凭据库");
    app.show_vault();
    assert!(app.vault.loaded, "打开密码工具箱时应读取凭据库");
}

#[test]
fn vault_backup_and_restore_use_picked_paths() {
    let (mut app, _, _) = vault_app(false);
    let vault_file = temp_vault_path("picked-vault");
    app.vault.path = Some(vault_file.clone());
    let backup = temp_vault_path("picked-backup");
    let _ = std::fs::remove_file(&backup);
    app.on_picked(Pick::VaultBackup, Some(backup.clone()));
    let text = std::fs::read_to_string(&backup).unwrap();
    assert!(Vault::from_json(&text).is_ok());
    app.on_picked(Pick::VaultRestore, Some(backup.clone()));
    assert_eq!(app.vault.screen, Screen::Locked);
    assert!(Vault::from_json(&std::fs::read_to_string(&vault_file).unwrap()).is_ok());
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::remove_file(&vault_file);
}

#[test]
fn vault_main_renders_offscreen() {
    let (mut app, _, credential_id) = vault_app(false);
    app.vault
        .reveal
        .insert((credential_id, SecretKind::Password));
    paint_once(&mut app);
    assert!(
        app.vault
            .hits
            .iter()
            .any(|(_, hit)| matches!(hit, crate::app::vault::VaultHit::Copy(..)))
    );
    shoot_if_asked(&mut app, "vault-main-light");
}

#[test]
fn vault_target_dialog_saves_encrypted_file() {
    let (mut app, _, _) = vault_app(false);
    let path = temp_vault_path("target");
    app.vault.path = Some(path.clone());
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewTarget)
    )));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Focus(VaultField::TargetName)
    )));
    app.on_ime(winit::event::Ime::Commit("edge-gateway".into()));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::SaveTarget)
    )));

    let data = app.vault.session.as_ref().unwrap().data();
    assert!(
        data.targets
            .iter()
            .any(|target| target.name == "edge-gateway")
    );
    assert!(app.vault.dialog.is_none());
    let text = std::fs::read_to_string(&path).expect("密码工具箱应写入磁盘");
    let reopened = Vault::from_json(&text)
        .expect("加密信封可解析")
        .open_with_password("correct horse battery")
        .expect("主密码可解锁");
    assert!(
        reopened
            .data()
            .targets
            .iter()
            .any(|t| t.name == "edge-gateway")
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn vault_search_uses_non_secret_fields_and_filters() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Focus(VaultField::Search)
    )));
    app.on_ime(winit::event::Ime::Commit("ops_admin".into()));
    app.vault.normalize_selection();
    paint(&mut app);
    // 用户名属于凭据；在目标列表搜索时也要带出其所属目标。
    assert_eq!(app.vault.filtered_targets().len(), 2);
    assert!(
        app.vault
            .hits
            .iter()
            .any(|(_, hit)| matches!(hit, VaultHit::SelectTarget(_)))
    );

    app.vault
        .field_mut(VaultField::Search)
        .set_text("admin-demo-password");
    app.vault.normalize_selection();
    assert!(app.vault.filtered_targets().is_empty());
    assert!(app.vault.filtered_credentials().is_empty());

    app.vault.field_mut(VaultField::Search).set_text("");
    app.vault.tag = Some("数据库".into());
    app.vault.normalize_selection();
    let targets = app.vault.filtered_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "prod-db-01");
}

#[test]
fn vault_locks_and_requires_master_password_to_unlock() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Lock)
    )));
    paint(&mut app);
    assert!(app.vault.session.is_none());
    assert_eq!(app.vault.screen, Screen::Locked);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Focus(VaultField::UnlockPassword)
    )));
    app.on_ime(winit::event::Ime::Commit("wrong-password".into()));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Unlock)
    )));
    paint(&mut app);
    assert!(app.vault.session.is_none());
    assert!(app.vault.error.is_some());

    app.vault
        .field_mut(VaultField::UnlockPassword)
        .set_text("correct horse battery");
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Unlock)
    )));
    assert!(app.vault.session.is_some());
    assert_eq!(app.vault.screen, Screen::Main);
    assert!(app.vault.error.is_none());
}

#[test]
fn vault_generator_only_fills_unsaved_password() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewCredential)
    )));
    assert_eq!(
        app.vault.session.as_ref().unwrap().data().credentials.len(),
        2
    );
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::GeneratorOpen)
    )));
    let generated = app.vault.generated.clone().expect("生成器应产生密码");
    assert_eq!(generated.len(), 20);
    assert_eq!(app.vault.field(VaultField::CredPassword).text(), "");
    assert_eq!(
        app.vault.session.as_ref().unwrap().data().credentials.len(),
        2
    );
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::GeneratorApply)
    )));
    assert_eq!(app.vault.field(VaultField::CredPassword).text(), generated);
    assert!(!app.vault.generator_open);
    assert_eq!(
        app.vault.session.as_ref().unwrap().data().credentials.len(),
        2
    );
}

#[test]
fn vault_auth_screens_render() {
    let (mut app, _, _) = vault_app(false);
    app.vault.session = None;
    app.vault.screen = Screen::Locked;
    app.vault.target_id = None;
    shoot_if_asked(&mut app, "vault-locked-light");

    let mut setup = blank_app(false);
    setup.vault = VaultState::new();
    setup.show_vault();
    shoot_if_asked(&mut setup, "vault-setup-light");

    let (mut reset, _, _) = vault_app(false);
    reset.vault.session = None;
    reset.vault.screen = Screen::Reset;
    reset.vault.target_id = None;
    shoot_if_asked(&mut reset, "vault-reset-light");

    let (mut recovery, _, _) = vault_app(false);
    recovery.vault.screen = Screen::Recovery;
    recovery.vault.recovery_key = Some("WINC-ATFQ-TG4U-Q522-G6S4-DDPD-BP8H".into());
    recovery.vault.target_id = None;
    shoot_if_asked(&mut recovery, "vault-recovery-light");
}

#[test]
fn vault_dialog_screens_render() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewTarget)
    )));
    shoot_if_asked(&mut app, "vault-target-dialog-light");

    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewCredential)
    )));
    shoot_if_asked(&mut app, "vault-credential-dialog-light");

    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewCredential)
    )));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::GeneratorOpen)
    )));
    shoot_if_asked(&mut app, "vault-generator-light");

    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Settings)
    )));
    assert!(app.settings.open);
    assert_eq!(app.settings.selected.page(), SettingsPage::Vault);
    shoot_if_asked(&mut app, "vault-settings-light");

    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Settings)
    )));
    click_part(
        &mut app,
        crate::layout::SettingsPart::Action(Setting::Vault(VaultSetting::MasterPassword)),
    );
    shoot_if_asked(&mut app, "vault-master-dialog-light");

    let (mut app, _, credential_id) = vault_app(false);
    assert!(click_hit(&mut app, |hit| {
        matches!(hit, VaultHit::EditCredential(id) if id == &credential_id)
    }));
    shoot_if_asked(&mut app, "vault-credential-edit-light");
}

#[test]
fn vault_dark_search_and_confirm_render() {
    let (mut app, _, credential_id) = vault_app(true);
    app.vault
        .reveal
        .insert((credential_id, SecretKind::Password));
    app.vault.field_mut(VaultField::Search).set_text("10.20.3");
    app.vault.normalize_selection();
    shoot_if_asked(&mut app, "vault-search-dark");

    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::DeleteTarget)
    )));
    shoot_if_asked(&mut app, "vault-delete-confirm-light");
}

#[test]
fn vault_setup_recovery_and_password_changes_persist() {
    let path = temp_vault_path("setup");
    let mut app = blank_app(false);
    let mut state = VaultState::new();
    state.path = Some(path.clone());
    app.vault = state;
    app.show_vault();

    enter(&mut app, VaultField::SetupPassword, "initial-pass-123");
    enter(&mut app, VaultField::SetupConfirm, "initial-pass-123");
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::ToggleAck)
    )));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::CreateVault)
    )));
    assert_eq!(app.vault.screen, Screen::Recovery);
    let first_key = app.vault.recovery_key.clone().expect("应显示恢复密钥");
    assert!(first_key.starts_with("WINC-"));

    let text = std::fs::read_to_string(&path).expect("应写出加密信封");
    assert!(!text.contains("initial-pass-123"));
    let envelope = Vault::from_json(&text).expect("信封可解析");
    assert!(envelope.open_with_password("initial-pass-123").is_ok());
    assert!(envelope.open_with_password("wrong-password").is_err());
    assert!(envelope.open_with_recovery_key(&first_key).is_ok());

    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::ToggleAck)
    )));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::RecoveryDone)
    )));
    assert_eq!(app.vault.screen, Screen::Main);

    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Settings)
    )));
    app.settings.selected = Setting::Vault(VaultSetting::MasterPassword);
    app.settings_activate();
    app.vault
        .field_mut(VaultField::ChangeCurrent)
        .set_text("initial-pass-123");
    app.vault
        .field_mut(VaultField::ChangeNew)
        .set_text("changed-pass-456");
    app.vault
        .field_mut(VaultField::ChangeConfirm)
        .set_text("changed-pass-456");
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::SavePassword)
    )));
    assert!(app.vault.dialog.is_none());
    assert!(app.vault.error.is_none());
    let text = std::fs::read_to_string(&path).expect("改主密码后应写入");
    let envelope = Vault::from_json(&text).expect("信封可解析");
    assert!(envelope.open_with_password("changed-pass-456").is_ok());
    assert!(envelope.open_with_password("initial-pass-123").is_err());

    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Lock)
    )));
    assert_eq!(app.vault.screen, Screen::Locked);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::ShowReset)
    )));
    assert_eq!(app.vault.screen, Screen::Reset);
    app.vault
        .field_mut(VaultField::ResetRecovery)
        .set_text(&first_key);
    app.vault
        .field_mut(VaultField::ResetPassword)
        .set_text("reset-pass-789");
    app.vault
        .field_mut(VaultField::ResetConfirm)
        .set_text("reset-pass-789");
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::ResetMaster)
    )));
    assert_eq!(app.vault.screen, Screen::Recovery);
    let second_key = app.vault.recovery_key.clone().expect("应显示新的恢复密钥");
    assert_ne!(second_key, first_key);
    let text = std::fs::read_to_string(&path).expect("重置后应写入");
    let envelope = Vault::from_json(&text).expect("信封可解析");
    assert!(envelope.open_with_password("reset-pass-789").is_ok());
    assert!(envelope.open_with_password("changed-pass-456").is_err());
    assert!(envelope.open_with_recovery_key(&second_key).is_ok());
    assert!(envelope.open_with_recovery_key(&first_key).is_err());

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn vault_shared_credential_and_delete_semantics() {
    let (mut app, web_id, _) = vault_app(false);
    let path = temp_vault_path("shared");
    app.vault.path = Some(path.clone());
    let db_id = app
        .vault
        .session
        .as_ref()
        .unwrap()
        .data()
        .targets
        .iter()
        .find(|target| target.name == "prod-db-01")
        .unwrap()
        .id
        .clone();

    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewCredential)
    )));
    assert_eq!(app.vault.links.len(), 1);
    enter(&mut app, VaultField::CredName, "共享 API 令牌");
    app.vault
        .field_mut(VaultField::CredUsername)
        .set_text("operator");
    app.vault
        .field_mut(VaultField::CredPassword)
        .set_text("shared-secret");
    assert!(click_hit(&mut app, |hit| {
        matches!(hit, VaultHit::LinkToggle(id) if id == &db_id)
    }));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::SaveCredential)
    )));
    let data = app.vault.session.as_ref().unwrap().data();
    let shared = data
        .credentials
        .iter()
        .find(|credential| credential.name == "共享 API 令牌")
        .cloned()
        .expect("新凭据应保存");
    assert_eq!(data.credentials.len(), 3);
    for target in &data.targets {
        assert!(target.credential_ids.contains(&shared.id));
    }
    assert_eq!(data.credentials_for_target(&web_id).len(), 2);
    assert_eq!(data.credentials_for_target(&db_id).len(), 2);

    assert!(click_hit(&mut app, |hit| {
        matches!(hit, VaultHit::SelectTarget(id) if id == &db_id)
    }));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::DeleteTarget)
    )));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let data = app.vault.session.as_ref().unwrap().data();
    assert!(!data.targets.iter().any(|target| target.id == db_id));
    assert!(data.credential(&shared.id).is_some());
    assert_eq!(data.credentials.len(), 3);

    assert!(click_hit(&mut app, |hit| {
        matches!(hit, VaultHit::DeleteCredential(id) if id == &shared.id)
    }));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let data = app.vault.session.as_ref().unwrap().data();
    assert!(data.credential(&shared.id).is_none());
    assert_eq!(data.credentials.len(), 2);
    assert!(
        data.targets
            .iter()
            .all(|target| !target.credential_ids.contains(&shared.id))
    );
    let reopened = Vault::from_json(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .open_with_password("correct horse battery")
        .unwrap();
    assert!(reopened.data().credential(&shared.id).is_none());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn vault_secret_copy_clears_and_idle_locks() {
    let (mut app, _, credential_id) = vault_app(false);
    let copy_secret = |app: &mut App, id: &str| {
        assert!(click_hit(app, |hit| {
            matches!(hit, VaultHit::Copy(hit_id, SecretKind::Password) if hit_id == id)
        }));
    };
    copy_secret(&mut app, &credential_id);
    assert_eq!(app.clipboard.copied.as_deref(), Some("admin-demo-password"));
    assert!(click_hit(&mut app, |hit| {
        matches!(hit, VaultHit::Action(VaultButton::Lock))
    }));
    assert!(app.vault.session.is_none());

    let (mut app, _, credential_id) = vault_app(false);
    copy_secret(&mut app, &credential_id);
    let until = app.vault.copy.as_ref().unwrap().1;
    app.vault_tick(until);
    assert_eq!(app.clipboard.copied.as_deref(), Some(""));

    copy_secret(&mut app, &credential_id);
    app.set_clipboard("unrelated clipboard text".into(), false);
    let until = app.vault.copy.as_ref().unwrap().1;
    app.vault_tick(until);
    assert_eq!(
        app.clipboard.copied.as_deref(),
        Some("unrelated clipboard text")
    );

    app.vault.last_activity = std::time::Instant::now() - std::time::Duration::from_secs(301);
    app.vault_tick(std::time::Instant::now());
    assert!(app.vault.session.is_none());
    assert_eq!(app.vault.screen, Screen::Locked);
}

#[test]
fn locked_vault_only_takes_keys_while_its_tab_is_active() {
    let (mut app, _, _) = vault_app(false);
    app.lock_vault("manual lock");
    assert!(app.vault_tab_active());
    assert!(app.vault_keyboard_modal());

    let other = app.editor.new_untitled();
    app.activate_tab(other);
    assert!(!app.vault_tab_active());
    assert!(!app.vault_keyboard_modal());

    app.show_vault();
    assert!(app.vault_tab_active());
    assert!(app.vault_keyboard_modal());
    assert_eq!(
        app.editor.documents.iter().filter(|doc| doc.vault).count(),
        1
    );
}

#[test]
fn vault_sidebar_click_from_another_tab_reopens_the_vault() {
    let (mut app, _, _) = vault_app(false);
    app.lock_vault("manual lock");
    let other = app.editor.new_untitled();
    app.activate_tab(other);
    assert!(!app.vault_tab_active());

    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Open)
    )));
    assert!(app.vault_tab_active());
    assert_eq!(app.vault.screen, Screen::Locked);
}

#[test]
fn vault_buttons_show_hover_and_press_feedback() {
    let (mut app, _, _) = vault_app(false);
    paint(&mut app);

    let (x, y) = app
        .vault
        .hits
        .iter()
        .find_map(|(rect, hit)| {
            matches!(hit, VaultHit::Action(VaultButton::Settings))
                .then_some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
        })
        .expect("设置按钮应可点击");
    app.on_mouse_move(x, y);
    assert_eq!(
        app.vault.hovered,
        Some(VaultHit::Action(VaultButton::Settings))
    );
    app.update_cursor_icon();
    assert_eq!(app.pointer.cursor_icon, winit::window::CursorIcon::Pointer);

    let hit = VaultHit::Action(VaultButton::View(ViewMode::Credentials));
    let (x, y) = app
        .vault
        .hits
        .iter()
        .find_map(|(rect, hit)| {
            (*hit == VaultHit::Action(VaultButton::View(ViewMode::Credentials)))
                .then_some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
        })
        .expect("全部凭据段应可点击");
    app.on_mouse_move(x, y);
    assert_eq!(app.vault.hovered, Some(hit.clone()));
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.vault.view, ViewMode::Credentials);
    assert_eq!(app.vault.pressed, Some(hit.clone()));
    shoot_if_asked(&mut app, "vault-view-pressed-light");
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.vault.pressed, None);
    assert_eq!(app.vault.hovered, Some(hit));

    let (mut app, _, _) = vault_app(false);
    paint(&mut app);
    let (x, y) = app
        .vault
        .hits
        .iter()
        .find_map(|(rect, hit)| {
            matches!(hit, VaultHit::Action(VaultButton::Settings))
                .then_some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
        })
        .expect("设置按钮应可点击");
    app.on_mouse_move(x, y);
    shoot_if_asked(&mut app, "vault-hover-light");
}

fn vault_hit_rect(app: &App, wanted: &VaultHit) -> Rect {
    app.vault
        .hits
        .iter()
        .find_map(|(rect, hit)| (hit == wanted).then_some(*rect))
        .unwrap_or_else(|| panic!("找不到命中区域：{wanted:?}"))
}

#[test]
fn vault_close_button_and_target_dialog_fit_content() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewTarget)
    )));
    paint(&mut app);
    let close = vault_hit_rect(&app, &VaultHit::Action(VaultButton::CloseDialog));
    assert!(
        close.w >= 36.0 && close.h >= 30.0,
        "关闭按钮可用区域不应小于 36×30，当前为 {}×{}",
        close.w,
        close.h
    );
    let notes = vault_hit_rect(&app, &VaultHit::Focus(VaultField::TargetNotes));
    let save = vault_hit_rect(&app, &VaultHit::Action(VaultButton::SaveTarget));
    let gap = save.y - notes.bottom();
    assert!(
        (0.0..=40.0).contains(&gap),
        "目标弹窗底部输入框与保存按钮之间不应留出大段空白，当前间距 {gap}"
    );
}

#[test]
fn vault_credential_and_password_dialogs_fit_content() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::NewCredential)
    )));
    paint(&mut app);
    let links = app
        .vault
        .hits
        .iter()
        .filter_map(|(rect, hit)| matches!(hit, VaultHit::LinkToggle(_)).then_some(*rect))
        .collect::<Vec<_>>();
    let links_bottom = links
        .iter()
        .map(Rect::bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    let save = vault_hit_rect(&app, &VaultHit::Action(VaultButton::SaveCredential));
    let gap = save.y - links_bottom;
    assert!(
        (0.0..=64.0).contains(&gap),
        "凭据弹窗关联目标与保存按钮之间不应留出大段空白，当前间距 {gap}"
    );

    let (mut app, _, _) = vault_app(false);
    app.vault.dialog = Some(crate::app::vault::VaultDialog::Password);
    app.vault.dialog_scroll = 0.0;
    paint(&mut app);
    let confirm = vault_hit_rect(&app, &VaultHit::Focus(VaultField::ChangeConfirm));
    let save = vault_hit_rect(&app, &VaultHit::Action(VaultButton::SavePassword));
    let gap = save.y - confirm.bottom();
    assert!(
        (0.0..=64.0).contains(&gap),
        "改密弹窗底部输入框与保存按钮之间不应留出大段空白（含一行提示），当前间距 {gap}"
    );
}

#[test]
fn vault_settings_live_in_winc_settings_and_route_actions() {
    let (mut app, _, _) = vault_app(false);
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Settings)
    )));
    assert!(app.settings.open, "工具箱的“设置”应打开 Winc 设置");
    assert_eq!(app.settings.selected.page(), SettingsPage::Vault);
    assert!(app.vault.dialog.is_none(), "旧工具箱设置弹窗不应再出现");
    let layout = app.settings_layout();
    assert!(
        layout
            .row(Setting::Vault(VaultSetting::MasterPassword))
            .is_some()
    );
    assert!(layout.row(Setting::Vault(VaultSetting::AutoLock)).is_some());

    app.settings.selected = Setting::Vault(VaultSetting::MasterPassword);
    app.settings_activate();
    assert!(!app.settings.open);
    assert!(matches!(
        app.vault.dialog,
        Some(crate::app::vault::VaultDialog::Password)
    ));

    app.open_settings_target(SettingsTarget::Page(SettingsPage::Vault));
    app.settings.selected = Setting::Vault(VaultSetting::AutoLock);
    app.settings_activate();
    assert!(app.settings.open, "只读说明行不应触发动作或关闭设置");

    let (mut app, _, _) = vault_app(false);
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(matches!(
        app.vault.dialog,
        Some(crate::app::vault::VaultDialog::Confirm {
            kind: crate::app::vault::ConfirmKind::EnableHello,
            ..
        })
    ));
    app.vault.dialog = None;
    app.run_editor_request(crate::winc::EditorRequest::Vault(VaultSetting::RecoveryKey));
    assert!(matches!(
        app.vault.dialog,
        Some(crate::app::vault::VaultDialog::Confirm {
            kind: crate::app::vault::ConfirmKind::RotateRecovery,
            ..
        })
    ));
}

#[cfg(windows)]
#[test]
fn vault_hello_enable_waits_for_verification() {
    let (mut app, _, _) = vault_app(false);
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    assert!(app.vault.dialog.is_none(), "确认后应立即关闭开启对话框");
    assert!(
        app.vault.toast.is_none(),
        "点击继续只应发起系统验证，不能在界面线程上同步等待并直接报告失败"
    );
}

#[cfg(windows)]
#[test]
fn vault_hello_enable_applies_verified_result_and_persists() {
    let _guard = HELLO_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hello_credentials();
    let path = temp_vault_path("hello-enable-ok");
    let (mut app, _, _) = vault_app(false);
    app.vault.path = Some(path.clone());
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let ticket = app.vault.pending_hello.as_ref().unwrap().ticket;
    let result = crate::app::vault_hello::finish(crate::app::vault_hello::Job::Enable, true);
    app.handle_event(crate::app::UserEvent::VaultHello(Box::new(
        crate::app::vault_hello::Finished { ticket, result },
    )));

    assert!(app.vault.pending_hello.is_none());
    assert!(app.vault.session.as_ref().unwrap().vault().has_hello());
    let secret = crate::credentials::find_vault_hello_secret().expect("验证通过后应保存解锁材料");
    let text = std::fs::read_to_string(&path).expect("应写入密码库文件");
    let vault = Vault::from_json(&text).expect("加密信封可解析");
    assert!(vault.has_hello(), "启用状态应随密码库落盘");
    let reopened = vault
        .open_with_hello(secret.as_bytes())
        .expect("保存的解锁材料应可重新打开密码库");
    assert_eq!(reopened.data().targets.len(), 2);
    reset_hello_credentials();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn vault_hello_enable_cancel_keeps_hello_disabled() {
    let _guard = HELLO_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hello_credentials();
    let (mut app, _, _) = vault_app(false);
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let ticket = app.vault.pending_hello.as_ref().unwrap().ticket;
    let result = crate::app::vault_hello::finish(crate::app::vault_hello::Job::Enable, false);
    app.handle_event(crate::app::UserEvent::VaultHello(Box::new(
        crate::app::vault_hello::Finished { ticket, result },
    )));

    assert!(app.vault.pending_hello.is_none());
    assert!(!app.vault.session.as_ref().unwrap().vault().has_hello());
    assert!(crate::credentials::find_vault_hello_secret().is_none());
    assert!(app.vault.toast.is_some(), "取消失败应反馈给用户");
}

#[cfg(windows)]
#[test]
fn vault_hello_unlock_waits_and_opens_session_from_verified_result() {
    let _guard = HELLO_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hello_credentials();
    let path = temp_vault_path("hello-unlock-ok");
    let secret = "0123456789abcdef0123456789abcdef";
    let (mut app, _, _) = vault_app(false);
    app.vault.path = Some(path.clone());
    app.vault
        .session
        .as_mut()
        .unwrap()
        .enable_hello(secret.as_bytes())
        .unwrap();
    assert!(app.vault_persist());
    assert!(crate::credentials::save_vault_hello_secret(secret));
    app.lock_vault("");
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::UnlockHello)
    )));
    assert!(app.vault.pending_hello.is_some());
    assert!(app.vault.session.is_none(), "等待系统验证时仍应保持锁定");
    let ticket = app.vault.pending_hello.as_ref().unwrap().ticket;
    let job = crate::app::vault_hello::Job::Unlock(Box::new(app.vault.vault.clone().unwrap()));
    let result = crate::app::vault_hello::finish(job, true);
    app.handle_event(crate::app::UserEvent::VaultHello(Box::new(
        crate::app::vault_hello::Finished { ticket, result },
    )));

    assert!(app.vault.pending_hello.is_none());
    assert_eq!(app.vault.screen, Screen::Main);
    assert_eq!(app.vault.session.as_ref().unwrap().data().targets.len(), 2);
    reset_hello_credentials();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn vault_hello_enable_cleans_up_when_vault_cannot_be_persisted() {
    let _guard = HELLO_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hello_credentials();
    let dir = temp_vault_path("hello-enable-fail");
    let blocked = dir.with_file_name("not-a-directory");
    std::fs::write(&blocked, "x").unwrap();
    let (mut app, _, _) = vault_app(false);
    app.vault.path = Some(blocked.join("vault.json"));
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let ticket = app.vault.pending_hello.as_ref().unwrap().ticket;
    let result = crate::app::vault_hello::finish(crate::app::vault_hello::Job::Enable, true);
    app.handle_event(crate::app::UserEvent::VaultHello(Box::new(
        crate::app::vault_hello::Finished { ticket, result },
    )));

    assert!(app.vault.pending_hello.is_none());
    assert!(!app.vault.session.as_ref().unwrap().vault().has_hello());
    assert!(
        crate::credentials::find_vault_hello_secret().is_none(),
        "密码库没有保存启用状态时不能留下系统解锁材料"
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn vault_hello_stale_enable_result_is_ignored() {
    let _guard = HELLO_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_hello_credentials();
    let (mut app, _, _) = vault_app(false);
    app.run_editor_request(crate::winc::EditorRequest::Vault(
        VaultSetting::WindowsHello,
    ));
    assert!(click_hit(&mut app, |hit| matches!(
        hit,
        VaultHit::Action(VaultButton::Confirm)
    )));
    let ticket = app.vault.pending_hello.as_ref().unwrap().ticket;
    app.lock_vault("");
    let result = crate::app::vault_hello::finish(crate::app::vault_hello::Job::Enable, true);
    app.handle_event(crate::app::UserEvent::VaultHello(Box::new(
        crate::app::vault_hello::Finished { ticket, result },
    )));

    assert_eq!(app.vault.screen, Screen::Locked);
    assert!(app.vault.session.is_none());
    assert!(
        crate::credentials::find_vault_hello_secret().is_none(),
        "锁定后到达的旧结果不能写入解锁材料"
    );
}
