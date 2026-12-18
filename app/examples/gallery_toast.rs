//! 토스트 갤러리: 글자만, 긴 글, 동작 버튼.
//! 실행: cargo run -p cloudroom-app --example gallery_toast [저장폴더]  (폴더를 주면 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::font::AppFont;
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::toast::{Toast, ToastSpec};
use gpui::*;
use std::time::Duration;

mod common;

const PLAIN: &str = "서버에 연결하지 못했습니다. (websocket_http_503)";
const LONG: &str = "전역 입력 감지를 시작하지 못했습니다. 입력 후크를 시작할 수 없습니다. 시스템 설정에서 입력 모니터링 권한을 허용한 뒤 앱을 다시 시작해 주세요. 계속 문제가 생기면 로그 폴더를 열어 확인해 보세요.";

/// 상태 이름과 내용.
fn states() -> [(&'static str, ToastSpec); 3] {
    [
        ("plain", ToastSpec::text(PLAIN)),
        ("long", ToastSpec::text(LONG)),
        ("action", ToastSpec::text("새 버전이 준비됐어요.").action("다시 시작", |_, _| println!("action clicked")).duration(Duration::ZERO)),
    ]
}

fn show_all(toast: &mut Toast, cx: &mut Context<Toast>) {
    for (_, spec) in states() { toast.show(spec, cx); }
}

fn button(t: &Theme, label: &'static str) -> Stateful<Div> {
    div().id(label).px_4().py_2().rounded_lg().bg(t.surface).text_color(t.hl_text).app_font().cursor_pointer().child(label)
}

/// 갤러리 화면.
struct Gallery {
    theme: Theme,
    toast: Entity<Toast>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let btn = |label: &'static str, act: fn(&mut Toast, &mut Context<Toast>)| {
            let toast = self.toast.clone();
            button(&t, label).on_click(move |_, _, cx| toast.update(cx, act))
        };
        let row = div().absolute().left(px(40.0)).top(px(300.0)).flex().gap_3()
            .child(btn("글자만", |x, cx| x.show(states()[0].1.clone(), cx)))
            .child(btn("긴 글", |x, cx| x.show(states()[1].1.clone(), cx)))
            .child(btn("동작 버튼", |x, cx| x.show(states()[2].1.clone(), cx)))
            .child(btn("3개 연속", show_all))
            .child(btn("모두 숨김", |x, cx| x.hide(cx)))
            .child(button(&t, "테마 바꾸기").on_click(cx.listener(|this, _, _, cx| {
                this.theme = Theme::get(common::next_theme(this.theme.id));
                this.toast.update(cx, |x, cx| x.set_theme(this.theme, cx));
                cx.notify();
            })));
        div().size_full().relative().bg(t.sky)
            // 뒤에 깔린 카드: 토스트가 위에 그려지는지 본다.
            .child(div().absolute().left(px(60.0)).top(px(0.0)).w(px(420.0)).h(px(160.0)).rounded(px(20.0)).bg(t.cloud_top))
            .child(row)
            .child(self.toast.clone())
    }
}

fn main() {
    common::gallery(
        |cx| common::window_options(Some("gallery_toast"), cx),
        |_, cx| {
            let theme = Theme::get(ThemeId::Cloudroom);
            let toast = cx.new(|_| Toast::new(theme));
            cx.new(|_| Gallery { theme, toast })
        },
        async |cx, shots, gallery| {
            for (tname, id) in common::themes() {
                let theme = Theme::get(id);
                let toast = cx.update(|cx| gallery.update(cx, |g, cx| { g.theme = theme; cx.notify(); g.toast.clone() }));
                cx.update(|cx| toast.update(cx, |t, cx| t.set_theme(theme, cx)));
                let hide = |cx: &mut AsyncApp| cx.update(|cx| toast.update(cx, |t, cx| { t.hide(cx); t.settle(cx); }));
                for (sname, spec) in states() {
                    cx.update(|cx| toast.update(cx, |t, cx| { t.show(spec, cx); t.settle(cx); }));
                    shots.take(cx, &format!("toast_{sname}_{tname}"), 300).await;
                    hide(cx);
                }
                // 세 장 쌓기: 글자만 + 긴 글 + 동작 버튼.
                cx.update(|cx| toast.update(cx, |t, cx| { show_all(t, cx); t.settle(cx); }));
                shots.take(cx, &format!("toast_stack_{tname}"), 300).await;
                if tname == "cloudroom" {
                    // 맨 위 토스트가 지워진 뒤 아래 것들이 올라오는 도중.
                    cx.update(|cx| toast.update(cx, |t, cx| t.hide_oldest(cx)));
                    common::wait(cx, 220).await;
                    shots.window(cx, |window, cx| window.draw(cx).clear(cx));
                    shots.take(cx, "toast_stack_glide", 80).await;
                }
                hide(cx);
            }
        },
    );
}
