// Velopack으로 넘기는 설치.
//
// 옛 업데이터는 받은 파일을 `/P /UPDATE /R`로 실행한다. Velopack의 Setup.exe는 그 인자를 모르고, 설치 폴더에 이미 앱이 있으면
// 질문 창을 띄우며, 조용히(-s) 설치하면 폴더 루트의 모르는 파일(settings.json, cache, logs)을 지운다.
// 그래서 여기서 사용자 데이터를 옆 폴더로 치우고, Setup.exe를 조용히 돌린 뒤, 데이터를 제자리로 돌려놓는다.
use crate::{
    payload::{self, Payload},
    sys::{self, rename_retry, APP_EXE},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Settings {
    /// 업데이트 모드: 앱이 끝나기를 기다려 준다. 일반 설치는 바로 닫는다.
    pub update: bool,
    /// 옛 앱의 WebView2 데이터도 지운다. (시험용으로 끌 수 있다)
    pub system: bool,
}

/// 옛 Tauri 앱의 WebView2 데이터 폴더 (%LocalAppData% 아래).
const WEBVIEW_DATA_DIR: &str = "com.cloudroom.desktop";

/// 앱 실행 파일과 제거 프로그램은 사용자 데이터가 아니다. (Velopack이 새로 만든다)
fn is_app_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // Velopack이 이미 설치한 폴더(Update.exe, current, packages) 위에 다시 실행해도 그 파일들을 옮기지 않는다.
    matches!(lower.as_str(), "cloudroom.exe" | "uninstall.exe" | "update.exe" | "current" | "packages") || lower.ends_with(".new") || lower.ends_with(".bak")
}

/// `from`의 항목을 `to`로 옮긴다. `to`에 같은 이름이 있으면 폴더는 안쪽까지 합치고, 파일은 `to`에 있는 쪽을 둔다.
/// 같은 이름의 파일 두 개 중 나중에 고친 쪽을 `dest` 자리에 두고, 오래된 쪽은 `dest`의 `.old`로 남긴다.
fn keep_newer(source: &Path, dest: &Path) -> std::io::Result<()> {
    let modified = |path: &Path| fs::metadata(path).and_then(|meta| meta.modified()).unwrap_or(std::time::UNIX_EPOCH);
    let mut old_name = dest.as_os_str().to_owned();
    old_name.push(".old");
    let old_path = PathBuf::from(old_name);
    let _ = fs::remove_file(&old_path);
    if modified(source) > modified(dest) {
        rename_retry(dest, &old_path)?;
        rename_retry(source, dest)
    } else {
        rename_retry(source, &old_path)
    }
}

/// 돌려주는 값은 `to`로 그대로 옮겨진(같은 이름이 없던) 항목의 이름이다. 실패했을 때 되돌릴 때 쓴다.
fn move_entries(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> std::io::Result<Vec<std::ffi::OsString>> {
    let mut moved = Vec::new();
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip(&name.to_string_lossy()) {
            continue;
        }
        let (source, dest) = (entry.path(), to.join(&name));
        if !dest.exists() {
            rename_retry(&source, &dest)?;
            moved.push(name);
        } else if source.is_dir() && dest.is_dir() {
            move_entries(&source, &dest, &|_| false)?;
            let _ = fs::remove_dir(&source);
        } else if source.is_file() && dest.is_file() {
            // 양쪽에 같은 이름의 파일이 있으면 더 나중에 고친 쪽을 쓰고, 오래된 쪽은 `.old`로 남긴다. (설치 폴더에 남은 파일은 Setup이 지운다)
            keep_newer(&source, &dest)?;
        }
    }
    Ok(moved)
}

fn rollback_dir(dir: &Path) -> PathBuf {
    dir.with_file_name("Cloudroom.rollback")
}

/// 설치 폴더 안의 모든 것을 `rollback`으로 옮겨 폴더를 비운다. 옮긴 이름을 돌려준다.
///
/// Velopack Setup은 설치 폴더가 비어 있지 않으면 그 폴더를 통째로 이름을 바꿔 두려 하는데, 어떤 프로세스가 그 폴더를 작업 폴더로 쓰거나
/// 붙잡고 있으면 "다른 프로세스가 사용 중"(오류 32)으로 실패한다. 폴더가 비어 있으면 붙잡혀 있어도 그대로 설치한다.
/// 그리고 실패했을 때 되돌릴 수 있도록 지우지 않고 옮겨 둔다. 사용 중이라 옮기지 못한 항목은 그대로 두고 건너뛴다.
fn stash_all(dir: &Path, rollback: &Path) -> std::io::Result<Vec<String>> {
    let mut stashed = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        fs::create_dir_all(rollback)?;
        let target = rollback.join(&name);
        if target.exists() {
            let _ = if target.is_dir() { fs::remove_dir_all(&target) } else { fs::remove_file(&target) };
        }
        if rename_retry(&entry.path(), &target).is_ok() {
            stashed.push(name.to_string_lossy().into_owned());
        }
    }
    Ok(stashed)
}

/// 치워 둔 항목을 설치 폴더로 돌려놓는다. 이미 같은 이름이 생겼다면 그대로 둔다.
fn restore_all(dir: &Path, rollback: &Path, stashed: &[String]) {
    for name in stashed {
        let target = dir.join(name);
        if !target.exists() {
            let _ = rename_retry(&rollback.join(name), &target);
        }
    }
}

/// 앱이 설정, 캐시, 로그를 두는 폴더. 설치 폴더와 나란히 있다. (앱의 `app_data_dir`와 같은 이름이어야 한다)
fn data_dir(dir: &Path) -> PathBuf {
    dir.with_file_name("CloudroomData")
}

pub fn run(exe: &Path, payload: &Payload, dir: &Path, settings: &Settings, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, String> {
    if payload.meta.kind != "velopack" {
        return Err("설치 파일이 올바르지 않습니다.".into());
    }
    sys::log(&format!("velopack install start: version={} dir={} update={}", payload.meta.version, dir.display(), settings.update));
    progress(1.0);
    // 이 프로세스가 설치 폴더를 작업 폴더로 쓰고 있으면(앱이 그 폴더에서 실행한 경우) Setup이 폴더를 옮기지 못한다.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    fs::create_dir_all(dir).map_err(|e| format!("폴더를 만들지 못했습니다: {e}"))?;
    let data = data_dir(dir);

    let wait = if settings.update { Duration::from_secs(15) } else { Duration::ZERO };
    sys::stop_app(&dir.join(APP_EXE), wait);
    // 이미 Velopack으로 설치되어 있다면 실행 중인 앱은 current 안에 있다.
    sys::stop_app(&dir.join("current").join(APP_EXE), wait);
    progress(5.0);

    let setup = std::env::temp_dir().join(format!("Cloudroom-velopack-setup-{}.exe", std::process::id()));
    let _ = sys::remove_file_retry(&setup);
    let mut last = 0.0f32;
    let extracted = payload::extract(exe, payload, &setup, &mut |ratio| {
        let percent = 5.0 + ratio * 55.0;
        if percent - last >= 1.0 {
            last = percent;
            progress(percent);
        }
    });
    if let Err(error) = extracted {
        let _ = fs::remove_file(&setup);
        sys::fail(dir, &format!("extract failed: {error}"));
        return Err("설치 파일이 손상되었습니다. 다시 받아 주세요.".into());
    }
    progress(61.0);

    // Velopack Setup은 설치 폴더의 모르는 파일을 지우므로, 설정과 캐시, 로그는 먼저 데이터 폴더로 옮겨 둔다.
    let moved = match move_entries(dir, &data, &is_app_file) {
        Ok(moved) => moved,
        Err(error) => {
            let _ = fs::remove_file(&setup);
            sys::fail(dir, &format!("moving app data failed: {error}"));
            return Err("설정 파일을 옮기지 못했습니다. 이전 버전은 그대로 유지됩니다.".into());
        }
    };
    // 설치 폴더를 비운다. (위 stash_all 설명 참고) 지난번에 중간에 멈춘 흔적이 있으면 먼저 돌려놓는다.
    let rollback = rollback_dir(dir);
    if rollback.exists() {
        if let Ok(names) = fs::read_dir(&rollback).map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()) {
            restore_all(dir, &rollback, &names);
        }
        let _ = fs::remove_dir_all(&rollback);
    }
    let stashed = stash_all(dir, &rollback).unwrap_or_else(|error| {
        sys::log(&format!("could not empty the install folder: {error}"));
        Vec::new()
    });
    progress(65.0);

    // Setup의 자체 기록을 남겨 두었다가, 실패했을 때 설치 기록(logs\installer.log)에 덧붙인다.
    let setup_log = std::env::temp_dir().join(format!("Cloudroom-velopack-setup-{}.log", std::process::id()));
    let app = dir.join("current").join(APP_EXE);
    // 파일을 잠깐 다른 프로그램이 잡고 있는 것 같은 일시적인 실패를 견디도록 몇 번 다시 시도한다. 실패한 시도의 Setup 기록은 남겨 둔다.
    let mut installed = false;
    for attempt in 1..=3 {
        let _ = fs::remove_file(&setup_log);
        let result = std::process::Command::new(&setup).args(["-s", "-v", "--log"]).arg(&setup_log).arg("-t").arg(dir).current_dir(std::env::temp_dir()).status();
        installed = matches!(&result, Ok(status) if status.success()) && app.exists();
        if installed {
            break;
        }
        sys::log(&format!("velopack setup attempt {attempt} failed: {result:?}"));
        if let Ok(text) = fs::read_to_string(&setup_log) {
            let lines: Vec<&str> = text.lines().collect();
            for line in &lines[lines.len().saturating_sub(40)..] {
                sys::log(&format!("  setup: {line}"));
            }
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    let _ = sys::remove_file_retry(&setup);
    progress(93.0);

    progress(97.0);
    if !installed {
        // 설치하지 못했으면 옛 앱이 다시 쓸 수 있게, 방금 옮긴 항목과 치워 둔 옛 앱 파일을 제자리로 돌려놓는다.
        for name in &moved {
            let _ = rename_retry(&data.join(name), &dir.join(name));
        }
        restore_all(dir, &rollback, &stashed);
        let _ = fs::remove_dir(&rollback);
        sys::fail(dir, "velopack setup failed after 3 attempts");
        let _ = fs::remove_file(&setup_log);
        return Err("설치하지 못했습니다. 실행 중인 Cloudroom을 닫고 다시 시도해 주세요.".into());
    }
    // 옛 Tauri 앱이 WebView2 데이터를 두던 폴더는 더 쓰이지 않는다. (시험용 /nosystem 실행에서는 건드리지 않는다)
    if settings.system {
        let webview = sys::local_app_data().join(WEBVIEW_DATA_DIR);
        if webview.exists() {
            if let Err(error) = sys::remove_dir_retry(&webview) {
                sys::log(&format!("could not remove {}: {error}", webview.display()));
            }
        }
    }
    let _ = fs::remove_file(&setup_log);
    let _ = fs::remove_dir_all(&rollback);
    progress(100.0);
    sys::log("velopack install done");
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudroom-installer-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn user_data_moves_aside_and_back_but_the_app_files_stay() {
        let root = temp("roundtrip");
        let dir = root.join("Cloudroom");
        fs::create_dir_all(dir.join("cache/emoji")).unwrap();
        fs::write(dir.join("cache/emoji/a.png"), "png").unwrap();
        fs::write(dir.join("settings.json"), "{}").unwrap();
        fs::write(dir.join("cloudroom.exe"), "old").unwrap();
        fs::write(dir.join("uninstall.exe"), "old").unwrap();
        let backup = data_dir(&dir);
        let moved = move_entries(&dir, &backup, &is_app_file).unwrap();
        assert_eq!(moved.len(), 2);
        assert!(dir.join("cloudroom.exe").exists() && dir.join("uninstall.exe").exists());
        assert!(!dir.join("settings.json").exists() && !dir.join("cache").exists());
        assert!(backup.join("settings.json").exists() && backup.join("cache/emoji/a.png").exists());
        move_entries(&backup, &dir, &|_| false).unwrap();
        assert_eq!(fs::read_to_string(dir.join("cache/emoji/a.png")).unwrap(), "png");
        assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), "{}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_velopack_install_is_not_treated_as_user_data() {
        for name in ["Update.exe", "current", "packages", "Cloudroom.exe", "cloudroom.exe", "uninstall.exe"] {
            assert!(is_app_file(name), "{name}");
        }
        for name in ["settings.json", "cache", "logs"] {
            assert!(!is_app_file(name), "{name}");
        }
    }

    #[test]
    fn restoring_merges_folders_and_keeps_the_newer_of_two_files() {
        let root = temp("merge");
        let (dir, backup) = (root.join("a"), root.join("b"));
        fs::create_dir_all(dir.join("logs")).unwrap();
        fs::create_dir_all(backup.join("logs")).unwrap();
        fs::write(dir.join("logs/new.log"), "new").unwrap();
        fs::write(backup.join("logs/old.log"), "old").unwrap();
        fs::write(dir.join("settings.json"), "fresh").unwrap();
        fs::write(backup.join("settings.json"), "stale").unwrap();
        let hours_ago = |hours: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
        fs::File::options().write(true).open(dir.join("settings.json")).unwrap().set_modified(hours_ago(1)).unwrap();
        fs::File::options().write(true).open(backup.join("settings.json")).unwrap().set_modified(hours_ago(5)).unwrap();
        move_entries(&backup, &dir, &|_| false).unwrap();
        assert!(dir.join("logs/new.log").exists() && dir.join("logs/old.log").exists());
        assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), "fresh");
        assert_eq!(fs::read_to_string(dir.join("settings.json.old")).unwrap(), "stale");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_install_folder_is_emptied_and_everything_comes_back_after_a_failed_install() {
        let root = temp("stash");
        let (dir, rollback) = (root.join("Cloudroom"), root.join("Cloudroom.rollback"));
        fs::create_dir_all(dir.join("current")).unwrap();
        fs::write(dir.join("cloudroom.exe"), "old app").unwrap();
        fs::write(dir.join("uninstall.exe"), "old uninstaller").unwrap();
        fs::write(dir.join("current").join("cloudroom.exe"), "velopack app").unwrap();
        let stashed = stash_all(&dir, &rollback).unwrap();
        assert_eq!(stashed.len(), 3);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "the folder must be empty so Setup does not have to rename it");
        restore_all(&dir, &rollback, &stashed);
        assert_eq!(fs::read_to_string(dir.join("cloudroom.exe")).unwrap(), "old app");
        assert_eq!(fs::read_to_string(dir.join("uninstall.exe")).unwrap(), "old uninstaller");
        assert_eq!(fs::read_to_string(dir.join("current").join("cloudroom.exe")).unwrap(), "velopack app");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_file_replaces_an_older_one_in_the_destination() {
        let root = temp("newer");
        let (source, dest) = (root.join("s"), root.join("d"));
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(source.join("settings.json"), "live").unwrap();
        fs::write(dest.join("settings.json"), "stale").unwrap();
        let hours_ago = |hours: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
        fs::File::options().write(true).open(dest.join("settings.json")).unwrap().set_modified(hours_ago(5)).unwrap();
        move_entries(&source, &dest, &|_| false).unwrap();
        assert_eq!(fs::read_to_string(dest.join("settings.json")).unwrap(), "live");
        assert_eq!(fs::read_to_string(dest.join("settings.json.old")).unwrap(), "stale");
        assert!(!source.join("settings.json").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
