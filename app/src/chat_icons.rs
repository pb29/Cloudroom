//! 채팅 알림에 붙일 이모지 그림(PNG)을 만들어 캐시 폴더에 둔다 (ensureChatIcons·emojiPng, main.js L1124-1163).
//! core는 알림을 띄울 때 이모지 id로 그 파일을 찾는다. 지워도 다음에 켤 때 다시 만든다.
use crate::emoji;
use resvg::{tiny_skia, usvg};

/// 그림 한 변의 크기(px).
pub const SIZE: u32 = 128;

/// SVG를 한 변이 size인 PNG로 그린다. 그림은 비율을 지키며 가운데에 놓인다.
pub fn svg_to_png(svg: &str, size: u32) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_str(&emoji::sized_svg(svg, size), &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = (size as f32 / width).min(size as f32 / height);
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate((size as f32 - width * scale) / 2.0, (size as f32 - height * scale) / 2.0);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

/// 아직 없는 알림 그림을 모두 만든다. 오래 걸릴 수 있어 화면 스레드 밖에서 부른다. 만든 개수를 돌려준다.
pub fn ensure() -> usize {
    let mut ids = emoji::picker_ids();
    ids.push(emoji::DEFAULT.to_owned());
    ids.sort();
    ids.dedup();
    let mut made = 0;
    for id in cloudroom_core::missing_chat_icons(ids) {
        if let Some(png) = emoji::svg_source(&id).and_then(|svg| svg_to_png(svg, SIZE)) {
            cloudroom_core::save_chat_icon(id, png);
            made += 1;
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::{svg_to_png, SIZE};
    use crate::emoji;

    fn decoded(png: &[u8]) -> image::RgbaImage {
        image::load_from_memory(png).expect("png").into_rgba8()
    }

    #[core::prelude::v1::test]
    fn every_picker_emoji_becomes_a_square_png() {
        let mut ids = emoji::picker_ids();
        ids.push(emoji::DEFAULT.to_owned());
        assert!(ids.len() > 100);
        for id in ids {
            let png = emoji::svg_source(&id).and_then(|svg| svg_to_png(svg, SIZE)).unwrap_or_else(|| panic!("{id}"));
            let image = decoded(&png);
            assert_eq!(image.dimensions(), (SIZE, SIZE), "{id}");
            // 무언가는 그려져 있어야 한다.
            assert!(image.pixels().any(|p| p.0[3] > 0), "{id}");
        }
    }

    #[core::prelude::v1::test]
    fn a_wide_drawing_is_centred() {
        let png = svg_to_png(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="20" height="10" fill="#f00"/></svg>"##, 40).unwrap();
        let image = decoded(&png);
        // 정사각형 뿌리에 맞춰 넣으면 위아래가 빈다.
        assert_eq!(image.get_pixel(20, 2).0[3], 0);
        assert_eq!(image.get_pixel(20, 20).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(20, 37).0[3], 0);
    }
}
