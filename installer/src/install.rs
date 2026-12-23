// 설치와 업데이트: 새 파일을 옆에 풀어 둔 뒤 바꿔치기하고, 실패하면 이전 파일로 되돌린다.
use crate::{
    payload::{self, Payload},
    sys::{self, rename_retry, APP_EXE, UNINSTALLER},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Settings {
    /// 업데이트 모드: 앱이 끝나기를 기다려 준다. 일반 설치는 바로 닫는다.
    pub update: bool,
    /// 제어판 항목과 바로 가기, 옛 앱의 WebView2 데이터도 다룬다. (시험용으로 끌 수 있다)
    pub system: bool,
}

/// 지금 설치된 앱. 0.2.1까지는 Velopack이 `current` 안에 설치했다.
pub fn installed_app(dir: &Path) -> PathBuf {
    let velopack = dir.join("current").join(APP_EXE);
    if dir.join("Update.exe").exists() && velopack.exists() { velopack } else { dir.join(APP_EXE) }
}

/// Velopack이 남긴 파일을 모두 지운다. 지우지 못한 것이 있으면 그 이유들. (앱도 켤 때 한 번 더 지운다)
pub fn remove_velopack(dir: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    sys::stop_app(&dir.join("Update.exe"), Duration::ZERO);
    for path in [dir.join("Update.exe"), std::env::temp_dir().join("velopack_Cloudroom.log")] {
        if let Err(error) = sys::remove_file_retry(&path) {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    for path in [dir.join("current"), dir.join("packages")] {
        if let Err(error) = sys::remove_dir_retry(&path) {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    problems
}

pub fn run(exe: &Path, payload: &Payload, dir: &Path, settings: &Settings, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, String> {
    sys::log(&format!("install start: version={} dir={} update={}", payload.meta.version, dir.display(), settings.update));
    progress(1.0);
    fs::create_dir_all(dir).map_err(|e| format!("폴더를 만들지 못했습니다: {e}"))?;

    let app = dir.join(APP_EXE);
    let wait = if settings.update { Duration::from_secs(15) } else { Duration::ZERO };
    sys::stop_app(&installed_app(dir), wait);
    sys::stop_app(&app, wait);
    progress(5.0);

    let new_app = dir.join(format!("{APP_EXE}.new"));
    let old_app = dir.join(format!("{APP_EXE}.bak"));
    let new_uninstaller = dir.join(format!("{UNINSTALLER}.new"));
    // 지난번 되돌리기까지 멈췄다면 이전 앱이 .bak으로만 남아 있다.
    if !app.exists() && old_app.exists() {
        let _ = rename_retry(&old_app, &app);
    }
    let _ = sys::remove_file_retry(&new_app);
    let _ = sys::remove_file_retry(&old_app);

    let mut last = 0.0f32;
    let extracted = payload::extract(exe, payload, &new_app, &mut |ratio| {
        let percent = 5.0 + ratio * 85.0;
        if percent - last >= 1.0 {
            last = percent;
            progress(percent);
        }
    });
    if let Err(error) = extracted {
        let _ = fs::remove_file(&new_app);
        sys::log(&format!("extract failed: {error}"));
        return Err("설치 파일이 손상되었습니다. 다시 받아 주세요.".into());
    }
    progress(91.0);

    // 이전 파일을 옆으로 치우고 새 파일을 제자리에 놓는다. 어느 단계에서든 실패하면 이전 파일로 되돌린다.
    let had_old = app.exists();
    let place = || -> Result<u64, String> {
        let stub = payload::stub_bytes(exe, payload)?;
        fs::write(&new_uninstaller, &stub).map_err(|e| format!("write uninstaller: {e}"))?;
        if had_old {
            rename_retry(&app, &old_app).map_err(|e| format!("move old: {e}"))?;
        }
        rename_retry(&new_app, &app).map_err(|e| format!("place new: {e}"))?;
        rename_retry(&new_uninstaller, &dir.join(UNINSTALLER)).map_err(|e| format!("place uninstaller: {e}"))?;
        Ok(stub.len() as u64)
    };
    let stub_len = match place() {
        Ok(length) => length,
        Err(reason) => {
            if !had_old || old_app.exists() {
                let _ = sys::remove_file_retry(&app);
            }
            if had_old && old_app.exists() {
                let _ = rename_retry(&old_app, &app);
            }
            let _ = fs::remove_file(&new_app);
            let _ = fs::remove_file(&new_uninstaller);
            sys::log(&format!("install failed, rolled back: {reason}"));
            return Err("설치하지 못했습니다. 이전 버전은 그대로 유지됩니다.\n실행 중인 Cloudroom을 닫고 다시 시도해 주세요.".into());
        }
    };
    progress(94.0);

    // 여기부터는 새 앱이 이미 쓸 수 있는 상태이므로, 실패해도 기록만 남기고 이어 간다.
    let from_velopack = dir.join("Update.exe").exists() || dir.join("current").exists();
    let mut problems = remove_velopack(dir);
    if let Err(error) = sys::remove_file_retry(&old_app) {
        problems.push(format!("{}: {error}", old_app.display()));
    }
    progress(97.0);
    if settings.system {
        let size_kb = ((payload.meta.raw_len + stub_len) / 1024) as u32;
        if let Err(error) = sys::register_uninstall(dir, &payload.meta.version, size_kb) {
            problems.push(format!("register: {error}"));
        }
        problems.extend(sys::update_shortcuts(&app, !settings.update, from_velopack));
        // 옛 Tauri 앱의 WebView2 데이터는 더 쓰이지 않는다.
        if let Err(error) = sys::remove_dir_retry(&sys::local_app_data().join("com.cloudroom.desktop")) {
            problems.push(format!("webview data: {error}"));
        }
    }
    if !problems.is_empty() {
        sys::fail(dir, &format!("install leftovers: {}", problems.join(" | ")));
    }
    progress(100.0);
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `setup_bytes`(tools/package)와 같은 모양의 작은 설치 파일. 내용은 압축하지 않은 brotli 한 덩어리다.
    fn setup(path: &Path, app: &[u8]) -> Payload {
        use sha2::{Digest, Sha256};
        assert!(app.len() <= 1 << 16 && !app.is_empty());
        // brotli: 창 크기 16(비트 0), ISLAST=0, MNIBBLES=4, MLEN-1(16비트), ISUNCOMPRESSED=1, 바이트 맞춤, 내용, 마지막 빈 덩어리(0b11).
        let header = ((app.len() as u32 - 1) << 4) | (1 << 20);
        let mut packed = header.to_le_bytes()[..3].to_vec();
        packed.extend_from_slice(app);
        packed.push(3);
        let sha: String = Sha256::digest(app).iter().map(|b| format!("{b:02x}")).collect();
        let meta = format!(r#"{{"version":"9.9.9","raw_len":{},"sha256":"{sha}","payload_len":{}}}"#, app.len(), packed.len());
        let mut out = b"stub".to_vec();
        out.extend_from_slice(&packed);
        out.extend_from_slice(meta.as_bytes());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(b"CRSETUP1");
        fs::write(path, out).unwrap();
        payload::locate(path).unwrap()
    }

    fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("cloudroom-installer-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Cloudroom")).unwrap();
        root
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    const SETTINGS: Settings = Settings { update: true, system: false };

    #[test]
    fn a_velopack_install_is_replaced_and_every_velopack_file_is_removed() {
        let root = temp("velopack");
        let dir = root.join("Cloudroom");
        fs::create_dir_all(dir.join("current")).unwrap();
        fs::create_dir_all(dir.join("packages/VelopackTemp/velopack")).unwrap();
        for file in ["Cloudroom.exe", "Update.exe", "current/Cloudroom.exe", "current/sq.version", "packages/.betaId", "packages/Cloudroom-0.2.1-full.nupkg"] {
            fs::write(dir.join(file), "velopack").unwrap();
        }
        fs::write(dir.join("settings.json"), "{}").unwrap();
        assert_eq!(installed_app(&dir), dir.join("current").join(APP_EXE));
        let file = root.join("setup.exe");
        let payload = setup(&file, b"new app");
        assert_eq!(run(&file, &payload, &dir, &SETTINGS, &mut |_| {}).unwrap(), dir.join(APP_EXE));
        // 옛 버전이 설치 폴더에 두던 설정은 앱이 켜질 때 옮기므로 그대로 둔다.
        assert_eq!(names(&dir), ["Cloudroom.exe", "settings.json", "uninstall.exe"]);
        assert_eq!(fs::read(dir.join(APP_EXE)).unwrap(), b"new app");
        assert_eq!(fs::read(dir.join(UNINSTALLER)).unwrap(), b"stub");
        assert_eq!(installed_app(&dir), dir.join(APP_EXE));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_setup_leaves_the_velopack_install_alone() {
        let root = temp("damaged");
        let dir = root.join("Cloudroom");
        fs::create_dir_all(dir.join("current")).unwrap();
        for file in ["Cloudroom.exe", "Update.exe", "current/Cloudroom.exe"] {
            fs::write(dir.join(file), "velopack").unwrap();
        }
        let file = root.join("setup.exe");
        let mut payload = setup(&file, b"new app");
        payload.meta.sha256 = "0".repeat(64);
        assert!(run(&file, &payload, &dir, &SETTINGS, &mut |_| {}).is_err());
        assert_eq!(names(&dir), ["Cloudroom.exe", "Update.exe", "current"]);
        assert_eq!(installed_app(&dir), dir.join("current").join(APP_EXE));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_locked_app_is_kept_and_nothing_new_is_left_behind() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = temp("locked");
        let dir = root.join("Cloudroom");
        fs::write(dir.join(APP_EXE), "old app").unwrap();
        let file = root.join("setup.exe");
        let payload = setup(&file, b"new app");
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join(APP_EXE)).unwrap();
        assert!(run(&file, &payload, &dir, &SETTINGS, &mut |_| {}).is_err());
        drop(lock);
        assert_eq!(names(&dir), ["Cloudroom.exe"]);
        assert_eq!(fs::read(dir.join(APP_EXE)).unwrap(), b"old app");
        // 잠금이 풀리면 그대로 다시 설치된다.
        run(&file, &payload, &dir, &SETTINGS, &mut |_| {}).unwrap();
        assert_eq!(names(&dir), ["Cloudroom.exe", "uninstall.exe"]);
        let _ = fs::remove_dir_all(&root);
    }
}
