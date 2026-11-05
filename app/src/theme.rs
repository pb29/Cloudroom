//! style.css의 :root 색상 변수에 해당하는 테마 팔레트.
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeId { Cloudroom, Darkcloud, Pastel }

#[derive(Clone, Copy)]
pub struct Theme {
    pub id: ThemeId,
    pub sky: Rgba, pub surface: Rgba, pub on_accent: Rgba, pub droplet: Rgba, pub entry: Rgba,
    pub hl: Rgba, pub hl_text: Rgba,
    pub cloud_top: Rgba, pub cloud_base: Rgba, pub cloud_bottom: Rgba,
    pub cloud_shadow: Rgba, pub cloud_shadow_alpha_scale: f32,
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba { Rgba { r: a.r * t + b.r * (1.0 - t), g: a.g * t + b.g * (1.0 - t), b: a.b * t + b.b * (1.0 - t), a: 1.0 } }

impl Theme {
    pub fn get(id: ThemeId) -> Self {
        match id {
            ThemeId::Cloudroom => Self::light(rgb(0x66ccff)),
            ThemeId::Pastel => Self::light(rgb(0xb1dafd)),
            ThemeId::Darkcloud => {
                let cloud = rgb(0x27374c);
                Self { id, sky: rgb(0x101925), surface: rgb(0x233145), on_accent: rgb(0xeef5fb), droplet: rgb(0x27374c), entry: rgb(0x344a63),
                    hl: rgb(0x4d7fab), hl_text: rgb(0xd0dfed), cloud_top: cloud, cloud_base: cloud, cloud_bottom: cloud,
                    cloud_shadow: rgb(0x000000), cloud_shadow_alpha_scale: 0.0 }
            }
        }
    }
    fn light(hl: Rgba) -> Self {
        Self { id: ThemeId::Cloudroom, sky: hl, surface: rgb(0xffffff), on_accent: rgb(0xffffff), droplet: rgb(0xffffff), entry: rgb(0xbbe1fd),
            hl, hl_text: hl, cloud_top: rgb(0xffffff), cloud_base: rgb(0xf3f9ff), cloud_bottom: rgb(0xeff8ff),
            cloud_shadow: rgb(0x4f7b99), cloud_shadow_alpha_scale: 1.0 }
    }
    pub fn hl_text_soft(&self) -> Rgba { mix(self.hl_text, rgb(0xffffff), 0.65) }
    pub fn hl_dark(&self) -> Rgba { mix(self.hl, rgb(0x3a9af0), 0.88) }
}
