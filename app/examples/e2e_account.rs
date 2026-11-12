//! 계정 흐름을 실제 호스트와 로컬 서버로 돌려 본다: 가입, 로그아웃, 틀린 비밀번호, 로그인, 별명 바꾸기, 게스트.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)만 가리키게(계정과 별명 없이) 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> target/debug/examples/e2e_account <저장폴더> [ID]
use cloudroom_app::{assets, host::{Host, Msg}, root::Root};
use cloudroom_logic::account::{Input, View};
use cloudroom_logic::fields::PromptStep;
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

struct Keep(#[allow(dead_code)] Entity<Host>);
impl Global for Keep {}

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    // 서버에 같은 ID가 남아 있으면 가입이 아니라 로그인이 되므로 돌릴 때마다 다른 ID를 쓴다.
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let id = std::env::args().nth(2).unwrap_or_else(|| format!("e2e{}", millis % 100_000_000));
    std::fs::create_dir_all(&out).ok();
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
                let img = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })).and_then(|r| r);
                match img {
                    Ok(img) => img.save(out.join(format!("{name}.png"))).expect("save"),
                    Err(e) => println!("{name}: capture failed {e:#}"),
                }
            };
            let check = |name: &str, ok: bool| println!("{} {name}", if ok { "PASS" } else { "FAIL" });
            let send = |cx: &mut AsyncApp, input: Input| {
                let _ = cx.update(|cx| host.update(cx, |h, cx| h.send(Msg::Account(input), cx)));
            };
            // 글자를 입력 칸에 넣고 다음 버튼을 누른 것처럼 보낸다. 서버의 답을 기다린다.
            let fill = |cx: &mut AsyncApp, text: &str| {
                let text = text.to_string();
                let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                    let field = root.read(cx).prompt().read(cx).field().clone();
                    // 앞서 넣은 글자가 남아 있을 수 있으므로 비우고 넣는다.
                    field.update(cx, |f, cx| {
                        f.clear(window, cx);
                        f.type_text(&text, window, cx);
                    });
                }));
            };
            let step = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).account.step());
            let view = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).view());
            let hint = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).account.prompt_view(0).map(|v| (v.hint, v.hint_is_error)).unwrap_or_default());
            let saved = || cloudroom_core::load_settings();
            let password = "Passw0rd!x";

            wait(2500).await;
            check("계정이 없으면 ID 입력에서 시작함", view(cx) == View::Prompt && step(cx) == Some(PromptStep::Username));

            // 가입: ID, 비밀번호, 확인, 사용자명, 별명.
            for (text, next) in [(id.as_str(), PromptStep::Password), (password, PromptStep::PasswordConfirm), (password, PromptStep::Handle), (id.as_str(), PromptStep::Nickname)] {
                fill(cx, text);
                wait(200).await;
                send(cx, Input::Submit);
                wait(1500).await;
                check(&format!("다음 단계로 감: {next:?}"), step(cx) == Some(next));
            }
            fill(cx, "수줍은 수달");
            wait(200).await;
            send(cx, Input::Submit);
            wait(2500).await;
            check("가입을 마치면 홈으로 감", view(cx) == View::Home);
            let s = saved();
            check("토큰과 별명이 저장됨", s.token.is_some() && !s.is_guest && s.nickname == "수줍은 수달" && s.handle.as_deref() == Some(id.as_str()));
            shot(cx, "1_registered_home");

            // 로그아웃: 확인 창을 거쳐 ID 입력으로 돌아간다.
            send(cx, Input::Logout);
            wait(300).await;
            check("로그아웃 확인 창이 뜸", cx.update(|cx| host.read(cx).account.dialog_view().is_some()));
            shot(cx, "2_logout_dialog");
            send(cx, Input::DialogConfirm);
            wait(1500).await;
            check("로그아웃하면 ID 입력으로 감", view(cx) == View::Prompt && step(cx) == Some(PromptStep::Username));
            check("토큰이 지워짐", saved().token.is_none());

            // 있는 ID를 넣으면 로그인 단계로 간다. 틀린 비밀번호는 그 자리에서 오류를 보인다.
            fill(cx, &id);
            wait(200).await;
            send(cx, Input::Submit);
            wait(1500).await;
            check("있는 ID는 로그인 단계로 감", step(cx) == Some(PromptStep::Login));
            fill(cx, "wrong-password");
            wait(200).await;
            send(cx, Input::Submit);
            wait(1500).await;
            let (text, is_error) = hint(cx);
            println!("     틀린 비밀번호 안내: {text} / 입력 칸에 남은 글자 수: {}", cx.update(|cx| host.read(cx).account.input_value().chars().count()));
            check("틀린 비밀번호는 로그인 단계에 남아 오류를 보임", step(cx) == Some(PromptStep::Login) && is_error && !text.is_empty() && saved().token.is_none());
            shot(cx, "3_wrong_password");
            fill(cx, password);
            wait(200).await;
            send(cx, Input::Submit);
            wait(2500).await;
            check("맞는 비밀번호로 홈에 들어감", view(cx) == View::Home);
            let s = saved();
            check("서버의 별명과 사용자명을 되찾음", s.token.is_some() && s.nickname == "수줍은 수달" && s.handle.as_deref() == Some(id.as_str()));

            // 별명 바꾸기: 입력 단계가 열리고, 저장하면 홈으로 돌아온다.
            send(cx, Input::ChangeNickname);
            wait(500).await;
            check("별명 바꾸기가 별명 단계를 엶", step(cx) == Some(PromptStep::Nickname));
            fill(cx, "느긋한 고래");
            wait(200).await;
            send(cx, Input::Submit);
            wait(2500).await;
            check("바꾼 별명이 저장되고 홈으로 돌아옴", view(cx) == View::Home && saved().nickname == "느긋한 고래");
            shot(cx, "4_renamed_home");

            // 사용자명 바꾸기: 지금 사용자명이 채워진 채 열리고, 저장하면 홈으로 돌아온다.
            send(cx, Input::ChangeHandle);
            wait(500).await;
            let prefilled = cx.update(|cx| host.read(cx).account.input_value().to_owned());
            check("사용자명 바꾸기가 지금 사용자명으로 열림", step(cx) == Some(PromptStep::Handle) && prefilled == id);
            let new_handle = format!("{id}x");
            fill(cx, &new_handle);
            wait(200).await;
            send(cx, Input::Submit);
            wait(2500).await;
            check("바꾼 사용자명이 저장되고 홈으로 돌아옴", view(cx) == View::Home && saved().handle.as_deref() == Some(new_handle.as_str()));

            // 잠금: 틀린 비밀번호를 다섯 번 넣으면 입력 칸이 잠기고 남은 시간을 알려 준다.
            send(cx, Input::Logout);
            wait(300).await;
            send(cx, Input::DialogConfirm);
            wait(1500).await;
            fill(cx, &id);
            wait(200).await;
            send(cx, Input::Submit);
            wait(1500).await;
            for _ in 0..5 {
                fill(cx, "wrong-password");
                wait(200).await;
                send(cx, Input::Submit);
                wait(1200).await;
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let locked = cx.update(|cx| host.read(cx).account.prompt_view(now).map(|v| (v.input_disabled, v.submit_enabled, v.hint)));
            println!("     잠금 안내: {:?}", locked.as_ref().map(|l| l.2.as_str()));
            check("다섯 번 틀리면 입력 칸이 잠기고 남은 시간을 알림", locked.is_some_and(|(disabled, submit, hint)| disabled && !submit && hint.contains("분")));
            shot(cx, "4b_locked");
            // "← ID 다시 입력"은 아래 링크다.
            send(cx, Input::LinkClicked);
            wait(500).await;
            check("잠긴 뒤에도 ID 입력으로 돌아갈 수 있음", step(cx) == Some(PromptStep::Username));

            // 게스트: 아래 링크로 간다. 확인 창을 지나 별명을 정하면 홈이다.
            send(cx, Input::LinkClicked);
            wait(300).await;
            check("게스트 확인 창이 뜸", cx.update(|cx| host.read(cx).account.guest_confirm_view().is_some()));
            shot(cx, "5_guest_confirm");
            send(cx, Input::GuestConfirmed);
            wait(1000).await;
            if step(cx) == Some(PromptStep::Nickname) {
                fill(cx, "지나가는 구름");
                wait(200).await;
                send(cx, Input::Submit);
                wait(2000).await;
            }
            check("게스트로 홈에 들어감", view(cx) == View::Home && saved().is_guest && saved().token.is_none());
            shot(cx, "6_guest_home");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
