//! 이전 버전이 settings.json에 남긴 토큰이 보안 저장소로 옮겨지고 파일에서는 지워지는지 실제 보안 저장소로 확인한다.
//! 보안 저장소가 있는 데스크톱에서만 돌린다: cargo test -p cloudroom-core --test vault_migration -- --ignored
//! 진짜 로그인 토큰과 겹치지 않도록 항목 이름(CLOUDROOM_VAULT_ACCOUNT)과 앱 폴더(CLOUDROOM_HOME)를 격리한다.
use cloudroom_core::{load_settings, save_settings, secrets::{OsVault, Vault}};

#[test]
#[ignore = "needs an OS vault"]
fn a_token_in_the_old_settings_file_moves_to_the_vault() {
    let dir = std::env::temp_dir().join(format!("cloudroom-vault-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let account = format!("login-token-test-{}", std::process::id());
    // 이 시험 하나만 환경변수를 바꾼다. (다른 시험과 같은 프로세스에서 돌지 않는다)
    unsafe {
        std::env::set_var("CLOUDROOM_HOME", &dir);
        std::env::set_var("CLOUDROOM_VAULT_ACCOUNT", &account);
    }
    let file = dir.join("settings.json");
    std::fs::write(&file, r#"{"username":"alice","token":"secret-token-123","nickname":"수달","isGuest":false}"#).unwrap();
    let vault = OsVault::new();
    assert_eq!(vault.get().unwrap(), None);

    // 1) 처음 읽으면 앱은 토큰을 받고, 보안 저장소로 옮겨지고, 파일에서는 지워진다.
    let prefs = load_settings();
    assert_eq!(prefs.token.as_deref(), Some("secret-token-123"));
    assert_eq!(vault.get().unwrap().as_deref(), Some("secret-token-123"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("secret-token-123"), "파일에 토큰이 남아 있다: {text}");
    assert!(text.contains("alice"), "다른 설정은 그대로여야 한다");
    assert!(!text.contains("\"token\""), "token 항목 자체가 없어야 한다: {text}");

    // 2) 다음에 읽으면 파일에 토큰이 없어도 보안 저장소에서 읽는다.
    assert_eq!(load_settings().token.as_deref(), Some("secret-token-123"));

    // 3) 저장해도 파일에는 토큰이 쓰이지 않는다.
    save_settings(prefs.clone()).unwrap();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("secret-token-123") && !saved.contains("\"token\""), "{saved}");

    // 4) 로그아웃(토큰 없이 저장)하면 보안 저장소에서도 지워진다.
    let mut out = prefs;
    out.token = None;
    out.username = None;
    save_settings(out).unwrap();
    assert_eq!(vault.get().unwrap(), None);
    assert_eq!(load_settings().token, None);

    let _ = std::fs::remove_dir_all(&dir);
}
