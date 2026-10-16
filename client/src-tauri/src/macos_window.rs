// macOS 창 제한. Windows의 constrain_live_resize(WM_SIZING)와 같은 규칙을 적용한다.
// - 창 비율(제목 표시줄 포함)을 MIN_ASPECT..=MAX_ASPECT 안으로 제한한다.
// - 전체화면과 최대화(초록 버튼, 메뉴, 제목 표시줄 더블클릭)를 막는다.
// tao가 이미 쓰는 창 delegate 클래스에 windowWillResize:toSize:와 windowShouldZoom:toFrame:을 런타임에 추가한다.
use std::{
    ffi::{c_char, c_void, CString},
    sync::atomic::{AtomicU64, Ordering},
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
        crate::diagnostic_log(format!("macOS window limits: resize={resize_added} zoom={zoom_added}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
