// 정식 빌드는 Windows에서 콘솔 창을 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cloudroom_app::{assets, host, root, shell};
use gpui::*;

/// 호스트를 앱이 끝날 때까지 붙잡아 둔다. 화면은 여기서 꺼내 구독한다.
struct HostHandle(#[allow(dead_code)] Entity<host::Host>);

impl Global for HostHandle {}

fn main() {
    // 제거 프로그램이 로그인 토큰을 지우라고 부른 경우. 가장 먼저 본다.
    if std::env::args().any(|arg| arg == "--forget-login") { return cloudroom_core::secrets::purge(); }
    // Linux 업데이트가 새 파일이 이 컴퓨터에서 실행되는지 보려고 부른 경우. 여기까지 왔으면 된 것이다.
    if std::env::args().any(|arg| arg == "--update-check") { return; }
    // 0.2.1까지 쓰던 Velopack이 설치, 업데이트, 제거 때 앱을 이런 인자로 부른다. 할 일이 없으므로 바로 끝낸다.
    if std::env::args().any(|arg| arg.starts_with("--veloapp-")) { return; }
    // Windows: "관리자 권한으로 실행"이 켜져 있고 지금 관리자가 아니면, UAC 동의를 받은 뒤 원본 인자를 물려주며 다시 켠다.
    // 시스템 시작(--minimized)으로도 이 길을 타므로 "시스템과 함께 시작"도 관리자 권한으로 켜진다. 성공하면 여기서 끝낸다.
    #[cfg(windows)]
    if shell::elevate_at_startup() { return; }
    // 이미 켜져 있으면 그 창을 앞으로 부르고 끝낸다.
    let Some(claim) = shell::claim_single_instance() else { return };
    // 화면보다 먼저 백엔드를 켠다. 이벤트는 호스트가 받아 간다.
    let (core, events) = cloudroom_core::start(assets::resources_dir());
    let app = gpui_platform::application();
    let pending = shell::prepare(&app, claim);
    app.run(move |cx| {
        gpui_base::init(cx);
        cloudroom_app::font::init(cx);
        let host = cx.new(|cx| host::Host::with_core(core, events, cx));
        cx.set_global(HostHandle(host.clone()));
        // 시스템 시작 항목(--minimized)으로 켜졌고 트레이가 켜져 있으면 창을 처음부터 숨긴다. 트레이 클릭으로 다시 보여 준다.
        // 설정은 core::start가 이미 읽어 두었다(cloudroom_core::minimize_to_tray).
        let hidden = cloudroom_core::started_minimized() && shell::start_hidden(cfg!(target_os = "macos"), cloudroom_core::minimize_to_tray());
        let for_window = host.clone();
        let open = move |bounds: Option<WindowBounds>, cx: &mut App| {
            let options = WindowOptions {
                window_bounds: Some(bounds.unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx)))),
                // 실제로 줄일 수 있는 가장 작은 크기.
                window_min_size: Some(size(px(714.0), px(519.0))),
                titlebar: Some(cloudroom_app::chrome::titlebar_options("Cloudroom")),
                show: !hidden,
                #[cfg(target_os = "linux")]
                app_id: Some(shell::APP_ID.to_owned()),
                #[cfg(target_os = "linux")]
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            };
            let for_window = for_window.clone();
            let (window, _) = cloudroom_app::open_window(options, cx, move |window, cx| {
                host::Host::attach_window(&for_window, window, cx);
                // 뿌리 화면이 호스트를 보고 입력 단계와 홈을 바꿔 그린다.
                let root = cx.new(|cx| root::Root::new(for_window.clone(), window, cx));
                // macOS: 입력 모니터링 권한이 없으면 안내한다.
                root.update(cx, |root, cx| root.enable_input_access_prompt(window, cx));
                root
            })
            .expect("window");
            window
        };
        let window = open(None, cx);
        host.update(cx, |host, cx| host.begin(cx));
        // 설정을 읽은 뒤에 트레이, 닫기 동작, 창 제한을 붙인다. 시스템 시작으로 켜졌으면 여기서 숨긴다.
        shell::attach(pending, host, window, cx);
        #[cfg(target_os = "linux")]
        shell::set_open(std::rc::Rc::new(open), cx);
    });
}
