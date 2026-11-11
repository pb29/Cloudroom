// macOS 창 제한. Windows의 constrain_live_resize(WM_SIZING)와 같은 규칙을 적용한다.
// - 창 비율(제목 표시줄 포함)을 MIN_ASPECT..=MAX_ASPECT 안으로 제한한다.
// - 전체화면과 최대화(초록 버튼, 메뉴, 제목 표시줄 더블클릭)를 막는다.
// 창이 이미 쓰는 delegate 클래스(GPUI는 창 자신)에 windowWillResize:toSize:와 windowShouldZoom:toFrame:을 런타임에 추가한다.
use std::{
    ffi::{c_char, c_void, CString},
    sync::{atomic::{AtomicU64, Ordering}, OnceLock},
};

const MIN_ASPECT: f64 = 930.0 / 810.0;
// 설정 패널 아래쪽(y=641)과 버전 표시까지 디자인 캔버스가 보이도록 하는 최대 비율.
const MAX_ASPECT: f64 = 951.0 / 641.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn object_getClass(object: *mut c_void) -> *mut c_void;
    fn class_addMethod(class: *mut c_void, name: *mut c_void, imp: *const c_void, types: *const c_char) -> bool;
    fn objc_msgSend();
    fn objc_getClass(name: *const c_char) -> *mut c_void;
}

// 직전에 허용한 크기. 어느 쪽을 끌고 있는지(가로/세로) 알아내는 데 쓴다.
static LAST_WIDTH: AtomicU64 = AtomicU64::new(0);
static LAST_HEIGHT: AtomicU64 = AtomicU64::new(0);

// 비율이 범위를 벗어나면 끌고 있는 방향의 반대쪽 크기를 맞춰 범위 안으로 되돌린다.
// 어느 쪽을 끄는지 모르면(처음) 창이 커지는 방향으로 맞춘다.
fn clamp_aspect(previous: Option<(f64, f64)>, width: f64, height: f64) -> (f64, f64) {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let ratio = width / height;
    if (MIN_ASPECT..=MAX_ASPECT).contains(&ratio) {
        return (width, height);
    }
    let dragging_vertically = previous.is_some_and(|(previous_width, previous_height)| {
        (height - previous_height).abs() > (width - previous_width).abs()
    });
    if ratio < MIN_ASPECT {
        // 너무 좁거나 높다. 세로를 끌었으면 높이를, 아니면 너비를 맞춘다.
        if dragging_vertically { (width, (width / MIN_ASPECT).floor()) } else { ((height * MIN_ASPECT).ceil(), height) }
    } else if dragging_vertically {
        // 너무 넓거나 낮다.
        (width, (width / MAX_ASPECT).ceil())
    } else {
        ((height * MAX_ASPECT).floor(), height)
    }
}

extern "C" fn window_will_resize(_this: *mut c_void, _selector: *mut c_void, _sender: *mut c_void, proposed: CGSize) -> CGSize {
    let previous = match (LAST_WIDTH.load(Ordering::Relaxed), LAST_HEIGHT.load(Ordering::Relaxed)) {
        (0, _) | (_, 0) => None,
        (width, height) => Some((f64::from_bits(width), f64::from_bits(height))),
    };
    let (width, height) = clamp_aspect(previous, proposed.width, proposed.height);
    LAST_WIDTH.store(width.to_bits(), Ordering::Relaxed);
    LAST_HEIGHT.store(height.to_bits(), Ordering::Relaxed);
    CGSize { width, height }
}

extern "C" fn window_should_zoom(_this: *mut c_void, _selector: *mut c_void, _sender: *mut c_void, _frame: CGRect) -> bool {
    false
}

// NSWindow 포인터(tauri의 ns_window)에 제한을 건다.
// 창이 실제로 화면에 보이는지. 최소화(Dock), Cmd+H 숨기기, 다른 Space나 전체 화면 앱에 가려짐, 다른 창에 완전히 가려짐을 모두 포함한다.
// tao는 이 상태 변화를 Tauri 이벤트로 전달하지 않으므로(최소화에서 Resized조차 오지 않을 수 있다) 창 delegate에 직접 받는다.
const OCCLUSION_STATE_VISIBLE: usize = 1 << 1;

fn window_is_shown(miniaturized: bool, occlusion_state: usize) -> bool {
    !miniaturized && occlusion_state & OCCLUSION_STATE_VISIBLE != 0
}

type VisibilityCallback = Box<dyn Fn(bool) + Send + Sync>;
static VISIBILITY_CALLBACK: OnceLock<VisibilityCallback> = OnceLock::new();

// windowDidMiniaturize:, windowDidDeminiaturize:, windowDidChangeOcclusionState: 공통 처리. 알림의 대상은 NSWindow이다.
extern "C" fn window_visibility_changed(_this: *mut c_void, _selector: *mut c_void, notification: *mut c_void) {
    let Some(callback) = VISIBILITY_CALLBACK.get() else { return };
    if notification.is_null() {
        return;
    }
    unsafe {
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool = std::mem::transmute(objc_msgSend as *const ());
        let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize = std::mem::transmute(objc_msgSend as *const ());
        let selector = |name: &str| {
            let name = CString::new(name).unwrap();
            sel_registerName(name.as_ptr())
        };
        let window = send_object(notification, selector("object"));
        if window.is_null() {
            return;
        }
        let (miniaturized, occlusion) = (send_bool(window, selector("isMiniaturized")), send_usize(window, selector("occlusionState")));
        let shown = window_is_shown(miniaturized, occlusion);
        crate::diagnostic_log(format!("macOS window visibility: miniaturized={miniaturized} occlusion={occlusion} shown={shown}"));
        callback(shown);
    }
}

// 창이 보이게 되거나 안 보이게 될 때마다 callback(shown)을 부른다. 메인 스레드에서 불린다.
pub fn observe_visibility(ns_window: *mut c_void, callback: impl Fn(bool) + Send + Sync + 'static) {
    if ns_window.is_null() || VISIBILITY_CALLBACK.set(Box::new(callback)).is_err() {
        return;
    }
    unsafe {
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let selector = |name: &str| {
            let name = CString::new(name).unwrap();
            sel_registerName(name.as_ptr())
        };
        let delegate = send_object(ns_window, selector("delegate"));
        if delegate.is_null() {
            crate::diagnostic_log("macOS window delegate not found; visibility tracking not installed");
            return;
        }
        let class = object_getClass(delegate);
        let added = ["windowDidMiniaturize:", "windowDidDeminiaturize:", "windowDidChangeOcclusionState:"].map(|name| {
            class_addMethod(class, selector(name), window_visibility_changed as *const c_void, c"v@:@".as_ptr())
        });
        // 이미 만들어진 NSWindow는 delegate에 나중에 추가한 메서드를 알림으로 받지 않는다. (setDelegate:를 다시 불러도 같은 객체면 무시된다)
        // 그래서 알림 센터에 delegate를 관찰자로 직접 등록한다. 셀렉터는 위에서 추가한 메서드를 가리킨다.
        let send_class: unsafe extern "C" fn(*const c_char) -> *mut c_void = std::mem::transmute(objc_getClass as *const ());
        let send_default_center: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_string: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_observer: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
        let center = send_default_center(send_class(c"NSNotificationCenter".as_ptr()), selector("defaultCenter"));
        let string_class = send_class(c"NSString".as_ptr());
        let mut observed = [false; 3];
        for (index, (method, name)) in [
            ("windowDidMiniaturize:", c"NSWindowDidMiniaturizeNotification"),
            ("windowDidDeminiaturize:", c"NSWindowDidDeminiaturizeNotification"),
            ("windowDidChangeOcclusionState:", c"NSWindowDidChangeOcclusionStateNotification"),
        ].into_iter().enumerate() {
            if center.is_null() || string_class.is_null() {
                break;
            }
            let ns_name = send_string(string_class, selector("stringWithUTF8String:"), name.as_ptr());
            if ns_name.is_null() {
                continue;
            }
            send_observer(center, selector("addObserver:selector:name:object:"), delegate, selector(method), ns_name, ns_window);
            observed[index] = true;
        }
        let added = (added, observed);
        crate::diagnostic_log(format!("macOS window visibility tracking: {added:?}"));
    }
}

pub fn restrict(ns_window: *mut c_void) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize = std::mem::transmute(objc_msgSend as *const ());
        let send_set_usize: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) = std::mem::transmute(objc_msgSend as *const ());
        let selector = |name: &str| {
            let name = CString::new(name).unwrap();
            sel_registerName(name.as_ptr())
        };

        // 전체화면 불가(NSWindowCollectionBehaviorFullScreenNone). 기존 FullScreenPrimary는 뺀다.
        const FULL_SCREEN_PRIMARY: usize = 1 << 7;
        const FULL_SCREEN_NONE: usize = 1 << 9;
        let behavior = send_usize(ns_window, selector("collectionBehavior"));
        send_set_usize(ns_window, selector("setCollectionBehavior:"), (behavior & !FULL_SCREEN_PRIMARY) | FULL_SCREEN_NONE);

        let delegate = send_object(ns_window, selector("delegate"));
        if delegate.is_null() {
            crate::diagnostic_log("macOS window delegate not found; resize limits not applied");
            return;
        }
        let class = object_getClass(delegate);
        let resize_added = class_addMethod(
            class,
            selector("windowWillResize:toSize:"),
            window_will_resize as *const c_void,
            c"{CGSize=dd}@:@{CGSize=dd}".as_ptr(),
        );
        let zoom_added = class_addMethod(
            class,
            selector("windowShouldZoom:toFrame:"),
            window_should_zoom as *const c_void,
            c"c@:@{CGRect={CGPoint=dd}{CGSize=dd}}".as_ptr(),
        );
        // 초록 버튼(NSWindowZoomButton = 2)도 눌리지 않게 한다.
        let send_button: unsafe extern "C" fn(*mut c_void, *mut c_void, isize) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_set_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, bool) = std::mem::transmute(objc_msgSend as *const ());
        let zoom_button = send_button(ns_window, selector("standardWindowButton:"), 2);
        if !zoom_button.is_null() {
            send_set_bool(zoom_button, selector("setEnabled:"), false);
        }
        crate::diagnostic_log(format!("macOS window limits: resize={resize_added} zoom={zoom_added}"));
    }
}

/// 창 하나를 숨기거나(orderOut:) 다시 앞으로 가져온다(makeKeyAndOrderFront:). 메인 스레드에서 부른다.
pub fn set_visible(ns_window: *mut c_void, visible: bool) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let send_arg: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
        let name = if visible { c"makeKeyAndOrderFront:" } else { c"orderOut:" };
        send_arg(ns_window, sel_registerName(name.as_ptr()), std::ptr::null_mut());
    }
}

/// 창이 화면에 올라와 있는지 (isVisible). 점검용.
pub fn is_visible(ns_window: *mut c_void) -> bool {
    if ns_window.is_null() {
        return false;
    }
    unsafe {
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool = std::mem::transmute(objc_msgSend as *const ());
        send_bool(ns_window, sel_registerName(c"isVisible".as_ptr()))
    }
}

/// 앱의 활성화 정책 (0 = 보통, 1 = Dock 아이콘 없음). 점검용.
pub fn activation_policy() -> isize {
    unsafe {
        let send_class: unsafe extern "C" fn(*const c_char) -> *mut c_void = std::mem::transmute(objc_getClass as *const ());
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_isize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize = std::mem::transmute(objc_msgSend as *const ());
        let app = send_object(send_class(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
        send_isize(app, sel_registerName(c"activationPolicy".as_ptr()))
    }
}

/// 닫기 버튼을 누른 것처럼 한다 (performClose:). 점검용. 창을 고치는 중에는 부르지 않는다.
pub fn perform_close(ns_window: *mut c_void) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let send_arg: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
        send_arg(ns_window, sel_registerName(c"performClose:".as_ptr()), std::ptr::null_mut());
    }
}

/// 창이 최소화(Dock)되어 있으면 되돌린다.
pub fn deminiaturize(ns_window: *mut c_void) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool = std::mem::transmute(objc_msgSend as *const ());
        let send_arg: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
        if send_bool(ns_window, sel_registerName(c"isMiniaturized".as_ptr())) {
            send_arg(ns_window, sel_registerName(c"deminiaturize:".as_ptr()), std::ptr::null_mut());
        }
    }
}

/// NSView에서 그 창(NSWindow)을 얻는다. GPUI의 원시 핸들은 뷰를 준다.
pub fn window_of_view(ns_view: *mut c_void) -> *mut c_void {
    if ns_view.is_null() {
        return ns_view;
    }
    unsafe {
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        send_object(ns_view, sel_registerName(c"window".as_ptr()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_only_when_not_minimized_and_not_occluded() {
        assert!(window_is_shown(false, OCCLUSION_STATE_VISIBLE));
        assert!(!window_is_shown(true, OCCLUSION_STATE_VISIBLE));
        assert!(!window_is_shown(false, 0));
        assert!(!window_is_shown(true, 0));
    }

    #[test]
    fn keeps_ratio_inside_range() {
        assert_eq!(clamp_aspect(None, 951.0, 692.0), (951.0, 692.0));
    }

    #[test]
    fn too_wide_horizontal_drag_limits_width() {
        let (width, height) = clamp_aspect(Some((951.0, 692.0)), 1600.0, 692.0);
        assert_eq!(height, 692.0);
        assert!((width / height - MAX_ASPECT).abs() < 0.01);
    }

    #[test]
    fn too_tall_vertical_drag_limits_height() {
        let (width, height) = clamp_aspect(Some((951.0, 692.0)), 951.0, 1300.0);
        assert_eq!(width, 951.0);
        assert!((width / height - MIN_ASPECT).abs() < 0.01);
    }

    #[test]
    fn too_wide_vertical_shrink_raises_height() {
        let (width, height) = clamp_aspect(Some((951.0, 692.0)), 951.0, 400.0);
        assert_eq!(width, 951.0);
        assert!((width / height - MAX_ASPECT).abs() < 0.01);
    }

    #[test]
    fn unknown_direction_grows_the_window() {
        let (width, height) = clamp_aspect(None, 951.0, 1300.0);
        assert_eq!(height, 1300.0);
        assert!(width > 951.0);
    }
}

// 알림 센터에 남아 있는 이 앱의 알림을 모두 지운다. (NSUserNotificationCenter)
pub fn remove_delivered_notifications() {
    unsafe {
        let send_class: unsafe extern "C" fn(*const c_char) -> *mut c_void = std::mem::transmute(objc_getClass as *const ());
        let send_object: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
        let send_void: unsafe extern "C" fn(*mut c_void, *mut c_void) = std::mem::transmute(objc_msgSend as *const ());
        let selector = |name: &str| {
            let name = CString::new(name).unwrap();
            sel_registerName(name.as_ptr())
        };
        let class = send_class(c"NSUserNotificationCenter".as_ptr());
        if class.is_null() {
            return;
        }
        let center = send_object(class, selector("defaultUserNotificationCenter"));
        if !center.is_null() {
            send_void(center, selector("removeAllDeliveredNotifications"));
        }
    }
}
