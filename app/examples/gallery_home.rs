//! 홈 화면만 띄워 본다. 호스트와 서버 없이 테마별 모습과 호버·입력을 확인한다.
//! 실행: cargo run -p cloudroom-app --example gallery_home [저장폴더]  (폴더를 주면 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::home::{Home, HomeEvent};
use cloudroom_app::theme::{Theme, ThemeId};
use gpui::*;
use std::path::PathBuf;

mod common;

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        let options = common::app_window_options(Some("gallery_home"), cx);
        let (handle, home) = cloudroom_app::open_window(options, cx, |window, cx| cx.new(|cx| Home::new(Theme::get(ThemeId::Cloudroom), "게스트".into(), window, cx))).expect("window");
        // 누른 동작을 그대로 찍어 본다.
        cx.subscribe(&home, |_, ev: &HomeEvent, _| println!("{ev:?}")).detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            let themes = [
                ("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud), ("typed", ThemeId::Cloudroom),
                // 버튼 위의 알림, 찾기 버튼의 안내, 돌아갈 구름이 있을 때의 찾기 버튼.
                ("notice_empty_code", ThemeId::Cloudroom), ("notice_no_public", ThemeId::Cloudroom), ("find_hover_tip", ThemeId::Cloudroom), ("returning", ThemeId::Cloudroom), ("returning_dark", ThemeId::Darkcloud),
            ];
            for (name, id) in themes {
                let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                    use cloudroom_logic::session::NoticeAnchor;
                    if name == "notice_empty_code" {
                        home.read(cx).code_field().clone().update(cx, |f, cx| f.clear(window, cx));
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
                    });
                }));
                if name == "typed" {
                    // 마지막 장은 코드를 넣은 모습이다.
                    let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                        let field = home.read(cx).code_field().clone();
                        field.update(cx, |f, cx| f.type_text("ab12cd", window, cx));
                    }));
                }                let _ = cx.update(|cx| home.update(cx, |h, cx| h.set_look(Theme::get(id), "게스트".into(), cx)));
                common::wait(cx, 900).await;
                // 가려진 창은 스스로 다시 그리지 않으므로 직접 한 번 그린 뒤 찍는다.
                let p = dir.join(format!("home_{name}.png"));
                if common::capture(cx, handle, &p) { println!("saved {}", p.display()); }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
