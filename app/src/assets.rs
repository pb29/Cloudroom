#![allow(dead_code)]
//! 자원 폴더 찾기와 소리 카탈로그, 패치노트, 소리 상태 변환.

use std::path::{Path, PathBuf};

use cloudroom_logic::changelog::{ChangelogEntry, load_changelog};
use cloudroom_logic::room::RoomState;
use cloudroom_logic::settings::Settings;
use cloudroom_logic::sounds::{self, AudioSettings, Category, build_sound_state};
use cloudroom_logic::startup::{self, PackSet};

/// 자원 폴더. 보통은 비어 있고, 그러면 실행 파일에 든 소리를 쓴다.
/// 소리를 고쳐 가며 들어 볼 때만 환경변수 `CLOUDROOM_RESOURCES`로 폴더(`sounds`가 든 곳)를 준다.
pub fn resources_dir() -> PathBuf {
    // core가 소리를 읽을 때 실행 파일에 든 것을 찾게 한다.
    cloudroom_core::shim::set_embedded_assets(crate::embedded::sound);
    std::env::var_os("CLOUDROOM_RESOURCES").map(PathBuf::from).unwrap_or_default()
}

// 폴더를 재귀로 훑어 (상대 경로, 파일 경로)를 모은다.
fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            out.push((rel, path));
        }
    }
    Ok(())
}

/// 실행 파일에 든 소리로 카탈로그를 만든다.
fn embedded_catalog() -> anyhow::Result<sounds::SoundCatalog> {
    let owned: Vec<(String, Option<&[u8]>)> = crate::embedded::SOUNDS
        .iter()
        .filter_map(|(rel, bytes)| {
            let name = rel.rsplit('/').next().unwrap_or("");
            let content = if name.eq_ignore_ascii_case("pack.json") { Some(*bytes) } else if rel.ends_with(".wav") { None } else { return None };
            Some((format!("sounds/{rel}"), content))
        })
        .collect();
    Ok(sounds::SoundCatalog::build(owned.iter().map(|(path, content)| (path.as_str(), *content)))?)
}

fn try_load_catalog(resources: &Path) -> anyhow::Result<sounds::SoundCatalog> {
    if resources.as_os_str().is_empty() {
        return embedded_catalog();
    }
    let root = resources.join("sounds");
    let mut files = Vec::new();
    walk(&root, &root, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut owned: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    for (rel, path) in files {
        let name = rel.rsplit('/').next().unwrap_or("");
        let content = if name.eq_ignore_ascii_case("pack.json") {
            Some(std::fs::read(&path)?)
        } else if rel.ends_with(".wav") {
            None
        } else {
            continue;
        };
        owned.push((format!("sounds/{rel}"), content));
    }
    let assets = owned.iter().map(|(path, content)| (path.as_str(), content.as_deref()));
    Ok(sounds::SoundCatalog::build(assets)?)
}

/// `<resources>/sounds`를 훑어 소리 카탈로그를 만든다. 실패하면 알리고 빈 카탈로그를 돌려준다.
pub fn load_sound_catalog(resources: &Path) -> sounds::SoundCatalog {
    try_load_catalog(resources).unwrap_or_else(|e| {
        eprintln!("소리 카탈로그를 읽지 못했습니다: {e}");
        sounds::SoundCatalog::default()
    })
}

/// 시작 순서가 쓰는 작은 카탈로그: 소리가 있는 팩 id와 기본 팩.
pub fn startup_catalog(catalog: &sounds::SoundCatalog) -> startup::SoundCatalog {
    let set = |category: Category| PackSet {
        valid: catalog.packs(category).iter().filter(|p| catalog.pack_has_audio(category, &p.id)).map(|p| p.id.clone()).collect(),
        default: catalog.default_pack(category),
    };
    startup::SoundCatalog { key: set(Category::Key), mouse: set(Category::Mouse), pen: set(Category::Pen) }
}

/// 내장 패치노트.
pub fn changelog() -> Vec<ChangelogEntry> {
    load_changelog(include_str!("../../client/changelog.yaml"))
}

/// 설정에서 소리에 쓰는 값만 뽑는다. 변환에 실패하면 기본값.
pub fn audio_settings(settings: &Settings) -> AudioSettings {
    let mut audio: AudioSettings = serde_json::to_value(settings).and_then(serde_json::from_value).unwrap_or_default();
    // 서버에 알리는 내 이모지. 게스트면 게스트용을 쓴다.
    audio.emoji = settings.emoji().to_owned();
    audio
}

/// 코어 소리 엔진에 넘길 카탈로그.
pub fn core_catalog(catalog: &sounds::SoundCatalog) -> Result<cloudroom_core::soundcore::CatalogInput, String> {
    let value = serde_json::to_value(&catalog.payload().catalog).map_err(|e| e.to_string())?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// 코어 소리 엔진에 넘길 상태.
pub fn core_sound_state(audio: &AudioSettings, room: &RoomState) -> Result<cloudroom_core::soundcore::SoundState, String> {
    let value = serde_json::to_value(&build_sound_state(audio, room).state).map_err(|e| e.to_string())?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real() -> sounds::SoundCatalog {
        load_sound_catalog(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/resources"))
    }

    #[test]
    fn real_resources_load() {
        let c = real();
        let defaults = (c.default_pack(Category::Key), c.default_pack(Category::Mouse), c.default_pack(Category::Pen));
        assert_eq!(defaults, ("plastic".into(), "plastic".into(), "paper".into()));
        let s = startup_catalog(&c);
        assert_eq!((s.key.default.as_str(), s.mouse.default.as_str(), s.pen.default.as_str()), ("plastic", "plastic", "paper"));
        assert_eq!(s.key.valid, ["plastic", "thocky", "walnut"]);
        assert_eq!(s.pen.valid, ["paper"]);
    }

    #[test]
    fn embedded_catalog_matches_the_folder() {
        let (disk, embedded) = (real(), load_sound_catalog(Path::new("")));
        assert_eq!(embedded.files().len(), disk.files().len());
        assert!(!embedded.files().is_empty());
        assert_eq!(embedded.default_pack(Category::Key), disk.default_pack(Category::Key));
        assert_eq!(embedded.notifications().len(), disk.notifications().len());
    }

    #[test]
    fn missing_resources_give_default() {
        assert!(load_sound_catalog(Path::new("/nonexistent/cloudroom")).files().is_empty());
    }

    #[test]
    fn changelog_not_empty() {
        assert!(!changelog().is_empty());
    }

    #[test]
    fn audio_settings_from_defaults() {
        let a = audio_settings(&Settings::default());
        assert_eq!(a.volume, 50.0);
        assert_eq!(a.keyboard_sound, "plastic");
    }

    #[test]
    fn core_round_trips() {
        let c = real();
        let input = core_catalog(&c).unwrap();
        assert_eq!(input.files.len(), c.files().len());
        assert_eq!(input.defaults.get("Key").map(String::as_str), Some("plastic"));
        let audio = audio_settings(&Settings::default());
        let state = core_sound_state(&audio, &RoomState::new()).unwrap();
        assert_eq!(state.volume, 50.0);
        assert_eq!(state.keyboard_sound, "plastic");
        assert_eq!(state.idle_minutes, 30);
    }
}
