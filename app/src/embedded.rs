//! 실행 파일에 넣은 소리와 이모지 파일. 표는 build.rs가 client/resources/sounds와 client/assets/emoji_*에서 만든다.
include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// 이모지 폴더 이름으로 그 표를 찾는다.
pub fn emoji_folder(folder: &str) -> &'static [(&'static str, &'static [u8])] {
    match folder {
        "emoji_system" => EMOJI_SYSTEM,
        "emoji_profile" => EMOJI_PROFILE,
        "emoji_profile_custom" => EMOJI_PROFILE_CUSTOM,
        _ => &[],
    }
}

/// 표에서 이름이 같은 파일을 찾는다. 표는 이름순이다.
pub fn find(table: &'static [(&'static str, &'static [u8])], name: &str) -> Option<&'static [u8]> {
    table.binary_search_by(|(path, _)| (*path).cmp(name)).ok().map(|at| table[at].1)
}

/// `snd:<sounds 기준 경로>` 주소의 소리 파일. core가 재생할 때 부른다.
pub fn sound(key: &str) -> Option<&'static [u8]> {
    find(SOUNDS, key.strip_prefix("snd:")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn tables_are_sorted_and_filled() {
        for table in [SOUNDS, EMOJI_SYSTEM, EMOJI_PROFILE, EMOJI_PROFILE_CUSTOM] {
            assert!(!table.is_empty());
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }

    #[core::prelude::v1::test]
    fn sounds_are_found_by_core_address() {
        let (path, bytes) = SOUNDS.iter().find(|(path, _)| path.ends_with(".wav")).expect("wav");
        assert_eq!(sound(&format!("snd:{path}")), Some(*bytes));
        assert_eq!(sound(path), None);
        assert_eq!(sound("snd:../settings.json"), None);
    }

    #[core::prelude::v1::test]
    fn default_emoji_is_embedded() {
        assert!(find(emoji_folder("emoji_system"), "1f4a7.svg").is_some() || find(emoji_folder("emoji_profile"), "1f4a7.svg").is_some());
        assert!(emoji_folder("nope").is_empty());
    }
}
