//! 구름 화면 갤러리: 호스트와 서버 없이 꾸민 구름 상태로 구름 화면과 그 위의 창들을 본다.
//! 누른 것은 갤러리가 들고 있는 구름 상태에만 반영된다 (스위치는 서버가 바로 답한 것처럼 넘어간다).
//! 실행: cargo run -p cloudroom-app --example gallery_session [저장폴더]  (폴더를 주면 장면별, 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::emoji_picker::{EmojiPicker, PickerEvent};
use cloudroom_app::session::chat::{self, ChatEvent};
use cloudroom_app::session::profile::{local_time, ProfileDialog, ProfileEvent};
use cloudroom_app::session::{Model, SessionEvent, SessionScreen};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::button::Unit;
use cloudroom_app::ui::modal::{Modal, ModalButton, ModalEvent, ModalSpec};
use cloudroom_logic::chat::{ChatState, IncomingChat, ReceiveCtx};
use cloudroom_logic::room::{self, Member, ProfileData, RoomState, SwitchKind};
use gpui_kit::*;
use serde_json::json;
use std::{path::PathBuf, time::Duration};

/// 기준 화면을 찍을 때 쓴 참가자들 (tools/ui-baseline/fixtures).
fn roster(count: usize) -> Vec<Member> {
    let all = json!([
        { "slot": 0, "cid": "c-0", "order": 0, "nick": "하늘", "emoji": "1f98a", "handle": "sky.blue", "uid": "u-sample" },
        { "slot": 1, "cid": "c-1", "order": 1, "nick": "푸른 고래", "emoji": "1f433", "handle": "blue.whale", "uid": "u-whale" },
        { "slot": 2, "cid": "c-2", "order": 2, "nick": "수줍은 수달", "emoji": "1f60a" },
        { "slot": 3, "cid": "c-3", "order": 3, "nick": "뛰어난 두루미", "emoji": "1f426", "handle": "crane", "uid": "u-crane" },
        { "slot": 4, "cid": "c-4", "order": 4, "nick": "여유로운 코알라", "emoji": "1f428", "uid": "u-koala" },
        { "slot": 5, "cid": "c-5", "order": 5, "nick": "날랜 치타", "emoji": "1f406" },
        { "slot": 6, "cid": "c-6", "order": 6, "nick": "엄청난 공룡과 함께하는 아주아주 긴 별명", "emoji": "1f996" },
        { "slot": 7, "cid": "c-7", "order": 7, "nick": "게스트", "emoji": "1f4a7", "offline": true },
    ]);
    serde_json::from_value::<Vec<Member>>(all).expect("roster").into_iter().take(count).collect()
}

/// 기준 화면의 시계: 2026-11-11 오후 2:30 (KST). 채팅의 시각은 이때를 기준으로 적는다.
const FIXTURE_NOW: i64 = 1_794_375_000_000;
const KST: i64 = 9 * 3600;

/// 기준 화면을 찍을 때 쓴 채팅 기록 열두 줄.
fn history() -> serde_json::Value {
    // day일 뒤(음수면 전)의 h시 m분.
    let at = |day: i64, h: i64, m: i64| (FIXTURE_NOW + KST * 1000).div_euclid(86_400_000) * 86_400_000 + day * 86_400_000 + (h * 3600 + m * 60 - KST) * 1000;
    let (whale, otter, sky) = ((1, "푸른 고래", "1f433"), (2, "수줍은 수달", "1f60a"), (0, "하늘", "1f98a"));
    let line = |who: (i64, &str, &str), text: &str, time: i64| json!({ "slot": who.0, "cid": format!("c-{}", who.0), "nick": who.1, "emoji": who.2, "text": text, "time": time });
    json!([
        line(whale, "다들 자러 갔나요?", at(-2, 23, 48)),
        line(otter, "좋은 아침이에요!", at(-1, 9, 12)),
        line(otter, "어제 말한 사운드팩 들어봤어요?", at(-1, 9, 13)),
        line(whale, "점심 먹고 왔어요", at(0, 13, 58)),
        line(whale, "이거 보세요 https://example.com/cloudroom/notes 재밌어요", at(0, 13, 59)),
        line(sky, "오 링크 열어볼게요", at(0, 14, 3)),
        line(otter, "오늘 할 일:\n1. 키보드 소리 테스트\n2. 사운드팩 정리\n3. 퇴근", at(0, 14, 5)),
        line(sky, "네 좋아요! 그런데 소리가 너무 커서 음량을 조금 낮췄어요. 다들 괜찮은가요?", at(0, 14, 21)),
        line(whale, "괜찮아요 ㅎㅎ", at(0, 14, 22)),
        line(otter, "저도요", at(0, 14, 27)),
        line(sky, "곧 회의 시작해요", at(0, 14, 29)),
        line(whale, "넵!", at(0, 14, 29)),
    ])
}

/// 이전 기록을 더 그리는 것을 보려고 만든 긴 기록. 1분에 한 줄씩, 세 사람이 돌아가며 말한다.
fn long_history(count: i64) -> serde_json::Value {
    let who = [("하늘", "1f98a"), ("푸른 고래", "1f433"), ("수줍은 수달", "1f60a")];
    json!((0..count).map(|i| {
        let (nick, emoji) = who[(i % 3) as usize];
        json!({ "slot": i % 3, "cid": format!("c-{}", i % 3), "nick": nick, "emoji": emoji, "text": format!("{}번째 메시지", i + 1), "time": FIXTURE_NOW - (count - i) * 60_000 })
    }).collect::<Vec<_>>())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 꾸민 구름. me는 내 자리, host는 호스트의 자리다.
fn room_with(count: usize, me: i64, host: i64, chat: bool) -> RoomState {
    let mut room = RoomState::new();
    (room.joined, room.code, room.my_slot, room.host, room.chat, room.members) = (true, "K7XM2P".into(), me, host, chat, roster(count));
    room.chat_lock_at = if chat { now_ms() + 300_000 } else { 0 };
    room
}

struct Gallery {
    theme: Theme,
    room: RoomState,
    volume: u8,
    mute_others: bool,
    pins: (bool, bool),
    /// 채팅 기록과, 줄이 바뀔 때마다 올리는 번호, 떠 있는 "진정하세요" 말풍선의 글.
    chat: ChatState,
    chat_rev: u64,
    calm: Option<String>,
    session: Entity<SessionScreen>,
    profile: Option<Entity<ProfileDialog>>,
    picker: Option<Entity<EmojiPicker>>,
    modal: Option<Entity<Modal>>,
}

impl Gallery {
    fn model(&mut self) -> Model {
        let now = now_ms();
        let room = &mut self.room;
        let chat = room.chat.then(|| {
            let mut model = chat::Model::from_state(&self.chat, room.my_slot, FIXTURE_NOW, KST, self.chat_rev);
            if let Some(text) = &self.calm {
                (model.calm_on, model.calm_text, model.cooldown) = (true, text.clone(), true);
            }
            model
        });
        Model {
            theme: self.theme,
            rows: room.member_rows(now, self.mute_others),
            options: room.options_view(self.pins.0, self.pins.1, now),
            menus: room.members.iter().map(|m| (m.slot, room::member_menu(&room.volumes, m, room.my_slot))).collect(),
            volume: self.volume,
            mute_others: self.mute_others,
            chat,
        }
    }

    /// 채팅 기록을 바꾼다.
    fn set_history(&mut self, history: serde_json::Value, cx: &mut Context<Self>) {
        self.chat.restore(Some(&history));
        self.chat_rev += 1;
        self.refresh(cx);
    }

    /// 다른 사람의 채팅 한 줄을 받는다. inactive이면 창이 뒤에 있던 것으로 쳐서 읽지 않음 표시가 붙는다.
    fn receive(&mut self, slot: i64, text: &str, inactive: bool, cx: &mut Context<Self>) {
        let member = self.room.member(slot).cloned().unwrap_or_default();
        let message = IncomingChat { slot: Some(slot), cid: member.cid, nick: member.nick, emoji: member.emoji, text: Some(text.to_owned()), time: Some((FIXTURE_NOW - 5000) as f64) };
        let ctx = ReceiveCtx { now_ms: FIXTURE_NOW, client_active: !inactive, notified: true, toasted: false, is_mac: true, tray_notify: false, taskbar_flash: false, list_visible: true };
        let outcome = self.chat.receive(&self.room, &message, &ctx);
        self.chat_rev += 1;
        self.refresh(cx);
        let panel = self.session.read(cx).chat().clone();
        panel.update(cx, |c, cx| c.received(outcome.mine, outcome.inactive, cx));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let model = self.model();
        self.session.update(cx, |s, cx| s.set_model(model, cx));
        cx.notify();
    }

    /// 구름 상태를 바꾸고 화면을 새로 만든다. 장면마다 깨끗한 상태에서 시작한다.
    fn reset(&mut self, theme: ThemeId, room: RoomState, window: &mut Window, cx: &mut Context<Self>) {
        (self.theme, self.room, self.volume, self.mute_others, self.pins) = (Theme::get(theme), room, 30, false, (false, false));
        (self.profile, self.picker, self.modal) = (None, None, None);
        // 여럿이 있는 채팅 구름은 기준 화면의 기록으로 시작한다.
        (self.chat, self.calm) = (ChatState::new(), None);
        if self.room.chat && self.room.members.len() > 1 {
            self.chat.restore(Some(&history()));
        }
        self.chat_rev += 1;
        let model = self.model();
        self.session = cx.new(|cx| SessionScreen::new(model, window, cx));
        cx.subscribe_in(&self.session, window, |this, _, event: &SessionEvent, window, cx| this.on_event(event, window, cx)).detach();
        cx.notify();
    }

    fn show_modal(&mut self, text: &str, buttons: Vec<ModalButton>, wide: bool, window: &mut Window, cx: &mut Context<Self>) {
        let spec = ModalSpec { message: text.to_owned().into(), buttons, dismiss_on_backdrop: false, dismiss_on_escape: true, wide, animate: true, theme: self.theme };
        let modal = cx.new(|cx| Modal::new(spec, window, cx));
        cx.subscribe(&modal, |this, _, event: &ModalEvent, cx| {
            println!("{event:?}");
            this.modal = None;
            cx.notify();
        })
        .detach();
        self.modal = Some(modal);
        cx.notify();
    }

    fn show_profile(&mut self, slot: i64, cx: &mut Context<Self>) {
        let Some(member) = self.room.member(slot) else { return };
        // 2026-03-02에 가입해 3시간 25분 머물렀다고 꾸민다. 계정이 없는 사람은 가입 시기가 없다.
        let created = member.uid.is_some().then_some(20_514.0 * 86_400.0 + 43_200.0);
        let data = ProfileData { slot, nick: member.nick.clone(), handle: member.handle.clone(), emoji: member.emoji.clone(), created, stayed: Some(12_300.0), events: Some(12_480.0) };
        let created_local = created.map(|c| local_time(c as i64, 0));
        let view = room::profile_view(&data, self.room.my_slot, created_local.as_ref(), None);
        let theme = self.theme;
        let dialog = cx.new(|cx| ProfileDialog::new(theme, view, cx));
        cx.subscribe(&dialog, |this, _, event: &ProfileEvent, cx| {
            match event {
                ProfileEvent::Close => this.profile = None,
                ProfileEvent::PickEmoji => this.show_picker(cx),
            }
            cx.notify();
        })
        .detach();
        self.profile = Some(dialog);
        cx.notify();
    }

    fn show_picker(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let picker = cx.new(|cx| EmojiPicker::new(theme, "1f98a".into(), Unit::Fixed, cx));
        cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| {
            println!("{event:?}");
            this.picker = None;
            cx.notify();
        })
        .detach();
        self.picker = Some(picker);
    }

    /// 호스트와 뿌리 화면이 할 일을 흉내 낸다.
    fn on_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        println!("{event:?}");
        match *event {
            SessionEvent::Chat(ref event) => match event {
                ChatEvent::Draft(_) => return,
                // 보낸 글은 서버가 바로 돌려준 것처럼 내 줄로 붙는다.
                ChatEvent::Send(text) => {
                    let (me, text) = (self.room.my_slot, text.trim().to_owned());
                    let panel = self.session.read(cx).chat().clone();
                    panel.update(cx, |c, cx| c.set_input("", window, cx));
                    self.receive(me, &text, false, cx);
                }
                ChatEvent::Seen => {
                    self.chat.clear_unread(true);
                    self.chat_rev += 1;
                }
                ChatEvent::Older => {
                    self.chat.show_older();
                    self.chat_rev += 1;
                }
                ChatEvent::OpenLink(_) => {}
            },
            SessionEvent::OpenSettings => {}
            SessionEvent::Leave => {
                let d = self.room.leave_dialog();
                self.show_modal(d.message, vec![ModalButton::confirm("떠나기", "ok"), ModalButton::cancel("취소", "cancel")], d.wide, window, cx);
            }
            SessionEvent::ToggleMuteOthers => self.mute_others = !self.mute_others,
            SessionEvent::Volume { value, .. } => self.volume = value,
            SessionEvent::ToggleSwitch(kind) => {
                // 처음 켤 때의 안내는 이미 본 것으로 친다.
                let mut seen = room::NoticeBook::default();
                seen.mark("public");
                seen.mark("chat");
                let action = match kind {
                    SwitchKind::Public => self.room.public_toggle_click(self.pins.0, &seen),
                    SwitchKind::Chat => self.room.chat_toggle_click(self.pins.1, &seen, now_ms()),
                };
                match action {
                    room::ToggleAction::Blocked(message) => self.session.update(cx, |s, cx| s.block_switch(kind, message, cx)),
                    room::ToggleAction::SetPublic(on) => self.room.public = on,
                    room::ToggleAction::SetChat(on) => {
                        self.room.chat = on;
                        self.room.chat_lock_at = now_ms() + 300_000;
                    }
                    _ => {}
                }
            }
            SessionEvent::TogglePin(kind) => {
                let (pin, flag) = if kind == SwitchKind::Public { (&mut self.pins.0, self.room.public) } else { (&mut self.pins.1, self.room.chat) };
                if let Some(next) = room::toggle_pin(*pin, flag) {
                    *pin = next;
                }
            }
            SessionEvent::Profile(slot) => self.show_profile(slot, cx),
            SessionEvent::UserVolume { slot, value, .. } => {
                self.room.set_user_volume(slot, value);
            }
            SessionEvent::ToggleUserMute(slot) => {
                let muted = self.room.is_muted(self.room.member(slot));
                self.room.set_user_volume(slot, if muted { 100.0 } else { 0.0 });
            }
        }
        self.refresh(cx);
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.session.clone()).children(self.modal.clone()).children(self.profile.clone()).children(self.picker.clone())
    }
}

type Scene = (&'static str, RoomState, Box<dyn Fn(&mut Gallery, &mut Window, &mut Context<Gallery>)>);

/// 찍을 장면들. 이름은 기준 화면의 이름을 따른다.
fn scenes() -> Vec<Scene> {
    fn scene(name: &'static str, room: RoomState, f: impl Fn(&mut Gallery, &mut Window, &mut Context<Gallery>) + 'static) -> Scene {
        (name, room, Box::new(f))
    }
    let open_options = |g: &mut Gallery, cx: &mut Context<Gallery>| g.session.update(cx, |s, cx| s.set_options_open(true, cx));
    let ok_cancel = |ok: &str| vec![ModalButton::confirm(ok, "ok"), ModalButton::cancel("취소", "cancel")];
    let public = |mut room: RoomState| {
        room.public = true;
        room
    };
    let locked = |mut room: RoomState| {
        room.chat_lock_at = 1;
        room
    };
    let non_host = || public(room_with(3, 2, 1, true));
    vec![
        scene("session_m1_chat_off", room_with(1, 0, 0, false), |_, _, _| {}),
        scene("session_m3_chat_off", room_with(3, 0, 0, false), |_, _, _| {}),
        scene("session_m8_chat_off", room_with(8, 0, 0, false), |_, _, _| {}),
        scene("session_m8_chat_on", room_with(8, 0, 0, true), |_, _, _| {}),
        scene("session_m1_chat_on_empty", room_with(1, 0, 0, true), |_, _, _| {}),
        scene("session_m3_chat_on", room_with(3, 0, 0, true), |_, _, _| {}),
        scene("session_m3_chat_on_scrolled_up", room_with(3, 0, 0, true), |g, _, cx| g.session.read(cx).chat().clone().update(cx, |c, cx| c.scroll_to_top(cx))),
        scene("session_m3_chat_link_hover", room_with(3, 0, 0, true), |g, _, cx| g.session.read(cx).chat().clone().update(cx, |c, cx| c.force_hover(4, 0, cx))),
        scene("session_m3_chat_draft_single_line", room_with(3, 0, 0, true), |g, window, cx| {
            let field = g.session.read(cx).chat().read(cx).field().clone();
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.type_text("안녕하세요, 잠깐 자리 비울게요", window, cx);
            });
        }),
        scene("session_m3_chat_draft_multiline", room_with(3, 0, 0, true), |g, window, cx| {
            let field = g.session.read(cx).chat().read(cx).field().clone();
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.type_text("첫 번째 줄\n두 번째 줄\n세 번째 줄", window, cx);
            });
        }),
        scene("session_m3_chat_unread_marker", room_with(3, 0, 0, true), |g, _, cx| g.receive(1, "자리에 계세요?", true, cx)),
        scene("session_m3_chat_calm_bubble", room_with(3, 0, 0, true), |g, _, cx| {
            g.calm = Some("진정하세요 ! ! !".into());
            g.refresh(cx);
        }),
        // 기준 화면에는 없는 장면: 250줄 가운데 100줄만 그린 채 맨 위로 올리면 이전 100줄이 붙고, 보던 151번째 줄이 그대로 맨 위에 있어야 한다.
        scene("session_m3_chat_older_loaded", room_with(3, 0, 0, true), |g, _, cx| {
            g.set_history(long_history(250), cx);
            g.session.read(cx).chat().clone().update(cx, |c, cx| c.scroll_to_top(cx));
        }),
        scene("session_m3_speaking", room_with(3, 0, 0, false), |g, _, cx| g.session.update(cx, |s, cx| s.spoke(1, cx))),
        scene("session_m3_host_hover_tip", room_with(3, 0, 0, false), |g, _, cx| g.session.update(cx, |s, cx| s.force_tips(Some("c-0"), None, false, cx))),
        scene("session_more_options_popup", room_with(3, 0, 0, false), move |g, _, cx| open_options(g, cx)),
        scene("session_more_options_popup_chat_on", room_with(3, 0, 0, true), move |g, _, cx| open_options(g, cx)),
        scene("session_more_options_popup_chat_locked", locked(room_with(3, 0, 0, true)), move |g, _, cx| open_options(g, cx)),
        scene("session_more_options_popup_non_host", non_host(), move |g, _, cx| open_options(g, cx)),
        scene("session_more_options_pin_tip", room_with(3, 0, 0, true), move |g, _, cx| {
            open_options(g, cx);
            g.session.update(cx, |s, cx| s.force_tips(None, Some(SwitchKind::Chat), false, cx));
        }),
        scene("session_more_options_host_only_tip", non_host(), move |g, _, cx| {
            open_options(g, cx);
            g.session.update(cx, |s, cx| s.force_tips(None, Some(SwitchKind::Chat), false, cx));
        }),
        scene("session_more_options_pinned", public(room_with(3, 0, 0, true)), move |g, _, cx| {
            g.pins = (true, true);
            g.refresh(cx);
            open_options(g, cx);
        }),
        scene("session_m3_copy_code_tip", room_with(3, 0, 0, false), move |g, _, cx| {
            open_options(g, cx);
            g.session.update(cx, |s, cx| s.force_tips(None, None, true, cx));
        }),
        scene("session_mute_popup", room_with(3, 0, 0, false), |g, _, cx| g.session.update(cx, |s, cx| s.set_mute_popup(true, cx))),
        scene("session_muted_all", room_with(3, 0, 0, false), |g, _, cx| {
            g.mute_others = true;
            g.refresh(cx);
        }),
        scene("session_member_menu_other", room_with(3, 0, 0, false), |g, _, cx| g.session.update(cx, |s, cx| s.open_menu(1, point(px(625.0), px(314.0)), cx))),
        scene("session_member_menu_self", room_with(3, 0, 0, false), |g, _, cx| g.session.update(cx, |s, cx| s.open_menu(0, point(px(327.0), px(314.0)), cx))),
        scene("session_member_menu_muted", room_with(3, 0, 0, false), |g, _, cx| {
            g.room.set_user_volume(1, 0.0);
            g.refresh(cx);
            g.session.update(cx, |s, cx| s.open_menu(1, point(px(625.0), px(314.0)), cx));
        }),
        scene("session_profile_dialog_self", room_with(3, 0, 0, false), |g, _, cx| g.show_profile(0, cx)),
        scene("session_profile_dialog_other", room_with(3, 0, 0, false), |g, _, cx| g.show_profile(1, cx)),
        scene("session_profile_dialog_other_guest", room_with(3, 0, 0, false), |g, _, cx| g.show_profile(2, cx)),
        scene("session_profile_emoji_picker", room_with(3, 0, 0, false), |g, _, cx| {
            g.show_profile(0, cx);
            g.show_picker(cx);
        }),
        scene("session_leave_dialog_host", room_with(3, 0, 0, false), move |g, window, cx| {
            let d = g.room.leave_dialog();
            g.show_modal(d.message, ok_cancel("떠나기"), d.wide, window, cx);
        }),
        scene("session_leave_dialog_alone", room_with(1, 0, 0, false), move |g, window, cx| {
            let d = g.room.leave_dialog();
            g.show_modal(d.message, ok_cancel("떠나기"), d.wide, window, cx);
        }),
        scene("session_chat_enable_dialog", room_with(3, 0, 0, false), move |g, window, cx| {
            open_options(g, cx);
            g.show_modal(room::CHAT_DIALOG_MESSAGE, ok_cancel("활성화"), true, window, cx);
        }),
        scene("session_public_enable_dialog", room_with(3, 0, 0, false), move |g, window, cx| {
            open_options(g, cx);
            g.show_modal(room::PUBLIC_DIALOG_MESSAGE, ok_cancel("전환"), false, window, cx);
        }),
        scene("session_pin_tip_dialog", room_with(3, 0, 0, false), move |g, window, cx| {
            open_options(g, cx);
            g.show_modal(room::PIN_TIP_DIALOG_MESSAGE, vec![ModalButton::confirm("확인", "ok")], false, window, cx);
        }),
        scene("session_offline_reconnecting", room_with(3, 0, 0, false), |g, window, cx| g.show_modal("서버와 연결이 끊겼습니다.\n재연결 시도 중", Vec::new(), false, window, cx)),
    ]
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            window_min_size: Some(size(px(714.0), px(519.0))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_session".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, gallery) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let theme = Theme::get(ThemeId::Cloudroom);
                let mut room = room_with(8, 0, 0, false);
                let model = Model { theme, rows: room.member_rows(now_ms(), false), options: room.options_view(false, false, now_ms()), menus: Vec::new(), volume: 30, mute_others: false, chat: None };
                let session = cx.new(|cx| SessionScreen::new(model, window, cx));
                let mut g = Gallery { theme, room: RoomState::new(), volume: 30, mute_others: false, pins: (false, false), chat: ChatState::new(), chat_rev: 0, calm: None, session, profile: None, picker: None, modal: None };
                // 손으로 볼 때는 여덟 명이 있는 구름에서 시작한다.
                g.reset(ThemeId::Cloudroom, room, window, cx);
                g
            })
        })
        .expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (theme, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                for (name, room, prepare) in scenes() {
                    let _ = cx.update(|cx| {
                        cx.update_window(handle, |_, window, cx| {
                            gallery.update(cx, |g, cx| {
                                g.reset(id, room, window, cx);
                                prepare(g, window, cx);
                                // 팝업이 열리는 전환과 줄의 움직임은 건너뛴다.
                                g.session.update(cx, |s, cx| s.settle(cx));
                                if let Some(profile) = &g.profile {
                                    profile.update(cx, |p, cx| p.settle(cx));
                                }
                            })
                        })
                    });
                    // 말하는 중 표시는 금방 꺼지므로 바로 찍고, 나머지는 그림과 전환이 끝나기를 기다린다.
                    let wait = if name == "session_m3_speaking" { 110 } else { 500 };
                    cx.background_executor().timer(Duration::from_millis(wait)).await;
                    // 가려진 창은 스스로 다시 그리지 않으므로 직접 그린 뒤 찍는다.
                    let shot = cx
                        .update(|cx| cx.update_window(handle, |_, window, cx| {
                            window.draw(cx).clear(cx);
                            window.draw(cx).clear(cx);
                            window.render_to_image()
                        }))
                        .and_then(|r| r);
                    match shot {
                        Ok(img) => {
                            let p = dir.join(format!("{name}__{theme}.png"));
                            img.save(&p).expect("save");
                            println!("saved {}", p.display());
                        }
                        Err(e) => println!("capture failed: {e:#}"),
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
