//! 호스트가 화면에 알리는 일(`HostEvent`)과, 리듀서의 효과 가운데 무엇이 화면으로 가는지 적은 목록.
//!
//! 효과마다 주인은 이 파일의 세 함수가 정한다. `Some`이면 화면에 알리고, `None`이면 호스트가 혼자 하거나 할 일이 없다.
//! 세 함수는 효과를 빠짐없이 적는다. 리듀서에 효과가 새로 생기면 여기서 먼저 컴파일이 멈춘다.
use cloudroom_logic::{account, session, startup};

/// 화면이 처리할 일. 리듀서의 효과는 그대로 나가지 않고 이 모양으로 바뀌어 나간다.
#[derive(Debug, Clone, PartialEq)]
pub enum HostEvent {
    /// 토스트를 띄운다.
    Toast(String),
    /// 구름 연결과 참가의 알림. 홈이고 `anchor`가 있으면 그 버튼 위에, 아니면 토스트로 띄운다. `duration_ms`가 0이면 계속 보인다.
    Notify { text: String, duration_ms: u32, anchor: Option<session::NoticeAnchor> },
    /// 큰 화면이 바뀌었다. 기다리던 알림을 거둔다.
    ViewChanged,
    /// 입력 단계의 입력 칸에 키보드를 준다.
    FocusInput,
    /// 설정을 닫는다.
    CloseSettings,
    /// 설정을 계정 탭에서 연다.
    OpenSettingsAccountTab,
    /// 구름 화면의 팝업과 확인 창을 닫는다.
    ClosePanels(session::Panels),
    /// 참가자 메뉴를 닫는다.
    CloseMemberMenu,
    /// 말하는 중 표시를 모두 끈다.
    ClearSpeaking,
    /// 이전 구름으로 돌아갈지 묻는 창을 열거나 닫는다.
    ReturnDialog(bool),
    /// 구름에 들어갔다. macOS 입력 모니터링 권한을 확인한다.
    PromptInputAccess,
    /// macOS 입력 모니터링 권한을 요청한 결과. `from_button`은 안내 창의 버튼으로 요청했는지.
    InputAccess { result: Result<bool, String>, from_button: bool },
    /// 업데이트 팝업이나 개발 빌드 표시가 바뀌었다.
    OverlaysChanged,
    /// 변경사항 창을 index 번째 버전에서 연다.
    OpenChangelog { index: usize },
    /// 이 자리의 참가자가 방금 입력했다. 구름 화면이 말하는 중 표시를 켠다 (flashSpeaking).
    Spoke(i64),
    /// 채팅 한 줄이 목록에 붙었다. 화면이 어디까지 내릴지 정한다 (receiveChat, main.js L1185).
    ChatReceived { mine: bool, inactive: bool },
    /// 구름에 들어와 채팅 기록을 새로 받았다. 입력 칸에는 이 초안을 넣는다 (restoreChat).
    ChatRestored { draft: String },
    /// 서버가 채팅을 막았다. 보내기 버튼을 흔들고, 입력 칸이 비어 있으면 이 글을 되살린다.
    ChatBlocked { restore: String },
    /// 채팅을 보내지 못했다. 입력 칸에 글을 되돌린다.
    ChatSendFailed(String),
}

/// 시작 흐름의 효과가 화면에 알릴 일.
pub(super) fn of_startup(effect: &startup::Effect) -> Option<HostEvent> {
    use startup::Effect as E;
    match effect {
        E::Toast(text) => Some(HostEvent::Toast(text.clone())),
        E::RefreshUpdatePopup | E::MountDevBadge { .. } => Some(HostEvent::OverlaysChanged),
        E::OpenChangelog { index } => Some(HostEvent::OpenChangelog { index: *index }),
        // 테마는 뿌리 화면이, 트레이와 시스템 시작과 절전은 플랫폼 셸이 설정을 보고 스스로 맞춘다.
        E::ApplyTheme | E::ListenSystemTheme | E::SetStartWithSystem { .. } | E::SetMinimizeToTray { .. } | E::SetSleepOnMinimize { .. } => None,
        // 네이티브에서는 할 일이 없다.
        E::MigrateLegacyChatCache | E::ArmAudioUnlock | E::SetMinWindowSize { .. } => None,
        // 호스트가 한다.
        E::GetDiagnosticLogPath { .. }
        | E::InstallEventListeners { .. }
        | E::AppVersion { .. }
        | E::AppBuild { .. }
        | E::ListenUpdateProgress { .. }
        | E::LoadSettings { .. }
        | E::MarkNoticeSeen(_)
        | E::Persist { .. }
        | E::SendSoundCatalog
        | E::ListOutputDevices { .. }
        | E::SetAudioDevices(_)
        | E::SetOutputDevice { .. }
        | E::SetChatAlerts { .. }
        | E::EnsureChatIcons { .. }
        | E::SetRandomAlphaRows { .. }
        | E::SyncSplitClicks
        | E::ResumeSession { .. }
        | E::PingServer { .. }
        | E::CheckUpdate { .. }
        | E::UpdateState { .. }
        | E::ApplyUpdate { .. }
        | E::Api { .. }
        | E::EnterHome
        | E::ShowPrompt { .. }
        | E::ShowOffline
        | E::StartTimer { .. }
        | E::Log(_)
        | E::Console(_) => None,
    }
}

/// 계정 흐름의 효과가 화면에 알릴 일.
pub(super) fn of_account(effect: &account::Effect) -> Option<HostEvent> {
    use account::Effect as E;
    match effect {
        E::FocusInput => Some(HostEvent::FocusInput),
        E::CloseSettings => Some(HostEvent::CloseSettings),
        E::OpenSettingsAccountTab => Some(HostEvent::OpenSettingsAccountTab),
        // 화면은 `Host::view`를 보고 그린다.
        E::SetView(_) => None,
        // 호스트가 한다.
        E::Api { .. }
        | E::Persist { .. }
        | E::StartTimer { .. }
        | E::CancelTimer(_)
        | E::SendNick
        | E::LeaveSession
        | E::ClearChatCache
        | E::ShowOffline
        | E::ResumeSession { .. }
        | E::Log(_)
        | E::ConsoleError(_) => None,
    }
}

/// 구름 접속의 효과가 화면에 알릴 일.
pub(super) fn of_session(effect: &session::Effect) -> Option<HostEvent> {
    use session::{Effect as E, ViewEffect as V};
    match effect {
        E::Toast(text) => Some(HostEvent::Toast(text.clone())),
        E::Notify { text, duration_ms, anchor } => Some(HostEvent::Notify { text: text.clone(), duration_ms: *duration_ms, anchor: *anchor }),
        E::PromptInputAccess => Some(HostEvent::PromptInputAccess),
        // 호스트도 계정 흐름에 알린다.
        E::View(V::Changed(_)) => Some(HostEvent::ViewChanged),
        E::View(V::ClosePanels(panels)) => Some(HostEvent::ClosePanels(*panels)),
        E::View(V::CloseMemberMenu) => Some(HostEvent::CloseMemberMenu),
        E::View(V::ClearSpeaking) => Some(HostEvent::ClearSpeaking),
        E::View(V::ReturnDialog(open)) => Some(HostEvent::ReturnDialog(*open)),
        // 화면은 호스트가 바뀔 때마다 통째로 맞춘다. 연결 끊김 창은 `Screen::offline`을 본다.
        E::View(V::Render | V::UpdateSessionView { .. }) | E::ShowOffline { .. } | E::ClearOffline => None,
        // 네이티브에서는 할 일이 없다.
        E::UnlockAudio => None,
        // 호스트가 한다. 채팅과 프로필, 입력 소리는 호스트가 처리한 뒤 따로 알린다.
        E::Connect(_)
        | E::Disconnect { .. }
        | E::CheckReachable { .. }
        | E::Persist
        | E::StartTimer { .. }
        | E::CancelTimer(_)
        | E::PlayNotification(_)
        | E::Log(_)
        | E::ConsoleError(_)
        | E::ResumeFinished { .. }
        | E::CheckForUpdate
        | E::FetchMe
        | E::ShowPrompt { .. }
        | E::Chat(_)
        | E::Profile(_)
        | E::Audio(_)
        | E::View(V::ClearShownMembers) => None,
    }
}
