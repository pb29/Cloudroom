//! 화면이 그릴 때 보는 값. 호스트가 만들어 주고, 화면은 호스트의 상태를 직접 읽지 않는다.
//! 시각은 호스트가 백엔드의 시계로 읽는다. 화면은 시계를 따로 두지 않는다.
use std::rc::Rc;

use cloudroom_logic::format::{local_day, local_time};
use cloudroom_logic::{account, layout, room, seat_returns, startup};

use super::Host;
use crate::{session as session_view, session::chat as chat_view, settings as settings_view, theme::Theme};

/// 뿌리 화면이 호스트가 바뀔 때마다 보는 값.
#[derive(Debug, Clone)]
pub struct Screen {
    /// 지금 보여 줄 큰 화면.
    pub view: account::View,
    /// 홈에 적을 별명.
    pub nickname: String,
    /// 입력 단계 카드의 내용. 입력 단계가 아니면 없다.
    pub prompt: Option<account::PromptView>,
    /// 게스트로 쓸지 묻는 확인 창.
    pub guest_confirm: Option<account::ModalView>,
    /// 계정 확인 창 (로그아웃, 구름에서 떠나야 하는 변경).
    pub account_dialog: Option<account::ModalView>,
    /// 연결 끊김 창을 띄울지.
    pub offline: bool,
    /// 내 이모지.
    pub emoji: String,
    /// 돌아갈 구름이 있는지. 홈의 찾기 버튼이 강조된다 (homeMarkup, main.js L484).
    pub returning: bool,
    /// 업데이트 팝업의 내용.
    pub update_popup: Option<startup::UpdatePopupView>,
    /// 개발 빌드의 해시. 정식 빌드에서는 비어 있다.
    pub build_hash: String,
    /// 개발 빌드를 만든 시각(초). 모르면 None.
    pub built_at: Option<u64>,
}

impl Host {
    /// 뿌리 화면이 보는 값. 기한이 지난 돌아갈 자리를 정리하므로 호스트를 바꿀 수 있게 받는다.
    pub fn screen(&mut self) -> Screen {
        let now = self.now_ms();
        let returning = seat_returns::latest_return_seat(&mut self.settings, now).is_some();
        Screen {
            view: self.view(),
            nickname: self.settings.display_name(),
            prompt: self.account.prompt_view(now),
            guest_confirm: self.account.guest_confirm_view(),
            account_dialog: self.account.dialog_view(),
            offline: self.session.is_offline(),
            emoji: self.settings.emoji().to_owned(),
            returning,
            update_popup: self.startup.update_popup(),
            build_hash: self.startup.build_hash().to_owned(),
            built_at: self.backend.built_at(),
        }
    }

    /// 구름 화면이 보는 값. 새로 들어온 줄의 기억과 채팅 줄의 캐시를 고치므로 호스트를 바꿀 수 있게 받는다.
    pub fn session_model(&mut self, theme: Theme) -> session_view::Model {
        let now = self.now_ms();
        let chat = self.room.chat.then(|| self.chat_model());
        let s = &self.settings;
        session_view::Model::build(&mut self.room, theme, s.volume, s.mute_others, (s.pin_public, s.pin_chat), chat, now)
    }

    /// 채팅 화면이 보는 값. 줄은 기록, 시간제, 날짜가 바뀔 때만 새로 만든다.
    pub fn chat_model(&mut self) -> chat_view::Model {
        let now_ms = self.now_ms();
        let offset = self.backend.utc_offset_seconds();
        let key = (self.chat_rev, self.settings.use_24h, local_day(now_ms.div_euclid(1000), offset));
        let lines = match &self.chat_lines {
            Some((k, lines)) if *k == key => lines.clone(),
            _ => {
                let lines = Rc::new(chat_view::lines(&self.chat, self.room.my_slot, now_ms, self.settings.use_24h, offset));
                self.chat_lines = Some((key, lines.clone()));
                lines
            }
        };
        self.limiter.tick(now_ms);
        chat_view::Model {
            lines,
            rev: self.chat_rev,
            zoom: layout::chat_zoom(self.settings.chat_scale),
            has_older: self.chat.shown() < self.chat.log().len(),
            has_unread: self.chat.has_unread(),
            calm_on: self.limiter.calm_on(),
            calm_text: self.limiter.calm_text(),
            cooldown: self.limiter.in_cooldown(now_ms),
        }
    }

    /// 설정 화면이 보는 값.
    pub fn settings_model(&self, theme: Theme) -> settings_view::Model {
        settings_view::Model::build(theme, self.settings.clone(), &self.audio_devices, &self.catalog)
    }

    /// 프로필 창이 보는 값. 구름 안에서 프로필을 받아 둔 동안만 있다. 가입 시기는 지금의 시간대로 적는다.
    pub fn profile_view(&self) -> Option<room::ProfileView> {
        if self.view() != account::View::Session {
            return None;
        }
        let data = self.profile.as_ref()?;
        let created = data.created.filter(|c| c.is_finite()).map(|c| local_time(c as i64, self.backend.utc_offset_seconds()));
        let recent = self.backend.is_dev_build().then(|| self.recent_inputs.recent(data.slot, self.now_ms()));
        Some(room::profile_view(data, self.room.my_slot, created.as_ref(), recent))
    }
}
