//! style.css의 테마 팔레트. 값은 cloudroom_logic::palette에서 가져와 GPUI 색으로 바꾼다.
use cloudroom_logic::palette::{self as pal, Palette};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeId { Cloudroom, Darkcloud, Pastel }

impl ThemeId {
    /// 설정 문자열("cloudroom" | "pastel" | "darkcloud")을 테마로. 모르는 값은 cloudroom.
    pub fn from_setting(s: &str) -> Self {
        match s { "pastel" => Self::Pastel, "darkcloud" => Self::Darkcloud, _ => Self::Cloudroom }
    }
    /// 설정과 시스템의 밝기에서 지금 쓸 테마를 고른다 (effectiveTheme, main.js L322).
    /// 시스템 연동을 켜면 라이트/다크 테마 중 하나를, 끄면 일반 테마를 쓴다. 고를 수 없는 값은 기본으로 돌린다.
    pub fn effective(settings: &cloudroom_logic::settings::Settings, system_dark: bool) -> Self {
        if !settings.system_theme {
            return Self::from_setting(&settings.theme);
        }
        if system_dark { Self::Darkcloud } else if settings.light_theme == "pastel" { Self::Pastel } else { Self::Cloudroom }
    }
    /// 설정 파일에 쓰는 이름.
    pub fn setting(self) -> &'static str {
        match self { Self::Cloudroom => "cloudroom", Self::Pastel => "pastel", Self::Darkcloud => "darkcloud" }
    }
    /// 설정 화면에 보이는 이름 (THEMES, main.js L315).
    pub fn name(self) -> &'static str {
        match self { Self::Cloudroom => "구름", Self::Pastel => "파스텔", Self::Darkcloud => "먹구름" }
    }
    fn logic(self) -> pal::Theme {
        match self { Self::Cloudroom => pal::Theme::Cloudroom, Self::Pastel => pal::Theme::Pastel, Self::Darkcloud => pal::Theme::Darkcloud }
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub id: ThemeId,
    /// 테마의 모든 색. 아래 필드에 없는 값은 `rgba`로 바꿔 쓴다.
    pub pal: Palette,
    pub sky: Rgba, pub surface: Rgba, pub on_accent: Rgba, pub droplet: Rgba, pub entry: Rgba,
    pub hl: Rgba, pub hl_text: Rgba, pub hl_text_soft: Rgba, pub hl_dark: Rgba,
    pub cloud_top: Rgba, pub cloud_base: Rgba, pub cloud_bottom: Rgba,
    /// 구름 그림자 색(rgb). 알파는 구름마다 따로 준다.
    pub cloud_shadow: Rgba,
    /// 인사말 글자색(다크는 hl-text-dark).
    pub greeting: Rgba,
    /// 코드 입력 안내와 아이콘의 대기 색.
    pub home_idle_fg: Rgba,
    /// 코드 입력 글자색.
    pub code_input: Rgba,
    /// 참가 버튼 호버 배경.
    pub enter_hover_bg: Rgba,
    /// 참가 버튼 호버 아이콘 색.
    pub enter_hover_fg: Rgba,
}

/// 팔레트의 0..255 채널을 GPUI의 0..1 채널로 바꾼다.
pub fn rgba(v: pal::Rgba) -> Rgba { Rgba { r: v.r / 255.0, g: v.g / 255.0, b: v.b / 255.0, a: v.a } }

impl Theme {
    pub fn get(id: ThemeId) -> Self {
        let p: Palette = pal::palette(id.logic());
        Self {
            id, pal: p, sky: rgba(p.sky), surface: rgba(p.surface), on_accent: rgba(p.on_accent), droplet: rgba(p.droplet), entry: rgba(p.entry),
            hl: rgba(p.hl), hl_text: rgba(p.hl_text), hl_text_soft: rgba(p.hl_text_soft), hl_dark: rgba(p.hl_dark),
            cloud_top: rgba(p.cloud_top), cloud_base: rgba(p.cloud_base), cloud_bottom: rgba(p.cloud_bottom),
            cloud_shadow: rgba(p.cloud_shadow_rgb), greeting: rgba(p.greeting_color), home_idle_fg: rgba(p.home_idle_fg),
            code_input: rgba(p.code_input_color), enter_hover_bg: rgba(p.enter_hover_bg), enter_hover_fg: rgba(p.enter_hover_fg),
        }
    }
}

/// 팔레트의 그림자를 GPUI 상자 그림자로 바꾼다. u는 길이에 곱할 배율이다.
/// GPUI의 blur_radius는 가우시안 sigma라서 CSS blur의 절반을 준다.
pub fn box_shadow(s: pal::Shadow, u: f32) -> BoxShadow {
    BoxShadow { color: rgba(s.color).into(), offset: point(px(s.dx * u), px(s.dy * u)), blur_radius: px(s.blur * u / 2.0), spread_radius: px(0.0), inset: false }
}
