//! Cloudroom GPUI 앱의 모듈 모음. 실행 파일과 예제가 함께 쓴다.
pub mod assets;
pub mod changelog;
pub mod chrome;
pub mod chat_icons;
pub mod embedded;
pub mod emoji;
pub mod emoji_picker;
pub mod font;
pub mod home;
pub mod host;
pub mod layers;
pub mod notices;
pub mod overlay;
pub mod prompt;
pub mod root;
pub mod session;
pub mod settings;
pub mod shadow;
pub mod shell;
pub mod sky;
pub mod svgpath;
pub mod theme;
pub mod ui;

use gpui::{AnyWindowHandle, App, AppContext, Entity, Render, Window, WindowOptions};

/// 창을 열고 뷰를 Base Root로 감싼다. `gpui_kit::open_window`를 그대로 재현한다.
///
/// 빌드 클로저는 앱의 내용 entity를 반환하고, 이 함수가 그것을 `gpui_base::Root`로 감싼 뒤
/// `(창 핸들, 내용 entity)` 튜플을 돌려 준다. 비동기 맥락에서는 `cx.update` 안에서 부른다.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    let mut built = None;
    let handle = cx.open_window_sync(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        cx.new(|cx| gpui_base::Root::new(view, window, cx))
    })?;
    Ok((handle.into(), built.expect("open_window_sync ran its build closure")))
}

#[cfg(test)]
mod tests {
    /// 다르면 업데이트한 앱이 같은 버전을 끝없이 다시 받는다.
    #[test]
    fn updates_compare_against_the_version_of_the_app() {
        assert_eq!(cloudroom_core::app_version(), env!("CARGO_PKG_VERSION"));
    }
}
