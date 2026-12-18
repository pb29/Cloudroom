//! 입력 단계 전체를 실제 호스트와 로컬 서버로 돌려 본다. 단계마다 PNG를 찍는다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run -p cloudroom-app --example e2e_prompt <저장폴더> <ID>
use cloudroom_app::host::Msg;
use cloudroom_logic::account::Input;
use cloudroom_logic::fields::PromptStep;
use common::{Stage, until, wait};
use gpui::*;
use std::path::PathBuf;

mod common;

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    let id = std::env::args().nth(2).expect("ID");
    std::fs::create_dir_all(&out).ok();
    let (core, events) = common::start_core();
    gpui_platform::application().run(move |cx| {
        let Stage { host, root, handle } = Stage::open(core, events, cx);
        cx.spawn(async move |cx| {
            let shot = |cx: &mut AsyncApp, name: &str| {
                if common::capture(cx, handle, &out.join(format!("{name}.png"))) {
                    let view = cx.update(|cx| { let h = host.read(cx); format!("{:?} step={:?} hint={:?}", h.view(), h.account().step(), h.account().prompt_view(0).map(|v| v.hint)) });
                    println!("{name}: {view}");
                }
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
            let step = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).account().step());
            // 시작하면 ID 입력이 뜬 뒤, 열리는 움직임이 끝나기를 잠시 더 기다린다.
            until(cx, 10_000, |cx| step(cx) == Some(PromptStep::Username)).await;
            wait(cx, 500).await;
            shot(cx, "1_start");
            for (name, text) in [("2_username", id.as_str()), ("3_password", "Passw0rd!x"), ("4_confirm", "Passw0rd!x"), ("5_handle", id.as_str()), ("6_nickname", "수줍은 수달")] {
                enter(cx, text);
                wait(cx, 300).await;
                shot(cx, &format!("{name}_typed"));
                let before = step(cx);
                submit(cx);
                // 서버의 답으로 단계가 바뀌기를 기다린 뒤, 바뀌는 움직임이 끝나기를 잠시 더 기다린다.
                until(cx, 10_000, |cx| step(cx) != before).await;
                wait(cx, 500).await;
                shot(cx, &format!("{name}_after"));
            }
            common::finish(cx);
        })
        .detach();
    });
}
