//! Host를 창과 서버 없이 돌려 보는 테스트. 백엔드 자리에 받아 적는 구현을 끼운다 (PLAN-architecture.md 후보 2).
//! 화면이 쓰는 길(그릴 값, 판단까지 하는 일, 알림)도 여기서 본다 (후보 5).
mod support;

use cloudroom_app::host::{Backend as _, ChatSend, HostEvent, Msg, SwitchClick};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_logic::{account, chat_rules, fields::PromptStep, room, room::SwitchKind, session};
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
}

#[test]
fn the_chat_history_owner_follows_the_account_and_is_sent_once() {
    // 설정을 읽기 전에는 주인이 없고, 게스트 설정을 읽으면 게스트 하나로 묶인다. 같은 값은 다시 알리지 않는다.
    let stage = Stage::started(guest());
    stage.settle();
    assert_eq!(*stage.backend.chat_owners.borrow(), [None, Some("guest".to_owned())]);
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
    assert_eq!(stage.read(|host| host.room().code.clone()), "ABCDEF");
}

/// 자동 참가를 켜거나 끄고 앱을 켠 손님.
fn started_with_auto_join(auto_join: bool, prepare: impl FnOnce(&Stage)) -> Stage {
    let mut settings = guest();
    settings["startWithSystem"] = true.into();
    settings["autoJoin"] = auto_join.into();
    let stage = Stage::new(settings);
    prepare(&stage);
    stage.host(|host, cx| host.begin(cx));
    stage.settle();
    stage
}

#[test]
fn auto_join_enters_a_cloud_once_and_only_when_enabled() {
    assert!(connects(&started_with_auto_join(false, |_| ()).backend.calls()).is_empty());
    let stage = started_with_auto_join(true, |_| ());
    assert_eq!(connects(&stage.backend.calls()).len(), 1);
    stage.backend.connects.answer(Ok(vec![support::joined("ABCDEF", 2)]));
    stage.settle();
    assert_eq!(stage.read(|host| host.view()), account::View::Session);
    // 구름을 떠나 홈으로 와도 다시 참가하지 않는다.
    stage.send(leave(false));
    stage.backend.take();
    stage.advance(60_000);
    assert!(connects(&stage.backend.calls()).is_empty());
}

#[test]
fn auto_join_waits_until_the_server_is_reachable() {
    let stage = started_with_auto_join(true, |stage| stage.backend.pings.always(Ok(false)));
    assert!(stage.read(|host| host.session().is_offline()));
    assert!(connects(&stage.backend.calls()).is_empty());
    stage.backend.pings.always(Ok(true));
    stage.advance(60_000);
    assert_eq!(connects(&stage.backend.calls()).len(), 1);
}

#[test]
fn auto_join_prefers_the_cloud_left_behind() {
    let first = Stage::in_room("ABCDEF");
    first.send(leave(true));
    let mut saved = serde_json::to_value(first.backend.saved.borrow().last().unwrap()).unwrap();
    for key in ["resumeCode", "resumeKey", "leftAt"] {
        saved[key] = serde_json::Value::Null;
    }
    saved["startWithSystem"] = true.into();
    saved["autoJoin"] = true.into();
    let stage = Stage::new(saved);
    stage.host(|host, cx| host.begin(cx));
    stage.settle();
    assert_eq!(connects(&stage.backend.calls()), [Call::Connect { connection_id: 1, create: false, code: Some("ABCDEF".to_owned()) }]);
}

// ----- 구름 드나들기 -----

#[test]
fn entering_mirrors_the_room() {
    let stage = Stage::in_room("ABCDEF");
    stage.read(|host| {
        assert!(host.room().joined);
        assert_eq!((host.room().code.as_str(), host.room().my_slot, host.room().members.len()), ("ABCDEF", 0, 2));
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
    assert!(stage.read(|host| host.settings().mute_others));
    stage.send(leave(false));
    assert!(!stage.read(|host| host.settings().mute_others));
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
    assert!(stage.read(|host| host.session().is_offline()));
    assert!(stage.host(|host, _| host.screen().offline));

    // 서버가 돌아오면 다음 확인에서 팝업이 닫힌다.
    stage.backend.pings.always(Ok(true));
    stage.advance(60_000);
    assert!(!stage.read(|host| host.session().is_offline()));
    assert!(!stage.host(|host, _| host.screen().offline));
}

// ----- 화면이 쓰는 길 -----

#[test]
fn the_screen_follows_the_reducers() {
    let stage = Stage::started(guest());
    let screen = stage.host(|host, _| host.screen());
    assert_eq!((screen.view, screen.nickname.as_str(), screen.offline, screen.returning), (account::View::Home, "수줍은 수달", false, false));
    assert!(screen.prompt.is_none() && screen.guest_confirm.is_none() && screen.account_dialog.is_none() && screen.update_popup.is_none());

    // 자리를 남기고 떠나면 홈의 찾기 버튼이 강조된다.
    let stage = Stage::in_room("ABCDEF");
    assert_eq!(stage.host(|host, _| host.screen().view), account::View::Session);
    stage.send(leave(true));
    let screen = stage.host(|host, _| host.screen());
    assert_eq!((screen.view, screen.returning), (account::View::Home, true));
    assert!(stage.events().contains(&HostEvent::ViewChanged));
}

#[test]
fn the_session_model_is_built_from_the_room() {
    let stage = Stage::in_room("ABCDEF");
    let theme = Theme::get(ThemeId::Cloudroom);
    let model = stage.host(|host, _| host.session_model(theme));
    assert_eq!((model.rows.rows.len(), model.menus.len(), model.options.code.as_str()), (2, 2, "ABCDEF"));
    assert!(model.options.is_host && model.chat.is_some(), "채팅이 켜진 구름에는 채팅이 있다");
    assert!(stage.read(|host| host.profile_view()).is_none(), "프로필을 받기 전에는 창이 없다");

    stage.host(|host, cx| host.edit_settings(&|s| s.volume = 7, false, cx));
    assert_eq!(stage.host(|host, _| host.session_model(theme)).volume, 7);
    assert_eq!(stage.read(|host| host.settings_model(theme)).settings.volume, 7);
}

#[test]
fn the_first_switch_click_asks_before_sending() {
    let stage = Stage::in_room("ABCDEF");
    let public_on: serde_json::Value = serde_json::from_str(&room::visibility_message(true)).unwrap();
    // 처음 켤 때는 묻기만 하고 보내지 않는다.
    assert_eq!(stage.host(|host, cx| host.toggle_switch(SwitchKind::Public, cx)), SwitchClick::Ask(SwitchKind::Public));
    stage.settle();
    assert!(stage.backend.sent().is_empty());

    // 켜기로 답하면 보내고, 둘 중 처음 답한 것이라 기본값 고정 안내를 보여 주라고 한다.
    assert!(stage.host(|host, cx| host.answer_notice(SwitchKind::Public, true, cx)));
    stage.settle();
    assert_eq!(stage.backend.sent(), [public_on.clone()]);

    // 한 번 답한 뒤에는 묻지 않고 바로 보낸다. 스위치는 서버가 알려 줄 때까지 그대로다.
    assert_eq!(stage.host(|host, cx| host.toggle_switch(SwitchKind::Public, cx)), SwitchClick::Done);
    stage.settle();
    assert_eq!(stage.backend.sent(), [public_on.clone(), public_on]);
    assert!(!stage.read(|host| host.room().public));
}

#[test]
fn declining_a_notice_sends_nothing_and_is_not_asked_again() {
    let stage = Stage::in_room("ABCDEF");
    assert!(stage.host(|host, cx| host.answer_notice(SwitchKind::Public, false, cx)), "처음 답한 뒤에 기본값 고정 안내가 한 번 나온다");
    assert!(!stage.host(|host, cx| host.answer_notice(SwitchKind::Public, false, cx)), "두 번째에는 나오지 않는다");
    stage.settle();
    assert!(stage.backend.sent().is_empty());
    assert_eq!(stage.host(|host, cx| host.toggle_switch(SwitchKind::Public, cx)), SwitchClick::Done);
}

#[test]
fn a_pinned_switch_is_blocked() {
    let stage = Stage::in_room("ABCDEF");
    // 채팅이 켜진 구름에서 채팅을 기본값으로 고정하면 끌 수 없다. 잠김이 풀린 뒤를 본다.
    stage.host(|host, cx| host.toggle_pin(SwitchKind::Chat, cx));
    assert!(stage.read(|host| host.settings().pin_chat));
    stage.advance(600_000);
    assert!(matches!(stage.host(|host, cx| host.toggle_switch(SwitchKind::Chat, cx)), SwitchClick::Blocked(_)));
    stage.settle();
    assert!(stage.backend.sent().is_empty());
}

#[test]
fn a_random_nickname_goes_into_the_prompt() {
    let stage = Stage::started(guest());
    // 별명 단계가 아니면 아무 일도 없다.
    stage.host(|host, cx| host.random_nickname(cx));
    assert_eq!(stage.read(|host| host.view()), account::View::Home);
    stage.send(Msg::Account(account::Input::Show { step: PromptStep::Nickname, value: String::new(), error: String::new(), cancelable: true }));
    assert_eq!(stage.read(|host| host.view()), account::View::Prompt);
    stage.host(|host, cx| host.random_nickname(cx));
    let first = stage.read(|host| host.account().input_value().to_owned());
    assert!(first.contains(' '), "형용사와 동물 사이에 빈칸이 있다: {first:?}");
    assert_eq!(stage.host(|host, _| host.screen().prompt.map(|p| p.value)), Some(first.clone()));
    // 다시 뽑으면 지금 값과 다른 별명이 나온다.
    stage.host(|host, cx| host.random_nickname(cx));
    assert_ne!(stage.read(|host| host.account().input_value().to_owned()), first);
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
    let log_enabled = stage.read(|host| host.settings().log_enabled);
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
    assert!(stage.backend.calls().contains(&Call::SetOutputDevice(vec!["없는 장치".to_owned()])));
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
    let model = stage.host(|host, _| host.chat_model());
    assert!(model.cooldown && model.calm_on);

    stage.advance(chat_rules::CHAT_COOLDOWN_MS as u64 + chat_rules::CALM_LINGER_MS as u64 + 100);
    let model = stage.host(|host, _| host.chat_model());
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
    assert_eq!(stage.read(|host| host.session().chat_draft().to_owned()), "안녕");
}

#[test]
fn a_received_message_is_appended() {
    let stage = Stage::in_room("ABCDEF");
    stage.server(serde_json::json!({ "t": "chat", "slot": 1, "nick": "n1", "text": "반가워요", "at": stage.backend.now_ms() }));
    assert_eq!(stage.read(|host| host.chat().log().len()), 1);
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
