//! 프로필 이모지 그림. 색이 있는 SVG라서 아이콘(`ui::icon`)과 달리 그림으로 그린다.
//! 지금은 자원 폴더 옆의 assets 폴더에서 읽는다. 바이너리에 넣는 일은 남아 있다.
use crate::assets;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// 이모지가 없을 때 쓰는 기본 이모지 (DEFAULT_EMOJI, main.js L21).
pub const DEFAULT: &str = "1f4a7";
/// 찾는 순서 (emojiSrc, main.js L24).
const FOLDERS: [&str; 3] = ["emoji_system", "emoji_profile", "emoji_profile_custom"];
/// SVG를 그릴 크기(px). viewBox만 있으면 36px로 그려져 크게 보일 때 흐리다.
const RASTER: u32 = 144;

thread_local! {
    static CACHE: RefCell<HashMap<String, Option<Arc<Image>>>> = RefCell::default();
}

fn assets_dir() -> PathBuf {
    assets::resources_dir().join("../assets")
}

/// SVG 뿌리에 크기를 적어 크게 그리게 한다.
pub fn sized_svg(source: &str) -> String {
    source.replacen("<svg ", &format!("<svg width=\"{RASTER}\" height=\"{RASTER}\" "), 1)
}

/// id가 파일 이름으로만 쓰이게 한다.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn load(id: &str) -> Option<Arc<Image>> {
    if !valid_id(id) {
        return None;
    }
    let dir = assets_dir();
    for folder in FOLDERS {
        if let Ok(text) = std::fs::read_to_string(dir.join(folder).join(format!("{id}.svg"))) {
            return Some(Arc::new(Image::from_bytes(ImageFormat::Svg, sized_svg(&text).into_bytes())));
        }
        if let Ok(bytes) = std::fs::read(dir.join(folder).join(format!("{id}.png"))) {
            return Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
        }
    }
    None
}

/// 이모지 그림. 없는 id는 기본 이모지로 대신한다.
pub fn image(id: &str) -> Option<Arc<Image>> {
    let cached = |id: &str| CACHE.with(|c| c.borrow_mut().entry(id.to_owned()).or_insert_with(|| load(id)).clone());
    cached(id).or_else(|| cached(DEFAULT))
}

/// 한 변이 size(px)인 이모지 요소. 그림이 없으면 빈 자리만 차지한다.
pub fn emoji(id: &str, size: f32) -> AnyElement {
    match image(id) {
        Some(image) => img(image).flex_none().size(px(size)).into_any_element(),
        None => div().flex_none().size(px(size)).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{sized_svg, valid_id};

    #[core::prelude::v1::test]
    fn svg_root_gets_a_size_once() {
        let out = sized_svg(r#"<svg xmlns="x" viewBox="0 0 36 36"><svg x="1"/></svg>"#);
        assert!(out.starts_with(r#"<svg width="144" height="144" xmlns="x""#));
        assert_eq!(out.matches("width=").count(), 1);
    }

    #[core::prelude::v1::test]
    fn ids_cannot_leave_the_folder() {
        assert!(valid_id("1f4a7") && valid_id("01"));
        assert!(!valid_id("../x") && !valid_id("") && !valid_id("a/b"));
    }
}
