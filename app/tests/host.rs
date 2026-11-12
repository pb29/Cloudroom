//! Host를 창과 서버 없이 돌려 보는 테스트. 백엔드 자리에 받아 적는 구현을 끼운다 (PLAN-architecture.md 후보 2).
mod support;

use cloudroom_app::host::{Backend as _, ChatSend, HostEvent, Msg};
use cloudroom_logic::{account, chat_rules, room, session};
use support::{Call, Stage, guest};

fn enter(intent: session::Intent, code: Option<&str>) -> Msg {
    Msg::Session(session::Input::Enter { intent, code: code.map(str::to_owned) })
}

fn leave(keep_seat: bool) -> Msg {
    Msg::Session(session::Input::Leave { keep_seat })
}

fn connects(calls: &[Call]) -> Vec<Call> {
    calls.iter().filter(|call| matches!(call, Call::Connect { .. })).cloned().collect()
}

// ----- 시작 -----

#[test]
fn a_guest_starts_at_home() {
    let stage = Stage::started(guest());
    assert_eq!(stage.read(|host| host.view()), account::View::Home);
    let calls = stage.backend.calls();
    // 소리 목록을 먼저 보내고, 서버에 닿는지와 새 버전을 확인한다.
    assert_eq!(calls.first(), Some(&Call::SetSoundCatalog));
    assert!(calls.contains(&Call::Ping("http://test.invalid".to_owned())));
    assert!(calls.contains(&Call::CheckUpdate));
    assert!(connects(&calls).is_empty(), "돌아갈 구름이 없으면 연결하지 않는다");
    assert!(stage.events().iter().any(|event| matches!(event, HostEvent::Account(account::Effect::SetView(account::View::Home)))));
}

#[test]
fn startup_returns_to_the_saved_cloud() {
    // 자리를 남기고 떠난 뒤의 설정으로 다시 켠다.
    let first = Stage::in_room("ABCDEF");
    first.send(leave(true));
    let saved = first.backend.saved.borrow().last().cloned().expect("떠날 때 저장한다");

    let stage = Stage::started(serde_json::to_value(&saved).unwrap());
    assert_eq!(connects(&stage.backend.calls()), [Call::Connect { connection_id: 1, create: false, code: Some("ABCDEF".to_owned()) }]);
    stage.backend.connects.answer(Ok(vec![support::joined("ABCDEF", 1)]));
    stage.settle();
    assert_eq!(stage.read(|host| host.view()), account::View::Session);
    assert_eq!(stage.read(|host| host.room.code.clone()), "ABCDEF");
}

// ----- 구름 드나들기 -----

#[test]
fn entering_mirrors_the_room() {
    let stage = Stage::in_room("ABCDEF");
    stage.read(|host| {
        assert!(host.room.joined);
        assert_eq!((host.room.code.as_str(), host.room.my_slot, host.room.members.len()), ("ABCDEF", 0, 2));
        assert_eq!(host.view(), account::View::Session);
    });
}

#[test]
fn rapid_reentry_waits_for_the_disconnect() {
    let stage = Stage::in_room("ABCDEF");
    stage.send(leave(true));
    assert!(stage.backend.calls().contains(&Call::Disconnect { leave: true }));
    assert_eq!(stage.read(|host| host.view()), account::View::Home);

    // 끊기가 끝나기 전에 다시 들어가려 하면 기다린다.
    stage.send(enter(session::Intent::Join, Some("ABCDEF")));
    assert!(connects(&stage.backend.calls()).is_empty(), "끊기가 끝나야 연결한다");

    stage.backend.disconnects.answer(Ok(()));
    stage.settle();
    let after = connects(&stage.backend.calls());
    assert!(matches!(after.as_slice(), [Call::Connect { create: false, code: Some(code), .. }] if code == "ABCDEF"), "{after:?}");
}

#[test]
fn mute_others_is_cleared_outside_the_cloud() {
    let stage = Stage::in_room("ABCDEF");
    stage.host(|host, cx| host.toggle_mute_others(cx));
    assert!(stage.read(|host| host.settings.mute_others));
    stage.send(leave(false));
    assert!(!stage.read(|host| host.settings.mute_others));
    assert_eq!(stage.backend.saved.borrow().last().map(|s| s.mute_others), Some(false));
}

// ----- 연결 끊김 -----

#[test]
fn an_unreachable_server_shows_the_offline_popup() {
    let stage = Stage::started(guest());
    stage.events();
    stage.backend.pings.always(Ok(false));
    stage.send(enter(session::Intent::Create, None));
    stage.backend.connects.answer(Err("connection refused".to_owned()));
    stage.settle();
    assert!(stage.read(|host| host.session.is_offline()));
    assert!(stage.events().iter().any(|event| matches!(event, HostEvent::Session(session::Effect::ShowOffline { .. }))));

    // 서버가 돌아오면 다음 확인에서 팝업이 닫힌다.
    stage.backend.pings.always(Ok(true));
    stage.advance(60_000);
    assert!(!stage.read(|host| host.session.is_offline()));
    assert!(stage.events().iter().any(|event| matches!(event, HostEvent::Session(session::Effect::ClearOffline))));
}

// ----- 설정 -----

#[test]
fn dragging_a_slider_does_not_save() {
    let stage = Stage::started(guest());
    stage.backend.take();
    stage.host(|host, cx| host.edit_settings(&|s| s.volume = 30, false, cx));
    assert_eq!(stage.backend.take(), [Call::SetSoundState], "끄는 동안에는 소리만 맞춘다");
    stage.host(|host, cx| host.edit_settings(&|s| s.volume = 40, true, cx));
    let calls = stage.backend.take();
    assert!(calls.contains(&Call::SaveSettings) && calls.contains(&Call::SetSoundState));
    assert_eq!(stage.backend.saved.borrow().last().map(|s| s.volume), Some(40));
}

#[test]
fn changed_settings_reach_the_backend_once() {
    let stage = Stage::started(guest());
    stage.backend.take();
    stage.host(|host, cx| {
        host.edit_settings(
            &|s| {
                s.log_enabled = !s.log_enabled;
                s.chat_tray_notify = false;
            },
            true,
            cx,
        )
    });
    let calls = stage.backend.take();
    let log_enabled = stage.read(|host| host.settings.log_enabled);
    assert_eq!(calls.iter().filter(|c| matches!(c, Call::SetLogging(_))).collect::<Vec<_>>(), [&Call::SetLogging(log_enabled)]);
    assert!(calls.contains(&Call::SetChatAlerts { tray: false, flash: true }));
    assert!(!calls.iter().any(|c| matches!(c, Call::SetInputLogging(_) | Call::SetRandomAlphaRows(_) | Call::SetOutputDevice(_))), "바뀌지 않은 값은 알리지 않는다");
}

#[test]
fn a_failed_output_device_is_reported() {
    let stage = Stage::started(guest());
    stage.backend.take();
    stage.events();
    stage.backend.output_device.always(Ok(false));
    stage.host(|host, cx| host.edit_settings(&|s| s.speaker_device = Some("없는 장치".to_owned()), true, cx));
    stage.settle();
    assert!(stage.backend.calls().contains(&Call::SetOutputDevice(Some("없는 장치".to_owned()))));
    assert_eq!(stage.toasts(), ["선택한 출력 장치로 소리를 내보내지 못했습니다."]);
}

// ----- 채팅 -----

#[test]
fn the_eleventh_quick_message_is_blocked_until_the_cooldown_ends() {
    let stage = Stage::in_room("ABCDEF");
    for i in 0..10 {
        assert_eq!(stage.host(|host, cx| host.send_chat(&format!("글 {i}"), cx)), ChatSend::Sent, "{i}");
    }
    assert_eq!(stage.host(|host, cx| host.send_chat("열한 번째", cx)), ChatSend::Blocked);
    stage.settle();
    // 막힌 글도 서버에는 보낸다 (옛 동작 그대로).
    assert_eq!(stage.backend.sent().iter().filter(|m| m["t"] == "chat").count(), 11);
    let model = stage.host(|host, _| host.chat_model(stage.backend.now_ms()));
    assert!(model.cooldown && model.calm_on);

    stage.advance(chat_rules::CHAT_COOLDOWN_MS as u64 + chat_rules::CALM_LINGER_MS as u64 + 100);
    let model = stage.host(|host, _| host.chat_model(stage.backend.now_ms()));
    assert!(!model.cooldown && !model.calm_on);
    assert_eq!(stage.host(|host, cx| host.send_chat("다시", cx)), ChatSend::Sent);
}

#[test]
fn a_message_that_could_not_be_sent_comes_back() {
    let stage = Stage::in_room("ABCDEF");
    stage.backend.texts.always(Err("closed".to_owned()));
    assert_eq!(stage.host(|host, cx| host.send_chat("안녕", cx)), ChatSend::Sent);
    stage.settle();
    assert!(stage.events().iter().any(|event| matches!(event, HostEvent::ChatSendFailed(text) if text == "안녕")));
    assert_eq!(stage.read(|host| host.session.chat_draft().to_owned()), "안녕");
}

#[test]
fn a_received_message_is_appended() {
    let stage = Stage::in_room("ABCDEF");
    stage.server(serde_json::json!({ "t": "chat", "slot": 1, "nick": "n1", "text": "반가워요", "at": stage.backend.now_ms() }));
    assert_eq!(stage.read(|host| host.chat.log().len()), 1);
    assert!(stage.events().iter().any(|event| matches!(event, HostEvent::ChatReceived { mine: false, .. })));
}

// ----- 프로필 -----

#[test]
fn a_profile_that_never_arrives_is_reported_once() {
    let stage = Stage::in_room("ABCDEF");
    stage.host(|host, cx| host.request_profile(1, cx));
    stage.settle();
    assert_eq!(stage.backend.sent().len(), 1);
    assert!(stage.toasts().is_empty());
    stage.advance(u64::from(room::PROFILE_TIMEOUT_MS));
    assert_eq!(stage.toasts(), [room::TOAST_PROFILE_FAILED]);
    stage.advance(u64::from(room::PROFILE_TIMEOUT_MS) * 3);
    assert_eq!(stage.toasts().len(), 1, "한 번만 알린다");
}

#[test]
fn a_profile_request_that_cannot_be_sent_fails_at_once() {
    let stage = Stage::in_room("ABCDEF");
    stage.backend.texts.always(Err("closed".to_owned()));
    stage.host(|host, cx| host.request_profile(1, cx));
    stage.settle();
    assert_eq!(stage.toasts(), [room::TOAST_PROFILE_FAILED]);
    // 기다리던 타이머는 지워져 다시 알리지 않는다.
    stage.advance(u64::from(room::PROFILE_TIMEOUT_MS) * 2);
    assert_eq!(stage.toasts().len(), 1);
}
