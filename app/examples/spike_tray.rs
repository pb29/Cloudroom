// 스파이크: 트레이/메뉴 막대 아이콘 + 닫기 시 숨김 + Dock 숨김.
use gpui::*;
use std::time::Duration;
use tray_icon::{menu::{Menu, MenuEvent, MenuId, MenuItem}, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

// 트레이 쪽 이벤트를 GPUI로 넘기는 명령.
#[derive(Debug)]
enum Cmd { Show, Quit }

struct Body;
impl Render for Body {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child("tray spike")
    }
}

// 단색 원 모양 RGBA 아이콘을 메모리에서 만든다.
fn make_icon() -> tray_icon::Icon {
    let n = 32u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let a = if dx * dx + dy * dy < 14.0 * 14.0 { 255 } else { 0 };
            px.extend_from_slice(&[0, 0, 0, a]);
        }
    }
    tray_icon::Icon::from_rgba(px, n, n).unwrap()
}

// 원시 핸들에서 NSWindow를 꺼내 숨기거나 보인다. (GPUI에는 창 하나만 숨기는 API가 없다)
#[cfg(target_os = "macos")]
fn native_window(window: &Window) -> Option<*mut objc2::runtime::AnyObject> {
    use objc2::{msg_send, runtime::AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
    let view = h.ns_view.as_ptr() as *mut AnyObject;
    let w: *mut AnyObject = unsafe { msg_send![view, window] };
    (!w.is_null()).then_some(w)
}

#[cfg(target_os = "macos")]
fn set_shown(window: &Window, shown: bool) {
    use objc2::{msg_send, runtime::{AnyObject, Bool}};
    let Some(w) = native_window(window) else { return };
    let none = std::ptr::null_mut::<AnyObject>();
    unsafe {
        if shown { let _: () = msg_send![w, makeKeyAndOrderFront: none]; } else { let _: () = msg_send![w, orderOut: none]; }
        let v: Bool = msg_send![w, isVisible];
        let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
        let pol: isize = msg_send![app, activationPolicy]; // 0=Regular 1=Accessory
        println!("[native] shown={shown} isVisible={} activationPolicy={pol}", v.as_bool());
    }
}
// 현재 활성화 정책을 읽어 출력한다. (0=Regular, 1=Accessory)
fn log_policy() {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::{msg_send, runtime::AnyObject};
        let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
        let pol: isize = msg_send![app, activationPolicy];
        println!("[native] activationPolicy now={pol}");
    }
}
#[cfg(target_os = "macos")]
fn close_button(w: usize) {
    use objc2::{msg_send, runtime::AnyObject};
    unsafe { let _: () = msg_send![w as *mut AnyObject, performClose: std::ptr::null_mut::<AnyObject>()]; }
}
#[cfg(not(target_os = "macos"))]
fn native_window(_: &Window) -> Option<*mut std::ffi::c_void> { None }
#[cfg(not(target_os = "macos"))]
fn close_button(_: usize) {}
#[cfg(not(target_os = "macos"))]
fn set_shown(_: &Window, _: bool) {}

// 창을 다시 보이고 Dock 아이콘도 되살린 뒤 앞으로 가져온다.
fn show_main(handle: AnyWindowHandle, cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
    let _ = handle.update(cx, |_, window, _| set_shown(window, true));
}

fn main() {
    let selftest = std::env::args().any(|a| a == "--selftest");
    // 이벤트 핸들러는 어느 스레드에서든 불릴 수 있으니 채널로만 넘긴다. (폴링 없음: 수신 쪽 waker가 포그라운드를 깨운다)
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Cmd>();
    let quit_id = MenuId::new("quit");
    let open_id = MenuId::new("open");
    {
        let (menu_tx, open_id, quit_id) = (tx.clone(), open_id.clone(), quit_id.clone()); // 메뉴용 복제
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            println!("[tray] menu event {:?}", e.id);
            if e.id == open_id { let _ = menu_tx.unbounded_send(Cmd::Show); }
            if e.id == quit_id { let _ = menu_tx.unbounded_send(Cmd::Quit); }
        }));
        let tx = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                println!("[tray] left click");
                let _ = tx.unbounded_send(Cmd::Show);
            }
        }));
    }

    // 창 핸들은 창을 연 뒤에 채운다. reopen 콜백은 Application 단계에서만 등록할 수 있다.
    let slot: std::rc::Rc<std::cell::Cell<Option<AnyWindowHandle>>> = Default::default();
    let app = gpui_platform::application();
    {
        let slot = slot.clone();
        app.on_reopen(move |cx| { println!("[step] reopen"); if let Some(h) = slot.get() { show_main(h, cx); } });
    }
    app.run(move |cx| {
        gpui_component::init(cx);
        // 트레이는 앱 시작 콜백(메인 스레드, NSApplication 가동 후)에서 만든다. 변수를 놓으면 아이콘이 사라지므로 계속 들고 있는다.
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id(open_id.clone(), "열기", true, None),
            &MenuItem::with_id(quit_id.clone(), "종료", true, None),
        ]).unwrap();
        let tray = TrayIconBuilder::new()
            .with_icon(make_icon())
            .with_icon_as_template(true)
            .with_tooltip("spike")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .expect("tray");
        println!("[step] tray created");

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(320.0), px(200.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("spike_tray".into()), ..Default::default() }),
            ..Default::default()
        };
        let (_, _) = (0, 0);
        let handle = cx.open_window_sync(options, |window, cx| {
            // 닫기 버튼: 닫지 않고 숨긴다. (Dock 숨김은 종료 정책에 따라 선택)
            window.on_window_should_close(cx, |window, cx| {
                println!("[step] close requested -> hide");
                set_shown(window, false);
                cx.set_activation_policy(ActivationPolicy::Accessory);
                false
            });
            cx.new(|_| Body)
        }).expect("window").into();
        let handle: AnyWindowHandle = handle;

        // 채널 수신: 폴링 없이 명령이 올 때만 깨어난다.
        cx.spawn(async move |cx| {
            use futures::StreamExt;
            while let Some(cmd) = rx.next().await {
                println!("[step] cmd {cmd:?}");
                match cmd {
                    Cmd::Show => { let _ = cx.update(|cx| show_main(handle, cx)); }
                    Cmd::Quit => { let _ = cx.update(|cx| cx.quit()); }
                }
            }
        }).detach();

        // Dock 아이콘 클릭(재실행)으로도 다시 보인다.
        slot.set(Some(handle));

        let _keep = Box::leak(Box::new(tray));

        if selftest {
            let t = |ms: u64| Duration::from_millis(ms);
            let hide = move |cx: &mut App, label: &'static str, dock: bool| {
                println!("[self] {label}");
                let _ = handle.update(cx, |_, w, _| set_shown(w, false));
                if dock { cx.set_activation_policy(ActivationPolicy::Accessory); log_policy(); }
            };
            cx.spawn(async move |cx| {
                cx.background_executor().timer(t(1500)).await;
                // 닫기 버튼과 같은 경로(windowShouldClose)를 performClose로 태운다.
                println!("[self] performClose (same path as close button)");
                // 창 갱신 중에 닫기를 부르면 should_close가 재진입으로 실패하므로, 포인터만 꺼내 밖에서 부른다.
                let ptr = handle.update(cx, |_, w, _| native_window(w).map(|p| p as usize).unwrap_or(0)).unwrap_or(0);
                close_button(ptr);
                cx.background_executor().timer(t(500)).await;
                let _ = tx.unbounded_send(Cmd::Show); println!("[self] sent Show");
                cx.background_executor().timer(t(1000)).await;
                let _ = cx.update(|cx| hide(cx, "hide window only (Dock stays)", false));
                cx.background_executor().timer(t(1500)).await;
                let _ = tx.unbounded_send(Cmd::Show); println!("[self] sent Show via channel (simulated tray click)");
                cx.background_executor().timer(t(1500)).await;
                let _ = cx.update(|cx| hide(cx, "hide window + Dock icon (Accessory)", true));
                cx.background_executor().timer(t(1500)).await;
                let _ = tx.unbounded_send(Cmd::Show); println!("[self] sent Show via channel (Regular again)");
                cx.background_executor().timer(t(1000)).await;
                println!("[self] sent Quit via channel");
                let _ = tx.unbounded_send(Cmd::Quit);
            }).detach();
        }
    });
    println!("[step] run() returned, exiting");
}
