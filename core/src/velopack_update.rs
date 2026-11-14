//! Windows와 macOS: Velopack으로 설치된 앱의 업데이트와 설치·제거 훅.
//!
//! - 업데이트는 서버의 `downloads/velopack/`(releases.win.json, *.nupkg)를 확인해 변경분(delta)만 받고, 받은 뒤 재시작하면서 적용한다.
//! - Velopack으로 설치된 앱이 아니면(개발 빌드, 포터블, 옛 설치) 쓰지 않는다. 그 경우는 옛 방식(updater.rs)이 맡는다.
//! - 제거할 때는 Velopack이 앱을 `--veloapp-uninstall`로 한 번 실행해 준다. 이때 설정 삭제 여부를 묻는다. (Windows만. macOS는 앱을 휴지통에 버리는
//!   방식이라 제거 훅이 없고, 사용자 데이터는 남는다.)
use crate::updater::UpdateInfo;
use std::sync::Mutex;
use velopack::{sources::HttpSource, UpdateCheck, UpdateInfo as VelopackInfo, UpdateManager};

/// `UpdateInfo.url`이 이 값으로 시작하면 Velopack 업데이트이다. (뒤는 버전)
pub const URL_PREFIX: &str = "velopack:";

/// 마지막 확인에서 찾은 업데이트. 받을 때 다시 쓴다.
static PENDING: Mutex<Option<VelopackInfo>> = Mutex::new(None);

pub fn is_velopack_update(info: &UpdateInfo) -> bool {
    info.url.starts_with(URL_PREFIX)
}

/// 서버 주소에서 Velopack 피드 주소를 만든다. (끝에 `/`가 있어야 `releases.win.json`이 그 아래에서 찾아진다)
fn feed_url(server_url: &str) -> Result<String, String> {
    let base = crate::updater::base_url(server_url)?;
    base.join("downloads/velopack/").map(|url| url.to_string()).map_err(|e| e.to_string())
}

fn manager(server_url: &str) -> Result<UpdateManager, String> {
    let source = HttpSource::new(feed_url(server_url)?);
    UpdateManager::new(source, None, None).map_err(|e| e.to_string())
}

/// 이 앱이 Velopack으로 설치되었는가. (설치 폴더에 Update.exe가 있고 매니페스트를 찾을 수 있는가)
pub fn installed_by_velopack() -> bool {
    UpdateManager::new(velopack::sources::NoneSource {}, None, None).is_ok()
}

fn to_info(target: &velopack::VelopackAsset) -> UpdateInfo {
    UpdateInfo { version: target.Version.clone(), sha256: target.SHA256.clone(), url: format!("{URL_PREFIX}{}", target.Version) }
}

/// 새 버전이 있으면 그 정보를 돌려준다. Velopack으로 설치된 앱이 아니면 `None`.
pub async fn check(server_url: &str) -> Option<Result<Option<UpdateInfo>, String>> {
    if !installed_by_velopack() { return None; }
    let server_url = server_url.to_owned();
    let checked = tokio::task::spawn_blocking(move || {
        let manager = manager(&server_url)?;
        manager.check_for_updates().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|result| result);
    Some(match checked {
        Ok(UpdateCheck::UpdateAvailable(found)) => {
            let info = to_info(&found.TargetFullRelease);
            if let Ok(mut pending) = PENDING.lock() { *pending = Some(*found); }
            Ok(Some(info))
        }
        Ok(_) => Ok(None),
        Err(error) => Err(error),
    })
}

/// 업데이트를 받고(변경분이 있으면 변경분만) 재시작하면서 적용한다. 성공하면 이 프로세스는 돌아오지 않는다.
/// `progress(받은 양, 전체)`는 0~100 퍼센트로 알린다.
pub async fn download_and_restart(server_url: &str, info: &UpdateInfo, progress: impl Fn(u64, u64) + Send + 'static) -> Result<(), String> {
    let server_url = server_url.to_owned();
    let wanted = info.version.clone();
    tokio::task::spawn_blocking(move || {
        let manager = manager(&server_url)?;
        let found = PENDING.lock().ok().and_then(|pending| pending.clone()).filter(|found| found.TargetFullRelease.Version == wanted);
        let found = match found {
            Some(found) => found,
            // 확인한 뒤 앱을 다시 켠 경우 등: 다시 확인해서 같은 버전을 찾는다.
            None => match manager.check_for_updates().map_err(|e| e.to_string())? {
                UpdateCheck::UpdateAvailable(found) if found.TargetFullRelease.Version == wanted => *found,
                _ => return Err("update_not_found".to_owned()),
            },
        };
        let (sender, receiver) = std::sync::mpsc::channel::<i16>();
        let relay = std::thread::spawn(move || {
            for percent in receiver { progress(percent.clamp(0, 100) as u64, 100); }
        });
        let downloaded = manager.download_updates(&found, Some(sender)).map_err(|e| e.to_string());
        let _ = relay.join();
        downloaded?;
        manager.apply_updates_and_restart(&found.TargetFullRelease).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|result| result)
}

// ---- 설치·제거 훅 ---------------------------------------------------------------------------------------------------

/// 앱을 켠 직후 가장 먼저 부른다. Velopack이 설치, 업데이트, 제거 때 앱을 특별한 인자로 실행하는데, 그 경우 일을 하고 여기서 끝난다.
#[cfg(windows)]
pub fn run_startup_hooks() {
    velopack::VelopackApp::build()
        .on_before_uninstall_fast_callback(|_| match ask_delete_user_data() {
            Answer::Delete => purge_user_data(),
            Answer::Keep => {}
            Answer::Cancel => cancel_uninstall(),
        })
        // 업데이트가 끝난 직후 새 버전이 한 번 실행된다. 바로가기가 새 실행 파일을 가리키게 하고, 없는 것은 만든다.
        .on_after_update_fast_callback(|_| crate::shortcuts::repair(true))
        .run();
    // 여기까지 왔으면 보통 실행이다. 설치된 앱이면 깨진 바로가기를 몰래 고친다. (시작을 늦추지 않게 따로 돌린다)
    if installed_by_velopack() {
        std::thread::spawn(|| crate::shortcuts::repair(false));
    }
}

/// macOS: 설치와 업데이트 훅(`--veloapp-*` 인자)을 처리한다. 제거 훅은 macOS에서 쓸 수 없다.
#[cfg(target_os = "macos")]
pub fn run_startup_hooks() {
    velopack::VelopackApp::build().run();
}

/// 사용자 데이터(설정, 캐시, 로그)를 지우고, 보안 저장소의 로그인 토큰도 지운다.
#[cfg(windows)]
pub fn purge_user_data() {
    if let Some(dir) = crate::app_data_dir() {
        remove_dir_retry(&dir);
    }
    crate::secrets::purge();
}

#[cfg(windows)]
fn remove_dir_retry(dir: &std::path::Path) {
    for _ in 0..10 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(300)),
        }
    }
}

#[cfg(windows)]
const BUTTON_DELETE: i32 = 101;
#[cfg(windows)]
const BUTTON_KEEP: i32 = 102;
#[cfg(windows)]
const BUTTON_CANCEL: i32 = 103;

/// 제거 대화 상자의 답.
#[cfg(windows)]
enum Answer {
    Delete,
    Keep,
    /// 제거 자체를 그만둔다.
    Cancel,
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// "사용자 설정도 삭제할까요?"를 묻는다. [삭제] [유지] [취소]이고, 창을 닫는 것도 취소로 본다. 대화 상자를 띄우지 못하면 지우지 않는다.
#[cfg(windows)]
fn ask_delete_user_data() -> Answer {
    use windows_sys::Win32::{
        Foundation::HWND,
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        UI::Controls::{TASKDIALOGCONFIG, TASKDIALOG_BUTTON},
    };
    type TaskDialogIndirect = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32;
    const TDF_ALLOW_DIALOG_CANCELLATION: i32 = 0x8;
    const IDCANCEL: i32 = 2;

    let title = wide("Cloudroom");
    let main = wide("사용자 설정을 삭제할까요?");
    let delete = wide("삭제");
    let keep = wide("유지");
    let cancel = wide("취소");
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: BUTTON_DELETE, pszButtonText: delete.as_ptr() },
        TASKDIALOG_BUTTON { nButtonID: BUTTON_KEEP, pszButtonText: keep.as_ptr() },
        TASKDIALOG_BUTTON { nButtonID: BUTTON_CANCEL, pszButtonText: cancel.as_ptr() },
    ];
    unsafe {
        let library = LoadLibraryW(wide("comctl32.dll").as_ptr());
        if library.is_null() { return Answer::Keep; }
        // comctl32 v6에만 있는 함수라 직접 찾는다. (매니페스트가 없는 환경에서도 앱이 켜지지 않는 일이 없게)
        let Some(function) = GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast()) else { return fallback_message_box() };
        let function: TaskDialogIndirect = std::mem::transmute(function);
        let mut config: TASKDIALOGCONFIG = std::mem::zeroed();
        config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
        config.hwndParent = 0 as HWND;
        config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION;
        config.pszWindowTitle = title.as_ptr();
        config.pszMainInstruction = main.as_ptr();
        config.cButtons = buttons.len() as u32;
        config.pButtons = buttons.as_ptr();
        config.nDefaultButton = BUTTON_KEEP;
        let mut pressed = 0i32;
        let result = function(&config, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut());
        if result < 0 { return fallback_message_box(); }
        match pressed {
            BUTTON_DELETE => Answer::Delete,
            // 창을 닫거나(X, Esc) [취소]를 누르면 제거를 그만둔다.
            BUTTON_CANCEL | IDCANCEL => Answer::Cancel,
            _ => Answer::Keep,
        }
    }
}

/// 제거를 그만둔다. 이 훅은 Velopack의 `Update.exe`가 제거를 진행하면서 실행해 준 것이라, 그 부모를 끝내면 파일 삭제와 등록 해제까지 가지 않는다.
/// 부모가 `Update.exe`가 아니면 아무것도 끝내지 않는다. (그 경우 취소는 효과가 없고 제거는 설정을 남긴 채 이어진다)
#[cfg(windows)]
fn cancel_uninstall() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE},
        },
    };
    unsafe {
        let me = std::process::id();
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot as isize == -1 { return; }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut processes = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            processes.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        let parent = processes.iter().find(|(pid, _, _)| *pid == me).and_then(|(_, ppid, _)| processes.iter().find(|(pid, _, name)| pid == ppid && name.eq_ignore_ascii_case("Update.exe")));
        if let Some((pid, _, _)) = parent {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, *pid);
            if !handle.is_null() {
                TerminateProcess(handle, 1);
                CloseHandle(handle);
            }
        }
    }
}

/// TaskDialog를 쓸 수 없을 때의 대체. "예"가 삭제, "아니요"가 유지, "취소"가 제거 취소이다.
#[cfg(windows)]
fn fallback_message_box() -> Answer {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDCANCEL, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNOCANCEL};
    let text = wide("사용자 설정도 삭제할까요?\n\n[예] 삭제   [아니요] 유지   [취소] 제거 취소");
    let title = wide("Cloudroom");
    let pressed = unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2) };
    match pressed {
        IDYES => Answer::Delete,
        IDCANCEL => Answer::Cancel,
        _ => Answer::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_lives_under_downloads_velopack() {
        assert_eq!(feed_url("https://cr.example.com/").unwrap(), "https://cr.example.com/downloads/velopack/");
        assert_eq!(feed_url("cr.example.com").unwrap(), "https://cr.example.com/downloads/velopack/");
        assert_eq!(feed_url("http://127.0.0.1:58270").unwrap(), "http://127.0.0.1:58270/downloads/velopack/");
    }

    #[test]
    fn a_velopack_update_is_recognised_by_its_url() {
        let asset = velopack::VelopackAsset { Version: "0.1.12".into(), SHA256: "ab".into(), ..Default::default() };
        let info = to_info(&asset);
        assert_eq!((info.version.as_str(), info.sha256.as_str(), info.url.as_str()), ("0.1.12", "ab", "velopack:0.1.12"));
        assert!(is_velopack_update(&info));
        assert!(!is_velopack_update(&UpdateInfo { version: "1".into(), sha256: String::new(), url: "downloads/Cloudroom64Setup.exe".into() }));
    }

    #[cfg(windows)]
    #[test]
    fn removing_a_folder_that_is_gone_is_fine() {
        let dir = std::env::temp_dir().join(format!("cloudroom-purge-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cache")).unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        remove_dir_retry(&dir);
        assert!(!dir.exists());
        remove_dir_retry(&dir);
    }
}
