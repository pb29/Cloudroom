// 제거: 앱 파일, 바로 가기, 제어판 항목, 옛 웹뷰 데이터(com.cloudroom.desktop)와 임시 캐시를 지운다.
// "설정 파일 삭제"를 고르면 데이터 폴더(설정, 캐시, 로그)와 로그인 토큰까지 모두 지운다.
use crate::{
    install,
    sys::{self, APP_EXE, UNINSTALLER},
};
use std::{fs, path::Path, time::Duration};

pub struct Settings {
    pub delete_settings: bool,
    /// 레지스트리와 바로 가기도 지운다. (시험용으로 끌 수 있다)
    pub system: bool,
}

pub fn run(dir: &Path, settings: &Settings, progress: &mut dyn FnMut(f32)) -> Result<(), String> {
    // 설치 폴더가 아닌 곳을 지우지 않도록 한 번 더 확인한다.
    let name = dir.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if !name.eq_ignore_ascii_case("Cloudroom") && settings.delete_settings {
        return Err("설치 폴더가 올바르지 않아 설정 파일은 지우지 않았습니다.".into());
    }
    sys::log(&format!("uninstall start: dir={} delete_settings={}", dir.display(), settings.delete_settings));
    progress(5.0);
    sys::stop_app(&dir.join(APP_EXE), Duration::ZERO);
    if settings.delete_settings && settings.system {
        sys::forget_login(&dir.join(APP_EXE));
    }
    progress(20.0);

    let mut problems = install::remove_velopack(dir);
    for file in [APP_EXE.to_string(), format!("{APP_EXE}.new"), format!("{APP_EXE}.bak"), UNINSTALLER.to_string(), format!("{UNINSTALLER}.new")] {
        if let Err(error) = sys::remove_file_retry(&dir.join(&file)) {
            problems.push(format!("{file}: {error}"));
        }
    }
    progress(40.0);

    if settings.system {
        sys::remove_shortcuts();
        sys::unregister(dir);
    }
    progress(50.0);

    // 옛 웹뷰 저장소와 업데이트 임시 파일
    let caches = if settings.system { vec![sys::local_app_data().join("com.cloudroom.desktop"), std::env::temp_dir().join("Cloudroom-update")] } else { Vec::new() };
    for path in caches {
        if let Err(error) = sys::remove_dir_retry(&path) {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    progress(75.0);

    if settings.delete_settings {
        // 데이터 폴더(설치 폴더 옆, 앱의 `app_data_dir`), 설치 폴더, 예전 버전이 쓰던 설정 위치
        let mut targets = vec![dir.with_file_name("CloudroomData"), dir.to_path_buf()];
        if let Some(roaming) = std::env::var_os("APPDATA").map(std::path::PathBuf::from).filter(|_| settings.system) {
            targets.push(roaming.join("Cloudroom"));
            targets.push(roaming.join("com.cloudroom.desktop"));
        }
        for path in targets {
            if let Err(error) = sys::remove_dir_retry(&path) {
                problems.push(format!("{}: {error}", path.display()));
            }
        }
    } else {
        // 설정 파일을 남기므로 폴더는 비어 있을 때만 지운다.
        let _ = fs::remove_dir(dir);
    }
    progress(100.0);
    if !problems.is_empty() {
        // 지우지 못한 것이 있으면 원인을 볼 수 있게 기록을 남긴다.
        let target = if dir.exists() { dir.to_path_buf() } else { std::env::temp_dir() };
        sys::fail(&target, &format!("uninstall leftovers: {}", problems.join(" | ")));
    }
    Ok(())
}
