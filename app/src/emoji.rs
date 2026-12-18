//! 프로필 이모지 그림. 색이 있는 SVG라서 아이콘(`ui::icon`)과 달리 그림으로 그린다.
//! 그림 파일은 실행 파일에 들어 있다 (`embedded`).
use crate::embedded;
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// 이모지가 없을 때 쓰는 기본 이모지 (DEFAULT_EMOJI, main.js L21).
pub const DEFAULT: &str = "1f4a7";
/// 찾는 순서 (emojiSrc, main.js L24).
const FOLDERS: [&str; 3] = ["emoji_system", "emoji_profile", "emoji_profile_custom"];
/// 그림을 화면 크기의 몇 배로 그릴지. 2배면 화면에서 줄어드는 폭이 2배 이하(배율이 1이면 정확히 2배)라 가장자리가 계단지지 않고 부드럽다.
/// 144px 한 장을 25px로 줄이던 때처럼 3배 넘게 줄이면 거칠어진다.
const OVERSAMPLE: f32 = 2.0;
/// 그리는 크기를 이 값의 배수로 맞춘다. 채팅 확대 비율이 연속으로 바뀌어도 캐시가 늘지 않게 한다.
const RASTER_STEP: u32 = 8;
const RASTER_MIN: u32 = 16;

/// 한 변이 size(px)로 보일 이모지를 그릴 크기.
fn raster_for(size: f32) -> u32 {
    let wanted = (size * OVERSAMPLE).ceil().max(1.0) as u32;
    (wanted.div_ceil(RASTER_STEP) * RASTER_STEP).max(RASTER_MIN)
}

/// 이름과 래스터 크기로 찾는 이모지 그림 캐시.
type EmojiCache = HashMap<(String, u32), Option<Arc<Image>>>;

thread_local! {
    static CACHE: RefCell<EmojiCache> = RefCell::default();
}

/// 태그 안에서 `name="..."` 또는 `name='...'` 속성을 지운다. `stroke-width`처럼 이름이 이어진 것은 건드리지 않는다.
fn without_attr(tag: &str, name: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let before = &rest[..at];
        let after = &rest[at + name.len()..];
        let quote = after.strip_prefix('=').and_then(|v| v.chars().next()).filter(|q| *q == '"' || *q == '\'');
        let end = quote.and_then(|q| after[2..].find(q).map(|n| n + 3));
        match (before.ends_with(char::is_whitespace), end) {
            (true, Some(end)) => {
                out.push_str(before.trim_end());
                rest = &after[end..];
            }
            _ => {
                out.push_str(&rest[..at + name.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// SVG 뿌리에 크기를 적어 크게 그리게 한다. 직접 만든 이모지처럼 크기가 이미 적힌 것은 그 값을 지우고 맞춘다 (emojiPng, main.js L1128).
pub fn sized_svg(source: &str, raster: u32) -> String {
    let Some(start) = source.find("<svg") else { return source.to_owned() };
    let Some(len) = source[start..].find('>') else { return source.to_owned() };
    let tag = without_attr(&without_attr(&source[start + 4..start + len], "width"), "height");
    format!("{}<svg width=\"{raster}\" height=\"{raster}\"{tag}{}", &source[..start], &source[start + len..])
}

/// 폴더 하나에서 이모지의 파일을 찾는다.
fn file(folder: &str, id: &str, ext: &str) -> Option<&'static [u8]> {
    embedded::find(embedded::emoji_folder(folder), &format!("{id}.{ext}"))
}

/// 이모지의 SVG 원본. 알림 아이콘을 만들 때 쓴다.
pub fn svg_source(id: &str) -> Option<&'static str> {
    if !valid_id(id) {
        return None;
    }
    FOLDERS.iter().find_map(|folder| file(folder, id, "svg")).and_then(|bytes| std::str::from_utf8(bytes).ok())
}

/// id가 파일 이름으로만 쓰이게 한다.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn load(id: &str, raster: u32) -> Option<Arc<Image>> {
    if !valid_id(id) {
        return None;
    }
    for folder in FOLDERS {
        if let Some(text) = file(folder, id, "svg").and_then(|bytes| std::str::from_utf8(bytes).ok()) {
            // SVG는 필요한 크기로 바로 그린다. 확대·축소 없이 벡터에서 곱게 그려진다.
            let png = crate::chat_icons::svg_to_png(text, raster)?;
            return Some(Arc::new(Image::from_bytes(ImageFormat::PNG, png)));
        }
        if let Some(bytes) = file(folder, id, "png") {
            return Some(Arc::new(Image::from_bytes(ImageFormat::PNG, shrunk_png(bytes, raster))));
        }
    }
    None
}

/// 그림이 필요한 크기보다 크면 부드러운 필터로 줄인다. 이미 작거나 읽지 못하면 그대로 쓴다.
fn shrunk_png(bytes: &[u8], raster: u32) -> Vec<u8> {
    let Ok(decoded) = image::load_from_memory(bytes) else { return bytes.to_vec() };
    if decoded.width() <= raster && decoded.height() <= raster {
        return bytes.to_vec();
    }
    let small = decoded.resize(raster, raster, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    match small.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png) {
        Ok(()) => out,
        Err(_) => bytes.to_vec(),
    }
}

/// 이모지 그림. 없는 id는 기본 이모지로 대신한다.
fn image(id: &str, raster: u32) -> Option<Arc<Image>> {
    let cached = |id: &str| CACHE.with(|c| c.borrow_mut().entry((id.to_owned(), raster)).or_insert_with(|| load(id, raster)).clone());
    cached(id).or_else(|| cached(DEFAULT))
}

/// 폴더에 있는 이모지 id를 이름순으로.
fn folder_ids(folder: &str) -> Vec<String> {
    let mut ids: Vec<String> = embedded::emoji_folder(folder)
        .iter()
        .filter_map(|(name, _)| name.rsplit_once('.').map(|(stem, _)| stem))
        .filter(|stem| valid_id(stem))
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// 고르는 창의 순서: 프로필 이모지 다음에 직접 만든 이모지 (emojiIds, main.js L23).
fn picker_order(mut ids: Vec<String>, mut custom: Vec<String>) -> Vec<String> {
    custom.retain(|id| !ids.contains(id));
    ids.append(&mut custom);
    ids
}

/// 고르는 창에 나오는 이모지 id.
pub fn picker_ids() -> Vec<String> {
    picker_order(folder_ids("emoji_profile"), folder_ids("emoji_profile_custom"))
}

/// 한 변이 size(px)인 이모지 요소. 그림이 없으면 빈 자리만 차지한다.
pub fn emoji(id: &str, size: f32) -> AnyElement {
    emoji_styled(id, size, false, 1.0)
}

/// 흑백이나 반투명으로 그리는 이모지 (음소거한 구름의 멤버, 오프라인 멤버).
pub fn emoji_styled(id: &str, size: f32, grayscale: bool, opacity: f32) -> AnyElement {
    match image(id, raster_for(size)) {
        Some(image) => img(image).flex_none().size(px(size)).grayscale(grayscale).opacity(opacity).into_any_element(),
        None => div().flex_none().size(px(size)).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{picker_order, raster_for, sized_svg, valid_id};

    #[core::prelude::v1::test]
    fn emoji_are_drawn_at_about_twice_their_size_in_steps() {
        assert_eq!(raster_for(25.0), 56);
        assert_eq!(raster_for(24.0), 48);
        assert_eq!(raster_for(1.0), 16);
        // 크기가 조금씩 달라도 그림 종류는 많이 늘지 않는다.
        let kinds: std::collections::HashSet<u32> = (0..10).map(|i| raster_for(24.0 + i as f32 * 0.1)).collect();
        assert!(kinds.len() <= 2, "{kinds:?}");
    }

    #[core::prelude::v1::test]
    fn svg_root_gets_a_size_once() {
        let out = sized_svg(r#"<svg xmlns="x" viewBox="0 0 36 36"><svg x="1"/></svg>"#, 144);
        assert!(out.starts_with(r#"<svg width="144" height="144" xmlns="x""#));
        assert_eq!(out.matches("width=").count(), 1);
    }

    #[core::prelude::v1::test]
    fn an_existing_size_is_replaced() {
        let out = sized_svg("<?xml version=\"1.0\"?>\n<svg xmlns=\"x\" width=\"1024\" height='1024' viewBox=\"0 0 4 4\" stroke-width=\"2\"><rect width=\"1\"/></svg>", 96);
        assert_eq!(out, "<?xml version=\"1.0\"?>\n<svg width=\"96\" height=\"96\" xmlns=\"x\" viewBox=\"0 0 4 4\" stroke-width=\"2\"><rect width=\"1\"/></svg>");
    }

    #[core::prelude::v1::test]
    fn every_embedded_emoji_gets_exactly_one_size() {
        for folder in super::FOLDERS {
            for (name, bytes) in crate::embedded::emoji_folder(folder).iter().filter(|(name, _)| name.ends_with(".svg")) {
                let out = sized_svg(std::str::from_utf8(bytes).unwrap(), 96);
                let tag = &out[out.find("<svg").unwrap()..];
                let tag = &tag[..tag.find('>').unwrap()];
                assert_eq!(tag.matches(" width=").count(), 1, "{folder}/{name}");
                assert_eq!(tag.matches(" height=").count(), 1, "{folder}/{name}");
            }
        }
    }

    #[core::prelude::v1::test]
    fn custom_emoji_come_last_without_repeats() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(picker_order(ids(&["1f400", "1f401"]), ids(&["01", "1f400"])), ids(&["1f400", "1f401", "01"]));
    }

    #[core::prelude::v1::test]
    fn ids_cannot_leave_the_folder() {
        assert!(valid_id("1f4a7") && valid_id("01"));
        assert!(!valid_id("../x") && !valid_id("") && !valid_id("a/b"));
    }
}
