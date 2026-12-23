// Windows 시스템 작업: 경로, 로그, 프로세스, 레지스트리, 바로 가기, 자기 삭제
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use winreg::{enums::*, RegKey};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
pub const APP_EXE: &str = "Cloudroom.exe";
pub const UNINSTALLER: &str = "uninstall.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Cloudroom";
const APP_KEY: &str = r"Software\cloudroom";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const SHORTCUT: &str = "Cloudroom.lnk";

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| !path.as_os_str().is_empty())
}

pub fn local_app_data() -> PathBuf {
    env_path("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
}

pub fn default_install_dir() -> PathBuf {
    local_app_data().join("Cloudroom")
}

/// 이미 설치되어 있으면 그 위치. (예전 NSIS 설치 프로그램이 등록한 값도 같은 곳에 있다)
pub fn registered_install_dir() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
    let value: String = key.get_value("InstallLocation").ok()?;
    let trimmed = value.trim().trim_matches('"');
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

// 진행 기록은 메모리에만 쌓아 두고, 문제가 생겼을 때만 파일(logs/installer.log)에 쓴다.
// 성공하면 파일을 만들지도 지우지도 않는다. (로그 파일을 지우는 동작은 악성 코드가 흔적을 지우는 방식과 비슷해 보안 프로그램이 의심할 수 있다)
static BUFFER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn timestamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 진행 기록을 메모리에 남긴다.
pub fn log(message: &str) {
    if let Ok(mut buffer) = BUFFER.lock() {
        buffer.push(format!("[{}] {message}", timestamp()));
    }
}

/// 문제가 생겼을 때: 지금까지 쌓인 기록과 함께 파일에 쓴다.
pub fn fail(dir: &Path, message: &str) {
    log(message);
    let lines = BUFFER.lock().map(|mut buffer| std::mem::take(&mut *buffer)).unwrap_or_default();
    let logs = dir.join("logs");
    let _ = fs::create_dir_all(&logs);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(logs.join("installer.log")) {
        for line in lines {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// 실행 파일 경로가 `app`과 같은 프로세스의 번호들. (같은 이름의 다른 폴더 앱, 예를 들어 개발 중인 앱은 건드리지 않는다)
fn app_pids(app: &Path) -> Vec<u32> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    let wanted = app.to_string_lossy().to_ascii_lowercase();
    let file_name = app.file_name().unwrap_or_default().to_string_lossy();
    let mut pids = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return pids };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            if name.eq_ignore_ascii_case(&file_name) {
                if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                    let mut buffer = [0u16; 1024];
                    let mut size = buffer.len() as u32;
                    if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size).is_ok() {
                        let path = String::from_utf16_lossy(&buffer[..size as usize]).to_ascii_lowercase();
                        if path == wanted {
                            pids.push(entry.th32ProcessID);
                        }
                    }
                    let _ = CloseHandle(process);
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    pids
}

fn kill_pids(pids: &[u32]) {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE},
    };
    for &pid in pids {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(process, 0);
                let _ = WaitForSingleObject(process, 3000);
                let _ = CloseHandle(process);
            }
        }
    }
}

/// 설치 폴더의 앱이 스스로 끝나기를 `wait` 동안 기다리고, 그래도 남아 있으면 강제로 끝낸다.
pub fn stop_app(app: &Path, wait: Duration) {
    let started = Instant::now();
    while !app_pids(app).is_empty() && started.elapsed() < wait {
        thread::sleep(Duration::from_millis(250));
    }
    kill_pids(&app_pids(app));
}

/// 잠깐 다른 프로세스가 잡고 있는 파일이나 폴더를 `delay` 간격으로 `tries`번까지 다시 시도한다.
fn retry(tries: u32, delay: u64, action: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..tries {
        last = action();
        if last.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
    }
    last
}

/// 이미 없는 것은 지운 것으로 본다.
fn missing_is_ok(result: std::io::Result<()>) -> std::io::Result<()> {
    result.or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

pub fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    retry(12, 250, || fs::rename(from, to))
}

pub fn remove_file_retry(path: &Path) -> std::io::Result<()> {
    retry(15, 300, || missing_is_ok(fs::remove_file(path)))
}

pub fn remove_dir_retry(path: &Path) -> std::io::Result<()> {
    retry(15, 400, || missing_is_ok(fs::remove_dir_all(path)))
}

/// 제어판(설정 > 앱)에 등록한다. Velopack이 같은 자리에 쓴 값(QuietUninstallString 등)이 남지 않게 새로 만든다.
pub fn register_uninstall(dir: &Path, version: &str, size_kb: u32) -> std::io::Result<()> {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let _ = root.delete_subkey_all(UNINSTALL_KEY);
    let (key, _) = root.create_subkey(UNINSTALL_KEY)?;
    let quote = |path: PathBuf| format!("\"{}\"", path.display());
    for (name, value) in [
        ("DisplayName", "Cloudroom".to_owned()),
        ("DisplayVersion", version.to_owned()),
        ("Publisher", "cloudroom".to_owned()),
        ("InstallLocation", quote(dir.to_path_buf())),
        ("DisplayIcon", quote(dir.join(APP_EXE))),
        ("UninstallString", quote(dir.join(UNINSTALLER))),
    ] {
        key.set_value(name, &value)?;
    }
    for (name, value) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", size_kb)] {
        key.set_value(name, &value)?;
    }
    Ok(())
}

/// 제어판 항목을 지우고, 이 설치 폴더의 앱을 켜는 시스템 시작 항목도 지운다. (개발 빌드가 등록한 항목은 남긴다)
pub fn unregister(dir: &Path) {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let _ = root.delete_subkey_all(UNINSTALL_KEY);
    let _ = root.delete_subkey_all(APP_KEY);
    if let Ok(run) = root.open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) {
        let command: String = run.get_value("Cloudroom").unwrap_or_default();
        let prefix = format!("{}\\", dir.display()).to_lowercase();
        if command.trim_start_matches('"').to_lowercase().starts_with(&prefix) {
            let _ = run.delete_value("Cloudroom");
        }
    }
}

/// 바로 가기가 놓이는 곳. 앞의 둘(시작 메뉴, 바탕 화면)은 설치할 때 만들고, 작업 표시줄은 사용자가 고정해 둔 것만 고친다.
fn shortcut_folders() -> [Option<PathBuf>; 3] {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    let desktop = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok().and_then(|path| {
            let folder = path.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(path.as_ptr().cast()));
            folder
        })
    };
    let roaming = env_path("APPDATA");
    [
        roaming.as_ref().map(|dir| dir.join(r"Microsoft\Windows\Start Menu\Programs")),
        desktop,
        roaming.as_ref().map(|dir| dir.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")),
    ]
}

/// 바로 가기가 `app`을 가리키게 한다. `create`면 시작 메뉴와 바탕 화면에 없는 것을 만든다. 실패한 이유들을 돌려준다.
/// `replace`면 이미 맞아도 새로 쓴다. Velopack이 넣은 앱 ID가 남으면 고정한 아이콘과 켜진 창이 작업 표시줄에서 따로 보인다.
pub fn update_shortcuts(app: &Path, create: bool, replace: bool) -> Vec<String> {
    let folders = shortcut_folders();
    let links = folders.iter().enumerate().filter_map(|(index, folder)| folder.as_ref().map(|folder| (folder.join(SHORTCUT), create && index < 2)));
    links.filter_map(|(link, create)| point_shortcut(&link, app, create, replace).err().map(|error| format!("{}: {error}", link.display()))).collect()
}

fn point_shortcut(link: &Path, app: &Path, create: bool, replace: bool) -> windows::core::Result<()> {
    use windows::{
        core::{Interface, HSTRING},
        Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ},
        Win32::UI::Shell::{IShellLinkW, ShellLink},
    };
    let exists = link.exists();
    if !exists && !create {
        return Ok(());
    }
    let new_link = || -> windows::core::Result<(IShellLinkW, IPersistFile)> {
        let shell: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
        let file = shell.cast()?;
        Ok((shell, file))
    };
    unsafe {
        // 이미 초기화된 스레드면 실패 코드가 오지만 그대로 써도 된다.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if exists && !replace {
            let (shell, file) = new_link()?;
            let mut target = [0u16; 1024];
            if file.Load(&HSTRING::from(link), STGM_READ).is_ok() && shell.GetPath(&mut target, std::ptr::null_mut(), 0).is_ok() {
                let length = target.iter().position(|&c| c == 0).unwrap_or(target.len());
                if String::from_utf16_lossy(&target[..length]).eq_ignore_ascii_case(&app.to_string_lossy()) {
                    return Ok(());
                }
            }
        }
        let (shell, file) = new_link()?;
        shell.SetPath(&HSTRING::from(app))?;
        if let Some(dir) = app.parent() {
            shell.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        shell.SetDescription(&HSTRING::from("Cloudroom"))?;
        file.Save(&HSTRING::from(link), true)
    }
}

pub fn remove_shortcuts() {
    for folder in shortcut_folders().into_iter().flatten() {
        let _ = fs::remove_file(folder.join(SHORTCUT));
    }
}

/// 제거하기 전에 앱이 보안 저장소의 로그인 토큰을 지우게 한다. 앱이 답하지 않아도 제거는 이어 간다.
pub fn forget_login(app: &Path) {
    let Ok(mut child) = Command::new(app).arg("--forget-login").creation_flags(CREATE_NO_WINDOW).spawn() else { return };
    for _ in 0..40 {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(250));
    }
    let _ = child.kill();
}

/// 앱을 따로 실행한다. 설치 프로그램이 끝나도 계속 실행된다.
pub fn launch(exe: &Path, args: &[&str]) -> Result<(), String> {
    Command::new(exe)
        .args(args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(DETACHED_PROCESS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 실행 중인 자기 자신은 지울 수 없으므로, 끝난 뒤에 파일을 지우는 명령을 따로 띄운다.
pub fn delete_later(files: &[PathBuf]) {
    let mut script = String::from("ping 127.0.0.1 -n 3 >nul");
    for file in files {
        script.push_str(&format!(" & del /F /Q \"{}\"", file.display()));
    }
    // cmd는 \" 같은 이스케이프를 모르므로 인자를 그대로(raw) 넘긴다. 바깥을 따옴표로 한 번 더 감싸면 cmd가 안쪽 따옴표를 그대로 쓴다.
    let _ = Command::new("cmd")
        .raw_arg(format!("/C \"{script}\""))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_made_only_when_asked_and_follows_the_app() {
        let root = std::env::temp_dir().join(format!("cloudroom-installer-test-link-{}", std::process::id()));
        fs::create_dir_all(root.join("current")).unwrap();
        let (old, new, link) = (root.join("current").join(APP_EXE), root.join(APP_EXE), root.join(SHORTCUT));
        fs::write(&old, "x").unwrap();
        fs::write(&new, "x").unwrap();
        point_shortcut(&link, &old, false, false).unwrap();
        assert!(!link.exists());
        point_shortcut(&link, &old, true, false).unwrap();
        let first = fs::read(&link).unwrap();
        // 이미 맞으면 건드리지 않고, 다른 곳을 가리키면 고친다.
        fs::write(&link, [&first[..], b"tail"].concat()).unwrap();
        point_shortcut(&link, &old, false, false).unwrap();
        assert!(fs::read(&link).unwrap().ends_with(b"tail"));
        point_shortcut(&link, &new, false, false).unwrap();
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let has = |text: &str| { let (bytes, wanted) = (fs::read(&link).unwrap(), wide(text)); bytes.windows(wanted.len()).any(|part| part == wanted) };
        assert!(!has(r"current\Cloudroom.exe"));
        let _ = fs::remove_dir_all(&root);
    }

    /// 이 프로세스에서만 HKEY_CURRENT_USER를 임시 키로 바꿔, 진짜 설치 정보를 건드리지 않고 확인한다.
    #[test]
    fn registration_drops_velopack_values_and_uninstall_keeps_foreign_autostart() {
        use windows::Win32::System::Registry::{RegOverridePredefKey, HKEY, HKEY_CURRENT_USER as USER};
        let real = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!(r"Software\CloudroomInstallerTest-{}", std::process::id());
        let (sandbox, _) = real.create_subkey(&name).unwrap();
        unsafe { RegOverridePredefKey(USER, Some(HKEY(sandbox.raw_handle() as _))).ok().unwrap() };
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let (old, _) = user.create_subkey(UNINSTALL_KEY).unwrap();
        old.set_value("QuietUninstallString", &"Update.exe --uninstall --silent").unwrap();
        let dir = Path::new(r"C:\Users\a\AppData\Local\Cloudroom");
        register_uninstall(dir, "9.9.9", 100).unwrap();
        let key = user.open_subkey(UNINSTALL_KEY).unwrap();
        let quiet = key.get_value::<String, _>("QuietUninstallString");
        let command: String = key.get_value("UninstallString").unwrap();
        let found = registered_install_dir();
        let (run, _) = user.create_subkey(RUN_KEY).unwrap();
        let mut left = Vec::new();
        for value in [r"C:\src\Cloudroom\target\debug\cloudroom-app.exe --minimized", r"C:\users\a\AppData\Local\Cloudroom\current\Cloudroom.exe --minimized"] {
            run.set_value("Cloudroom", &value).unwrap();
            unregister(dir);
            left.push(run.get_value::<String, _>("Cloudroom").is_ok());
        }
        let gone = user.open_subkey(UNINSTALL_KEY).is_err();
        unsafe { RegOverridePredefKey(USER, None).ok().unwrap() };
        real.delete_subkey_all(&name).unwrap();
        assert!(quiet.is_err() && gone);
        assert_eq!(command, format!("\"{}\"", dir.join(UNINSTALLER).display()));
        assert_eq!(found.as_deref(), Some(dir));
        assert_eq!(left, [true, false]);
    }
}
