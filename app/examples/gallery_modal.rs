//! 모달 갤러리: 홈 화면 위에 확인 카드를 띄워 본다.
//! 실행: cargo run -p cloudroom-app --example gallery_modal [저장폴더]
//! 키: 1 알림(버튼 1개) 2 떠나기(호스트) 3 로그아웃 4 긴 문장, t 테마 바꾸기. 폴더를 주면 테마별 PNG를 찍고 끝낸다.
use cloudroom_app::home::Home;
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::modal::{Modal, ModalButton, ModalEvent, ModalSpec};
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

/// 갤러리가 보여 줄 대화상자.
#[derive(Clone, Copy)]
enum Dialog { Notice, Leave, Logout, Guest }

impl Dialog {
    const ALL: [(&'static str, Dialog); 4] = [
        ("session_pin_tip_dialog", Dialog::Notice), ("session_leave_dialog_host", Dialog::Leave),
        ("logout_dialog", Dialog::Logout), ("guest_confirm_dialog", Dialog::Guest),
    ];
    fn spec(self, theme: Theme, animate: bool) -> ModalSpec {
        let (message, buttons, wide) = match self {
            Dialog::Notice => ("공개 구름 및 채팅 토글 스위치를\n우클릭하여 구름을 띄울 때\n기본값으로 고정할 수 있습니다.", vec![ModalButton::confirm("확인", "ok")], false),
            Dialog::Leave => ("이 구름에서 떠날까요?\n호스트를 무작위로 다른 사람에게 위임합니다.", vec![ModalButton::confirm("떠나기", "leave"), ModalButton::cancel("취소", "cancel")], true),
            Dialog::Logout => ("정말 로그아웃 할까요?", vec![ModalButton::confirm("로그아웃", "logout"), ModalButton::cancel("취소", "cancel")], false),
            Dialog::Guest => ("계정 없이도 사용할 수 있지만 일부 기능 사용에 제약이 있을 수 있습니다.", vec![ModalButton::confirm("확인", "ok"), ModalButton::cancel("취소", "cancel")], false),
        };
        ModalSpec { message: message.into(), buttons, dismiss_on_backdrop: true, dismiss_on_escape: true, wide, animate, theme }
    }
}

/// 홈 위에 모달을 얹는 화면.
struct Gallery {
    home: Entity<Home>,
    modal: Option<Entity<Modal>>,
    theme: ThemeId,
    focus: FocusHandle,
}

impl Gallery {
    fn open(&mut self, d: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let spec = d.spec(Theme::get(self.theme), true);
        let modal = cx.new(|cx| Modal::new(spec, window, cx));
        // 사건을 받으면 모달을 버리고 포커스를 되돌린다.
        cx.subscribe_in(&modal, window, |this, _, ev: &ModalEvent, window, cx| {
            println!("{ev:?}");
            this.modal = None;
            window.focus(&this.focus, cx);
            cx.notify();
        }).detach();
        self.modal = Some(modal);
        cx.notify();
    }

    fn set_theme(&mut self, id: ThemeId, cx: &mut Context<Self>) {
        self.theme = id;
        let t = Theme::get(id);
        self.home.update(cx, |h, cx| h.set_look(t, "게스트".into(), cx));
        if let Some(m) = &self.modal { m.update(cx, |m, cx| m.set_theme(t, cx)); }
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "1" => this.open(Dialog::Notice, window, cx),
                    "2" => this.open(Dialog::Leave, window, cx),
                    "3" => this.open(Dialog::Logout, window, cx),
                    "4" => this.open(Dialog::Guest, window, cx),
                    "t" => {
                        let next = match this.theme { ThemeId::Cloudroom => ThemeId::Pastel, ThemeId::Pastel => ThemeId::Darkcloud, ThemeId::Darkcloud => ThemeId::Cloudroom };
                        this.set_theme(next, cx);
                    }
                    _ => {}
                }
            }))
            .child(self.home.clone())
            // 모달은 마지막 자식이라 맨 위에 그려진다.
            .children(self.modal.clone())
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_modal".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, gallery) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| {
            let home = cx.new(|cx| Home::new(Theme::get(ThemeId::Cloudroom), "게스트".into(), window, cx));
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Gallery { home, modal: None, theme: ThemeId::Cloudroom, focus }
        })).expect("window");
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (tname, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                for (name, d) in Dialog::ALL {
                    let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| gallery.update(cx, |g, cx| {
                        g.set_theme(id, cx);
                        g.open(d, window, cx);
                    })));
                    cx.background_executor().timer(Duration::from_millis(700)).await;
                    // 가려진 창은 스스로 다시 그리지 않으므로 직접 한 번 그린 뒤 찍는다.
                    let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                    match shot {
                        Ok(img) => { let p = dir.join(format!("{name}__{tname}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                        Err(e) => println!("capture failed: {e:#}"),
                    }
                }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
