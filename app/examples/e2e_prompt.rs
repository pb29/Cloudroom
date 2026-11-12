//! 입력 단계 전체를 실제 호스트와 로컬 서버로 돌려 본다. 단계마다 PNG를 찍는다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run -p cloudroom-app --example e2e_prompt <저장폴더> <ID>
use cloudroom_app::{assets, host::{Host, Msg}, root::Root};
use cloudroom_logic::account::Input;
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

struct Keep(#[allow(dead_code)] Entity<Host>);
impl Global for Keep {}

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    let id = std::env::args().nth(2).expect("ID");
    std::fs::create_dir_all(&out).ok();
    // 실제 서버로 나가지 않게, 켜기 전에 설정 파일이 로컬 서버를 가리키는지 확인한다.
    let url = cloudroom_core::load_settings().server_url;
    assert!(url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {url}");
    let (core, events) = cloudroom_core::start(assets::resources_dir());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let host = cx.new(|cx| Host::new(core, events, cx));
        cx.set_global(Keep(host.clone()));
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))), ..Default::default() };
        let for_window = host.clone();
        let (handle, root) = gpui_kit::open_window(options, cx, move |window, cx| {
            Host::attach_window(&for_window, window, cx);
            cx.new(|cx| Root::new(for_window.clone(), window, cx))
        })
        .expect("window");
        host.update(cx, |host, cx| host.begin(cx));
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms: u64| executor.timer(Duration::from_millis(ms));
            let shot = |cx: &mut AsyncApp, name: &str| {
                let img = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                let view = cx.update(|cx| { let h = host.read(cx); format!("{:?} step={:?} hint={:?}", h.view(), h.account.step(), h.account.prompt_view(0).map(|v| v.hint)) });
                match img { Ok(img) => { img.save(out.join(format!("{name}.png"))).expect("save"); println!("{name}: {view}"); } Err(e) => println!("{name}: capture failed {e:#}") }
            };
            // 글자를 입력 칸에 넣고 다음 버튼을 누른 것처럼 보낸다.
            let enter = |cx: &mut AsyncApp, text: &str| {
                let text = text.to_string();
                let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                    let field = root.read(cx).prompt().read(cx).field().clone();
                    field.update(cx, |f, cx| f.type_text(&text, window, cx));
                }));
            };
            let submit = |cx: &mut AsyncApp| { let _ = cx.update(|cx| host.update(cx, |h, cx| h.send(Msg::Account(Input::Submit), cx))); };
            wait(2500).await;
            shot(cx, "1_start");
            for (n, (name, text)) in [("2_username", id.as_str()), ("3_password", "Passw0rd!x"), ("4_confirm", "Passw0rd!x"), ("5_handle", id.as_str()), ("6_nickname", "수줍은 수달")].into_iter().enumerate() {
                enter(cx, text);
                wait(300).await;
                shot(cx, &format!("{name}_typed"));
                submit(cx);
                wait(if n == 0 { 1500 } else { 2500 }).await;
                shot(cx, &format!("{name}_after"));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
