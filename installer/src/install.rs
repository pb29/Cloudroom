// 설치와 업데이트: 새 파일을 옆에 풀어 둔 뒤 바꿔치기하고, 실패하면 이전 파일로 되돌린다.
use crate::{
    payload::{self, Payload},
    sys::{self, APP_EXE, UNINSTALLER},
};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub struct Settings {
    /// 업데이트 모드: 앱이 끝나기를 기다려 준다. 일반 설치는 바로 닫는다.
    pub update: bool,
    /// 레지스트리(제어판 항목)와 시작 메뉴 바로 가기를 만든다. (시험용으로 끌 수 있다)
    pub system: bool,
}

pub fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..12 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => last = Err(error),
        }
        thread::sleep(Duration::from_millis(250));
    }
    last
}

pub fn run(exe: &Path, payload: &Payload, dir: &Path, settings: &Settings, progress: &mut dyn FnMut(f32)) -> Result<PathBuf, String> {
    if payload.meta.kind == "velopack" {
        return crate::velopack::run(exe, payload, dir, settings, progress);
    }
    let log = |message: String| sys::log(dir, &message);
    log(format!("install start: version={} dir={} update={}", payload.meta.version, dir.display(), settings.update));
    progress(1.0);
    fs::create_dir_all(dir).map_err(|e| format!("폴더를 만들지 못했습니다: {e}"))?;

    sys::stop_app(&dir.join(APP_EXE), if settings.update { Duration::from_secs(15) } else { Duration::ZERO });
    progress(5.0);

    let app = dir.join(APP_EXE);
    let new_app = dir.join(format!("{APP_EXE}.new"));
    let old_app = dir.join(format!("{APP_EXE}.bak"));
    let _ = sys::remove_file_retry(&new_app);
    let _ = sys::remove_file_retry(&old_app);

    let stub = payload::stub_bytes(exe, payload)?;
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
        sys::fail(dir, &format!("extract failed: {error}"));
        return Err("설치 파일이 손상되었습니다. 다시 받아 주세요.".into());
    }
    progress(91.0);

    // 이전 파일을 옆으로 치우고 새 파일을 제자리에 놓는다. 어느 단계에서든 실패하면 이전 파일로 되돌린다.
    let had_old = app.exists();
    let rollback = |reason: String| {
        let _ = fs::remove_file(&new_app);
        let _ = fs::remove_file(dir.join(format!("{UNINSTALLER}.new")));
        if had_old && !app.exists() {
            let _ = fs::rename(&old_app, &app);
        }
        sys::fail(dir, &format!("install failed, rolled back: {reason}"));
        "설치하지 못했습니다. 이전 버전은 그대로 유지됩니다.\n실행 중인 Cloudroom을 닫고 다시 시도해 주세요.".to_string()
    };
    if had_old {
        rename_retry(&app, &old_app).map_err(|e| rollback(format!("move old: {e}")))?;
    }
    if let Err(error) = rename_retry(&new_app, &app) {
        return Err(rollback(format!("place new: {error}")));
    }
    progress(94.0);

    let new_uninstaller = dir.join(format!("{UNINSTALLER}.new"));
    let write_uninstaller = fs::write(&new_uninstaller, &stub).map_err(|e| e.to_string()).and_then(|_| rename_retry(&new_uninstaller, &dir.join(UNINSTALLER)).map_err(|e| e.to_string()));
    if let Err(error) = write_uninstaller {
        // 새 앱을 되돌린다.
        let _ = fs::remove_file(&app);
        return Err(rollback(format!("write uninstaller: {error}")));
    }
    progress(97.0);

    if settings.system {
        let size_kb = ((payload.meta.raw_len + stub.len() as u64) / 1024).min(u32::MAX as u64) as u32;
        if let Err(error) = sys::register_uninstall(dir, &payload.meta.version, size_kb) {
            sys::fail(dir, &format!("register failed: {error}"));
        }
        if let Err(error) = sys::create_shortcut(&app) {
            sys::fail(dir, &format!("shortcut failed: {error}"));
        }
    }
    let _ = sys::remove_file_retry(&old_app);
    progress(100.0);
    log("install done".into());
    Ok(app)
}
