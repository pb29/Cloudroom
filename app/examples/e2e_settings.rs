//! 설정 창을 실제 호스트에 붙여 돌려 본다. 탭이 낸 이벤트가 설정 파일까지 가는지 확인하고 장면마다 PNG를 찍는다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 주소(http://localhost:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run -p cloudroom-app --example e2e_settings <저장폴더>
use cloudroom_app::settings::{SettingsTab, TabEvent};
use cloudroom_app::host::Msg;
use cloudroom_logic::{account::View, startup};
use common::{Stage, check, until, wait};
use gpui_kit::*;
use std::path::PathBuf;

mod common;

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("저장 폴더").into();
    std::fs::create_dir_all(&out).ok();
    let (core, events) = common::start_core();
    gpui_kit::application().run(move |cx| {
        let Stage { host, root, handle } = Stage::open(core, events, cx);
        cx.spawn(async move |cx| {
            let shot = |cx: &mut AsyncApp, name: &str| {
                common::capture(cx, handle, &out.join(format!("{name}.png")));
            };
            // 소리 탭이 낸 것처럼 이벤트를 보낸다. 패널과 뿌리 화면, 호스트를 차례로 지난다.
            let emit = |cx: &mut AsyncApp, event: TabEvent| {
                let _ = cx.update(|cx| {
                    let panel = root.read(cx).settings().cloned().expect("설정 화면이 닫혔다");
                    let sound = panel.read(cx).contents().sound.clone();
                    sound.update(cx, |_, cx| cx.emit(event));
                });
            };
            let set_tab = |cx: &mut AsyncApp, tab: SettingsTab| {
                let _ = cx.update(|cx| root.read(cx).settings().cloned().expect("panel").update(cx, |p, cx| p.set_tab(tab, cx)));
            };
            let saved = || cloudroom_core::load_settings();
            let live = |cx: &mut AsyncApp| cx.update(|cx| host.read(cx).settings().clone());

            check("홈에서 시작함", until(cx, 10_000, |cx| cx.update(|cx| host.read(cx).view()) == View::Home).await);
            // 코드 없이 참가를 누르면 알림이 토스트가 아니라 참가 버튼 위에 붙는다.
            let home = cx.update(|cx| root.read(cx).home().clone());
            let _ = cx.update(|cx| home.update(cx, |_, cx| cx.emit(cloudroom_app::home::HomeEvent::Join(String::new()))));
            let noticed = until(cx, 3000, |cx| cx.update(|cx| home.read(cx).notice_text()).is_some_and(|(anchor, text)| anchor == cloudroom_logic::session::NoticeAnchor::Join && text.as_ref() == "구름 코드를 6자리로 입력해 주세요.")).await;
            check("빈 코드 알림이 참가 버튼 위에 붙음", noticed);
            shot(cx, "0_join_notice");
            let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| root.update(cx, |r, cx| r.open_settings(window, cx))));
            check("설정 화면이 열림", until(cx, 3000, |cx| cx.update(|cx| root.read(cx).settings().is_some())).await);
            // 열리는 애니메이션이 끝난 뒤에 찍는다.
            wait(cx, 400).await;
            shot(cx, "1_open");

            emit(cx, TabEvent::edit(|s| s.volume = 77));
            check("고친 값이 파일에 저장됨", until(cx, 3000, |_| saved().volume == 77).await);
            emit(cx, TabEvent::drag(|s| s.volume = 12));
            // 저장되지 않아야 하는 것을 보므로 정해진 시간만큼 기다린다.
            wait(cx, 300).await;
            check("끄는 동안의 값은 저장하지 않음", live(cx).volume == 12 && saved().volume == 77);

            emit(cx, TabEvent::edit(|s| s.theme = "darkcloud".into()));
            set_tab(cx, SettingsTab::Display);
            check("테마가 저장됨", until(cx, 3000, |_| saved().theme == "darkcloud").await);
            wait(cx, 200).await;
            shot(cx, "2_darkcloud_display");

            emit(cx, TabEvent::edit(|s| s.log_enabled = true));
            set_tab(cx, SettingsTab::System);
            check("로그 켜기가 저장됨", until(cx, 3000, |_| saved().log_enabled).await);
            wait(cx, 200).await;
            shot(cx, "3_system_logging");

            emit(cx, TabEvent::Reset);
            wait(cx, 500).await;
            shot(cx, "4_reset_dialog");
            let _ = cx.update(|cx| host.update(cx, |h, cx| h.reset_settings(cx)));
            let reset = until(cx, 3000, |_| { let s = saved(); (s.volume, s.theme.as_str(), s.log_enabled) == (30, "cloudroom", false) }).await;
            check("초기화가 설정 창의 값을 되돌림", reset);
            let s = saved();
            check("초기화가 계정은 그대로 둠", s.nickname == live(cx).nickname && !s.nickname.is_empty());
            shot(cx, "5_after_reset");

            // 업데이트 팝업: 백엔드가 새 버전을 알린 것처럼 넣고, 버튼을 누른다.
            // 개발 빌드는 서버에 묻지 않고 "새 버전 없음"을 돌려주므로, 누르면 팝업이 사라지고 최신이라는 알림이 뜬다.
            let popup = cx.update(|cx| root.read(cx).update_popup().clone());
            let info = serde_json::from_value(serde_json::json!({ "version": "9.9.9", "sha256": "aa", "url": "http://localhost/none" })).ok();
            let _ = cx.update(|cx| host.update(cx, |h, cx| h.send(Msg::Startup(startup::Input::UpdateInfo(info)), cx)));
            check("새 버전 팝업이 뜸", until(cx, 3000, |cx| cx.update(|cx| popup.read(cx).view().is_some_and(|v| v.button == Some("업데이트")))).await);
            shot(cx, "6_update_popup");
            let _ = cx.update(|cx| popup.update(cx, |p, cx| p.press(cx)));
            check("최신 버전이면 팝업이 사라짐", until(cx, 5000, |cx| cx.update(|cx| popup.read(cx).view().is_none())).await);
            // 알림이 다 뜬 뒤에 찍는다.
            wait(cx, 300).await;
            shot(cx, "7_update_latest");

            // 입력 모니터링 안내 창. 예제는 시스템에 권한을 묻지 않고 창만 띄워 본다.
            let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| root.update(cx, |r, cx| r.open_input_access_dialog(window, cx))));
            wait(cx, 500).await;
            shot(cx, "8_input_access");
            let dialog = cx.update(|cx| root.read(cx).input_access_dialog().cloned());
            if let Some(dialog) = dialog {
                let _ = cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(cloudroom_app::ui::modal::ModalEvent::Chosen("later".into()))));
            }
            check("나중에를 누르면 안내 창이 닫힘", until(cx, 3000, |cx| cx.update(|cx| root.read(cx).input_access_dialog().is_none())).await);
            common::finish(cx);
        })
        .detach();
    });
}
