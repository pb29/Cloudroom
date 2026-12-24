//! 플랫폼 셸: 트레이(메뉴 막대) 아이콘, 창 닫기와 숨기기, Dock 표시, 시스템과 함께 실행, 중복 실행 막기, 창 크기 제한.
//! 옛 Tauri 클라이언트의 run()과 그 주변(client/src-tauri/src/lib.rs L1304-1440, L1597-1700)을 옮겼다.
//!
//! 쓰는 순서: `claim_single_instance` → `prepare`(앱을 돌리기 전) → 창을 연 뒤 `attach`.
use crate::host::Host;
#[cfg(any(windows, target_os = "linux"))]
use crate::host::HostEvent;
use cloudroom_core as core;
use futures::{channel::mpsc, StreamExt};
use gpui::*;

pub mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use core::LINUX_APP_ID as APP_ID;

/// 번들 식별자. 중복 실행을 막는 이름에 쓴다 (tauri.conf.json의 identifier).
const BUNDLE_ID: &str = "com.cloudroom.desktop";
/// 시스템 시작 항목의 이름 (옛 클라이언트의 productName).
const AUTOSTART_NAME: &str = "Cloudroom";
/// 트레이 메뉴의 종료 항목.
#[cfg(not(target_os = "linux"))]
const EXIT_ID: &str = "exit";

/// 트레이 아이콘. macOS 메뉴 막대에는 흰 구름을 템플릿 이미지로 쓴다.
#[cfg(target_os = "macos")]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../assets/cloud_menubar.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../assets/icon/cloudroom-icon.png");

actions!(cloudroom, [Quit]);

/// 창 밖(트레이, 다른 인스턴스)에서 오는 명령.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// 창을 다시 보이고 앞으로 가져온다.
    Show,
    /// 앱을 끝낸다.
    Quit,
    /// 트레이 아이콘을 보여 주던 패널이 사라졌다(Linux만). 숨긴 창을 다시 부를 길이 없으므로 보인다.
    #[cfg(target_os = "linux")]
    TrayLost,
}

/// 창을 (다시) 여는 함수. 자리를 주면 그 크기로 연다. Linux는 숨긴 창을 이것으로 다시 연다.
#[cfg(target_os = "linux")]
pub type Open = std::rc::Rc<dyn Fn(Option<WindowBounds>, &mut App) -> AnyWindowHandle>;

#[cfg(target_os = "linux")]
type Tray = linux::Tray;
#[cfg(not(target_os = "linux"))]
type Tray = tray_icon::TrayIcon;

/// 창을 닫으려 할 때 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// 창만 숨긴다. `hide_dock`이면 Dock 아이콘도 숨긴다.
    Hide { hide_dock: bool },
    /// 앱을 끝낸다.
    Quit,
}

/// 닫기 버튼의 규칙. macOS는 늘 숨기고, Windows는 트레이가 켜져 있을 때만 숨긴다.
/// Dock 아이콘은 트레이 아이콘이 다시 여는 유일한 길일 때만, 곧 둘 다 켜져 있을 때만 숨긴다.
pub fn close_action(is_mac: bool, tray: bool, menu_bar_only: bool) -> CloseAction {
    if is_mac || tray { CloseAction::Hide { hide_dock: menu_bar_only && tray } } else { CloseAction::Quit }
}

/// 시스템 시작(--minimized)으로 켜졌을 때 창을 숨길지(true) 최소화할지(false).
pub fn start_hidden(is_mac: bool, tray: bool) -> bool {
    is_mac || tray
}

/// 중복 실행을 막는 소켓의 경로. 개발 빌드는 따로 쓰고, 점검용으로 CLOUDROOM_INSTANCE_ID를 주면 그것도 따로 쓴다.
#[cfg(target_os = "linux")]
pub fn socket_path(dev: bool) -> String {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_owned());
    let extra = std::env::var("CLOUDROOM_INSTANCE_ID").ok().filter(|value| !value.is_empty()).or(dev.then(|| "dev".to_owned()));
    format!("{dir}/{BUNDLE_ID}{}.sock", extra.map(|extra| format!("-{extra}")).unwrap_or_default())
}

/// 중복 실행을 막는 소켓의 경로 (tauri-plugin-single-instance와 같은 이름). 개발 빌드는 따로 쓴다.
#[cfg(not(target_os = "linux"))]
pub fn socket_path(dev: bool) -> String {
    // 점검용으로 CLOUDROOM_INSTANCE_ID를 주면 설치된 앱과 따로 켤 수 있다.
    let extra = std::env::var("CLOUDROOM_INSTANCE_ID").ok().filter(|value| !value.is_empty()).map(|extra| format!("_{extra}")).unwrap_or_default();
    format!("/tmp/{}_si{}{extra}.sock", BUNDLE_ID.replace(['.', '-'], "_"), if dev { "_dev" } else { "" })
}

/// 첫 인스턴스라는 표식. 끝날 때 `release`한다.
pub struct Claim {
    #[cfg(unix)]
    listener: std::os::unix::net::UnixListener,
    #[cfg(windows)]
    native: windows::Claim,
    #[cfg(windows)]
    wake: std::sync::Arc<std::sync::Mutex<Option<mpsc::UnboundedSender<Cmd>>>>,
}

/// 이미 켜진 Cloudroom이 있으면 그 창을 앞으로 부르고 None을 돌려준다. 호출한 쪽은 바로 끝낸다.
#[cfg(unix)]
pub fn claim_single_instance() -> Option<Claim> {
    use std::{io::Write, os::unix::net::{UnixListener, UnixStream}};
    core::wait_for_relaunch();
    let path = socket_path(core::is_dev_build());
    if let Ok(mut stream) = UnixStream::connect(&path) {
        // 옛 클라이언트와 같은 형식: 작업 폴더, 빈 칸 둘, 인자들.
        let cwd = std::env::current_dir().unwrap_or_default();
        let _ = write!(stream, "{}\0\0{}", cwd.to_str().unwrap_or_default(), std::env::args().collect::<Vec<_>>().join("\0"));
        return None;
    }
    // 받는 쪽이 없는 낡은 소켓 파일은 지우고 새로 연다.
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => Some(Claim { listener }),
        Err(error) => {
            // 소켓을 못 열어도 앱은 켠다. 중복 실행만 막지 못한다.
            core::write_diagnostic_log(format!("single instance socket failed: {error}"));
            UnixListener::bind(format!("{path}.{}", std::process::id())).ok().map(|listener| Claim { listener })
        }
    }
}

#[cfg(windows)]
pub fn claim_single_instance() -> Option<Claim> {
    core::wait_for_relaunch();
    let wake = std::sync::Arc::new(std::sync::Mutex::new(None::<mpsc::UnboundedSender<Cmd>>));
    let for_callback = wake.clone();
    let id = if core::is_dev_build() { format!("{BUNDLE_ID}-dev") } else { BUNDLE_ID.to_owned() };
    // 점검용: 이 값을 주면 설치된 앱과 따로 켤 수 있다. (같은 이름의 뮤텍스를 쓰는 앱끼리만 서로 막기 때문이다)
    let id = std::env::var("CLOUDROOM_INSTANCE_ID").ok().filter(|value| !value.is_empty()).map_or(id, |extra| format!("{BUNDLE_ID}-{extra}"));
    let native = windows::claim(&id, move || {
        if let Ok(slot) = for_callback.lock() && let Some(tx) = slot.as_ref() {
            let _ = tx.unbounded_send(Cmd::Show);
        }
    })?;
    Some(Claim { native, wake })
}

impl Claim {
    /// 다른 인스턴스가 켜질 때마다 `tx`로 Show를 보내기 시작한다.
    fn listen(&self, tx: mpsc::UnboundedSender<Cmd>) {
        #[cfg(unix)]
        if let Ok(listener) = self.listener.try_clone() {
            std::thread::Builder::new()
                .name("cloudroom-single-instance".into())
                .spawn(move || {
                    for stream in listener.incoming() {
                        if stream.is_ok() && tx.unbounded_send(Cmd::Show).is_err() {
                            break;
                        }
                    }
                })
                .ok();
        }
        #[cfg(windows)]
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(tx);
        }
    }

    /// 표식을 돌려준다. 앱이 끝날 때 부른다.
    fn release(&self) {
        #[cfg(unix)]
        if let Ok(address) = self.listener.local_addr() && let Some(path) = address.as_pathname() {
            let _ = std::fs::remove_file(path);
        }
        #[cfg(windows)]
        windows::release(&self.native);
    }
}

/// 앱을 돌리기 전에 걸어 둔 것. `attach`에 넘긴다.
pub struct Pending {
    claim: Claim,
    rx: mpsc::UnboundedReceiver<Cmd>,
    #[cfg(target_os = "linux")]
    tx: mpsc::UnboundedSender<Cmd>,
}

/// 트레이와 다른 인스턴스, Dock 클릭의 알림을 받을 준비를 한다. `Application::run` 전에 부른다.
pub fn prepare(app: &Application, claim: Claim) -> Pending {
    let (tx, rx) = mpsc::unbounded();
    // 트레이의 사건은 어느 스레드에서든 올 수 있어 통로로만 넘긴다.
    #[cfg(not(target_os = "linux"))]
    watch_tray(&tx);
    claim.listen(tx.clone());
    // 숨긴 뒤 Dock 아이콘을 누르면 다시 보인다.
    app.on_reopen(show);
    Pending { claim, rx, #[cfg(target_os = "linux")] tx }
}

#[cfg(not(target_os = "linux"))]
fn watch_tray(tx: &mpsc::UnboundedSender<Cmd>) {
    let menu_tx = tx.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
        let cmd = match event.id.as_ref() {
            EXIT_ID => Cmd::Quit,
            _ => return,
        };
        let _ = menu_tx.unbounded_send(cmd);
    }));
    let tray_tx = tx.clone();
    tray_icon::TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
        if let tray_icon::TrayIconEvent::Click { button: tray_icon::MouseButton::Left, button_state: tray_icon::MouseButtonState::Up, .. } = event {
            let _ = tray_tx.unbounded_send(Cmd::Show);
        }
    }));
}

/// 셸을 앱이 끝날 때까지 붙잡아 둔다.
struct ShellHandle(Entity<Shell>);

impl Global for ShellHandle {}

/// 붙여 둔 셸에 일을 시킨다. 아직 붙이지 않았으면 아무것도 하지 않는다.
fn with_shell(cx: &mut App, f: impl FnOnce(&mut Shell, &mut Context<Shell>)) {
    if let Some(shell) = cx.try_global::<ShellHandle>().map(|handle| handle.0.clone()) {
        shell.update(cx, f);
    }
}

/// 숨겨졌거나 최소화된 창을 다시 보인다.
pub fn show(cx: &mut App) {
    with_shell(cx, Shell::show);
}

/// 재시작 팝업에서 [다시 시작]을 눌렀다: `desired_admin` 권한에 맞게 앱을 다시 켠다. 성공하면 지금 앱은 끝낸다.
pub fn relaunch_for_admin(desired_admin: bool, cx: &mut App) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (desired_admin, cx);
        Err("관리자 권한은 Windows에서만 바꿀 수 있어요.".to_owned())
    }
    #[cfg(windows)]
    {
        // 새 인스턴스는 이 프로세스가 끝날 때까지 기다린다(--relaunch).
        windows::relaunch(desired_admin, &[])?;
        cx.quit();
        Ok(())
    }
}

/// Windows 시작: "관리자 권한으로 실행"이 켜져 있고 지금 프로세스가 관리자가 아니면, 원본 인자를 물려주며 UAC 동의 후 다시 켠다.
/// 성공하면 이 프로세스는 끝나야 한다. 시스템 시작으로 켜졌으면 --minimized도 따라간다.
pub fn elevate_at_startup() -> bool {
    #[cfg(not(windows))]
    {
        false
    }
    #[cfg(windows)]
    {
        if windows::is_elevated() || !cloudroom_core::load_settings().run_as_admin {
            return false;
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        match windows::relaunch(true, &args) {
            Ok(()) => true,
            // 동의를 얻지 못했으면 일반 권한으로 계속 돈다. 설정은 다음 시작부터 적용된다.
            Err(error) => {
                core::write_diagnostic_log(format!("admin relaunch at startup failed: {error}"));
                false
            }
        }
    }
}

/// 트레이 아이콘이 지금 있는지. 예제에서 확인할 때 쓴다.
pub fn has_tray(cx: &App) -> bool {
    cx.try_global::<ShellHandle>().is_some_and(|handle| handle.0.read(cx).has_tray())
}

/// 설정에서 셸이 보는 값.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Flags {
    tray: bool,
    menu_bar_only: bool,
    autostart: bool,
    admin: bool,
}

impl Flags {
    fn of(host: &Host) -> Self {
        let s = host.settings();
        Self { tray: s.minimize_to_tray, menu_bar_only: s.menu_bar_only_on_close, autostart: s.start_with_system, admin: s.run_as_admin }
    }
}

/// 창 하나의 플랫폼 셸.
pub struct Shell {
    host: Entity<Host>,
    window: AnyWindowHandle,
    /// 트레이 아이콘. 놓으면 사라진다.
    tray: Option<Tray>,
    flags: Flags,
    claim: Claim,
    #[cfg(target_os = "linux")]
    tx: mpsc::UnboundedSender<Cmd>,
    /// 창을 다시 여는 함수.
    #[cfg(target_os = "linux")]
    open: Option<Open>,
    /// 숨긴(닫은) 창의 자리와, 그동안 와서 다시 열 때 보여 줄 물음.
    #[cfg(target_os = "linux")]
    closed: Option<(WindowBounds, Vec<HostEvent>)>,
}

/// 창을 연 뒤 셸을 붙인다. 호스트의 시작 흐름을 돌리기 시작한 뒤에 불러야 설정이 읽혀 있다.
pub fn attach(pending: Pending, host: Entity<Host>, window: AnyWindowHandle, cx: &mut App) {
    let Pending { claim, mut rx, #[cfg(target_os = "linux")] tx } = pending;
    let flags = Flags::of(host.read(cx));
    let shell = cx.new(|cx| {
        cx.observe(&host, |shell: &mut Shell, _, cx| shell.sync(cx)).detach();
        #[cfg(target_os = "linux")]
        cx.subscribe(&host, |shell: &mut Shell, _, event: &HostEvent, _| {
            if let Some((_, missed)) = &mut shell.closed && matches!(event, HostEvent::ReturnDialog(_) | HostEvent::OpenChangelog { .. }) {
                missed.push(event.clone());
            }
        })
        .detach();
        Shell {
            host: host.clone(), window, tray: None, flags, claim,
            #[cfg(target_os = "linux")] tx,
            #[cfg(target_os = "linux")] open: None,
            #[cfg(target_os = "linux")] closed: None,
        }
    });
    cx.set_global(ShellHandle(shell.clone()));

    // 종료: 앱 메뉴와 Cmd+Q, 그리고 창이 정말 닫혔을 때.
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    cx.set_menus(vec![Menu { name: "Cloudroom".into(), items: vec![MenuItem::action("Cloudroom 종료", Quit)], disabled: false }]);
    #[cfg(not(target_os = "linux"))]
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    // Linux는 창을 숨길 때도 닫는다.
    #[cfg(target_os = "linux")]
    {
        cx.set_quit_mode(QuitMode::Explicit);
        cx.on_window_closed(|cx, _| cx.defer(|cx| with_shell(cx, |shell, cx| if shell.closed.is_none() { cx.quit() }))).detach();
    }
    let for_quit = shell.downgrade();
    cx.on_app_quit(move |cx| {
        let _ = for_quit.update(cx, |shell, _| {
            shell.tray = None;
            shell.claim.release();
        });
        async {}
    })
    .detach();

    bind_window(shell.downgrade(), window, cx);

    // 통로로 온 명령은 올 때만 깨어나 처리한다.
    cx.spawn(async move |cx| {
        while let Some(cmd) = rx.next().await {
            cx.update(|cx| match cmd {
                Cmd::Show => show(cx),
                Cmd::Quit => cx.quit(),
                #[cfg(target_os = "linux")]
                Cmd::TrayLost => with_shell(cx, |shell, cx| if shell.closed.is_some() { shell.show(cx) }),
            });
        }
    })
    .detach();

    shell.update(cx, |shell, cx| shell.start(cx));
}

/// 창에 크기 제한과 닫기 버튼의 규칙을 건다.
fn bind_window(shell: WeakEntity<Shell>, window: AnyWindowHandle, cx: &mut App) {
    // 창 제한과 원시 입력 등록에는 core 핸들이 필요하다. 호스트는 백엔드 뒤에 두고 있어 core에서 직접 얻는다.
    let core_handle = cloudroom_core::shim::current();
    let _ = window.update(cx, |_, window, cx| {
        if let Some(core) = &core_handle {
            native::restrict(window, core);
        }
        window.on_window_should_close(cx, move |window, cx| shell.update(cx, |shell, cx| shell.close_requested(window, cx)).unwrap_or(true));
    });
}

/// 창을 다시 여는 함수를 정한다. `attach` 바로 뒤에 부른다.
#[cfg(target_os = "linux")]
pub fn set_open(open: Open, cx: &mut App) {
    with_shell(cx, |shell, _| shell.open = Some(open));
}

/// 직접 그린 닫기 단추를 눌렀다.
#[cfg(target_os = "linux")]
pub fn close(window: &mut Window, cx: &mut App) {
    let mut close = true;
    with_shell(cx, |shell, cx| close = shell.close_requested(window, cx));
    if close {
        window.remove_window();
    }
}

impl Shell {
    /// 트레이 아이콘이 있는지. Linux는 아이콘을 보여 주는 패널이 있어야 한다.
    fn has_tray(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.tray.as_ref().is_some_and(Tray::is_online);
        #[cfg(not(target_os = "linux"))]
        self.tray.is_some()
    }

    /// 켤 때의 설정을 적용한다 (main.js L3217-3222).
    fn start(&mut self, cx: &mut Context<Self>) {
        let flags = self.flags;
        self.set_tray(flags.tray);
        // 앱 경로가 바뀌었을 수 있으므로(업데이트) 켜져 있으면 등록을 다시 맞춘다. 실패해도 알리지 않는다.
        if flags.autostart {
            let _ = set_autostart(true);
        }
        if core::started_minimized() {
            if start_hidden(cfg!(target_os = "macos"), if cfg!(target_os = "linux") { self.has_tray() } else { flags.tray }) {
                self.hide(flags.menu_bar_only && flags.tray, cx);
            } else {
                let _ = self.window.update(cx, |_, window, _| window.minimize_window());
            }
        }
    }

    /// 설정이 바뀌었으면 트레이, Dock, 시스템 시작 항목을 맞춘다 (main.js L2791-2805).
    fn sync(&mut self, cx: &mut Context<Self>) {
        let now = Flags::of(self.host.read(cx));
        let before = std::mem::replace(&mut self.flags, now);
        if now.tray != before.tray {
            self.set_tray(now.tray);
        }
        // 메뉴 막대에서만 표시를 끄면 숨어 있던 Dock 아이콘을 되살린다.
        if before.menu_bar_only && !now.menu_bar_only {
            cx.set_activation_policy(ActivationPolicy::Regular);
        }
        if now.autostart != before.autostart
            && let Err(error) = set_autostart(now.autostart)
        {
            core::write_diagnostic_log(format!("start with system failed: {error}"));
            // 바꾸지 못했으면 스위치를 되돌리고 알린다.
            self.flags.autostart = before.autostart;
            let host = self.host.clone();
            cx.defer(move |cx| {
                host.update(cx, |host, cx| {
                    host.edit_settings(&move |s| s.start_with_system = before.autostart, true, cx);
                    host.toast("시스템과 함께 시작 설정을 바꾸지 못했어요.", cx);
                });
            });
        }
        // 바꾼 설정이 지금 권한과 다를 때만 다시 시작할지 묻는다.
        #[cfg(windows)]
        if now.admin != before.admin && now.admin != windows::is_elevated() {
            self.host.update(cx, |_, cx| cx.emit(HostEvent::AdminPrompt { elevated_now: !now.admin }));
        }
    }

    /// 트레이 아이콘을 만들거나 없앤다. "시스템 트레이에 최소화"(macOS는 "메뉴 막대에서 보기")가 켜진 동안만 둔다.
    fn set_tray(&mut self, on: bool) {
        if !on {
            self.tray = None;
        } else if self.tray.is_none() {
            #[cfg(target_os = "linux")]
            let tray = Tray::new(self.tx.clone());
            #[cfg(not(target_os = "linux"))]
            let tray = build_tray();
            match tray {
                Ok(tray) => self.tray = Some(tray),
                Err(error) => core::write_diagnostic_log(format!("tray icon failed: {error}")),
            }
        }
    }

    /// 닫기 버튼을 눌렀다. 창을 정말 닫을지 돌려준다.
    fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match close_action(cfg!(target_os = "macos"), self.flags.tray && self.has_tray(), self.flags.menu_bar_only) {
            CloseAction::Quit => true,
            CloseAction::Hide { hide_dock } => {
                #[cfg(target_os = "linux")]
                self.closed.replace((window.window_bounds(), Vec::new()));
                #[cfg(not(target_os = "linux"))]
                native::set_visible(window, false);
                self.hidden(hide_dock, cx);
                cfg!(target_os = "linux")
            }
        }
    }

    /// 창을 숨긴다.
    fn hide(&mut self, hide_dock: bool, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        let _ = self.window.update(cx, |_, window, _| {
            self.closed = Some((window.window_bounds(), Vec::new()));
            window.remove_window();
        });
        #[cfg(not(target_os = "linux"))]
        let _ = self.window.update(cx, |_, window, _| native::set_visible(window, false));
        self.hidden(hide_dock, cx);
    }

    /// 창을 숨긴 뒤의 뒷일: 화면용 메시지를 미루게 하고, 필요하면 Dock 아이콘을 숨긴다.
    fn hidden(&mut self, hide_dock: bool, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.set_window_visible(false, cx));
        if hide_dock {
            cx.set_activation_policy(ActivationPolicy::Accessory);
        }
    }

    /// 창을 다시 보이고 앞으로 가져온다. Dock 아이콘도 되살린다 (show_main_window).
    fn show(&mut self, cx: &mut Context<Self>) {
        // Wayland에는 창을 숨기고 보이는 요청이 없어, Linux는 닫은 창을 새로 연다. 화면이 들고 있던 것은 호스트에서 되살린다.
        #[cfg(target_os = "linux")]
        if self.closed.is_some() && let Some(open) = self.open.clone() {
            let shell = cx.weak_entity();
            cx.defer(move |cx| {
                let Some((bounds, missed)) = shell.update(cx, |shell, _| shell.closed.take()).ok().flatten() else { return };
                let window = open(Some(bounds), cx);
                bind_window(shell.clone(), window, cx);
                let Ok(host) = shell.update(cx, |shell, _| { shell.window = window; shell.host.clone() }) else { return };
                host.update(cx, |host, cx| {
                    host.set_window_visible(true, cx);
                    cx.emit(HostEvent::ChatRestored { draft: host.chat_draft().to_owned() });
                    missed.into_iter().for_each(|event| cx.emit(event));
                });
            });
            return;
        }
        self.host.update(cx, |host, cx| host.set_window_visible(true, cx));
        cx.set_activation_policy(ActivationPolicy::Regular);
        cx.activate(true);
        let _ = self.window.update(cx, |_, window, _| {
            #[cfg(not(target_os = "linux"))]
            native::set_visible(window, true);
            // 숨긴 채 처음 열리는 창은 gpui가 자리를 미뤄 두었다. activate가 그 자리(가운데)를 적용하고 포커스도 맞춘다.
            window.activate_window();
        });
    }
}

/// 트레이 아이콘과 메뉴를 만든다. 왼쪽 클릭은 창을 보이고, 메뉴는 오른쪽 클릭으로 연다.
#[cfg(not(target_os = "linux"))]
fn build_tray() -> Result<Tray, String> {
    let image = image::load_from_memory(TRAY_ICON_PNG).map_err(|e| e.to_string())?.into_rgba8();
    let (width, height) = image.dimensions();
    let icon = tray_icon::Icon::from_rgba(image.into_raw(), width, height).map_err(|e| e.to_string())?;
    let menu = tray_icon::menu::Menu::new();
    menu.append(&tray_icon::menu::MenuItem::with_id(EXIT_ID, "Cloudroom 종료", true, None)).map_err(|e| e.to_string())?;
    tray_icon::TrayIconBuilder::new()
        .with_icon(icon)
        .with_icon_as_template(cfg!(target_os = "macos"))
        .with_tooltip("Cloudroom")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())
}

/// 시스템(로그인)과 함께 시작하게 등록하거나 지운다. 그때는 "--minimized"로 켜진다.
/// 이름, 경로, 방식(macOS는 LaunchAgent)이 옛 클라이언트와 같아 같은 항목을 고쳐 쓴다.
fn set_autostart(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let exe = exe.canonicalize().map_err(|e| e.to_string())?;
    let path = exe.display().to_string();
    // .desktop 파일의 Exec은 빈 칸과 특수 문자를 따옴표와 역슬래시로 감싸야 한다. auto-launch는 그대로 적는다.
    #[cfg(target_os = "linux")]
    let path = desktop_exec(&path);
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder.set_app_name(AUTOSTART_NAME).set_app_path(&path).set_args(&["--minimized"]);
    #[cfg(target_os = "macos")]
    builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
    let launcher = builder.build().map_err(|e| e.to_string())?;
    if enabled {
        return launcher.enable().map_err(|e| e.to_string());
    }
    match launcher.disable() {
        // 이미 꺼져 있어 지울 것이 없는 것은 실패가 아니다.
        Err(auto_launch::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(|e| e.to_string()),
    }
}

/// 경로를 .desktop 파일의 Exec에 쓸 모양으로 바꾼다. 값 자체와 따옴표 안의 이스케이프가 겹쳐 역슬래시는 두 번씩 쓴다.
#[cfg(target_os = "linux")]
fn desktop_exec(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => out.push_str(r"\\\\"),
            '"' | '`' | '$' => out.extend([r"\\", c.encode_utf8(&mut [0; 4])]),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// 작업표시줄 버튼을 깜빡이거나 멈춘다. 이 플랫폼에서 직접 했으면 true. (Windows만 멈출 수 있다)
pub fn flash_taskbar(window: &Window, on: bool) -> bool {
    native::flash(window, on)
}

/// 창의 원시 핸들로 하는 일.
#[cfg(target_os = "macos")]
mod native {
    use cloudroom_core::{macos_window, shim::AppHandle};
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;

    fn ns_window(window: &Window) -> *mut c_void {
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::AppKit(handle)) => macos_window::window_of_view(handle.ns_view.as_ptr()),
            _ => std::ptr::null_mut(),
        }
    }

    /// 비율 제한을 걸고 전체화면과 확대를 막는다.
    pub fn restrict(window: &Window, _core: &AppHandle) {
        macos_window::restrict(ns_window(window));
    }

    pub fn set_visible(window: &Window, visible: bool) {
        let ns_window = ns_window(window);
        if visible {
            macos_window::deminiaturize(ns_window);
        }
        macos_window::set_visible(ns_window, visible);
    }

    pub fn flash(_: &Window, _: bool) -> bool {
        false
    }
}

#[cfg(windows)]
mod native {
    use super::windows;
    use cloudroom_core::shim::AppHandle;
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;

    fn hwnd(window: &Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// 비율 제한과 최대화 막기를 걸고, 원시 입력(WM_INPUT)을 core로 넘긴다.
    pub fn restrict(window: &Window, core: &AppHandle) {
        let Some(hwnd) = hwnd(window) else { return };
        // hwnd는 window_handle에서 온 유효한 핸들이다.
        unsafe {
            windows::install(hwnd, cloudroom_core::input::handle_raw_input);
            cloudroom_core::input::register_raw_input(hwnd, core.clone());
        }
    }

    pub fn set_visible(window: &Window, visible: bool) {
        if let Some(hwnd) = hwnd(window) {
            // hwnd는 window_handle에서 온 유효한 핸들이다.
            unsafe { windows::set_visible(hwnd, visible); }
        }
    }

    pub fn flash(window: &Window, on: bool) -> bool {
        let Some(hwnd) = hwnd(window) else { return false };
        windows::flash(hwnd, on);
        true
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod native {
    use cloudroom_core::shim::AppHandle;
    use gpui::Window;

    pub fn restrict(_: &Window, _: &AppHandle) {}
    pub fn flash(_: &Window, _: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{close_action, start_hidden, CloseAction};

    #[core::prelude::v1::test]
    fn mac_always_hides_and_windows_follows_the_tray() {
        assert_eq!(close_action(true, false, false), CloseAction::Hide { hide_dock: false });
        assert_eq!(close_action(true, true, false), CloseAction::Hide { hide_dock: false });
        assert_eq!(close_action(false, true, false), CloseAction::Hide { hide_dock: false });
        assert_eq!(close_action(false, false, false), CloseAction::Quit);
    }

    #[core::prelude::v1::test]
    fn dock_hides_only_when_the_tray_can_bring_the_window_back() {
        assert_eq!(close_action(true, true, true), CloseAction::Hide { hide_dock: true });
        assert_eq!(close_action(true, false, true), CloseAction::Hide { hide_dock: false });
    }

    #[core::prelude::v1::test]
    fn autostart_hides_with_a_tray_and_minimises_without() {
        assert!(start_hidden(true, false));
        assert!(start_hidden(false, true));
        assert!(!start_hidden(false, false));
    }

    #[cfg(target_os = "linux")]
    #[core::prelude::v1::test]
    fn autostart_paths_are_quoted_for_desktop_files() {
        assert_eq!(super::desktop_exec("/opt/내 앱/Cloudroom"), "\"/opt/내 앱/Cloudroom\"");
        assert_eq!(super::desktop_exec(r"/a%b$c\d"), r#""/a%%b\\$c\\\\d""#);
    }

    #[cfg(not(target_os = "linux"))]
    #[core::prelude::v1::test]
    fn socket_name_matches_the_old_client() {
        use super::socket_path;
        assert_eq!(socket_path(false), "/tmp/com_cloudroom_desktop_si.sock");
        assert_eq!(socket_path(true), "/tmp/com_cloudroom_desktop_si_dev.sock");
    }
}
