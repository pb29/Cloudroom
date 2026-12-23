//! 로그인 토큰 보관. 설정 파일(settings.json)에 두지 않고 운영체제 보안 저장소에 둔다.
//!
//! - Windows: 자격 증명 관리자 (DPAPI로 사용자 계정에 묶여 보호된다)
//! - macOS: 키체인
//! - Linux: Secret Service (GNOME 키링, KWallet). 데스크톱 세션이 아니거나 서비스가 없으면 쓸 수 없다.
//!
//! 보안 저장소를 쓸 수 없을 때는 로그인이 풀리지 않도록 설정 파일에 두는 쪽으로 물러선다. (그 경우는 진단 로그에 남긴다)
//! 판단은 `Vault`를 받는 함수에 모아 두어, 실제 저장소 없이 시험할 수 있다.
use crate::lock;
use std::sync::Mutex;

const SERVICE: &str = "Cloudroom";
// 로그인은 한 번에 하나이므로 항목도 하나다. 어느 계정·서버의 토큰인지는 설정 파일의 username, serverUrl이 말해 준다.
const ACCOUNT: &str = "login-token";

/// 토큰 한 개를 담는 저장소.
pub trait Vault {
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, token: &str) -> Result<(), String>;
    fn delete(&self) -> Result<(), String>;
}

/// 운영체제 보안 저장소. 항목 이름은 시험이 진짜 토큰을 건드리지 않게 바꿀 수 있다.
#[derive(Clone)]
pub struct OsVault {
    account: String,
}

impl OsVault {
    pub fn new() -> Self {
        Self { account: vault_account_override().unwrap_or_else(|| ACCOUNT.to_owned()) }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, &self.account).map_err(|e| e.to_string())
    }

    #[cfg(not(target_os = "linux"))]
    fn run<T>(&self, action: impl FnOnce(&Self) -> Result<T, String>) -> Result<T, String> {
        action(self)
    }

    /// Secret Service는 답하지 않거나, 잠긴 키링의 암호 창이 닫힐 때까지 기다리게 할 수 있다.
    /// 앱이 켜지지 못하고 멈추지 않게 잠시만 기다리고, 답이 없으면 이번 실행에서는 다시 부르지 않는다.
    #[cfg(target_os = "linux")]
    fn run<T: Send + 'static>(&self, action: impl FnOnce(&Self) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        use std::{sync::{atomic::{AtomicBool, Ordering}, mpsc}, time::Duration};
        static SILENT: AtomicBool = AtomicBool::new(false);
        if SILENT.load(Ordering::Relaxed) { return Err("the OS vault did not answer earlier".to_owned()); }
        let (reply, answer) = mpsc::channel();
        let vault = self.clone();
        std::thread::spawn(move || reply.send(action(&vault)));
        answer.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|error| {
            SILENT.store(true, Ordering::Relaxed);
            Err(error.to_string())
        })
    }
}

impl Default for OsVault {
    fn default() -> Self {
        Self::new()
    }
}

impl Vault for OsVault {
    fn get(&self) -> Result<Option<String>, String> {
        self.run(|vault| match vault.entry()?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        })
    }

    fn set(&self, token: &str) -> Result<(), String> {
        let token = token.to_owned();
        self.run(move |vault| vault.entry()?.set_password(&token).map_err(|e| e.to_string()))
    }

    fn delete(&self) -> Result<(), String> {
        self.run(|vault| match vault.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        })
    }
}

/// 설정을 읽은 직후의 판단. (앱이 쓸 토큰, 설정 파일을 토큰 없이 다시 써야 하는지)를 돌려준다.
///
/// - 파일에 토큰이 있으면(이전 버전이 남긴 것) 보안 저장소로 옮기고, 옮겼으면 파일에서 지운다.
///   옮기지 못하면 로그인이 풀리지 않게 파일에 그대로 둔다.
/// - 파일에 토큰이 없고 로그인한 계정이 있으면 보안 저장소에서 읽는다.
pub fn on_load(vault: &dyn Vault, file_token: Option<String>, username: Option<&str>, log: &dyn Fn(String)) -> (Option<String>, bool) {
    if let Some(token) = file_token.filter(|t| !t.is_empty()) {
        return match vault.set(&token) {
            Ok(()) => (Some(token), true),
            Err(error) => {
                log(format!("secrets: could not move the login token to the OS vault; keeping it in settings.json: {error}"));
                (Some(token), false)
            }
        };
    }
    if username.is_some_and(|name| !name.is_empty()) {
        match vault.get() {
            Ok(token) => return (token.filter(|t| !t.is_empty()), false),
            Err(error) => log(format!("secrets: could not read the login token from the OS vault: {error}")),
        }
    }
    (None, false)
}

/// 설정을 저장하기 직전의 판단. 설정 파일에 토큰을 써야 하는지를 돌려준다.
/// 토큰이 있으면 보안 저장소에 넣고(성공하면 파일에는 쓰지 않는다), 없으면(로그아웃) 저장소에서 지운다.
pub fn on_save(vault: &dyn Vault, token: Option<&str>, log: &dyn Fn(String)) -> bool {
    match token.filter(|t| !t.is_empty()) {
        Some(token) => match vault.set(token) {
            Ok(()) => false,
            Err(error) => {
                log(format!("secrets: could not save the login token to the OS vault; keeping it in settings.json: {error}"));
                true
            }
        },
        None => {
            if let Err(error) = vault.delete() {
                log(format!("secrets: could not delete the login token from the OS vault: {error}"));
            }
            false
        }
    }
}

/// 제거할 때 사용자 데이터를 지우면서 보안 저장소의 로그인 토큰도 지운다. (시험과 점검 실행에서는 건드리지 않는다)
pub fn purge() {
    if vault_disabled() { return; }
    let _ = OsVault::new().delete();
}

// 저장소가 지금 담고 있다고 아는 값. 설정을 저장할 때마다 보안 저장소를 부르지 않으려고 기억해 둔다.
static KNOWN: Mutex<Option<Option<String>>> = Mutex::new(None);

/// 시험과 점검(앱 폴더를 따로 준 실행, CLOUDROOM_NO_VAULT)에서는 실제 보안 저장소를 건드리지 않는다.
/// 보안 저장소는 운영체제 사용자 하나에 하나뿐이라, 임시 폴더로 돌린 점검이 진짜 로그인 토큰을 덮거나 지울 수 있기 때문이다.
/// 항목 이름을 CLOUDROOM_VAULT_ACCOUNT로 따로 주면 점검에서도 진짜 보안 저장소를 쓴다. (진짜 항목과 겹치지 않는 이름으로 격리된다)
fn vault_account_override() -> Option<String> {
    std::env::var("CLOUDROOM_VAULT_ACCOUNT").ok().filter(|name| !name.is_empty())
}

fn vault_disabled() -> bool {
    if vault_account_override().is_some() { return false; }
    crate::data_dir_override().is_some() || std::env::var_os("CLOUDROOM_NO_VAULT").is_some_and(|value| !value.is_empty())
}

/// 실제 보안 저장소로 `on_load`를 돌린다.
pub fn load(file_token: Option<String>, username: Option<&str>) -> (Option<String>, bool) {
    if vault_disabled() {
        return (file_token, false);
    }
    let result = on_load(&OsVault::new(), file_token, username, &|line| crate::diagnostic_log(line));
    // 파일에서 저장소로 옮긴 경우에만 저장소의 값을 안다. 그 밖에는 모르는 채로 두어 다음 저장 때 한 번 맞춘다.
    *lock(&KNOWN) = result.1.then(|| result.0.clone());
    result
}

/// 실제 보안 저장소로 `on_save`를 돌린다. 저장소가 이미 같은 값을 담고 있으면 부르지 않는다.
pub fn save(token: Option<&str>) -> bool {
    if vault_disabled() {
        return true;
    }
    let wanted = token.filter(|t| !t.is_empty()).map(str::to_owned);
    if lock(&KNOWN).as_ref() == Some(&wanted) {
        return false;
    }
    let keep_in_file = on_save(&OsVault::new(), token, &|line| crate::diagnostic_log(line));
    // 저장소에 넣지 못해 파일에 둔 경우에는 저장소의 값을 알 수 없으므로 기억하지 않는다. (다음에 다시 시도한다)
    *lock(&KNOWN) = if keep_in_file { None } else { Some(wanted) };
    keep_in_file
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        stored: RefCell<Option<String>>,
        broken: bool,
    }

    impl Vault for Fake {
        fn get(&self) -> Result<Option<String>, String> {
            if self.broken { return Err("no service".into()) }
            Ok(self.stored.borrow().clone())
        }
        fn set(&self, token: &str) -> Result<(), String> {
            if self.broken { return Err("no service".into()) }
            *self.stored.borrow_mut() = Some(token.to_owned());
            Ok(())
        }
        fn delete(&self) -> Result<(), String> {
            if self.broken { return Err("no service".into()) }
            *self.stored.borrow_mut() = None;
            Ok(())
        }
    }

    fn quiet(_: String) {}

    // 이 기계의 실제 보안 저장소로 저장, 읽기, 지우기를 한 번 돌려 본다. 진짜 토큰 항목과 겹치지 않는 이름을 쓴다.
    // 보안 저장소가 없는 환경(서비스가 없는 Linux)에서는 돌리지 않는다: cargo test -p cloudroom-core secrets -- --ignored
    #[test]
    #[ignore = "needs an OS vault"]
    fn the_os_vault_round_trips() {
        let vault = OsVault { account: format!("login-token-test-{}", std::process::id()) };
        assert_eq!(vault.get().unwrap(), None);
        vault.set("tok-1").unwrap();
        assert_eq!(vault.get().unwrap().as_deref(), Some("tok-1"));
        vault.set("tok-2").unwrap();
        assert_eq!(vault.get().unwrap().as_deref(), Some("tok-2"));
        vault.delete().unwrap();
        assert_eq!(vault.get().unwrap(), None);
        vault.delete().unwrap();
    }

    #[test]
    fn a_token_left_in_the_file_moves_to_the_vault_and_the_file_is_rewritten() {
        let vault = Fake::default();
        let (token, rewrite) = on_load(&vault, Some("tok".into()), Some("alice"), &quiet);
        assert_eq!((token.as_deref(), rewrite), (Some("tok"), true));
        assert_eq!(vault.stored.borrow().as_deref(), Some("tok"));
    }

    #[test]
    fn a_token_that_cannot_move_stays_in_the_file_so_the_login_survives() {
        let vault = Fake { broken: true, ..Fake::default() };
        let (token, rewrite) = on_load(&vault, Some("tok".into()), Some("alice"), &quiet);
        assert_eq!((token.as_deref(), rewrite), (Some("tok"), false));
    }

    #[test]
    fn without_a_file_token_a_signed_in_account_reads_the_vault() {
        let vault = Fake::default();
        *vault.stored.borrow_mut() = Some("tok".into());
        assert_eq!(on_load(&vault, None, Some("alice"), &quiet), (Some("tok".into()), false));
        // 로그인한 계정이 없으면 남아 있는 값을 쓰지 않는다.
        assert_eq!(on_load(&vault, None, None, &quiet), (None, false));
        assert_eq!(on_load(&vault, Some(String::new()), Some(""), &quiet), (None, false));
        // 저장소를 읽지 못해도 앱은 로그아웃 상태로 켜진다.
        let broken = Fake { broken: true, ..Fake::default() };
        assert_eq!(on_load(&broken, None, Some("alice"), &quiet), (None, false));
    }

    #[test]
    fn saving_puts_the_token_in_the_vault_and_keeps_it_out_of_the_file() {
        let vault = Fake::default();
        assert!(!on_save(&vault, Some("tok"), &quiet));
        assert_eq!(vault.stored.borrow().as_deref(), Some("tok"));
    }

    #[test]
    fn saving_without_a_vault_falls_back_to_the_file() {
        let vault = Fake { broken: true, ..Fake::default() };
        assert!(on_save(&vault, Some("tok"), &quiet));
    }

    #[test]
    fn logging_out_deletes_the_vault_entry() {
        let vault = Fake::default();
        *vault.stored.borrow_mut() = Some("tok".into());
        assert!(!on_save(&vault, None, &quiet));
        assert_eq!(*vault.stored.borrow(), None);
    }
}
