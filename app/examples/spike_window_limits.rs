// 스파이크: GPUI 창의 크기 제한(최소 크기, 비율 범위, 전체화면/확대 금지) 실험. macOS 전용.
// 실행: cargo run -p cloudroom-app --example spike_window_limits [-- --selftest]
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("macOS 전용 스파이크입니다.");
}

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use gpui::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        ffi::{c_char, c_void},
        time::Duration,
    };

    // core/src/macos_window.rs와 같은 규칙.
    const MIN_ASPECT: f64 = 930.0 / 810.0;
    const MAX_ASPECT: f64 = 951.0 / 641.0;

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn object_getClass(object: *mut c_void) -> *mut c_void;
        fn class_getName(class: *mut c_void) -> *const c_char;
        fn class_addMethod(class: *mut c_void, name: *mut c_void, imp: *const c_void, types: *const c_char) -> bool;
        fn objc_msgSend();
    }

    fn sel(name: &std::ffi::CStr) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    // 비율이 범위를 벗어나면 끌고 있는 방향의 반대쪽을 맞춘다. (core와 같은 계산)
    fn clamp_aspect(previous: (f64, f64), width: f64, height: f64) -> (f64, f64) {
        let (width, height) = (width.max(1.0), height.max(1.0));
        let ratio = width / height;
        if (MIN_ASPECT..=MAX_ASPECT).contains(&ratio) {
            return (width, height);
        }
        let vertical = (height - previous.1).abs() > (width - previous.0).abs();
        if ratio < MIN_ASPECT {
            if vertical { (width, (width / MIN_ASPECT).floor()) } else { ((height * MIN_ASPECT).ceil(), height) }
        } else if vertical {
            (width, (width / MAX_ASPECT).ceil())
        } else {
            ((height * MAX_ASPECT).floor(), height)
        }
    }

    unsafe fn frame_of(window: *mut c_void) -> CGRect {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> CGRect = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(window, sel(c"frame")) }
    }

    // 델리게이트(=GPUI 창 자신)에 추가하는 windowWillResize:toSize:. 직전 크기는 창의 현재 frame에서 읽는다.
    extern "C" fn window_will_resize(this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void, proposed: CGSize) -> CGSize {
        let current = unsafe { frame_of(this) }.size;
        let (width, height) = clamp_aspect((current.width, current.height), proposed.width, proposed.height);
        CGSize { width, height }
    }

    extern "C" fn window_should_zoom(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void, _frame: CGRect) -> bool {
        false
    }

    // GPUI 창의 raw handle(NSView)에서 NSWindow를 얻는다.
    fn ns_window_of(window: &Window) -> Option<*mut c_void> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return None };
        let view = handle.ns_view.as_ptr();
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let ns_window = unsafe { send(view, sel(c"window")) };
        (!ns_window.is_null()).then_some(ns_window)
    }

    fn restrict(ns_window: *mut c_void) {
        unsafe {
            let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_set_usize: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) = std::mem::transmute(objc_msgSend as *const ());
            let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            let send_set_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, bool) = std::mem::transmute(objc_msgSend as *const ());
            let send_button: unsafe extern "C" fn(*mut c_void, *mut c_void, isize) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            // 전체화면 금지: FullScreenPrimary(1<<7)를 빼고 FullScreenNone(1<<9)을 켠다.
            let behavior = send_usize(ns_window, sel(c"collectionBehavior"));
            send_set_usize(ns_window, sel(c"setCollectionBehavior:"), (behavior & !(1 << 7)) | (1 << 9));
            // 초록 버튼(NSWindowZoomButton = 2) 비활성화.
            let zoom = send_button(ns_window, sel(c"standardWindowButton:"), 2);
            if !zoom.is_null() {
                send_set_bool(zoom, sel(c"setEnabled:"), false);
            }
            // GPUI 창 클래스(GPUIWindow)가 곧 델리게이트다. 이미 구현했는지 확인하려고 반환값을 찍는다.
            let delegate = send_object(ns_window, sel(c"delegate"));
            let class = object_getClass(delegate);
            let name = std::ffi::CStr::from_ptr(class_getName(class)).to_string_lossy().into_owned();
            let resize = class_addMethod(class, sel(c"windowWillResize:toSize:"), window_will_resize as *const c_void, c"{CGSize=dd}@:@{CGSize=dd}".as_ptr());
            let zoom_m = class_addMethod(class, sel(c"windowShouldZoom:toFrame:"), window_should_zoom as *const c_void, c"c@:@{CGRect={CGPoint=dd}{CGSize=dd}}".as_ptr());
            println!("델리게이트 클래스={name} delegate==window:{} 추가: resize={resize} zoom={zoom_m}", delegate == ns_window);
        }
    }

    struct Probe;

    impl Render for Probe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(rgb(0x2b3a55))
        }
    }

    // 자체 점검: 범위 밖 크기를 setFrame으로 넣어 보고, 델리게이트도 직접 호출해 본다.
    fn selftest(ns_window: *mut c_void) {
        unsafe {
            let set_frame: unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect, bool) = std::mem::transmute(objc_msgSend as *const ());
            let will_resize: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, CGSize) -> CGSize = std::mem::transmute(objc_msgSend as *const ());
            let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_button: unsafe extern "C" fn(*mut c_void, *mut c_void, isize) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            let delegate = send_object(ns_window, sel(c"delegate"));
            let zoom = send_button(ns_window, sel(c"standardWindowButton:"), 2);
            println!("[selftest] zoom 버튼 enabled={} collectionBehavior={:#x}", send_bool(zoom, sel(c"isEnabled")), send_usize(ns_window, sel(c"collectionBehavior")));
            let min_size: unsafe extern "C" fn(*mut c_void, *mut c_void) -> CGSize = std::mem::transmute(objc_msgSend as *const ());
            let m = min_size(ns_window, sel(c"contentMinSize"));
            println!("[selftest] contentMinSize={}x{} (setFrame/setContentSize는 최소 크기를 강제하지 않음, 사용자 드래그만)", m.width, m.height);
            let origin = frame_of(ns_window).origin;
            // 1) setFrame: 최소 크기는 AppKit이 적용한다. (프레임 = 콘텐츠 + 제목 표시줄)
            for (w, h) in [(1600.0, 500.0), (500.0, 1000.0), (300.0, 200.0), (951.0, 720.0)] {
                set_frame(ns_window, sel(c"setFrame:display:"), CGRect { origin, size: CGSize { width: w, height: h } }, true);
                let f = frame_of(ns_window).size;
                println!("[selftest] setFrame {w}x{h} -> {}x{} (비율 {:.3})", f.width, f.height, f.width / f.height);
            }
            // 2) 사용자 드래그 때 AppKit이 부르는 델리게이트 메서드를 직접 호출한다.
            let current = frame_of(ns_window).size;
            println!("[selftest] 현재 frame {}x{}, 허용 비율 {:.3}..{:.3}", current.width, current.height, MIN_ASPECT, MAX_ASPECT);
            for (w, h) in [(1600.0, 720.0), (951.0, 1300.0), (951.0, 400.0), (1000.0, 720.0)] {
                let r = will_resize(delegate, sel(c"windowWillResize:toSize:"), ns_window, CGSize { width: w, height: h });
                println!("[selftest] windowWillResize {w}x{h} -> {}x{} (비율 {:.3})", r.width, r.height, r.width / r.height);
            }
            let should = {
                let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, CGRect) -> bool = std::mem::transmute(objc_msgSend as *const ());
                f(delegate, sel(c"windowShouldZoom:toFrame:"), ns_window, frame_of(ns_window))
            };
            println!("[selftest] windowShouldZoom -> {should}");
            // 2b) GPUI Window::resize가 쓰는 setContentSize: 최소 크기 적용 여부.
            let set_content: unsafe extern "C" fn(*mut c_void, *mut c_void, CGSize) = std::mem::transmute(objc_msgSend as *const ());
            set_content(ns_window, sel(c"setContentSize:"), CGSize { width: 300.0, height: 200.0 });
            let f = frame_of(ns_window).size;
            println!("[selftest] setContentSize 300x200 -> frame {}x{}", f.width, f.height);
            // 3) 프로그램에서 zoom/전체화면을 시도해 본다.
            let send_arg: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
            let before = frame_of(ns_window).size;
            send_arg(ns_window, sel(c"zoom:"), std::ptr::null_mut());
            let after = frame_of(ns_window).size;
            println!("[selftest] zoom: {}x{} -> {}x{}", before.width, before.height, after.width, after.height);
            send_arg(ns_window, sel(c"toggleFullScreen:"), std::ptr::null_mut());
        }
    }

    pub fn run() {
        let selftest_mode = std::env::args().any(|a| a == "--selftest");
        gpui_platform::application().run(move |cx| {
            gpui_component::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
                window_min_size: Some(size(px(714.0), px(519.0))),
                titlebar: Some(TitlebarOptions { title: Some("window limits spike".into()), ..Default::default() }),
                ..Default::default()
            };
            let handle = cloudroom_app::open_window(options, cx, move |window, cx| {
                if let Some(ns_window) = ns_window_of(window) {
                    restrict(ns_window);
                } else {
                    println!("NSWindow를 얻지 못함");
                }
                let probe = cx.new(|_| Probe);
                // 크기가 바뀔 때마다 출력한다.
                let _ = probe.update(cx, |_, cx| {
                    cx.observe_window_bounds(window, |_, window, _| {
                        let b = window.bounds().size;
                        println!("resize: {}x{}", b.width.as_f32(), b.height.as_f32());
                    })
                    .detach();
                });
                println!("시작 content {:?}", window.viewport_size());
                probe
            })
            .expect("window");
            if selftest_mode {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_millis(1500)).await;
                    // update 밖에서 호출해야 resize 관찰자가 동기로 불린다.
                    let ns_window = handle.0.update(cx, |_, window, _| ns_window_of(window)).ok().flatten();
                    if let Some(ns_window) = ns_window {
                        selftest(ns_window);
                    }
                    cx.background_executor().timer(Duration::from_millis(2500)).await;
                    if let Some(ns_window) = ns_window {
                        let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
                        let mask = unsafe { send_usize(ns_window, sel(c"styleMask")) };
                        println!("[selftest] toggleFullScreen 뒤 styleMask={mask:#x} 전체화면={}", mask & (1 << 14) != 0);
                    }
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
        });
    }
}
