//! 계정 흐름을 실제 호스트와 로컬 서버로 돌려 본다: 가입, 로그아웃, 틀린 비밀번호, 로그인, 별명 바꾸기, 게스트.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)만 가리키게(계정과 별명 없이) 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> target/debug/examples/e2e_account <저장폴더> [ID]
use cloudroom_app::host::Msg;
use cloudroom_logic::account::{Input, View};
use cloudroom_logic::fields::PromptStep;
use common::{Stage, check, until, wait};
use gpui::*;
use std::path::PathBuf;

mod common;

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    // 서버에 같은 ID가 남아 있으면 가입이 아니라 로그인이 되므로 돌릴 때마다 다른 ID를 쓴다.
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let id = std::env::args().nth(2).unwrap_or_else(|| format!("e2e{}", millis % 100_000_000));
    std::fs::create_dir_all(&out).ok();
    let (core, events) = common::start_core();
    gpui_platform::application().run(move |cx| {
        let Stage { host, root, handle } = Stage::open(core, events, cx);
        cx.spawn(async move |cx| {
            let shot = |cx: &mut AsyncApp, name: &str| {
                common::capture(cx, handle, &out.join(format!("{name}.png")));
            };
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
                        f.set_value("", window, cx);
                        f.type_text(&text, window, cx);
                    });
                }));
            };
            let step = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).account().step());
            let view = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).view());
            let hint = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).account().prompt_view(0).map(|v| (v.hint, v.hint_is_error)).unwrap_or_default());
            let saved = || cloudroom_core::load_settings();
            let now_ms = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let password = "Passw0rd!x";

            check("계정이 없으면 ID 입력에서 시작함", until(cx, 10_000, |cx| view(cx) == View::Prompt && step(cx) == Some(PromptStep::Username)).await);

            // 가입: ID, 비밀번호, 확인, 사용자명, 별명.
            for (text, next) in [(id.as_str(), PromptStep::Password), (password, PromptStep::PasswordConfirm), (password, PromptStep::Handle), (id.as_str(), PromptStep::Nickname)] {
                fill(cx, text);
                wait(cx, 200).await;
                send(cx, Input::Submit);
                check(&format!("다음 단계로 감: {next:?}"), until(cx, 10_000, |cx| step(cx) == Some(next)).await);
            }
            fill(cx, "수줍은 수달");
            wait(cx, 200).await;
            send(cx, Input::Submit);
            check("가입을 마치면 홈으로 감", until(cx, 10_000, |cx| view(cx) == View::Home).await);
            let registered = until(cx, 3000, |_| { let s = saved(); s.token.is_some() && !s.is_guest && s.nickname == "수줍은 수달" && s.handle.as_deref() == Some(id.as_str()) }).await;
            check("토큰과 별명이 저장됨", registered);
            shot(cx, "1_registered_home");

            // 로그아웃: 확인 창을 거쳐 ID 입력으로 돌아간다.
            send(cx, Input::Logout);
            check("로그아웃 확인 창이 뜸", until(cx, 3000, |cx| cx.update(|cx| host.read(cx).account().dialog_view().is_some())).await);
            shot(cx, "2_logout_dialog");
            send(cx, Input::DialogConfirm);
            check("로그아웃하면 ID 입력으로 감", until(cx, 10_000, |cx| view(cx) == View::Prompt && step(cx) == Some(PromptStep::Username)).await);
            check("토큰이 지워짐", until(cx, 3000, |_| saved().token.is_none()).await);

            // 있는 ID를 넣으면 로그인 단계로 간다. 틀린 비밀번호는 그 자리에서 오류를 보인다.
            fill(cx, &id);
            wait(cx, 200).await;
            send(cx, Input::Submit);
            check("있는 ID는 로그인 단계로 감", until(cx, 10_000, |cx| step(cx) == Some(PromptStep::Login)).await);
            fill(cx, "wrong-password");
            wait(cx, 200).await;
            send(cx, Input::Submit);
            // 로그인 단계에 그대로 머무르므로, 서버가 거절해 안내가 오류로 바뀌기를 기다린다.
            until(cx, 10_000, |cx| hint(cx).1).await;
            let (text, is_error) = hint(cx);
            println!("     틀린 비밀번호 안내: {text} / 입력 칸에 남은 글자 수: {}", cx.update(|cx| host.read(cx).account().input_value().chars().count()));
            check("틀린 비밀번호는 로그인 단계에 남아 오류를 보임", step(cx) == Some(PromptStep::Login) && is_error && !text.is_empty() && saved().token.is_none());
            shot(cx, "3_wrong_password");
            fill(cx, password);
            wait(cx, 200).await;
            send(cx, Input::Submit);
            check("맞는 비밀번호로 홈에 들어감", until(cx, 10_000, |cx| view(cx) == View::Home).await);
            let recovered = until(cx, 3000, |_| { let s = saved(); s.token.is_some() && s.nickname == "수줍은 수달" && s.handle.as_deref() == Some(id.as_str()) }).await;
            check("서버의 별명과 사용자명을 되찾음", recovered);

            // 별명 바꾸기: 입력 단계가 열리고, 저장하면 홈으로 돌아온다.
            send(cx, Input::ChangeNickname);
            check("별명 바꾸기가 별명 단계를 엶", until(cx, 3000, |cx| step(cx) == Some(PromptStep::Nickname)).await);
            fill(cx, "느긋한 고래");
            wait(cx, 200).await;
            send(cx, Input::Submit);
            check("바꾼 별명이 저장되고 홈으로 돌아옴", until(cx, 10_000, |cx| view(cx) == View::Home && saved().nickname == "느긋한 고래").await);
            shot(cx, "4_renamed_home");

            // 사용자명 바꾸기: 지금 사용자명이 채워진 채 열리고, 저장하면 홈으로 돌아온다.
            send(cx, Input::ChangeHandle);
            let opened = until(cx, 3000, |cx| {
                let prefilled = cx.update(|cx| host.read(cx).account().input_value().to_owned());
                step(cx) == Some(PromptStep::Handle) && prefilled == id
            })
            .await;
            check("사용자명 바꾸기가 지금 사용자명으로 열림", opened);
            let new_handle = format!("{id}x");
            fill(cx, &new_handle);
            wait(cx, 200).await;
            send(cx, Input::Submit);
            check("바꾼 사용자명이 저장되고 홈으로 돌아옴", until(cx, 10_000, |cx| view(cx) == View::Home && saved().handle.as_deref() == Some(new_handle.as_str())).await);

            // 잠금: 틀린 비밀번호를 다섯 번 넣으면 입력 칸이 잠기고 남은 시간을 알려 준다.
            send(cx, Input::Logout);
            wait(cx, 300).await;
            send(cx, Input::DialogConfirm);
            wait(cx, 1500).await;
            fill(cx, &id);
            wait(cx, 200).await;
            send(cx, Input::Submit);
            wait(cx, 1500).await;
            for _ in 0..5 {
                fill(cx, "wrong-password");
                wait(cx, 200).await;
                send(cx, Input::Submit);
                wait(cx, 1200).await;
            }
            // 마지막 답이 늦으면 잠김이 보이기를 더 기다린다.
            until(cx, 10_000, |cx| cx.update(|cx| host.read(cx).account().prompt_view(now_ms()).is_some_and(|v| v.input_disabled))).await;
            let locked = cx.update(|cx| host.read(cx).account().prompt_view(now_ms()).map(|v| (v.input_disabled, v.submit_enabled, v.hint)));
            println!("     잠금 안내: {:?}", locked.as_ref().map(|l| l.2.as_str()));
            check("다섯 번 틀리면 입력 칸이 잠기고 남은 시간을 알림", locked.is_some_and(|(disabled, submit, hint)| disabled && !submit && hint.contains("분")));
            shot(cx, "4b_locked");
            // "← ID 다시 입력"은 아래 링크다.
            send(cx, Input::LinkClicked);
            check("잠긴 뒤에도 ID 입력으로 돌아갈 수 있음", until(cx, 3000, |cx| step(cx) == Some(PromptStep::Username)).await);

            // 게스트: 아래 링크로 간다. 확인 창을 지나 별명을 정하면 홈이다.
            send(cx, Input::LinkClicked);
            check("게스트 확인 창이 뜸", until(cx, 3000, |cx| cx.update(|cx| host.read(cx).account().guest_confirm_view().is_some())).await);
            shot(cx, "5_guest_confirm");
            send(cx, Input::GuestConfirmed);
            // 별명 단계가 열리거나 바로 홈으로 가기를 기다린다.
            until(cx, 10_000, |cx| step(cx) == Some(PromptStep::Nickname) || view(cx) == View::Home).await;
            if step(cx) == Some(PromptStep::Nickname) {
                fill(cx, "지나가는 구름");
                wait(cx, 200).await;
                send(cx, Input::Submit);
            }
            check("게스트로 홈에 들어감", until(cx, 10_000, |cx| view(cx) == View::Home && saved().is_guest && saved().token.is_none()).await);
            shot(cx, "6_guest_home");
            common::finish(cx);
        })
        .detach();
    });
}
