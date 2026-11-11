#![allow(dead_code)]
//! 한 번만 보여주는 안내의 기록을 파일에 남긴다.

use std::path::PathBuf;

use cloudroom_logic::startup::{Notice, Notices};

/// 본 안내 기록: 파일 경로, 저장된 이름 목록, 메모리 기록.
pub struct NoticeStore {
    path: PathBuf,
    keys: Vec<String>,
    notices: Notices,
}

impl NoticeStore {
    /// 기본 저장 위치: 설정 파일 옆의 `notices.json`.
    pub fn default_path() -> Option<PathBuf> {
        cloudroom_core::settings_path().ok().map(|p| p.with_file_name("notices.json"))
    }

    /// 파일에서 읽는다. 없거나 깨졌으면 빈 기록.
    pub fn load(path: PathBuf) -> Self {
        let keys: Vec<String> = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let notices = Notices::from_keys(keys.iter().map(String::as_str));
        Self { path, keys, notices }
    }

    /// 이미 본 안내인가.
    pub fn seen(&self, notice: Notice) -> bool {
        self.notices.seen(notice)
    }

    /// 본 것으로 기록하고 파일에 쓴다. 이미 봤으면 아무것도 하지 않는다.
    pub fn mark(&mut self, notice: Notice) {
        if self.notices.seen(notice) {
            return;
        }
        self.notices.mark(notice);
        self.keys.push(notice.key().to_string());
        self.save();
    }

    /// 안내에 답했다고 기록한다. 기본값 고정 안내를 지금 띄워야 하면 true.
    pub fn answered(&mut self, notice: Notice) -> bool {
        let show = self.notices.answered(notice);
        for n in [notice, Notice::PinTip] {
            if self.notices.seen(n) && !self.keys.iter().any(|k| k == n.key()) {
                self.keys.push(n.key().to_string());
            }
        }
        self.save();
        show
    }

    // 쓰기 실패는 알리기만 한다.
    fn save(&self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string(&self.keys).unwrap_or_else(|_| "[]".into());
        if let Err(e) = cloudroom_core::write_if_changed(&self.path, &text) {
            eprintln!("안내 기록을 저장하지 못했습니다: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudroom-notices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("sub").join("notices.json")
    }

    #[test]
    fn mark_persists() {
        let path = temp("mark");
        let mut store = NoticeStore::load(path.clone());
        assert!(!store.seen(Notice::Chat));
        store.mark(Notice::Chat);
        store.mark(Notice::Chat);
        let again = NoticeStore::load(path.clone());
        assert!(again.seen(Notice::Chat) && !again.seen(Notice::Public));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"["chat"]"#);
    }

    #[test]
    fn answered_persists_pin_tip() {
        let path = temp("answered");
        let mut store = NoticeStore::load(path.clone());
        assert!(store.answered(Notice::Public));
        assert!(!store.answered(Notice::Chat));
        let again = NoticeStore::load(path);
        assert!(again.seen(Notice::Public) && again.seen(Notice::Chat) && again.seen(Notice::PinTip));
    }

    #[test]
    fn unknown_and_garbage_ignored() {
        let path = temp("garbage");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"["public","nope"]"#).unwrap();
        let store = NoticeStore::load(path.clone());
        assert!(store.seen(Notice::Public) && !store.seen(Notice::Chat));
        std::fs::write(&path, "not json {").unwrap();
        let store = NoticeStore::load(path);
        assert!(!store.seen(Notice::Public));
    }
}
