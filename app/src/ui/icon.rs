//! 아이콘. 원본 클라이언트의 SVG를 그대로 넣고 GPUI의 svg 요소로 그린다. 색은 한 가지만 입힐 수 있다.
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::style::{Layout, Unit};
use gpui::*;
use std::rc::Rc;

/// 아이콘 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// 오른쪽 화살표 (viewBox 44, 선 3). 참가와 다음 버튼.
    Arrow,
    /// 돋보기 (viewBox 44, 선 3.2).
    Search,
    /// 눈 (viewBox 24, 선 2).
    Eye,
    /// 사선이 그어진 눈.
    EyeOff,
    /// 드롭다운 화살표 (14x8, 선 2).
    Chevron,
    /// 설정 물방울 (viewBox 36x49).
    Droplet,
    /// 물방울 위의 닫기 X (viewBox 36x49, 선 4.4).
    DropletX,
    /// 닫기 X (viewBox 36, 선 4.4). 변경사항 창.
    Close,
    /// 채널 밸런스 손잡이의 음표 (viewBox 349.8x468, css L203).
    Note,
    /// 왼쪽 화살표 (viewBox 24, 선 3). 구름에서 떠나기.
    Leave,
    /// 오른쪽 화살표 (viewBox 24, 선 3). 채팅 보내기.
    Send,
    /// "진정하세요" 말풍선의 꼬리 (viewBox 36, main.js L1039).
    CalmTail,
    /// 스피커 (viewBox 24). 숫자는 오른쪽 물결의 수다 (speakerIconMarkup, main.js L871).
    Speaker0,
    Speaker1,
    Speaker2,
    Speaker3,
    /// 빗금이 그어진 스피커.
    SpeakerMuted,
}

/// 스피커 아이콘. group은 전체를, body는 몸통을 가로로 옮기는 양이고 extra는 물결이나 빗금이다 (main.js L853-869).
macro_rules! speaker_svg {
    ($group:literal, $body:literal, $extra:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g transform="translate("#, $group, r#" 0)"><g transform="translate("#, $body,
            r#" 0)"><path d="M2.6,9 H5.6 L10.3,5.1 C10.9,4.6 11.8,5 11.8,5.8 V18.2 C11.8,19 10.9,19.4 10.3,18.9 L5.6,15 H2.6 C2,15 1.5,14.5 1.5,13.9 V10.1 C1.5,9.5 2,9 2.6,9 Z"/></g>"#,
            r#"<g fill="none" stroke="black" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">"#, $extra, "</g></g></svg>"
        )
    };
}

macro_rules! stroke_svg {
    ($view:literal, $width:literal, $body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox=""#, $view,
            r#"" fill="none" stroke="black" stroke-width=""#, $width,
            r#"" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</svg>"
        )
    };
}

impl Icon {
    /// SVG 원문. main.js와 style.css에 있던 그대로다.
    fn source(self) -> &'static str {
        match self {
            Self::Arrow => stroke_svg!("0 0 44 44", "3", r#"<path d="M10 22h23M23 11l11 11-11 11"/>"#),
            Self::Search => stroke_svg!("0 0 44 44", "3.2", r#"<circle cx="19" cy="19" r="11"/><path d="M27.5 27.5 37 37"/>"#),
            Self::Eye => stroke_svg!("0 0 24 24", "2", r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>"#),
            Self::EyeOff => stroke_svg!("0 0 24 24", "2", r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/><path d="M4 4l16 16"/>"#),
            Self::Chevron => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 8"><path d="m1 1 6 6 6-6" fill="none" stroke="black" stroke-width="2"/></svg>"#,
            Self::Droplet => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 49"><path d="M18 1C13 10 2 20 2 31a16 16 0 0 0 32 0C34 20 23 10 18 1Z"/></svg>"#,
            Self::Note => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-9.8 0 349.8 468"><path fill-rule="evenodd" d="M305.1,287.000 C295.016,299.989 282.766,313.682 265.1,315.000 C251.730,316.122 255.120,296.759 263.000,289.000 C272.380,279.765 279.802,242.670 271.000,217.000 C262.198,191.330 230.460,157.326 192.1,149.1 L192.1,335.793 C193.345,336.601 193.706,337.398 194.028,338.222 C212.363,385.188 185.104,439.707 133.143,459.993 C81.182,480.278 24.195,458.649 5.859,411.683 C-12.477,364.717 14.782,310.198 66.744,289.913 C91.239,280.350 116.847,280.109 138.1,287.439 L138.1,8.1 C138.1,4.029 143.029,-0.000 148.000,-0.000 L192.1,1.1 C192.1,1.1 261.344,50.059 289.1,76.000 C325.180,107.847 333.327,134.014 339.000,166.000 C344.600,197.570 325.823,263.557 305.1,287.000 Z"/></svg>"#,
            Self::Leave => stroke_svg!("0 0 24 24", "3", r#"<path d="M19 12H5M11 6l-6 6 6 6"/>"#),
            Self::Send => stroke_svg!("0 0 24 24", "3", r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#),
            Self::CalmTail => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36"><path d="M0 0H32C28 10 27 22 31 34C17 27 15 18 10 12C7 6 3 3 0 0Z"/></svg>"#,
            Self::Speaker0 => speaker_svg!("3.05", "0", ""),
            Self::Speaker1 => speaker_svg!("3.05", "0", r#"<path d="M14.6,9.2 C15.6,10.9 15.6,13.1 14.6,14.8"/>"#),
            Self::Speaker2 => speaker_svg!("1.1", "0", r#"<path d="M14.6,9.2 C15.6,10.9 15.6,13.1 14.6,14.8"/><path d="M17.6,6.6 C19.8,9.9 19.8,14.1 17.6,17.4"/>"#),
            Self::Speaker3 => speaker_svg!("-1.4", "0", r#"<path d="M14.6,9.2 C15.6,10.9 15.6,13.1 14.6,14.8"/><path d="M17.6,6.6 C19.8,9.9 19.8,14.1 17.6,17.4"/><path d="M21.3,4.2 C24.3,8.8 24.3,15.2 21.3,19.8"/>"#),
            Self::SpeakerMuted => speaker_svg!("0", "2.5", r#"<path d="M5.7,4.6 L19.5,18.6"/>"#),
            Self::Close => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36"><path d="M12 12 24 24M24 12 12 24" fill="none" stroke="black" stroke-width="4.4"/></svg>"#,
            Self::DropletX => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 49"><path d="M12 25 24 37M24 25 12 37" fill="none" stroke="black" stroke-width="4.4"/></svg>"#,
        }
    }

    /// 스피커 음량(0~100)과 음소거 여부에 맞는 스피커 아이콘 (speakerLevelFor, main.js L859).
    pub fn speaker(volume: u8, muted: bool) -> Self {
        match (muted, volume) {
            (true, _) => Self::SpeakerMuted,
            (_, 0) => Self::Speaker0,
            (_, 1..=33) => Self::Speaker1,
            (_, 34..=66) => Self::Speaker2,
            _ => Self::Speaker3,
        }
    }
}

/// 아이콘 요소. 크기는 px이고, viewBox와 같은 비율로 줘야 찌그러지지 않는다.
pub fn icon(icon: Icon, w: f32, h: f32, color: impl Into<Hsla>) -> Svg {
    svg().data(icon.source().as_bytes()).flex_none().w(px(w)).h(px(h)).text_color(color.into())
}

/// 설정 물방울 (.droplet, 35x49 상자). m은 호버 배율이고 x에 색을 주면 닫기 X를 겹쳐 그린다.
fn droplet(m: f32, body: Rgba, x: Option<Rgba>) -> Div {
    // viewBox 36x49를 폭 35에 맞추면 높이는 47.64가 되고, 상자 안에서 세로 가운데에 온다.
    let (w, h) = (35.0 * m, 35.0 * m * 49.0 / 36.0);
    let layer = |i: Icon, c: Rgba| div().absolute().inset_0().centered().child(icon(i, w, h, c));
    div().relative().size_full().child(layer(Icon::Droplet, body)).children(x.map(|c| layer(Icon::DropletX, c)))
}

/// 화면 오른쪽 위의 물방울 버튼. 크기와 자리가 창 배율과 상관없이 같다. colors는 (몸통, 닫기 X)의 색.
pub fn droplet_button(colors: impl Fn(&Face) -> (Rgba, Option<Rgba>) + 'static, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) -> Entity<Button> {
    let face = Rc::new(move |f: &Face, _: &mut Window, _: &mut App| {
        let (body, x) = colors(f);
        droplet(f.u, body, x).into_any_element()
    });
    Button::entity(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), face, on_click, cx)
}

/// 물방울 버튼이 놓이는 자리.
pub fn droplet_corner() -> Div {
    div().absolute().right(px(18.0)).top(px(16.0 + crate::chrome::height()))
}

#[cfg(test)]
mod tests {
    use super::Icon;

    #[core::prelude::v1::test]
    fn speaker_follows_volume_and_mute() {
        assert_eq!(Icon::speaker(0, false), Icon::Speaker0);
        assert_eq!(Icon::speaker(33, false), Icon::Speaker1);
        assert_eq!(Icon::speaker(34, false), Icon::Speaker2);
        assert_eq!(Icon::speaker(66, false), Icon::Speaker2);
        assert_eq!(Icon::speaker(67, false), Icon::Speaker3);
        assert_eq!(Icon::speaker(80, true), Icon::SpeakerMuted);
    }

    #[core::prelude::v1::test]
    fn sources_are_single_svg_documents() {
        for i in [Icon::Arrow, Icon::Search, Icon::Eye, Icon::EyeOff, Icon::Chevron, Icon::Droplet, Icon::DropletX, Icon::Close, Icon::Note, Icon::Leave, Icon::Send, Icon::CalmTail, Icon::Speaker0, Icon::Speaker1, Icon::Speaker2, Icon::Speaker3, Icon::SpeakerMuted] {
            let s = i.source();
            assert!(s.starts_with("<svg xmlns=") && s.ends_with("</svg>"), "{i:?}");
            assert_eq!(s.matches("<svg").count(), 1, "{i:?}");
        }
    }
}
