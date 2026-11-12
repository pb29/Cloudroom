//! 플랫폼 셸을 실제 호스트와 창에 붙여 돌려 본다 (macOS, Windows). 닫기 → 숨김, 다시 보이기, 트레이, 시스템 시작 항목, 중복 실행. (macOS는 Dock 숨김도, Windows는 최대화 막기와 비율 제한도)
//! 반드시 앱 폴더(macOS는 HOME, Windows는 CLOUDROOM_HOME)를 빈 폴더로 두고, 그 안의 settings.json이 로컬 주소(http://localhost:포트, http://127.0.0.1:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> target/debug/examples/e2e_shell (Windows: CLOUDROOM_HOME=<빈 폴더> target\debug\examples\e2e_shell.exe)
//! Windows의 시스템 시작 항목은 실제 사용자의 Run 레지스트리를 쓴다. 같은 이름의 값이 이미 있으면 건드리지 않고 건너뛴다.
#[cfg(not(any(target_os = "macos", windows)))]
fn main() {
    eprintln!("macOS와 Windows에서만 돌린다.");
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use cloudroom_app::{assets, host::Host, root::Root, shell};
    use cloudroom_core::macos_window;
    use gpui_kit::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::time::Duration;

    struct Keep(#[allow(dead_code)] Entity<Host>);
    impl Global for Keep {}

    /// NSWindow 포인터를 숫자로 꺼낸다. 닫기는 창을 고치는 중이 아닐 때 불러야 한다.
    fn ns_window(window: &Window) -> usize {
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::AppKit(h)) => macos_window::window_of_view(h.ns_view.as_ptr()) as usize,
            _ => 0,
        }
    }

    pub fn run() {
        // 두 번째로 켜진 프로세스는 여기서 첫 창을 부르고 끝난다.
        let Some(claim) = shell::claim_single_instance() else {
            println!("second instance: notified the first and exits");
            return;
        };
        let url = cloudroom_core::load_settings().server_url;
        assert!(url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {url}");
        let agent = std::path::PathBuf::from(std::env::var("HOME").expect("HOME")).join("Library/LaunchAgents/Cloudroom.plist");
        let (core, events) = cloudroom_core::start(assets::resources_dir());
        let app = gpui_kit::application();
        let pending = shell::prepare(&app, claim);
        app.run(move |cx| {
            gpui_kit::init(cx);
            let host = cx.new(|cx| Host::new(core, events, cx));
            cx.set_global(Keep(host.clone()));
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))), window_min_size: Some(size(px(714.0), px(519.0))), ..Default::default() };
            let for_window = host.clone();
            let (handle, _) = gpui_kit::open_window(options, cx, move |window, cx| {
                Host::attach_window(&for_window, window, cx);
                cx.new(|cx| Root::new(for_window.clone(), window, cx))
            })
            .expect("window");
            host.update(cx, |host, cx| host.begin(cx));
            shell::attach(pending, host.clone(), handle, cx);
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms: u64| executor.timer(Duration::from_millis(ms));
                let check = |name: &str, ok: bool| println!("{} {name}", if ok { "PASS" } else { "FAIL" });
                let ptr = handle.update(cx, |_, window, _| ns_window(window)).unwrap_or(0);
                let visible = || macos_window::is_visible(ptr as *mut _);
                let edit = |cx: &mut AsyncApp, f: fn(&mut cloudroom_logic::settings::Settings)| {
                    let _ = cx.update(|cx| host.update(cx, |h, cx| h.edit_settings(&f, true, cx)));
                };
                wait(1500).await;
                check("창이 보임", visible());
                check("트레이 아이콘이 있음 (기본값 켜짐)", cx.update(|cx| shell::has_tray(cx)));

                // 닫기 버튼: 닫히지 않고 숨는다.
                macos_window::perform_close(ptr as *mut _);
                wait(500).await;
                check("닫기를 누르면 숨음", !visible());
                check("창은 살아 있음", handle.update(cx, |_, _, _| ()).is_ok());
                cx.update(|cx| shell::show(cx));
                wait(500).await;
                check("다시 보임", visible());

                // 두 번째 인스턴스가 첫 창을 부른다.
                macos_window::perform_close(ptr as *mut _);
                wait(500).await;
                let status = std::process::Command::new(std::env::current_exe().expect("exe")).status();
                wait(800).await;
                check("두 번째 인스턴스는 바로 끝남", status.is_ok_and(|s| s.success()));
                check("두 번째 인스턴스가 첫 창을 다시 보임", visible());

                // 트레이를 끄면 아이콘이 사라지고, 켜면 돌아온다.
                edit(cx, |s| s.minimize_to_tray = false);
                wait(300).await;
                check("트레이를 끄면 아이콘이 없음", !cx.update(|cx| shell::has_tray(cx)));
                edit(cx, |s| s.minimize_to_tray = true);
                wait(300).await;
                check("트레이를 켜면 아이콘이 있음", cx.update(|cx| shell::has_tray(cx)));

                // 메뉴 막대에서만 표시: 닫으면 Dock 아이콘도 숨고, 보이면 돌아온다.
                edit(cx, |s| s.menu_bar_only_on_close = true);
                wait(300).await;
                macos_window::perform_close(ptr as *mut _);
                wait(500).await;
                check("메뉴 막대에서만 표시: 숨음", !visible());
                check("메뉴 막대에서만 표시: Dock 아이콘 숨음", macos_window::activation_policy() == 1);
                cx.update(|cx| shell::show(cx));
                wait(500).await;
                check("다시 보이면 Dock 아이콘도 돌아옴", visible() && macos_window::activation_policy() == 0);
                edit(cx, |s| s.menu_bar_only_on_close = false);

                // 시스템과 함께 실행: 등록 파일이 생기고 지워진다.
                edit(cx, |s| s.start_with_system = true);
                wait(500).await;
                let text = std::fs::read_to_string(&agent).unwrap_or_default();
                check("시스템 시작 항목이 생김", text.contains("--minimized") && text.contains("e2e_shell"));
                edit(cx, |s| s.start_with_system = false);
                wait(500).await;
                check("시스템 시작 항목이 지워짐", !agent.exists());
                check("설정이 그대로 저장됨", !cloudroom_core::load_settings().start_with_system);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        println!("{} 끝난 뒤 소켓 파일이 지워짐", if std::path::Path::new(&shell::socket_path(true)).exists() { "FAIL" } else { "PASS" });
    }
}

#[cfg(windows)]
mod win {
    use cloudroom_app::{assets, host::Host, root::Root, shell};
    use gpui_kit::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{sync::atomic::{AtomicBool, Ordering}, time::Duration};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::{GetWindowLongPtrW, IsWindowVisible, IsZoomed, PostMessageW, SendMessageW, GWL_STYLE, SC_MAXIMIZE, WM_CLOSE, WM_SIZING, WM_SYSCOMMAND, WS_MAXIMIZEBOX},
    };

    struct Keep(#[allow(dead_code)] Entity<Host>);
    impl Global for Keep {}

    /// 시스템 시작 항목이 들어가는 곳과 이름 (auto-launch가 Windows에서 쓰는 값).
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_NAME: &str = "Cloudroom";
    /// 이 점검이 Run 값을 만들었는지. 끝난 뒤 남아 있으면 지운다.
    static CREATED: AtomicBool = AtomicBool::new(false);
    /// 트레이를 끄고 닫았는데 앱이 끝나지 않았는지.
    static STILL_RUNNING: AtomicBool = AtomicBool::new(false);

    /// 창의 HWND를 숫자로 꺼낸다.
    fn hwnd_of(window: &Window) -> isize {
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    /// Run 키의 값을 읽는다. 없으면 None.
    fn run_value() -> Option<String> {
        let out = std::process::Command::new("reg").args(["query", RUN_KEY, "/v", RUN_NAME]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn remove_run_value() {
        let _ = std::process::Command::new("reg").args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"]).output();
    }

    pub fn run() {
        // 두 번째로 켜진 프로세스는 여기서 첫 창을 부르고 끝난다.
        let Some(claim) = shell::claim_single_instance() else {
            println!("second instance: notified the first and exits");
            return;
        };
        let url = cloudroom_core::load_settings().server_url;
        assert!(url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {url}");
        // 사용자의 실제 시작 항목이 이미 있으면 건드리지 않는다.
        let autostart_taken = run_value().is_some();
        let (core, events) = cloudroom_core::start(assets::resources_dir());
        let app = gpui_kit::application();
        let pending = shell::prepare(&app, claim);
        app.run(move |cx| {
            gpui_kit::init(cx);
            let host = cx.new(|cx| Host::new(core, events, cx));
            cx.set_global(Keep(host.clone()));
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))), window_min_size: Some(size(px(714.0), px(519.0))), ..Default::default() };
            let for_window = host.clone();
            let (handle, _) = gpui_kit::open_window(options, cx, move |window, cx| {
                Host::attach_window(&for_window, window, cx);
                cx.new(|cx| Root::new(for_window.clone(), window, cx))
            })
            .expect("window");
            host.update(cx, |host, cx| host.begin(cx));
            shell::attach(pending, host.clone(), handle, cx);
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms: u64| executor.timer(Duration::from_millis(ms));
                let check = |name: &str, ok: bool| println!("{} {name}", if ok { "PASS" } else { "FAIL" });
                let hwnd = handle.update(cx, |_, window, _| hwnd_of(window)).unwrap_or(0);
                let visible = || unsafe { IsWindowVisible(hwnd as HWND) } != 0;
                let close = || unsafe { PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0) };
                let edit = |cx: &mut AsyncApp, f: fn(&mut cloudroom_logic::settings::Settings)| {
                    let _ = cx.update(|cx| host.update(cx, |h, cx| h.edit_settings(&f, true, cx)));
                };
                wait(1500).await;
                check("HWND를 얻음", hwnd != 0);
                check("창이 보임", visible());
                check("트레이 아이콘이 있음 (기본값 켜짐)", cx.update(|cx| shell::has_tray(cx)));

                // 창에 건 제한: 최대화 버튼이 없고, 최대화 명령은 막히고, 끄는 크기는 비율 안으로 맞춰진다.
                let style = unsafe { GetWindowLongPtrW(hwnd as HWND, GWL_STYLE) } as usize;
                check("최대화 버튼 스타일이 없음", style & WS_MAXIMIZEBOX as usize == 0);
                unsafe { SendMessageW(hwnd as HWND, WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0) };
                check("최대화 명령이 막힘", unsafe { IsZoomed(hwnd as HWND) } == 0);
                let mut rect = RECT { left: 0, top: 0, right: 3000, bottom: 700 };
                let handled = unsafe { SendMessageW(hwnd as HWND, WM_SIZING, 2, &mut rect as *mut RECT as LPARAM) };
                let ratio = f64::from(rect.right - rect.left) / f64::from(rect.bottom - rect.top);
                check("너무 넓게 끌면 비율 안으로 맞춰짐", handled == 1 && rect.bottom == 700 && (ratio - shell::windows::MAX_ASPECT).abs() < 0.01);

                // 닫기 버튼: 닫히지 않고 숨는다.
                close();
                wait(500).await;
                check("닫기를 누르면 숨음", !visible());
                check("창은 살아 있음", handle.update(cx, |_, _, _| ()).is_ok());
                cx.update(|cx| shell::show(cx));
                wait(500).await;
                check("다시 보임", visible());

                // 두 번째 인스턴스가 첫 창을 부른다. 이 스레드를 막으면 상대가 보내는 메시지를 못 받으니 기다리지 않고 지켜본다.
                close();
                wait(500).await;
                let mut child = std::process::Command::new(std::env::current_exe().expect("exe")).stdout(std::process::Stdio::null()).spawn().expect("second instance");
                let mut status = None;
                for _ in 0..60 {
                    wait(100).await;
                    if let Ok(Some(done)) = child.try_wait() {
                        status = Some(done);
                        break;
                    }
                }
                if status.is_none() {
                    let _ = child.kill();
                }
                wait(500).await;
                check("두 번째 인스턴스는 바로 끝남", status.is_some_and(|s| s.success()));
                check("두 번째 인스턴스가 첫 창을 다시 보임", visible());

                // 트레이를 끄면 아이콘이 사라지고, 켜면 돌아온다.
                edit(cx, |s| s.minimize_to_tray = false);
                wait(300).await;
                check("트레이를 끄면 아이콘이 없음", !cx.update(|cx| shell::has_tray(cx)));
                edit(cx, |s| s.minimize_to_tray = true);
                wait(300).await;
                check("트레이를 켜면 아이콘이 있음", cx.update(|cx| shell::has_tray(cx)));

                // 시스템과 함께 실행: Run 값이 생기고 지워진다.
                if autostart_taken {
                    println!("SKIP 시스템 시작 항목: 이미 {RUN_NAME} 값이 있어 건드리지 않음");
                } else {
                    edit(cx, |s| s.start_with_system = true);
                    wait(500).await;
                    let value = run_value().unwrap_or_default();
                    CREATED.store(!value.is_empty(), Ordering::SeqCst);
                    check("시스템 시작 항목이 생김", value.contains("--minimized") && value.contains("e2e_shell"));
                    edit(cx, |s| s.start_with_system = false);
                    wait(500).await;
                    check("시스템 시작 항목이 지워짐", run_value().is_none());
                    check("설정이 그대로 저장됨", !cloudroom_core::load_settings().start_with_system);
                }

                // 트레이가 꺼져 있으면 닫기는 앱을 끝낸다 (끝났으면 STILL_RUNNING은 켜지지 않는다).
                edit(cx, |s| s.minimize_to_tray = false);
                wait(300).await;
                close();
                wait(1500).await;
                STILL_RUNNING.store(true, Ordering::SeqCst);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        println!("{} 트레이가 꺼져 있을 때 닫기는 앱을 끝냄", if STILL_RUNNING.load(Ordering::SeqCst) { "FAIL" } else { "PASS" });
        // 점검이 만든 시작 항목이 남아 있으면 지운다.
        if CREATED.load(Ordering::SeqCst) && run_value().is_some() {
            remove_run_value();
            println!("FAIL 시스템 시작 항목이 남아 있어 지움");
        }
    }
}
