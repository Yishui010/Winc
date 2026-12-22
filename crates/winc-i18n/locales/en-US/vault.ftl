# 密码工具箱（Vault）界面文案。vault-title 复用 commands.ftl。

vault-glyph-logo = V
vault-glyph-lock = L
vault-glyph-setup = M
vault-glyph-key = K

vault-locked-title = Password Vault is locked
vault-locked-subtitle = Your master password is verified only on this device. Unlock to view, copy, and manage credentials.
vault-label-master-password = Master password
vault-placeholder-master-password = Enter master password
vault-unlock-button = Unlock Vault
vault-unlock-hello-button = Unlock with Windows Hello
vault-show-setup-button = First time here? Create a vault
vault-show-reset-button = Reset master password with recovery key…
vault-restore-button = Restore from backup…
vault-locked-footnote = Locks automatically after { $minutes } minutes of inactivity. Windows Hello can be enabled in Settings after unlocking.

vault-setup-title = Create a local vault
vault-setup-subtitle = Credentials are encrypted and stored only on this device. Winc won’t keep your master password for you or recover it if you forget it.
vault-placeholder-min-8 = At least 8 characters
vault-placeholder-confirm-master = Re-enter master password
vault-setup-ack = I understand that if I forget my master password and don’t have the offline recovery key, my credentials can’t be recovered.
vault-setup-ack-required = Please confirm: if you forget your master password and don’t have the offline recovery key, you won’t be able to recover your credentials.
vault-create-button = Create and generate recovery key
vault-back-button = Back to unlock
vault-setup-footnote = The master password must be at least 8 characters. After creation, the recovery key is shown only once—save it somewhere offline.

vault-recovery-title = Save your offline recovery key
vault-recovery-subtitle = Your master password is set. This is the only key that can restore access from outside this device, so write it down or save it somewhere offline.
vault-recovery-notice = Winc doesn’t keep a copy of your recovery key that it can use to let you back in. If you forget your master password and lose the recovery key, recovery will be impossible.
vault-label-recovery-key = Offline recovery key
vault-recovery-missing = (No recovery key generated)
vault-copy-recovery-button = Copy recovery key
vault-recovery-ack = I’ve saved the recovery key somewhere offline
vault-recovery-ack-required = Please confirm that you’ve saved the recovery key somewhere offline.
vault-recovery-done-button = Saved—open the vault
vault-recovery-footnote = The recovery key is shown only here. Regenerating it later will immediately invalidate the old key.
vault-recovery-done-toast = Recovery key saved. Opening the vault.

vault-reset-title = Reset master password with recovery key
vault-reset-subtitle = Enter the offline recovery key you saved when you created the vault. Once verification succeeds, the old master password and old recovery key will stop working immediately.
vault-reset-notice = Resetting will generate a new recovery key; have somewhere offline ready to save it. The old master password and recovery key will stop working immediately.
vault-label-recovery = Recovery key
vault-placeholder-recovery = WINC-XXXX-XXXX-… (spaces and hyphens are ignored)
vault-label-new-master = New master password
vault-placeholder-confirm-new-master = Re-enter new master password
vault-label-confirm-master = Re-enter password
vault-reset-button = Reset master password and generate new recovery key
vault-enter-recovery-key = Enter the offline recovery key.
vault-recovery-unlock-failed = Couldn’t unlock with the recovery key: { $error }
vault-reset-failed = Couldn’t reset the master password: { $error }
vault-reset-write-failed = Couldn’t write the reset vault; the original file is unchanged.
vault-reset-toast = Master password reset. Save your new offline recovery key.
vault-not-created = There’s no vault to unlock yet.
vault-not-resettable = There’s no vault to reset yet.
vault-enter-master = Enter your master password.
vault-unlock-failed = Couldn’t unlock: { $error }
vault-already-exists = A vault already exists. Unlock it first.
vault-master-too-short = The master password must be at least 8 characters long.
vault-master-mismatch = The master passwords don’t match.
vault-create-failed = Couldn’t create the vault: { $error }
vault-create-write-failed = Couldn’t write the vault data; creation was cancelled.
vault-created-toast = Vault created. Save the recovery key somewhere offline.
vault-unlocked-toast = Unlocked.
vault-locked-manual = Locked.
vault-locked-windows = Windows is locked, so the vault locked automatically.
vault-locked-idle = Locked automatically after { $minutes } minutes of inactivity.
vault-clipboard-cleared = The secret was cleared from the clipboard automatically.
vault-load-no-state-dir = Couldn’t determine the local state directory; the vault is temporarily unavailable.
vault-load-invalid-file = Couldn’t read the vault file: { $error }
vault-load-read-failed = Couldn’t read the vault file: { $error }
vault-save-no-state-dir = Couldn’t determine the local state directory; the vault can’t be saved.
vault-save-create-dir-failed = Couldn’t create the vault directory: { $error }
vault-save-failed = Couldn’t save the vault: { $error }

vault-enter-current-master = Enter your current master password.
vault-new-master-too-short = The new master password must be at least 8 characters long.
vault-new-master-mismatch = The new master passwords don’t match.
vault-vault-locked = The vault isn’t unlocked.
vault-change-master = Change master password
vault-change-master-subtitle = Verify your current master password first
vault-label-current-master = Current master password
vault-change-master-hint = Once changed, the old master password stops working immediately. The existing offline recovery key can still unlock the vault unless you regenerate it later.
vault-change-master-failed = Couldn’t change the master password: { $error }
vault-master-changed-toast = Master password changed. The recovery key is unchanged.
vault-master-change-write-failed = The master password was changed for this session, but writing to disk failed. Don’t quit Winc until the disk problem is fixed.

vault-backup-save-title = Save encrypted vault backup
vault-backup-open-title = Choose a vault backup
vault-backup-filter = Winc encrypted backup
vault-backup-serialize-failed = Couldn’t create the encrypted backup.
vault-backup-saved-toast = Encrypted backup saved. Keep the backup file safe.
vault-backup-write-failed = Couldn’t write the encrypted backup: { $error }
vault-backup-read-failed = Couldn’t read the backup file: { $error }
vault-backup-invalid = The selected file isn’t a valid Winc encrypted backup: { $error }
vault-restore-write-failed = Couldn’t write the current vault file; restore was cancelled.
vault-restored-toast = Restored from the encrypted backup. Unlock with the master password used when the backup was made.
vault-create-backup-button = Create backup…
vault-settings-backup-desc = Save or restore an encrypted backup manually. There’s no plaintext export and no cloud sync.

vault-target-not-found-edit = Couldn’t find the target to edit.
vault-credential-not-found-edit = Couldn’t find the credential to edit.
vault-credential-not-found-delete = Couldn’t find the credential to delete.
vault-select-target-first = Select a target first.
vault-target-name-required = The target name can’t be empty.
vault-target-create-failed = Couldn’t create the target: { $error }
vault-target-save-failed = Couldn’t save the target: { $error }
vault-target-updated-toast = Target updated.
vault-target-created-toast = Target created.
vault-target-deleted-toast = Target deleted. Its credentials remain under All credentials.
vault-target-gone = This target no longer exists.
vault-credential-gone = This credential no longer exists.
vault-credential-deleted-toast = Credential deleted and removed from all linked targets.
vault-totp-invalid = The TOTP secret or otpauth URI isn’t valid.
vault-credential-create-failed = Couldn’t create the credential: { $error }
vault-credential-save-failed = Couldn’t save the credential: { $error }
vault-credential-link-failed = Couldn’t save the credential links: { $error }
vault-credential-updated-toast = Credential updated.
vault-credential-created-toast = Credential created.
vault-credential-unnamed = Unnamed credential
vault-delete-target-title = Delete target?
vault-delete-target-confirm = Delete target
vault-delete-target-message = Delete the target “{ $name }”? Its { $count ->
        [one] 1 linked credential won’t be deleted; it will only be unlinked and will remain under “All credentials”.
       *[other] { $count } linked credentials won’t be deleted; they will only be unlinked and will remain under “All credentials”.
    } Deleting a target can’t be undone.
vault-delete-credential-title = Delete credential?
vault-delete-credential-confirm = Delete credential
vault-delete-credential-message = Delete the credential “{ $name }”? It will be removed from { $count ->
        [one] 1 linked target
       *[other] { $count } linked targets
    }. No other credentials are affected. Deleting a credential can’t be undone.

vault-confirm-rotate-title = Generate a new recovery key?
vault-confirm-rotate-message = The old recovery key will stop working immediately. Anyone who only saved the old key won’t be able to use it to reset the master password.
vault-confirm-rotate-confirm = Generate new key
vault-confirm-hello-enable-title = Enable Windows Hello unlock?
vault-confirm-hello-enable-message = After verification succeeds, you can use Windows Hello to unlock the vault on this PC. The master password still works.
vault-confirm-hello-enable-confirm = Continue
vault-confirm-hello-disable-title = Turn off Windows Hello unlock?
vault-confirm-hello-disable-message = Once turned off, only the master password or offline recovery key can unlock the vault. Saved Hello credentials will also be deleted.
vault-confirm-hello-disable-confirm = Turn off
vault-recovery-rotate-toast = New recovery key generated. The old recovery key stopped working immediately.
vault-recovery-rotate-write-failed = The new recovery key is active, but writing to disk failed. Don’t quit Winc until the disk problem is fixed.
vault-recovery-rotate-failed = Couldn’t generate a new recovery key: { $error }
vault-hello-enabled-toast = Windows Hello unlock enabled.
vault-hello-enable-write-failed = Windows Hello unlock is active, but writing to disk failed. Try again later or re-enable it.
vault-hello-disabled-toast = Windows Hello unlock turned off.
vault-hello-disable-write-failed = Windows Hello was turned off, but writing to disk failed. Check disk permissions.

vault-hello-random-unavailable = The system random number source is unavailable.
vault-hello-unsupported-unlock = Windows Hello isn’t supported on this system. Enter your master password to unlock.
vault-hello-not-enabled = Windows Hello hasn’t been enabled on this PC. Enter your master password to unlock.
vault-hello-verification-failed = Windows Hello verification failed or was cancelled.
vault-hello-unlock-failed = Windows Hello unlock failed. The unlock material may have expired; enter your master password and enable it again in Settings.
vault-hello-unsupported = Windows Hello isn’t supported on this system.
vault-hello-enable-failed = Couldn’t save the Windows Hello unlock information.
vault-hello-save-credential-failed = Couldn’t write the Windows Hello unlock information to the system credential manager.
vault-hello-prompt = Verify your identity to unlock Winc Password Vault

vault-secret-password = password
vault-secret-api-token = API token
vault-secret-totp = authenticator code
vault-copy-missing-secret = This credential has no { $kind } set.
vault-copy-secret-toast = Copied the { $kind }. The clipboard will be cleared in { $seconds } seconds.
vault-copy-missing-username = This credential has no username set.
vault-copy-username-toast = Username copied.
vault-copy-recovery-toast = Recovery key copied. The clipboard will be cleared in { $seconds } seconds.
vault-generator-length-invalid = Password length must be a whole number from 8 to 64.
vault-generator-failed = Couldn’t generate a password: { $error }
vault-generator-applied = Password filled in. It will be saved only when you save the credential.
vault-generator-keep-one = Keep at least one character type.

vault-sidebar-open = Open vault
vault-sidebar-summary = { $targets ->
        [one] 1 target
       *[other] { $targets } targets
    } · { $credentials ->
        [one] 1 credential
       *[other] { $credentials } credentials
    }
vault-sidebar-tags = Tags
vault-sidebar-locked = Vault locked. Open the vault to unlock.
vault-sidebar-not-created = No vault yet. Open the vault to get started.
vault-main-subtitle = Local vault · Unlocked · Locks automatically after { $minutes } minutes of inactivity
vault-lock-button = Lock
vault-settings-button = Settings
vault-search-placeholder = Search targets, IPs, platforms, usernames, notes, or tags
vault-view-targets = By target
vault-view-credentials = All credentials
vault-new-target-button = + New target
vault-new-credential-button = + New credential
vault-filter-environment = Environment: { $value }
vault-filter-platform = Platform: { $value }
vault-filter-tag = Tag: { $value }
vault-filter-all = All
vault-clear-filters = Clear filters
vault-target-count = { $count ->
        [one] 1 target
       *[other] { $count } targets
    }
vault-credential-count = { $count ->
        [one] 1 credential
       *[other] { $count } credentials
    }

vault-empty-targets-title = No matching targets
vault-empty-targets-hint = Adjust your search or filters, or create a new target.
vault-target-initial-fallback = T
vault-target-credential-badge = { $count ->
        [one] 1 credential
       *[other] { $count } credentials
    }
vault-no-address = No address
vault-select-target-hint = Select a target on the left
vault-edit-button = Edit
vault-delete-button = Delete
vault-more-addresses = { $count ->
        [one] 1 more address
       *[other] { $count } more addresses
    }
vault-target-credentials-header = { $count ->
        [one] 1 credential
       *[other] { $count } credentials
    } · Passwords and tokens are hidden by default
vault-target-no-credentials = This target has no credentials yet.
vault-reveal-button = Show
vault-hide-button = Hide
vault-copy-button = Copy
vault-links-label = Linked: { $links }
vault-label-username = Username
vault-label-password = Password
vault-totp-code = { $code }  { $seconds } s
vault-totp-invalid-code = Invalid secret
vault-label-totp = TOTP
vault-label-api-token = API Token
vault-label-notes = Notes
vault-label-ssh-key = SSH private key
vault-label-cert-file = Certificate file
vault-credentials-total = { $count } total
vault-empty-credentials-title = No matching credentials.
vault-empty-credentials-hint = Adjust your search or filters, or create a new credential.
vault-list-separator = ,

vault-done-button = Done
vault-target-dialog-edit-title = Edit target
vault-target-dialog-new-title = New target
vault-target-dialog-subtitle = A target can link to multiple credentials
vault-label-target-name = Target name
vault-label-tags = Tags
vault-placeholder-target-name-example = e.g. prod-web-01
vault-label-environment = Environment
vault-placeholder-environment = e.g. Production, Staging
vault-label-platform = System / platform
vault-placeholder-platform = e.g. Linux, Windows Server
vault-label-addresses = Addresses / URLs
vault-placeholder-addresses = IP, domain, or URL (multiple allowed)
vault-addresses-hint = Enter one per line; you can add several.
vault-placeholder-tags = Separate with commas or spaces, e.g. ops, SSH
vault-placeholder-target-notes = Purpose, access method, notes (optional)
vault-save-target-button = Save target
vault-credential-dialog-edit-title = Edit credential
vault-credential-dialog-new-title = New credential
vault-credential-dialog-subtitle = Passwords, API tokens, and TOTP secrets are hidden by default
vault-label-credential-name = Display name
vault-placeholder-credential-name = e.g. Web ops admin (optional)
vault-placeholder-username = e.g. ops_admin (optional)
vault-placeholder-credential-password = Password (optional)
vault-collapse-button = Hide
vault-generate-button = Generate
vault-label-totp-secret = TOTP secret
vault-placeholder-totp = Base32 secret or otpauth:// URI (optional)
vault-placeholder-api-token = API token (optional)
vault-placeholder-credential-notes = Scope, precautions (optional)
vault-placeholder-ssh-key = Local private key file path (text record only, optional)
vault-placeholder-cert-file = Certificate file path (text record only, optional)
vault-label-linked-targets = Linked targets
vault-no-targets-to-link = No targets to manage yet. After saving, create and link one under “By target”.
vault-links-hint = A target can have multiple credentials, and one credential can link to multiple targets (sharing the same secret).
vault-save-credential-button = Save credential

vault-generator-title = Generate random password
vault-generator-hint = Fills this form only; not saved automatically
vault-generator-length-label = Length
vault-generator-length-range = 8–64 characters
vault-generator-uppercase = Uppercase A-Z
vault-generator-lowercase = Lowercase a-z
vault-generator-digits = Digits 0-9
vault-generator-symbols = Symbols !@#…
vault-generator-empty-hint = Click “Regenerate” to create a password.
vault-regenerate-button = Regenerate
vault-use-password-button = Use this password

vault-settings-title = Vault settings
vault-settings-subtitle = Master password, Windows Hello, recovery key, and encrypted backups
vault-settings-master-desc = Used to unlock the vault. Changing it requires verifying your current master password.
vault-change-master-button = Change master password…
vault-settings-hello-title = Windows Hello
vault-settings-hello-desc = Unlock quickly with this PC’s PIN, fingerprint, or face. The master password still works when it’s off.
vault-hello-enable-button = Enable Windows Hello
vault-hello-disable-button = Turn off Windows Hello
vault-settings-recovery-desc = For when you forget your master password. Regenerating it invalidates the old key immediately.
vault-rotate-recovery-button = Generate new key…
vault-setting-auto-lock = Auto-lock
vault-setting-auto-lock-desc = 5 minutes of inactivity (fixed). The vault also locks at startup, on manual lock, when you quit Winc, or when Windows locks.
vault-setting-clipboard = Clipboard
vault-setting-clipboard-desc = Copied secrets are cleared after 30 seconds, but only if the clipboard still contains that secret. Usernames and addresses aren’t cleared automatically.
vault-setting-encrypted-backup = Encrypted backups
vault-confirm-dialog-subtitle = Please confirm
vault-settings-hello-button = Set up…
vault-settings-restore-title = Restore from backup
vault-settings-restore-desc = Choose an encrypted backup and replace the current vault. Unlock it with the master password used when that backup was made.
