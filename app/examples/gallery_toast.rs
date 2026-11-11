//! 토스트 갤러리: 글자만, 긴 글, 동작 버튼.
//! 실행: cargo run -p cloudroom-app --example gallery_toast [저장폴더]  (폴더를 주면 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::home::FONT;
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::toast::{Toast, ToastSpec};
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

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

/// 갤러리 화면.
struct Gallery {
    theme: Theme,
    toast: Entity<Toast>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let toast = self.toast.clone();
        let btn = |label: &'static str, i: usize| {
            let toast = toast.clone();
            div().id(label).px_4().py_2().rounded_lg().bg(t.surface).text_color(t.hl_text).font_family(FONT).cursor_pointer().child(label)
                .on_click(move |_, _, cx| {
                    let spec = states()[i].1.clone();
                    toast.update(cx, |x, cx| x.show(spec, cx));
                })
        };
        let multi = {
            let toast = toast.clone();
            div().id("multi").px_4().py_2().rounded_lg().bg(t.surface).text_color(t.hl_text).font_family(FONT).cursor_pointer().child("3개 연속")
                .on_click(move |_, _, cx| {
                    toast.update(cx, |x, cx| for (_, spec) in states() { x.show(spec, cx); });
                })
        };
        let clear = {
            let toast = toast.clone();
            div().id("clear").px_4().py_2().rounded_lg().bg(t.surface).text_color(t.hl_text).font_family(FONT).cursor_pointer().child("모두 숨김")
                .on_click(move |_, _, cx| toast.update(cx, |x, cx| x.hide(cx)))
        };
        let theme_btn = div().id("theme").px_4().py_2().rounded_lg().bg(t.surface).text_color(t.hl_text).font_family(FONT).cursor_pointer().child("테마 바꾸기")
            .on_click(cx.listener(|this, _, _, cx| {
                let next = match this.theme.id { ThemeId::Cloudroom => ThemeId::Pastel, ThemeId::Pastel => ThemeId::Darkcloud, ThemeId::Darkcloud => ThemeId::Cloudroom };
                this.theme = Theme::get(next);
                this.toast.update(cx, |x, cx| x.set_theme(this.theme, cx));
                cx.notify();
            }));
        div().size_full().relative().bg(t.sky)
            // 뒤에 깔린 카드: 토스트가 위에 그려지는지 본다.
            .child(div().absolute().left(px(60.0)).top(px(0.0)).w(px(420.0)).h(px(160.0)).rounded(px(20.0)).bg(t.cloud_top))
            .child(div().absolute().left(px(40.0)).top(px(300.0)).flex().gap_3().child(btn("글자만", 0)).child(btn("긴 글", 1)).child(btn("동작 버튼", 2)).child(multi).child(clear).child(theme_btn))
            .child(self.toast.clone())
    }
}

/// 기다렸다가 그려서 PNG로 저장한다.
async fn snap(cx: &mut AsyncApp, handle: AnyWindowHandle, dir: &std::path::Path, name: &str, wait_ms: u64) {
    cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
    let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
    match shot {
        Ok(img) => { img.save(dir.join(name)).expect("save"); println!("saved {name}"); }
        Err(e) => println!("capture failed: {e:#}"),
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_toast".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, gallery) = gpui_kit::open_window(options, cx, |_, cx| {
            let theme = Theme::get(ThemeId::Cloudroom);
            let toast = cx.new(|_| Toast::new(theme));
            cx.new(|_| Gallery { theme, toast })
        }).expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            let themes = [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)];
            for (tname, id) in themes {
                let theme = Theme::get(id);
                let toast = cx.update(|cx| gallery.update(cx, |g, cx| { g.theme = theme; cx.notify(); g.toast.clone() }));
                let _ = cx.update(|cx| toast.update(cx, |t, cx| t.set_theme(theme, cx)));
                for (sname, spec) in states() {
                    let _ = cx.update(|cx| toast.update(cx, |t, cx| { t.show(spec, cx); t.settle(cx); }));
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                    match shot {
                        Ok(img) => { let p = dir.join(format!("toast_{sname}_{tname}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                        Err(e) => println!("capture failed: {e:#}"),
                    }
                    let _ = cx.update(|cx| toast.update(cx, |t, cx| { t.hide(cx); t.settle(cx); }));
                }
                // 세 장 쌓기: 글자만 + 긴 글 + 동작 버튼.
                let _ = cx.update(|cx| toast.update(cx, |t, cx| { for (_, s) in states() { t.show(s, cx); } t.settle(cx); }));
                snap(cx, handle, &dir, &format!("toast_stack_{tname}.png"), 300).await;
                if tname == "cloudroom" {
                    // 맨 위 토스트가 지워진 뒤 아래 것들이 올라오는 도중.
                    let _ = cx.update(|cx| toast.update(cx, |t, cx| t.hide_oldest(cx)));
                    cx.background_executor().timer(Duration::from_millis(220)).await;
                    let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); }));
                    snap(cx, handle, &dir, "toast_stack_glide.png", 80).await;
                }
                let _ = cx.update(|cx| toast.update(cx, |t, cx| { t.hide(cx); t.settle(cx); }));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
