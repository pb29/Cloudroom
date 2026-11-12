//! 글꼴 순서. style.css의 `"Apple SD Gothic Neo", "Pretendard", "Pretendard Variable", "NanumBarunGothic", "Malgun Gothic", sans-serif`에 해당한다.
//!
//! GPUI의 `font_family`는 설치된 글꼴 이름 하나만 받고 CSS처럼 목록을 차례로 시도하지 않는다.
//! 그래서 시작할 때 설치된 글꼴을 조회해서, 목록에서 설치된 첫 글꼴을 기본 글꼴로 삼고
//! 나머지 설치된 글꼴을 글자 단위 대체 글꼴(fallbacks)로 붙인다. 아무것도 없으면 시스템 UI 글꼴(sans-serif)이다.
use gpui_kit::*;
use std::sync::OnceLock;

/// 우선순위 순서. 앞의 글꼴에 없는 글자는 뒤의 글꼴에서 찾는다.
pub const STACK: &[&str] = &["Apple SD Gothic Neo", "Pretendard", "Pretendard Variable", "NanumBarunGothic", "Malgun Gothic"];

/// CSS의 마지막 `sans-serif`에 해당하는 시스템 UI 글꼴.
const SANS_SERIF: &str = ".SystemUIFont";

static FONT: OnceLock<Font> = OnceLock::new();

/// 설치된 글꼴 이름들에서 쓸 글꼴을 고른다. 대소문자는 구분하지 않는다.
pub fn resolve(installed: &[String]) -> Font {
    let found: Vec<String> = STACK
        .iter()
        .filter_map(|wanted| installed.iter().find(|name| name.eq_ignore_ascii_case(wanted)).cloned())
        .collect();
    match found.split_first() {
        Some((first, rest)) => Font {
            family: first.clone().into(),
            fallbacks: (!rest.is_empty()).then(|| FontFallbacks::from_fonts(rest.to_vec())),
            ..Font::default()
        },
        None => Font { family: SANS_SERIF.into(), ..Font::default() },
    }
}

/// 설치된 글꼴을 조회해 글꼴 순서를 정한다. 창을 열기 전에 한 번 부른다.
pub fn init(cx: &App) {
    let _ = FONT.set(resolve(&cx.text_system().all_font_names()));
}

/// 앱이 쓰는 글꼴. `init` 전에는 시스템 UI 글꼴이다.
pub fn font() -> Font {
    FONT.get().cloned().unwrap_or_else(|| resolve(&[]))
}

/// 요소에 앱 글꼴(기본 글꼴과 대체 글꼴)을 정한다. 굵기와 기울임은 건드리지 않는다.
pub trait AppFont: Styled + Sized {
    fn app_font(mut self) -> Self {
        let font = font();
        let style = self.text_style();
        style.font_family = Some(font.family);
        style.font_fallbacks = font.fallbacks;
        self
    }
}

impl<T: Styled> AppFont for T {}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[core::prelude::v1::test]
    fn first_installed_is_primary_and_the_rest_are_fallbacks() {
        let font = resolve(&names(&["Arial", "Malgun Gothic", "pretendard", "Pretendard Variable"]));
        assert_eq!(font.family.as_ref(), "pretendard");
        assert_eq!(font.fallbacks.unwrap().fallback_list(), ["Pretendard Variable", "Malgun Gothic"]);
    }

    #[core::prelude::v1::test]
    fn apple_font_wins_over_pretendard() {
        let font = resolve(&names(&["Pretendard", "Apple SD Gothic Neo"]));
        assert_eq!(font.family.as_ref(), "Apple SD Gothic Neo");
        assert_eq!(font.fallbacks.unwrap().fallback_list(), ["Pretendard"]);
    }

    #[core::prelude::v1::test]
    fn a_single_installed_font_has_no_fallbacks() {
        let font = resolve(&names(&["Malgun Gothic"]));
        assert_eq!(font.family.as_ref(), "Malgun Gothic");
        assert!(font.fallbacks.is_none());
    }

    #[core::prelude::v1::test]
    fn none_installed_uses_the_system_ui_font() {
        let font = resolve(&names(&["Arial"]));
        assert_eq!(font.family.as_ref(), ".SystemUIFont");
        assert!(font.fallbacks.is_none());
    }
}
