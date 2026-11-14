//! Windows: 바탕 화면과 시작 메뉴의 바로가기가 설치된 앱(`current\Cloudroom.exe`)을 가리키게 맞춘다.
//! 실행 파일 이름이 `cloudroom.exe`에서 `Cloudroom.exe`로 바뀐 업데이트(0.2.1)에서 바로가기가 깨진 적이 있어서,
//! 업데이트가 끝난 직후와 앱을 켤 때 다시 확인한다. 바로가기를 새로 만들지는 않는다(처음 설치 때만 만든다). 바로가기의 다른 속성(AppUserModelID 등)은 그대로 둔다.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        Storage::FileSystem::WIN32_FIND_DATAW,
        System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ},
        UI::Shell::{IShellLinkW, ShellLink},
    },
};

/// 바로가기 파일 이름 (Velopack이 `--packTitle`로 정한다).
const LINK_NAME: &str = "Cloudroom.lnk";

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// 바로가기가 놓이는 폴더: 바탕 화면과 시작 메뉴.
fn folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(desktop) = directories::UserDirs::new().and_then(|dirs| dirs.desktop_dir().map(Path::to_path_buf)) {
        folders.push(desktop);
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        folders.push(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    folders
}

/// 두 경로가 같은 파일을 가리키는지. Windows 파일 이름은 대소문자를 구분하지 않는다.
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// 바로가기 link가 exe를 가리키게 한다. 이미 그렇게 되어 있으면 건드리지 않는다. 바꾸거나 만들었으면 true.
/// 바로가기가 없으면 create일 때만 새로 만든다. 같은 이름의 바로가기를 읽어 고치므로 다른 속성은 남는다.
fn point_at(link: &Path, exe: &Path, create: bool) -> Result<bool, String> {
    let exists = link.exists();
    if !exists && !create {
        return Ok(false);
    }
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let persist: IPersistFile = shell.cast().map_err(|e| e.to_string())?;
        if exists {
            persist.Load(PCWSTR(wide(link.as_os_str()).as_ptr()), STGM_READ).map_err(|e| e.to_string())?;
            let mut current = [0u16; 1024];
            let _ = shell.GetPath(&mut current, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0);
            let length = current.iter().position(|&c| c == 0).unwrap_or(current.len());
            if same_path(Path::new(&String::from_utf16_lossy(&current[..length])), exe) {
                return Ok(false);
            }
        }
        shell.SetPath(PCWSTR(wide(exe.as_os_str()).as_ptr())).map_err(|e| e.to_string())?;
        if let Some(dir) = exe.parent() {
            shell.SetWorkingDirectory(PCWSTR(wide(dir.as_os_str()).as_ptr())).map_err(|e| e.to_string())?;
        }
        persist.Save(PCWSTR(wide(link.as_os_str()).as_ptr()), true).map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// 폴더들의 Cloudroom 바로가기를 exe로 맞춘다. 고치거나 만든 바로가기의 개수.
fn repair_in(folders: &[PathBuf], exe: &Path, create: bool) -> usize {
    // COM은 이 일만 하는 스레드에서 따로 켠다 (화면 스레드가 이미 다른 방식으로 켰을 수 있다).
    let (folders, exe) = (folders.to_vec(), exe.to_path_buf());
    std::thread::spawn(move || {
        let initialised = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let fixed = folders
            .iter()
            .filter(|folder| match point_at(&folder.join(LINK_NAME), &exe, create) {
                Ok(changed) => changed,
                Err(error) => {
                    crate::diagnostic_log(format!("shortcut repair failed in {}: {error}", folder.display()));
                    false
                }
            })
            .count();
        if initialised {
            unsafe { CoUninitialize() };
        }
        fixed
    })
    .join()
    .unwrap_or(0)
}

/// 지금 실행 중인 설치된 앱을 가리키도록 바탕 화면과 시작 메뉴의 바로가기를 고친다.
/// 이미 있는 것만 고친다. 바로가기는 처음 설치할 때만 만들고, 업데이트 뒤나 앱을 켤 때는 새로 만들지 않는다. (사용자가 지운 바로가기를 되살리지 않는다)
pub fn repair() {
    let Ok(exe) = std::env::current_exe() else { return };
    let fixed = repair_in(&folders(), &exe, false);
    if fixed > 0 {
        crate::diagnostic_log(format!("shortcuts now point to {}: {fixed}", exe.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(link: &Path) -> String {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let persist: IPersistFile = shell.cast().unwrap();
            persist.Load(PCWSTR(wide(link.as_os_str()).as_ptr()), STGM_READ).unwrap();
            let mut buffer = [0u16; 1024];
            shell.GetPath(&mut buffer, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0).unwrap();
            let length = buffer.iter().position(|&c| c == 0).unwrap();
            String::from_utf16_lossy(&buffer[..length])
        }
    }

    #[test]
    fn a_shortcut_is_created_repointed_and_left_alone_when_correct() {
        let dir = std::env::temp_dir().join(format!("cloudroom-shortcuts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("old").join("cloudroom.exe"), dir.join("current").join("Cloudroom.exe"));
        for exe in [&old, &new] {
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(exe, "x").unwrap();
        }
        let folders = vec![dir.join("desktop"), dir.join("menu")];
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
        }
        // 켤 때(create 없음)는 없는 바로가기를 만들지 않는다.
        assert_eq!(repair_in(&folders, &old, false), 0);
        assert!(!folders[0].join(LINK_NAME).exists());
        // create를 주면 만든다. (앱은 이 경로를 쓰지 않고, 시험에서 바로가기를 하나 만들어 두는 데만 쓴다)
        assert_eq!(repair_in(&folders, &old, true), 2);
        assert!(same_path(Path::new(&target(&folders[0].join(LINK_NAME))), &old));
        // 다른 파일을 가리키면 고친다. 이미 맞으면 건드리지 않는다.
        assert_eq!(repair_in(&folders, &new, false), 2);
        assert!(same_path(Path::new(&target(&folders[1].join(LINK_NAME))), &new));
        assert_eq!(repair_in(&folders, &new, false), 0);
        // 대소문자만 다른 경로는 같은 것으로 본다.
        let upper = PathBuf::from(new.to_string_lossy().to_uppercase());
        assert_eq!(repair_in(&folders, &upper, false), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
