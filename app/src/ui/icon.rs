//! 아이콘. 원본 클라이언트의 SVG를 그대로 넣고 GPUI의 svg 요소로 그린다. 색은 한 가지만 입힐 수 있다.
use gpui_kit::*;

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
            Self::Close => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36"><path d="M12 12 24 24M24 12 12 24" fill="none" stroke="black" stroke-width="4.4"/></svg>"#,
            Self::DropletX => r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 49"><path d="M12 25 24 37M24 25 12 37" fill="none" stroke="black" stroke-width="4.4"/></svg>"#,
        }
    }
}

/// 아이콘 요소. 크기는 px이고, viewBox와 같은 비율로 줘야 찌그러지지 않는다.
pub fn icon(icon: Icon, w: f32, h: f32, color: impl Into<Hsla>) -> Svg {
    svg().data(icon.source().as_bytes()).flex_none().w(px(w)).h(px(h)).text_color(color.into())
}

/// 설정 물방울 (.droplet, 35x49 상자). m은 호버 배율이고 x에 색을 주면 닫기 X를 겹쳐 그린다.
pub fn droplet(m: f32, body: Rgba, x: Option<Rgba>) -> Div {
    // viewBox 36x49를 폭 35에 맞추면 높이는 47.64가 되고, 상자 안에서 세로 가운데에 온다.
    let (w, h) = (35.0 * m, 35.0 * m * 49.0 / 36.0);
    let layer = |i: Icon, c: Rgba| div().absolute().inset_0().flex().items_center().justify_center().child(icon(i, w, h, c));
    div().relative().size_full().child(layer(Icon::Droplet, body)).children(x.map(|c| layer(Icon::DropletX, c)))
}

#[cfg(test)]
mod tests {
    use super::Icon;

    #[core::prelude::v1::test]
    fn sources_are_single_svg_documents() {
        for i in [Icon::Arrow, Icon::Search, Icon::Eye, Icon::EyeOff, Icon::Chevron, Icon::Droplet, Icon::DropletX, Icon::Close, Icon::Note] {
            let s = i.source();
            assert!(s.starts_with("<svg xmlns=") && s.ends_with("</svg>"), "{i:?}");
            assert_eq!(s.matches("<svg").count(), 1, "{i:?}");
        }
    }
}
