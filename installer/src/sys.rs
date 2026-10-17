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
pub const APP_EXE: &str = "cloudroom.exe";
pub const UNINSTALLER: &str = "uninstall.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Cloudroom";
const APP_KEY: &str = r"Software\cloudroom";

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

fn start_menu_shortcut() -> Option<PathBuf> {
    env_path("APPDATA").map(|dir| dir.join(r"Microsoft\Windows\Start Menu\Programs\Cloudroom.lnk"))
}

// 진행 기록은 메모리에만 쌓아 두고, 문제가 생겼을 때만 파일(logs/installer.log)에 쓴다.
// 성공하면 파일을 만들지도 지우지도 않는다. (로그 파일을 지우는 동작은 악성 코드가 흔적을 지우는 방식과 비슷해 보안 프로그램이 의심할 수 있다)
static BUFFER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn timestamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 진행 기록을 메모리에 남긴다.
pub fn log(_dir: &Path, message: &str) {
    if let Ok(mut buffer) = BUFFER.lock() {
        buffer.push(format!("[{}] {message}", timestamp()));
    }
}

/// 문제가 생겼을 때: 지금까지 쌓인 기록과 함께 파일에 쓴다.
pub fn fail(dir: &Path, message: &str) {
    log(dir, message);
    let lines = BUFFER.lock().map(|mut buffer| std::mem::take(&mut *buffer)).unwrap_or_default();
    let logs = dir.join("logs");
    let _ = fs::create_dir_all(&logs);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(logs.join("installer.log")) {
        for line in lines {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// 실행 파일 경로가 `app`과 같은 cloudroom.exe 프로세스의 번호들. (같은 이름의 다른 폴더 앱, 예를 들어 개발 중인 앱은 건드리지 않는다)
fn app_pids(app: &Path) -> Vec<u32> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    let wanted = app.to_string_lossy().to_ascii_lowercase();
    let mut pids = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return pids };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            if name.eq_ignore_ascii_case(APP_EXE) {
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
    let remaining = app_pids(app);
    if !remaining.is_empty() {
        kill_pids(&remaining);
    }
}

/// 잠깐 다른 프로세스가 잡고 있는 파일은 몇 번 다시 시도해서 지운다.
pub fn remove_file_retry(path: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..15 {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Err(error),
        }
        thread::sleep(Duration::from_millis(300));
    }
    last
}

pub fn remove_dir_retry(path: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..15 {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Err(error),
        }
        thread::sleep(Duration::from_millis(400));
    }
    last
}

pub fn register_uninstall(dir: &Path, version: &str, size_kb: u32) -> Result<(), String> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(UNINSTALL_KEY).map_err(|e| e.to_string())?;
    let quote = |path: PathBuf| format!("\"{}\"", path.display());
    let set = |name: &str, value: String| key.set_value(name, &value).map_err(|e| e.to_string());
    set("DisplayName", "Cloudroom".into())?;
    set("DisplayVersion", version.into())?;
    set("Publisher", "cloudroom".into())?;
    set("InstallLocation", quote(dir.to_path_buf()))?;
    set("DisplayIcon", quote(dir.join(APP_EXE)))?;
    set("UninstallString", quote(dir.join(UNINSTALLER)))?;
    key.set_value("NoModify", &1u32).map_err(|e| e.to_string())?;
    key.set_value("NoRepair", &1u32).map_err(|e| e.to_string())?;
    key.set_value("EstimatedSize", &size_kb).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn unregister() {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let _ = root.delete_subkey_all(UNINSTALL_KEY);
    let _ = root.delete_subkey_all(APP_KEY);
}

pub fn create_shortcut(target: &Path) -> Result<(), String> {
    use windows::{
        core::{Interface, HSTRING},
        Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
        Win32::UI::Shell::{IShellLinkW, ShellLink},
    };
    let link_path = start_menu_shortcut().ok_or("APPDATA를 찾지 못했습니다.")?;
    if let Some(parent) = link_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    unsafe {
        // 이미 초기화된 스레드면 실패 코드가 오지만 그대로 써도 된다.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        link.SetPath(&HSTRING::from(target.as_os_str())).map_err(|e| e.to_string())?;
        if let Some(parent) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(parent.as_os_str())).map_err(|e| e.to_string())?;
        }
        link.SetDescription(&HSTRING::from("Cloudroom")).map_err(|e| e.to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        file.Save(&HSTRING::from(link_path.as_os_str()), true).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn remove_shortcut() {
    if let Some(path) = start_menu_shortcut() {
        let _ = fs::remove_file(path);
    }
}

/// 앱을 따로 실행한다. 설치 프로그램이 끝나도 계속 실행된다.
pub fn launch(exe: &Path) -> Result<(), String> {
    launch_with(exe, &[])
}

pub fn launch_with(exe: &Path, args: &[&str]) -> Result<(), String> {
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

/// 실행 중인 자기 자신은 지울 수 없으므로, 끝난 뒤에 파일(과 웹뷰 임시 폴더)을 지우는 명령을 따로 띄운다.
pub fn delete_later(files: &[PathBuf], dirs: &[PathBuf]) {
    let mut script = String::from("ping 127.0.0.1 -n 3 >nul");
    for file in files {
        script.push_str(&format!(" & del /F /Q \"{}\"", file.display()));
    }
    // 웹뷰 프로세스가 끝나는 데 시간이 걸려 폴더 삭제가 한 번에 안 될 수 있으므로 한 번 더 지운다.
    for _ in 0..2 {
        for dir in dirs {
            script.push_str(&format!(" & rmdir /S /Q \"{}\"", dir.display()));
        }
        if !dirs.is_empty() {
            script.push_str(" & ping 127.0.0.1 -n 4 >nul");
        }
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
