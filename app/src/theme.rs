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
    fn logic(self) -> pal::Theme {
        match self { Self::Cloudroom => pal::Theme::Cloudroom, Self::Pastel => pal::Theme::Pastel, Self::Darkcloud => pal::Theme::Darkcloud }
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub id: ThemeId,
    pub sky: Rgba, pub surface: Rgba, pub on_accent: Rgba, pub droplet: Rgba, pub entry: Rgba,
    pub hl: Rgba, pub hl_text: Rgba, pub hl_text_soft: Rgba, pub hl_dark: Rgba,
    pub cloud_top: Rgba, pub cloud_base: Rgba, pub cloud_bottom: Rgba,
    /// 구름 그림자 색(rgb). 알파는 구름마다 따로 준다.
    pub cloud_shadow: Rgba,
    /// 인사말 글자색(다크는 hl-text-dark).
    pub greeting: Rgba,
    /// 코드 입력 안내와 아이콘의 대기 색.
    pub home_idle_fg: Rgba,
}

/// 팔레트의 0..255 채널을 GPUI의 0..1 채널로 바꾼다.
fn c(v: pal::Rgba) -> Rgba { Rgba { r: v.r / 255.0, g: v.g / 255.0, b: v.b / 255.0, a: v.a } }

impl Theme {
    pub fn get(id: ThemeId) -> Self {
        let p: Palette = pal::palette(id.logic());
        Self {
            id, sky: c(p.sky), surface: c(p.surface), on_accent: c(p.on_accent), droplet: c(p.droplet), entry: c(p.entry),
            hl: c(p.hl), hl_text: c(p.hl_text), hl_text_soft: c(p.hl_text_soft), hl_dark: c(p.hl_dark),
            cloud_top: c(p.cloud_top), cloud_base: c(p.cloud_base), cloud_bottom: c(p.cloud_bottom),
            cloud_shadow: c(p.cloud_shadow_rgb), greeting: c(p.greeting_color), home_idle_fg: c(p.home_idle_fg),
        }
    }
}
