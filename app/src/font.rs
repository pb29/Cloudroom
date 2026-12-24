//! 글꼴 순서. style.css의 `"Apple SD Gothic Neo", "Pretendard", "Pretendard Variable", "NanumBarunGothic", "Malgun Gothic", sans-serif`에 해당한다.
//!
//! GPUI의 `font_family`는 설치된 글꼴 이름 하나만 받고 CSS처럼 목록을 차례로 시도하지 않는다.
//! 그래서 시작할 때 설치된 글꼴을 조회해서, 목록에서 설치된 첫 글꼴을 기본 글꼴로 삼고
//! 나머지 설치된 글꼴을 글자 단위 대체 글꼴(fallbacks)로 붙인다. 아무것도 없으면 시스템 UI 글꼴(sans-serif)이다.
use gpui::*;
use std::sync::{OnceLock, RwLock};

/// 우선순위 순서. 앞의 글꼴에 없는 글자는 뒤의 글꼴에서 찾는다.
const STACK: &[&str] = &["Apple SD Gothic Neo", "Apple SD 산돌고딕 Neo", "Pretendard", "Pretendard Variable", "NanumBarunGothic", "나눔바른고딕", "Malgun Gothic",
    // 배포판 대부분에 있는 글꼴. 이름을 적지 않으면 한글이 일본어판 모양으로 나올 수 있다.
    #[cfg(target_os = "linux")] "NanumGothic", #[cfg(target_os = "linux")] "Noto Sans CJK KR", #[cfg(target_os = "linux")] "Noto Sans KR"];

/// 설정에서 고를 수 있는 글꼴. 순서가 곧 기본 우선순위이다. 맑은 고딕은 대체 글꼴로만 쓰고 고르지는 않는다.
pub struct Choice {
    /// 설정 파일에 저장되는 값.
    pub id: &'static str,
    /// 목록에 보이는 이름.
    pub label: &'static str,
    /// 이 선택에 속한 설치 글꼴 이름들. (프리텐다드는 두 가지를 하나로 묶는다)
    pub families: &'static [&'static str],
}

pub const CHOICES: &[Choice] = &[
    Choice { id: "apple", label: "Apple 산돌고딕 Neo", families: &["Apple SD Gothic Neo", "Apple SD 산돌고딕 Neo"] },
    Choice { id: "pretendard", label: "프리텐다드", families: &["Pretendard", "Pretendard Variable"] },
    Choice { id: "nanum", label: "나눔바른고딕", families: &["NanumBarunGothic", "나눔바른고딕"] },
];

/// CSS의 마지막 `sans-serif`에 해당하는 시스템 UI 글꼴.
const SANS_SERIF: &str = ".SystemUIFont";

/// 산돌고딕 Neo는 글꼴에 적힌 여백 때문에 글자가 줄 가운데보다 위에 놓인다. 프리텐다드와 같은 높이가 되게 글자 크기의 이만큼 내린다.
const APPLE_SHIFT: f32 = 0.07;

static FONT: RwLock<Option<Font>> = RwLock::new(None);
static INSTALLED: OnceLock<Vec<String>> = OnceLock::new();

fn has(installed: &[String], wanted: &str) -> Option<String> {
    installed.iter().find(|name| name.eq_ignore_ascii_case(wanted)).cloned()
}

/// 이 선택의 글꼴이 하나라도 설치되어 있는가.
pub fn is_installed(choice: &Choice, installed: &[String]) -> bool {
    choice.families.iter().any(|family| has(installed, family).is_some())
}

/// 목록에서 고른 것으로 칠 값. 저장된 값이 설치되어 있으면 그것, 아니면(바꾼 적이 없거나 지워진 글꼴) 설치된 첫 글꼴이다.
pub fn effective_choice(saved: Option<&str>, installed: &[String]) -> Option<&'static str> {
    let wanted = saved.and_then(|id| CHOICES.iter().find(|c| c.id == id)).filter(|c| is_installed(c, installed));
    wanted.or_else(|| CHOICES.iter().find(|c| is_installed(c, installed))).map(|c| c.id)
}

/// 설치된 글꼴 이름들과 고른 값에서 쓸 글꼴을 정한다. 대소문자는 구분하지 않는다.
/// 고른 글꼴이 맨 앞이고, 나머지 설치된 글꼴은 기본 순서대로 대체 글꼴이 된다.
pub fn resolve(installed: &[String], saved: Option<&str>) -> Font {
    let primary = effective_choice(saved, installed).and_then(|id| CHOICES.iter().find(|c| c.id == id)).map_or(&[][..], |c| c.families);
    let found: Vec<String> = primary.iter().chain(STACK.iter().filter(|name| !primary.contains(name))).filter_map(|wanted| has(installed, wanted)).collect();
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
    let _ = INSTALLED.set(cx.text_system().all_font_names());
    for family in CHOICES[0].families {
        cx.text_system().set_baseline_shift(*family, APPLE_SHIFT);
    }
    apply(None);
}

/// 설치된 글꼴 이름들. `init` 전에는 비어 있다.
pub fn installed() -> &'static [String] {
    INSTALLED.get().map_or(&[], Vec::as_slice)
}

/// 저장된 글꼴 선택을 반영한다.
pub fn apply(saved: Option<&str>) {
    let next = resolve(installed(), saved);
    let mut slot = FONT.write().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref() != Some(&next) {
        *slot = Some(next);
    }
}

/// 앱이 쓰는 글꼴. `init` 전에는 시스템 UI 글꼴이다.
pub fn font() -> Font {
    FONT.read().ok().and_then(|slot| slot.clone()).unwrap_or_else(|| resolve(&[], None))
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
        let font = resolve(&names(&["Arial", "Malgun Gothic", "pretendard", "Pretendard Variable"]), None);
        assert_eq!(font.family.as_ref(), "pretendard");
        assert_eq!(font.fallbacks.unwrap().fallback_list(), ["Pretendard Variable", "Malgun Gothic"]);
    }

    #[core::prelude::v1::test]
    fn apple_font_wins_over_pretendard_when_nothing_was_chosen() {
        let font = resolve(&names(&["Pretendard", "Apple SD Gothic Neo"]), None);
        assert_eq!(font.family.as_ref(), "Apple SD Gothic Neo");
        assert_eq!(font.fallbacks.unwrap().fallback_list(), ["Pretendard"]);
    }

    #[core::prelude::v1::test]
    fn a_chosen_font_goes_first() {
        let font = resolve(&names(&["Pretendard", "NanumBarunGothic", "Malgun Gothic"]), Some("nanum"));
        assert_eq!(font.family.as_ref(), "NanumBarunGothic");
        assert_eq!(font.fallbacks.unwrap().fallback_list(), ["Pretendard", "Malgun Gothic"]);
    }

    #[core::prelude::v1::test]
    fn a_chosen_font_that_is_gone_falls_back_to_the_default_order() {
        let installed = names(&["Pretendard", "Malgun Gothic"]);
        assert_eq!(effective_choice(Some("nanum"), &installed), Some("pretendard"));
        assert_eq!(effective_choice(None, &installed), Some("pretendard"));
        assert_eq!(effective_choice(Some("pretendard"), &installed), Some("pretendard"));
        assert_eq!(effective_choice(None, &names(&["Malgun Gothic"])), None);
    }

    #[core::prelude::v1::test]
    fn pretendard_counts_as_installed_with_either_name() {
        assert!(is_installed(&CHOICES[1], &names(&["Pretendard Variable"])));
        assert!(!is_installed(&CHOICES[1], &names(&["Arial"])));
    }

    #[core::prelude::v1::test]
    fn a_single_installed_font_has_no_fallbacks() {
        let font = resolve(&names(&["Malgun Gothic"]), None);
        assert_eq!(font.family.as_ref(), "Malgun Gothic");
        assert!(font.fallbacks.is_none());
    }

    #[core::prelude::v1::test]
    fn none_installed_uses_the_system_ui_font() {
        let font = resolve(&names(&["Arial"]), None);
        assert_eq!(font.family.as_ref(), ".SystemUIFont");
        assert!(font.fallbacks.is_none());
    }
}
