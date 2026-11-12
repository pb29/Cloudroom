//! 구름 화면을 실제 호스트와 로컬 서버에 붙여 돌려 본다. 구름을 띄우고, 스위치와 음량을 바꾸고, 프로필을 보고, 떠났다가 코드로 돌아온다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)를 가리키고 게스트 별명이 있게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run -p cloudroom-app --example e2e_session <저장폴더> [서버 PID]
//! 띄운 구름의 코드를 <저장폴더>/code.txt에 적는다. 그 코드로 다른 참가자가 들어와 입력을 보내면 참가자 줄과 말하는 중 표시, 사용자 음량도 확인한다.
//! 다른 참가자는 `cargo run -p cloudroom-core --example e2e_peer <서버 주소> <저장폴더>`가 맡는다. tools/e2e.sh가 서버와 함께 띄운다.
//! 서버 PID를 주면 마지막에 서버를 꺼서 연결 끊김 창이 뜨는지 본다.
use cloudroom_app::home::HomeEvent;
use cloudroom_app::session::chat::ChatEvent;
use cloudroom_app::session::SessionEvent;
use cloudroom_app::ui::modal::ModalEvent;
use cloudroom_app::host::HostEvent;
use cloudroom_logic::account::View;
use cloudroom_logic::room::SwitchKind;
use common::{Stage, check, until, wait};
use gpui_kit::*;
use std::{cell::Cell, path::PathBuf, rc::Rc};

mod common;

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    let server_pid = std::env::args().nth(2);
    std::fs::create_dir_all(&out).ok();
    let _ = std::fs::remove_file(out.join("code.txt"));
    let _ = std::fs::remove_file(out.join("peer-leave.txt"));
    let (core, events) = common::start_core();
    gpui_kit::application().run(move |cx| {
        let Stage { host, root, handle } = Stage::open(core, events, cx);
        // 다른 참가자의 말하는 중 표시가 몇 번 켜졌는지 센다.
        let spoke = Rc::new(Cell::new(0u32));
        let count = spoke.clone();
        cx.subscribe(&host, move |host, event: &HostEvent, cx| {
            if matches!(event, HostEvent::Spoke(slot) if *slot != host.read(cx).room.my_slot) {
                count.set(count.get() + 1);
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            let shot = |cx: &mut AsyncApp, name: &str| {
                common::capture(cx, handle, &out.join(format!("{name}.png")));
            };
            let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            // 구름 화면이 낸 것처럼 사건을 보낸다. 뿌리 화면과 호스트를 차례로 지난다.
            let emit = |cx: &mut AsyncApp, event: SessionEvent| {
                let _ = cx.update(|cx| root.read(cx).session().clone().update(cx, |_, cx| cx.emit(event)));
            };
            let home = |cx: &mut AsyncApp, event: HomeEvent| {
                let _ = cx.update(|cx| root.read(cx).home().clone().update(cx, |_, cx| cx.emit(event)));
            };
            // 떠 있는 확인 창의 버튼을 누른 것처럼 한다. 창이 없으면 false.
            let press = |cx: &mut AsyncApp, id: &'static str| {
                cx.update(|cx| match root.read(cx).session_dialog().cloned() {
                    Some(modal) => {
                        modal.update(cx, |_, cx| cx.emit(ModalEvent::Chosen(id.into())));
                        true
                    }
                    None => false,
                })
            };
            let dialog = |cx: &mut AsyncApp| cx.update(|cx| root.read(cx).session_dialog().is_some());
            let saved = || cloudroom_core::load_settings();
            let view = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).view());

            check("홈에서 시작함", until(cx, 10_000, |cx| view(cx) == View::Home).await);
            home(cx, HomeEvent::Create);
            until(cx, 10_000, |cx| view(cx) == View::Session && cx.update(|cx| host.read(cx).room.joined)).await;
            let (joined, members, is_host, code) = cx.update(|cx| {
                let r = &host.read(cx).room;
                (r.joined, r.members.len(), r.is_host(), r.code.clone())
            });
            check("구름을 띄우면 구름 화면으로 감", view(cx) == View::Session && joined);
            check("혼자이고 호스트임", members == 1 && is_host);
            check("구름 코드가 여섯 글자임", code.chars().count() == 6);
            shot(cx, "1_created");
            std::fs::write(out.join("code.txt"), &code).expect("code.txt");

            // 공개 구름: 처음에는 안내가 뜨고, 확인하면 서버가 알려 준 뒤에 켜진다. 이어서 기본값 고정 안내가 한 번 뜬다.
            let _ = cx.update(|cx| root.read(cx).session().clone().update(cx, |s, cx| s.set_options_open(true, cx)));
            emit(cx, SessionEvent::ToggleSwitch(SwitchKind::Public));
            until(cx, 3000, |cx| dialog(cx)).await;
            // 안내가 다 뜬 뒤에 찍는다.
            wait(cx, 300).await;
            shot(cx, "2_public_notice");
            check("공개 구름 안내가 뜸", press(cx, "ok"));
            check("서버가 공개 구름을 켬", until(cx, 10_000, |cx| cx.update(|cx| host.read(cx).room.public)).await);
            until(cx, 3000, |cx| dialog(cx)).await;
            wait(cx, 300).await;
            shot(cx, "3_pin_tip");
            check("기본값 고정 안내가 이어서 뜸", press(cx, "ok"));
            // 닫혀야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 300).await;
            check("안내가 모두 닫힘", !press(cx, "ok"));

            // 채팅: 안내는 종류마다 한 번이다. 켜면 참가자 목록이 한 줄이 된다.
            emit(cx, SessionEvent::ToggleSwitch(SwitchKind::Chat));
            check("채팅 안내가 뜸", until(cx, 3000, |cx| press(cx, "ok")).await);
            check("서버가 채팅을 켬", until(cx, 10_000, |cx| cx.update(|cx| host.read(cx).room.chat)).await);
            // 뜨지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 300).await;
            check("기본값 고정 안내는 다시 뜨지 않음", !press(cx, "ok"));
            shot(cx, "4_public_and_chat");

            // 채팅: 보낸 글은 서버를 돌아 내 줄로 붙고 입력 칸은 비워진다. 쓰던 글은 리듀서가 기억한다.
            let chat = |cx: &mut AsyncApp, event: ChatEvent| emit(cx, SessionEvent::Chat(event));
            let log = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).chat.log().iter().map(|e| e.text.clone()).collect::<Vec<_>>());
            let input = |cx: &mut AsyncApp| cx.update(|cx| root.read(cx).session().read(cx).chat().read(cx).field().read(cx).value(cx));
            let _ = cx.update(|cx| {
                let field = root.read(cx).session().read(cx).chat().read(cx).field().clone();
                cx.update_window(handle, |_, window, cx| field.update(cx, |f, cx| f.type_text("안녕하세요 https://example.com/a 보세요", window, cx)))
            });
            check("쓰던 글을 리듀서가 기억함", until(cx, 3000, |cx| cx.update(|cx| host.read(cx).session.chat_draft().to_owned()) == "안녕하세요 https://example.com/a 보세요").await);
            let typed = input(cx);
            chat(cx, ChatEvent::Send(typed));
            check("보낸 글이 내 줄로 붙음", until(cx, 10_000, |cx| log(cx) == ["안녕하세요 https://example.com/a 보세요"]).await);
            check("보낸 뒤 입력 칸과 초안이 비워짐", input(cx).is_empty() && cx.update(|cx| host.read(cx).session.chat_draft().is_empty()));
            check("내 글에는 읽지 않음 표시가 붙지 않음", !cx.update(|cx| host.read(cx).chat.has_unread()));
            shot(cx, "4b_chat_sent");
            chat(cx, ChatEvent::Send("   ".into()));
            wait(cx, 300).await;
            check("공백뿐인 글은 보내지 않음", log(cx).len() == 1);
            // 10초 안에 열 개까지만 보낼 수 있다. 열한 번째는 막히고 말풍선이 뜬다.
            for i in 2..=10 {
                chat(cx, ChatEvent::Send(format!("{i}번째")));
                wait(cx, 60).await;
            }
            check("열 개까지는 모두 붙음", until(cx, 10_000, |cx| log(cx).len() == 10).await);
            let _ = cx.update(|cx| {
                let field = root.read(cx).session().read(cx).chat().read(cx).field().clone();
                cx.update_window(handle, |_, window, cx| field.update(cx, |f, cx| f.type_text("막힐 글", window, cx)))
            });
            chat(cx, ChatEvent::Send("막힐 글".into()));
            // 막힌 글이 나가지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 700).await;
            let calm = |cx: &mut AsyncApp| cx.update(|cx| host.update(cx, |h, _| h.chat_model(now()).calm_on));
            check("열한 번째는 막히고 말풍선이 뜸", calm(cx) && log(cx).len() == 10);
            check("막힌 글은 입력 칸에 남음", input(cx) == "막힐 글");
            shot(cx, "4c_chat_calm");
            wait(cx, 6200).await;
            check("쿨다운이 끝나면 말풍선이 사라짐", !calm(cx));
            let _ = cx.update(|cx| {
                let panel = root.read(cx).session().read(cx).chat().clone();
                cx.update_window(handle, |_, window, cx| panel.update(cx, |c, cx| c.set_input("", window, cx)))
            });
            chat(cx, ChatEvent::Draft(String::new()));

            // 기본값 고정: 켜진 스위치를 우클릭하면 저장되고, 그 뒤로는 눌러도 꺼지지 않는다.
            emit(cx, SessionEvent::TogglePin(SwitchKind::Public));
            check("공개 구름 고정이 저장됨", until(cx, 3000, |_| saved().pin_public).await);
            emit(cx, SessionEvent::ToggleSwitch(SwitchKind::Public));
            // 꺼지지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 600).await;
            check("고정된 스위치는 꺼지지 않음", cx.update(|cx| host.read(cx).room.public));
            shot(cx, "5_pinned_blocked");
            emit(cx, SessionEvent::TogglePin(SwitchKind::Public));
            until(cx, 3000, |_| !saved().pin_public).await;
            emit(cx, SessionEvent::ToggleSwitch(SwitchKind::Public));
            check("고정을 풀면 꺼짐", until(cx, 10_000, |cx| !cx.update(|cx| host.read(cx).room.public) && !saved().pin_public).await);

            // 스피커 음량과 모두 음소거.
            emit(cx, SessionEvent::Volume { value: 12, save: false });
            // 저장되지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 200).await;
            check("끄는 동안의 음량은 저장하지 않음", cx.update(|cx| host.read(cx).settings.volume) == 12 && saved().volume != 12);
            emit(cx, SessionEvent::Volume { value: 55, save: true });
            check("놓으면 음량이 저장됨", until(cx, 3000, |_| saved().volume == 55).await);
            emit(cx, SessionEvent::ToggleMuteOthers);
            check("모두 음소거가 저장됨", until(cx, 3000, |_| saved().mute_others).await);
            let _ = cx.update(|cx| root.read(cx).session().clone().update(cx, |s, cx| s.set_mute_popup(true, cx)));
            wait(cx, 300).await;
            shot(cx, "6_muted_volume_popup");

            // 프로필: 서버가 답하면 창이 뜨고, 열려 있는 동안 1초마다 새로 받는다.
            let me = cx.update(|cx| host.read(cx).room.my_slot);
            emit(cx, SessionEvent::Profile(me));
            let stayed = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).profile.as_ref().and_then(|p| p.stayed));
            until(cx, 10_000, |cx| stayed(cx).is_some()).await;
            let first = stayed(cx);
            check("프로필이 도착함", first.is_some());
            // 창이 다 뜬 뒤에 찍는다.
            wait(cx, 300).await;
            shot(cx, "7_profile");
            // 새로 받는 간격이 1초이므로 정해진 시간만큼 기다린다.
            wait(cx, 2300).await;
            check("머문 시간이 새로 옴", stayed(cx) > first);
            let _ = cx.update(|cx| host.update(cx, |h, cx| h.close_profile(cx)));
            // 다시 열리지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 1500).await;
            check("닫은 프로필은 다시 열리지 않음", stayed(cx).is_none());

            // 다른 참가자: 들어오면 줄이 생기고, 입력하면 말하는 중 표시가 켜진다. 음소거하면 표시도 켜지지 않는다.
            let others = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).room.members.iter().map(|m| m.slot).find(|s| *s != me));
            until(cx, 8000, |cx| others(cx).is_some()).await;
            match others(cx) {
                None => common::skip("다른 참가자가 들어오지 않아 참가자 확인을 건너뜀"),
                Some(guest) => {
                    emit(cx, SessionEvent::ToggleMuteOthers);
                    // 말하는 중 표시를 세는 시간이므로 정해진 시간만큼 기다린다.
                    wait(cx, 1200).await;
                    check("다른 참가자의 입력이 말하는 중 표시를 켬", spoke.get() > 0);
                    shot(cx, "7b_guest_typing");
                    emit(cx, SessionEvent::UserVolume { slot: guest, value: 0.0, save: true });
                    wait(cx, 300).await;
                    let before = spoke.get();
                    wait(cx, 700).await;
                    check("음량 0은 음소거로 보이고 표시를 막음", cx.update(|cx| { let r = &host.read(cx).room; r.is_muted(r.member(guest)) }) && spoke.get() == before);
                    let _ = cx.update(|cx| root.read(cx).session().clone().update(cx, |s, cx| s.open_menu(guest, point(px(500.0), px(330.0)), cx)));
                    wait(cx, 300).await;
                    shot(cx, "7c_guest_muted_menu");
                    emit(cx, SessionEvent::ToggleUserMute(guest));
                    wait(cx, 700).await;
                    check("음소거를 풀면 다시 켜짐", spoke.get() > before);
                    // 상대역(core의 e2e_peer 예제)에게 이제 나가라고 알린다.
                    let _ = std::fs::write(out.join("peer-leave.txt"), "leave");
                    // 서버는 나간 사람의 자리를 얼마 동안 남겨 둔다. 그동안 줄은 오프라인으로 흐리게 남는다.
                    let gone = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).room.member(guest).is_none_or(|m| m.offline));
                    check("참가자가 나가면 오프라인 줄로 남거나 사라짐", until(cx, 8000, |cx| gone(cx)).await);
                    shot(cx, "7d_guest_left");
                    // 떠날 때 음소거가 풀리는지 보려고 다시 켜 둔다.
                    emit(cx, SessionEvent::ToggleMuteOthers);
                    until(cx, 3000, |_| saved().mute_others).await;
                }
            }

            // 떠나기: 확인하면 홈으로 돌아가고 음소거가 풀린다.
            emit(cx, SessionEvent::Leave);
            until(cx, 3000, |cx| dialog(cx)).await;
            wait(cx, 300).await;
            shot(cx, "8_leave_dialog");
            check("떠나기 확인 창이 뜸", press(cx, "ok"));
            check("홈으로 돌아옴", until(cx, 10_000, |cx| view(cx) == View::Home && !cx.update(|cx| host.read(cx).room.joined)).await);
            check("구름 밖에서는 음소거가 풀림", until(cx, 3000, |_| !saved().mute_others).await);
            shot(cx, "9_home_again");

            // 코드로 돌아오기. 남겨 둔 자리를 되찾는다.
            home(cx, HomeEvent::Join(code.to_lowercase()));
            check("코드로 같은 구름에 돌아옴", until(cx, 10_000, |cx| view(cx) == View::Session && cx.update(|cx| host.read(cx).room.code.clone()) == code).await);
            check("돌아오면 채팅 기록이 되살아남", until(cx, 10_000, |cx| cx.update(|cx| host.read(cx).chat.log().len()) >= 10).await);
            shot(cx, "10_rejoined");
            // 서버가 꺼지면 화면은 그대로 두고 연결 끊김 창을 띄운 채 다시 연결을 시도한다.
            if let Some(pid) = server_pid {
                #[cfg(windows)]
                let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &pid]).output();
                #[cfg(not(windows))]
                let _ = std::process::Command::new("kill").arg(&pid).status();
                check("서버가 꺼지면 연결 끊김 창이 뜸", until(cx, 15_000, |cx| cx.update(|cx| host.read(cx).session.is_offline()) && view(cx) == View::Session).await);
                wait(cx, 300).await;
                shot(cx, "11_offline");
            } else {
                emit(cx, SessionEvent::Leave);
                until(cx, 3000, |cx| press(cx, "ok")).await;
                until(cx, 10_000, |cx| view(cx) == View::Home).await;
            }
            common::finish(cx);
        })
        .detach();
    });
}
