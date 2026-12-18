//! 홈 화면만 띄워 본다. 호스트와 서버 없이 테마별 모습과 호버·입력을 확인한다.
//! 실행: cargo run -p cloudroom-app --example gallery_home [저장폴더]  (폴더를 주면 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::home::{Home, HomeEvent};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_logic::session::NoticeAnchor;
use gpui::*;

mod common;

/// 찍을 장면과 테마. 버튼 위의 알림, 찾기 버튼의 안내, 돌아갈 구름이 있을 때의 찾기 버튼도 본다.
const SCENES: [(&str, ThemeId); 9] = [
    ("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud), ("typed", ThemeId::Cloudroom),
    ("notice_empty_code", ThemeId::Cloudroom), ("notice_no_public", ThemeId::Cloudroom), ("find_hover_tip", ThemeId::Cloudroom), ("returning", ThemeId::Cloudroom), ("returning_dark", ThemeId::Darkcloud),
];

fn main() {
    common::gallery(
        |cx| common::app_window_options(Some("gallery_home"), cx),
        |window, cx| {
            let home = cx.new(|cx| Home::new(Theme::get(ThemeId::Cloudroom), "게스트".into(), window, cx));
            // 누른 동작을 그대로 찍어 본다.
            cx.subscribe(&home, |_, ev: &HomeEvent, _| println!("{ev:?}")).detach();
            home
        },
        async |cx, shots, home| {
            for (name, id) in SCENES {
                shots.window(cx, |window, cx| {
                    let field = home.read(cx).code_field().clone();
                    if name == "notice_empty_code" {
                        field.update(cx, |f, cx| f.set_value("", window, cx));
                    }
                    home.update(cx, |h, cx| {
                        h.clear_notice(cx);
                        h.set_returning(name.starts_with("returning"), cx);
                        match name {
                            "notice_empty_code" => h.notice(NoticeAnchor::Join, "구름 코드를 6자리로 입력해 주세요.", 0, cx),
                            "notice_no_public" => h.notice(NoticeAnchor::Find, "공개된 구름을 찾을 수 없어요.", 0, cx),
                            _ => {}
                        }
                        h.force_tips(name == "find_hover_tip", name.starts_with("notice"), cx);
                        h.set_look(Theme::get(id), "게스트".into(), cx);
                    });
                    if name == "typed" {
                        field.update(cx, |f, cx| f.type_text("ab12cd", window, cx));
                    }
                });
                shots.take(cx, &format!("home_{name}"), 900).await;
            }
        },
    );
}
