// Cloudroom 설치 프로그램. 하나의 실행 파일이 설치/업데이트/제거를 모두 맡는다.
//  - 설치 프로그램(Cloudroom64Setup.exe): 뒤에 압축한 앱이 붙어 있다. 실행하면 설치 화면이 나온다.
//  - 업데이트: 앱의 자동 업데이트가 `/P /UPDATE /R`로 실행한다. 질문 없이 설치하고 앱을 다시 실행한다.
//  - 제거 프로그램(설치 폴더의 uninstall.exe): 설치 프로그램 본체만 복사한 것이다. 제어판의 제거가 실행한다.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("Cloudroom 설치 프로그램은 Windows에서만 사용합니다.");
}

#[cfg(windows)]
mod install;
#[cfg(windows)]
mod payload;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod velopack;

#[cfg(windows)]
mod app {
    use super::{install, payload, sys, uninstall};
    use std::{
        path::{Path, PathBuf},
        process::Command,
        sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
        thread,
        time::Duration,
    };
    use tao::{
        dpi::{LogicalSize, PhysicalPosition},
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::windows::{IconExtWindows, WindowBuilderExtWindows},
        window::{Icon, WindowBuilder},
    };
    use wry::{WebContext, WebViewBuilder};

    const HTML: &str = include_str!("ui.html");
    const WIDTH: f64 = 400.0;

    #[derive(Default)]
    struct Args {
        uninstall: bool,
        stage2: bool,
        update: bool,
        relaunch: bool,
        keep: bool,
        no_system: bool,
        /// 화면 없이 제거한다. (`/silent`, 설정 파일까지 지우려면 `/deletesettings`)
        silent: bool,
        delete_settings: bool,
        dir: Option<PathBuf>,
    }

    impl Args {
        fn parse() -> Self {
            let mut args = Args::default();
            for raw in std::env::args().skip(1) {
                let lower = raw.to_ascii_lowercase();
                match lower.as_str() {
                    "/uninstall" => args.uninstall = true,
                    "/stage2" => args.stage2 = true,
                    "/update" => args.update = true,
                    "/r" | "/relaunch" => args.relaunch = true,
                    "/keep" => args.keep = true,
                    "/nosystem" => args.no_system = true,
                    "/silent" => args.silent = true,
                    "/deletesettings" => args.delete_settings = true,
                    // /P(passive)는 업데이트 모드에서 항상 질문 없이 진행하므로 따로 구분하지 않는다.
                    "/p" | "/passive" | "/s" => {}
                    // 절대 경로만 받는다. (빈 값이나 상대 경로로 엉뚱한 곳에 설치하지 않도록)
                    _ if lower.starts_with("/d=") => args.dir = Some(PathBuf::from(raw[3..].trim_matches('"'))).filter(|dir| dir.is_absolute()),
                    _ => {}
                }
            }
            args
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Install,
        Update,
        Uninstall,
    }

    enum UserEvent {
        Js(String),
        Drag,
        Size(f64),
        Ready,
        Install,
        Launch,
        Uninstall(bool),
        Exit,
    }

    struct Shared {
        mode: Mode,
        args: Args,
        exe: PathBuf,
        payload: Option<payload::Payload>,
        dir: Option<PathBuf>,
        installed_app: Mutex<Option<PathBuf>>,
        /// 설치가 끝까지 성공했는지. 성공한 뒤에만 설치 프로그램 파일을 지운다. (중간에 닫거나 실패하면 다시 쓸 수 있게 남긴다)
        completed: AtomicBool,
    }

    fn js_string(text: &str) -> String {
        serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
    }

    pub fn main() {
        let args = Args::parse();
        let Ok(exe) = std::env::current_exe() else { return };
        let payload = payload::locate(&exe);
        let uninstall = args.uninstall || payload.is_none();

        // 제거 프로그램은 설치 폴더 안의 자기 파일을 지울 수 없으므로, 임시 폴더에 복사해서 다시 실행한다.
        if uninstall && !args.stage2 {
            let copy = std::env::temp_dir().join(format!("cloudroom-uninstall-{}.exe", std::process::id()));
            if std::fs::copy(&exe, &copy).is_ok() {
                let mut command = Command::new(&copy);
                command.args(std::env::args().skip(1)).args(["/uninstall", "/stage2"]);
                if command.spawn().is_ok() {
                    return;
                }
            }
        }

        let mode = if uninstall {
            Mode::Uninstall
        } else if args.update {
            Mode::Update
        } else {
            Mode::Install
        };
        let dir = match mode {
            Mode::Uninstall => args.dir.clone().or_else(sys::registered_install_dir),
            _ => Some(args.dir.clone().or_else(sys::registered_install_dir).unwrap_or_else(sys::default_install_dir)),
        };
        if mode == Mode::Uninstall && args.silent {
            if let Some(dir) = dir.as_ref().filter(|dir| dir.exists()) {
                let settings = uninstall::Settings { delete_settings: args.delete_settings, system: !args.no_system };
                let _ = uninstall::run(dir, &settings, &mut |_| {});
            }
            if args.stage2 && !args.keep {
                sys::delete_later(&[exe], &[]);
            }
            return;
        }
        run_ui(Arc::new(Shared { mode, args, exe, payload, dir, installed_app: Mutex::new(None), completed: AtomicBool::new(false) }));
    }

    fn run_ui(shared: Arc<Shared>) {
        let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
        let proxy = event_loop.create_proxy();
        let window = WindowBuilder::new()
            .with_title("Cloudroom")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_undecorated_shadow(false)
            // 실행 파일에 넣은 아이콘(리소스 1번)을 작업 표시줄 등에 쓴다.
            .with_window_icon(Icon::from_resource(1, None).ok())
            .with_taskbar_icon(Icon::from_resource(1, None).ok())
            .with_visible(false)
            .with_inner_size(LogicalSize::new(WIDTH, 300.0))
            .build(&event_loop)
            .expect("창을 만들지 못했습니다.");

        let data_dir = std::env::temp_dir().join(format!("Cloudroom-setup-ui-{}", std::process::id()));
        let mut context = WebContext::new(Some(data_dir.clone()));
        let mode_name = match shared.mode {
            Mode::Install => "install",
            Mode::Update => "update",
            Mode::Uninstall => "uninstall",
        };
        let ipc_proxy = proxy.clone();
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_transparent(true)
            .with_html(HTML)
            .with_initialization_script(format!("window.__MODE = '{mode_name}';"))
            .with_ipc_handler(move |request| {
                let body = request.body().as_str();
                let event = match body {
                    "ready" => UserEvent::Ready,
                    "install" => UserEvent::Install,
                    "drag" => UserEvent::Drag,
                    "launch" => UserEvent::Launch,
                    "close" => UserEvent::Exit,
                    "uninstall:0" => UserEvent::Uninstall(false),
                    "uninstall:1" => UserEvent::Uninstall(true),
                    _ => match body.strip_prefix("size:").and_then(|value| value.parse::<f64>().ok()) {
                        Some(height) => UserEvent::Size(height),
                        None => return,
                    },
                };
                let _ = ipc_proxy.send_event(event);
            })
            .build(&window)
            .expect("화면을 만들지 못했습니다. (WebView2가 필요합니다)");

        let mut first_size = true;
        let mut started = false;
        let worker_proxy = proxy.clone();
        let delete_self = match shared.mode {
            Mode::Uninstall => shared.args.stage2 && !shared.args.keep,
            _ => shared.payload.is_some() && !shared.args.keep,
        };

        event_loop.run(move |event, _, control_flow| {
            *control_flow = ControlFlow::Wait;
            match event {
                Event::UserEvent(UserEvent::Js(script)) => {
                    let _ = webview.evaluate_script(&script);
                }
                Event::UserEvent(UserEvent::Ready) => {
                    // 화면이 준비되면: 문제가 있으면 알리고, 업데이트는 바로 시작한다.
                    let problem = match shared.mode {
                        Mode::Uninstall if shared.dir.as_ref().is_none_or(|dir| !dir.exists()) => Some("설치 정보를 찾지 못했습니다."),
                        Mode::Install | Mode::Update if shared.payload.is_none() => Some("설치 파일이 올바르지 않습니다."),
                        _ => None,
                    };
                    if let Some(message) = problem {
                        let _ = webview.evaluate_script(&format!("window.__fatal({})", js_string(message)));
                    } else if shared.mode == Mode::Update && !started {
                        started = true;
                        start_install(shared.clone(), worker_proxy.clone());
                    }
                }
                Event::UserEvent(UserEvent::Install) => {
                    if !started && shared.payload.is_some() && shared.mode == Mode::Install {
                        started = true;
                        start_install(shared.clone(), worker_proxy.clone());
                    }
                }
                Event::UserEvent(UserEvent::Uninstall(delete_settings)) => {
                    if !started {
                        started = true;
                        start_uninstall(shared.clone(), worker_proxy.clone(), delete_settings);
                    }
                }
                Event::UserEvent(UserEvent::Launch) => {
                    if let Some(app) = shared.installed_app.lock().unwrap().clone() {
                        if let Err(error) = sys::launch(&app) {
                            if let Some(dir) = &shared.dir {
                                sys::fail(dir, &format!("launch failed: {error}"));
                            }
                        }
                    }
                    cleanup(&shared, delete_self, &data_dir);
                    *control_flow = ControlFlow::Exit;
                }
                Event::UserEvent(UserEvent::Drag) => {
                    let _ = window.drag_window();
                }
                Event::UserEvent(UserEvent::Size(height)) => {
                    window.set_inner_size(LogicalSize::new(WIDTH, height.clamp(120.0, 700.0)));
                    if first_size {
                        first_size = false;
                        center(&window);
                        window.set_visible(true);
                        window.set_focus();
                    }
                }
                Event::UserEvent(UserEvent::Exit) | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                    cleanup(&shared, delete_self, &data_dir);
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            }
        });
    }

    fn center(window: &tao::window::Window) {
        if let Some(monitor) = window.primary_monitor() {
            let screen = monitor.size();
            let origin = monitor.position();
            let size = window.outer_size();
            let x = origin.x + (screen.width as i32 - size.width as i32) / 2;
            let y = origin.y + (screen.height as i32 - size.height as i32) / 2;
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    /// 끝낼 때: 설치 프로그램 파일과 웹뷰 임시 폴더를 지운다.
    fn cleanup(shared: &Shared, delete_self: bool, data_dir: &Path) {
        let remove_exe = delete_self && (shared.mode == Mode::Uninstall || shared.completed.load(Ordering::SeqCst));
        let files = if remove_exe { vec![shared.exe.clone()] } else { Vec::new() };
        sys::delete_later(&files, &[data_dir.to_path_buf()]);
    }

    fn start_install(shared: Arc<Shared>, proxy: tao::event_loop::EventLoopProxy<UserEvent>) {
        thread::spawn(move || {
            let (Some(payload), Some(dir)) = (shared.payload.as_ref(), shared.dir.as_ref()) else { return };
            let settings = install::Settings { update: shared.mode == Mode::Update, system: !shared.args.no_system };
            let progress_proxy = proxy.clone();
            let mut progress = move |percent: f32| {
                let _ = progress_proxy.send_event(UserEvent::Js(format!("window.__progress({percent:.1})")));
            };
            progress(0.0);
            match install::run(&shared.exe, payload, dir, &settings, &mut progress) {
                Ok(app) => {
                    *shared.installed_app.lock().unwrap() = Some(app.clone());
                    shared.completed.store(true, Ordering::SeqCst);
                    let _ = proxy.send_event(UserEvent::Js("window.__done()".into()));
                    if shared.mode == Mode::Update {
                        // 업데이트는 질문 없이 끝낸다. 앱을 다시 실행하고 잠깐 완료 화면을 보여 준 뒤 닫는다.
                        if shared.args.relaunch {
                            if let Err(error) = sys::launch(&app) {
                                sys::fail(dir, &format!("relaunch failed: {error}"));
                            }
                        }
                        thread::sleep(Duration::from_millis(1200));
                        let _ = proxy.send_event(UserEvent::Exit);
                    }
                }
                Err(message) => {
                    sys::fail(dir, &format!("install error: {message}"));
                    if shared.mode == Mode::Update && shared.args.relaunch {
                        // 업데이트에 실패해도 이전 버전은 그대로이므로, 다시 켜고 앱이 재시도 안내를 띄우게 한다.
                        let _ = sys::launch_with(&dir.join(sys::APP_EXE), &["--update-failed"]);
                        thread::sleep(Duration::from_millis(500));
                        let _ = proxy.send_event(UserEvent::Exit);
                        return;
                    }
                    let _ = proxy.send_event(UserEvent::Js(format!("window.__fail({})", js_string(&message))));
                }
            }
        });
    }

    fn start_uninstall(shared: Arc<Shared>, proxy: tao::event_loop::EventLoopProxy<UserEvent>, delete_settings: bool) {
        thread::spawn(move || {
            let Some(dir) = shared.dir.as_ref() else { return };
            let settings = uninstall::Settings { delete_settings, system: !shared.args.no_system };
            let progress_proxy = proxy.clone();
            let mut progress = move |percent: f32| {
                let _ = progress_proxy.send_event(UserEvent::Js(format!("window.__progress({percent:.1})")));
            };
            match uninstall::run(dir, &settings, &mut progress) {
                Ok(()) => {
                    let _ = proxy.send_event(UserEvent::Js("window.__done()".into()));
                }
                Err(message) => {
                    let _ = proxy.send_event(UserEvent::Js(format!("window.__fail({})", js_string(&message))));
                }
            }
        });
    }
}

#[cfg(windows)]
fn main() {
    app::main();
}
