// macOS global input listener built directly on a CGEventTap.
//
// rdev 0.5.3's macOS listener converts every key event into a character string via
// TSMGetInputSourceProperty, which recent macOS versions only allow on the main thread
// (dispatch_assert_queue -> SIGTRAP). Tauri owns the main thread, so the listener has to
// run elsewhere; this tap only reads keycodes/buttons/flags and never touches TSM.
// Keys and buttons are still rdev types; the event itself has the same shape as linux_input's so input.rs mapping stays shared with Linux.
use crate::input::Pens;
use rdev::{Button, Key, ListenError};
use std::{ffi::c_void, ptr};

pub struct Event { pub event_type: EventType }

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventType { KeyPress(Key), KeyRelease(Key), ButtonPress(Button), ButtonRelease(Button), Wheel, Scroll, Pen(u8) }

#[repr(C)]
struct CGPoint { x: f64, y: f64 }
#[repr(C)]
struct CGRect { origin: CGPoint, width: f64, height: f64 }

type CFTypeRef = *mut c_void;
type CGEventTapCallBack = unsafe extern "C" fn(CFTypeRef, u32, CFTypeRef, *mut c_void) -> CFTypeRef;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, events_of_interest: u64, callback: CGEventTapCallBack, user_info: *mut c_void) -> CFTypeRef;
    fn CGEventTapEnable(tap: CFTypeRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CFTypeRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CFTypeRef) -> u64;
    fn CGEventGetLocation(event: CFTypeRef) -> CGPoint;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDCheckAccess(request_type: u32) -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CFTypeRef;
    fn CFMachPortCreateRunLoopSource(allocator: CFTypeRef, port: CFTypeRef, order: isize) -> CFTypeRef;
    fn CFRunLoopGetCurrent() -> CFTypeRef;
    fn CFRunLoopAddSource(run_loop: CFTypeRef, source: CFTypeRef, mode: CFTypeRef);
    fn CFRunLoopRun();
}

const HID_EVENT_TAP: u32 = 0;
const HEAD_INSERT_EVENT_TAP: u32 = 0;
const TAP_OPTION_LISTEN_ONLY: u32 = 1;

const LEFT_MOUSE_DOWN: u32 = 1;
const LEFT_MOUSE_UP: u32 = 2;
const RIGHT_MOUSE_DOWN: u32 = 3;
const RIGHT_MOUSE_UP: u32 = 4;
const LEFT_MOUSE_DRAGGED: u32 = 6;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const FLAGS_CHANGED: u32 = 12;
const SCROLL_WHEEL: u32 = 22;
const OTHER_MOUSE_DOWN: u32 = 25;
const OTHER_MOUSE_UP: u32 = 26;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

const FIELD_MOUSE_BUTTON_NUMBER: u32 = 3;
// kCGMouseEventSubtype: 펜이 만든 마우스 이벤트는 1(kCGEventMouseSubtypeTabletPoint)이다. 마우스는 0, 트랙패드는 3.
const FIELD_MOUSE_SUBTYPE: u32 = 7;
const SUBTYPE_TABLET_POINT: i64 = 1;
const FIELD_KEYBOARD_KEYCODE: u32 = 9;
const FIELD_SCROLL_DELTA_AXIS_1: u32 = 96;
const FIELD_SCROLL_DELTA_AXIS_2: u32 = 97;
// kCGScrollWheelEventIsContinuous: 트랙패드와 Magic Mouse는 1, 칸이 있는 일반 휠 마우스는 0.
const FIELD_SCROLL_IS_CONTINUOUS: u32 = 88;
// kCGScrollWheelEventScrollPhase / MomentumPhase: 손가락이 닿은 동안과 손을 뗀 뒤의 관성 스크롤을 구분한다.
const FIELD_SCROLL_PHASE: u32 = 99;
const FIELD_SCROLL_MOMENTUM_PHASE: u32 = 123;
// 트랙패드 스크롤 로그는 이 간격(ms)에 한 번만 남긴다. 이벤트가 초당 수십 번 오기 때문이다.
const TRACKPAD_SCROLL_LOG_MS: u64 = 250;
/// 트랙패드로 이만큼(화면 좌표) 밀 때마다 휠 소리를 한 번 내되, 이 간격보다 자주 내지 않는다.
const TRACKPAD_SCROLL_STEP: i64 = 20;
const TRACKPAD_SCROLL_GAP: std::time::Duration = std::time::Duration::from_millis(75);

#[derive(Default)]
struct Scroll { moved: i64, sounded: Option<std::time::Instant> }

impl Scroll {
    /// 이번 스크롤에 휠 소리를 낼지 정한다. 손을 뗀 뒤 관성으로 밀리는 동안에는 내지 않는다.
    fn update(&mut self, moved: i64, momentum: bool, now: std::time::Instant) -> bool {
        self.moved = if momentum { 0 } else { self.moved + moved };
        if self.moved < TRACKPAD_SCROLL_STEP || self.sounded.is_some_and(|last| now.duration_since(last) < TRACKPAD_SCROLL_GAP) { return false; }
        (self.moved, self.sounded) = (0, Some(now));
        true
    }
}

// Device-dependent modifier bits (IOLLEvent.h NX_DEVICE*KEYMASK) tell left/right apart,
// so releasing one Shift while the other is held is still reported as a release.
const FLAG_LEFT_CONTROL: u64 = 0x0000_0001;
const FLAG_LEFT_SHIFT: u64 = 0x0000_0002;
const FLAG_RIGHT_SHIFT: u64 = 0x0000_0004;
const FLAG_LEFT_COMMAND: u64 = 0x0000_0008;
const FLAG_RIGHT_COMMAND: u64 = 0x0000_0010;
const FLAG_LEFT_OPTION: u64 = 0x0000_0020;
const FLAG_RIGHT_OPTION: u64 = 0x0000_0040;
const FLAG_RIGHT_CONTROL: u64 = 0x0000_2000;
const FLAG_FUNCTION: u64 = 0x0080_0000;

const CAPS_LOCK_KEYCODE: i64 = 57;

// Without Input Monitoring the tap is still created and still sees mouse and modifier
// (flags-changed) events; macOS only drops key down/up. Nothing fails, so check explicitly.
pub fn has_input_access() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

// True while macOS has not recorded an answer yet, which is the only time it still shows its own prompt.
// After the user answered once (granted or denied) requesting again does nothing.
pub fn can_prompt_input_access() -> bool {
    const LISTEN_EVENT: u32 = 1;
    const ACCESS_UNKNOWN: u32 = 2;
    unsafe { IOHIDCheckAccess(LISTEN_EVENT) == ACCESS_UNKNOWN }
}

// Shows the system "Allow" prompt and adds the app to the Input Monitoring list.
pub fn request_input_access() -> bool {
    unsafe { CGRequestListenEventAccess() }
}

struct TapContext {
    tap: CFTypeRef,
    pen: Pen,
    scroll: Scroll,
    callback: Box<dyn FnMut(Event)>,
}

/// 좌표의 소수 부분까지 정수로 다루려고 곱하는 값.
const FINE: f64 = 16.0;

/// 펜 상태. 펜촉은 왼쪽 버튼으로 오고, 닿아 있으면 가만히 있어도 끌기 이벤트가 이어진다.
struct Pen {
    /// 긋기로 볼 이동 거리(화면 좌표).
    stroke: [u32; 2],
    pens: Pens,
}

impl Pen {
    // 타블렛의 실제 크기는 알 수 없고, 펜이 움직이는 범위는 화면 크기와 같다. 그 1/128(폭 25cm면 약 2mm)을 긋기로 본다.
    fn new() -> Self {
        let screen = unsafe { CGDisplayBounds(CGMainDisplayID()) };
        Self { stroke: [screen.width, screen.height].map(|side| (side * FINE) as u32 / (crate::input::PEN_STROKE_PART * 2)), pens: Pens::default() }
    }

    fn convert(&mut self, event_type: u32, at: CGPoint, now: std::time::Instant) -> Option<EventType> {
        // 주 화면의 왼쪽이나 위에 있는 화면에서는 좌표가 음수다.
        let position = [at.x, at.y].map(|value| ((value + 65536.0) * FINE) as u32);
        self.pens.update(1, event_type != LEFT_MOUSE_UP, Some(position.into()), self.stroke, now).map(EventType::Pen)
    }
}

pub fn listen<T>(callback: T) -> Result<(), ListenError>
where
    T: FnMut(Event) + 'static,
{
    // A tap created before the grant keeps missing key events even afterwards, so wait for it.
    while !has_input_access() {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let mask = [
        LEFT_MOUSE_DOWN, LEFT_MOUSE_UP, RIGHT_MOUSE_DOWN, RIGHT_MOUSE_UP, KEY_DOWN, KEY_UP,
        FLAGS_CHANGED, SCROLL_WHEEL, OTHER_MOUSE_DOWN, OTHER_MOUSE_UP, LEFT_MOUSE_DRAGGED,
    ]
    .iter()
    .fold(0u64, |mask, event_type| mask | (1u64 << event_type));
    // Leaked on purpose: the tap callback may run until the process exits.
    let context = Box::into_raw(Box::new(TapContext { tap: ptr::null_mut(), pen: Pen::new(), scroll: Scroll::default(), callback: Box::new(callback) }));
    unsafe {
        let tap = CGEventTapCreate(HID_EVENT_TAP, HEAD_INSERT_EVENT_TAP, TAP_OPTION_LISTEN_ONLY, mask, raw_callback, context.cast());
        if tap.is_null() {
            // Usually means Input Monitoring permission has not been granted yet.
            return Err(ListenError::EventTapError);
        }
        (*context).tap = tap;
        let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
        if source.is_null() {
            return Err(ListenError::LoopSourceError);
        }
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        CFRunLoopRun();
    }
    Ok(())
}

unsafe extern "C" fn raw_callback(_proxy: CFTypeRef, event_type: u32, event: CFTypeRef, user_info: *mut c_void) -> CFTypeRef {
    let context = unsafe { &mut *user_info.cast::<TapContext>() };
    if matches!(event_type, TAP_DISABLED_BY_TIMEOUT | TAP_DISABLED_BY_USER_INPUT) {
        unsafe { CGEventTapEnable(context.tap, true) };
        return event;
    }
    // 펜이 만든 왼쪽 버튼 이벤트는 마우스 소리 대신 펜 소리를 낸다.
    if matches!(event_type, LEFT_MOUSE_DOWN | LEFT_MOUSE_UP | LEFT_MOUSE_DRAGGED) && unsafe { CGEventGetIntegerValueField(event, FIELD_MOUSE_SUBTYPE) } == SUBTYPE_TABLET_POINT {
        if let Some(event_type) = context.pen.convert(event_type, unsafe { CGEventGetLocation(event) }, std::time::Instant::now()) {
            (context.callback)(Event { event_type });
        }
        return event;
    }
    // 트랙패드 스크롤은 잘게 쏟아지므로 휠 소리를 가끔만 낸다.
    if event_type == SCROLL_WHEEL && unsafe { CGEventGetIntegerValueField(event, FIELD_SCROLL_IS_CONTINUOUS) } != 0 {
        log_trackpad_scroll(event);
        let field = |field| unsafe { CGEventGetIntegerValueField(event, field) };
        let moved = field(FIELD_SCROLL_DELTA_AXIS_1).abs() + field(FIELD_SCROLL_DELTA_AXIS_2).abs();
        let sound = context.scroll.update(moved, field(FIELD_SCROLL_MOMENTUM_PHASE) != 0, std::time::Instant::now());
        (context.callback)(Event { event_type: if sound { EventType::Wheel } else { EventType::Scroll } });
        return event;
    }
    for converted in unsafe { convert(event_type, event) }.into_iter().flatten() {
        (context.callback)(Event { event_type: converted });
    }
    event
}

// 입력 로그가 켜져 있을 때 트랙패드(Magic Mouse 포함, 연속 스크롤 장치) 스크롤을 일정 간격으로만 기록한다.
fn log_trackpad_scroll(event: CFTypeRef) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);
    static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static EVENTS_SINCE_LOG: AtomicU64 = AtomicU64::new(0);
    EVENTS_SINCE_LOG.fetch_add(1, Ordering::Relaxed);
    let now = STARTED.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST_LOG_MS.load(Ordering::Relaxed);
    if last != 0 && now - last < TRACKPAD_SCROLL_LOG_MS { return; }
    LAST_LOG_MS.store(now, Ordering::Relaxed);
    let count = EVENTS_SINCE_LOG.swap(0, Ordering::Relaxed);
    let (dx, dy, phase, momentum) = unsafe {(
        CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS_2),
        CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS_1),
        CGEventGetIntegerValueField(event, FIELD_SCROLL_PHASE),
        CGEventGetIntegerValueField(event, FIELD_SCROLL_MOMENTUM_PHASE),
    )};
    // 손가락이 닿아 있으면 phase, 손을 뗀 뒤 관성으로 이어지면 momentum 값이 0이 아니다.
    let stage = if momentum != 0 { "momentum" } else if phase != 0 { "touch" } else { "other" };
    crate::input_log(format!("trackpad scroll (continuous device): {stage}; dx={dx} dy={dy} phase={phase} momentumPhase={momentum}; {count} events since last log"));
}

unsafe fn convert(event_type: u32, event: CFTypeRef) -> [Option<EventType>; 2] {
    let single = |converted: EventType| [Some(converted), None];
    match event_type {
        LEFT_MOUSE_DOWN => single(EventType::ButtonPress(Button::Left)),
        LEFT_MOUSE_UP => single(EventType::ButtonRelease(Button::Left)),
        RIGHT_MOUSE_DOWN => single(EventType::ButtonPress(Button::Right)),
        RIGHT_MOUSE_UP => single(EventType::ButtonRelease(Button::Right)),
        OTHER_MOUSE_DOWN => single(EventType::ButtonPress(other_button(unsafe { CGEventGetIntegerValueField(event, FIELD_MOUSE_BUTTON_NUMBER) }))),
        OTHER_MOUSE_UP => single(EventType::ButtonRelease(other_button(unsafe { CGEventGetIntegerValueField(event, FIELD_MOUSE_BUTTON_NUMBER) }))),
        KEY_DOWN => single(EventType::KeyPress(key_from_code(unsafe { CGEventGetIntegerValueField(event, FIELD_KEYBOARD_KEYCODE) }))),
        KEY_UP => single(EventType::KeyRelease(key_from_code(unsafe { CGEventGetIntegerValueField(event, FIELD_KEYBOARD_KEYCODE) }))),
        SCROLL_WHEEL => single(EventType::Wheel),
        FLAGS_CHANGED => {
            let code = unsafe { CGEventGetIntegerValueField(event, FIELD_KEYBOARD_KEYCODE) };
            let key = key_from_code(code);
            // Caps Lock only reports its toggle, once per physical press: treat it as a tap.
            if code == CAPS_LOCK_KEYCODE {
                return [Some(EventType::KeyPress(key)), Some(EventType::KeyRelease(key))];
            }
            let Some(mask) = modifier_mask(code) else { return [None, None] };
            if unsafe { CGEventGetFlags(event) } & mask != 0 {
                single(EventType::KeyPress(key))
            } else {
                single(EventType::KeyRelease(key))
            }
        }
        _ => [None, None],
    }
}

fn other_button(number: i64) -> Button {
    match number {
        2 => Button::Middle,
        // Side buttons: 3 = back, 4 = forward, matching XBUTTON1/XBUTTON2 sound kinds 4/5 on Windows.
        3 => Button::Unknown(4),
        4 => Button::Unknown(5),
        other => Button::Unknown(other.clamp(0, u8::MAX as i64) as u8),
    }
}

fn modifier_mask(code: i64) -> Option<u64> {
    Some(match code {
        56 => FLAG_LEFT_SHIFT,
        60 => FLAG_RIGHT_SHIFT,
        59 => FLAG_LEFT_CONTROL,
        62 => FLAG_RIGHT_CONTROL,
        58 => FLAG_LEFT_OPTION,
        61 => FLAG_RIGHT_OPTION,
        55 => FLAG_LEFT_COMMAND,
        54 => FLAG_RIGHT_COMMAND,
        63 => FLAG_FUNCTION,
        _ => return None,
    })
}

// macOS virtual keycodes (HIToolbox Events.h, ANSI layout positions), same table rdev uses.
fn key_from_code(code: i64) -> Key {
    match code {
        0 => Key::KeyA, 1 => Key::KeyS, 2 => Key::KeyD, 3 => Key::KeyF, 4 => Key::KeyH, 5 => Key::KeyG,
        6 => Key::KeyZ, 7 => Key::KeyX, 8 => Key::KeyC, 9 => Key::KeyV, 11 => Key::KeyB, 12 => Key::KeyQ,
        13 => Key::KeyW, 14 => Key::KeyE, 15 => Key::KeyR, 16 => Key::KeyY, 17 => Key::KeyT,
        18 => Key::Num1, 19 => Key::Num2, 20 => Key::Num3, 21 => Key::Num4, 22 => Key::Num6, 23 => Key::Num5,
        24 => Key::Equal, 25 => Key::Num9, 26 => Key::Num7, 27 => Key::Minus, 28 => Key::Num8, 29 => Key::Num0,
        30 => Key::RightBracket, 31 => Key::KeyO, 32 => Key::KeyU, 33 => Key::LeftBracket, 34 => Key::KeyI,
        35 => Key::KeyP, 36 => Key::Return, 37 => Key::KeyL, 38 => Key::KeyJ, 39 => Key::Quote, 40 => Key::KeyK,
        41 => Key::SemiColon, 42 => Key::BackSlash, 43 => Key::Comma, 44 => Key::Slash, 45 => Key::KeyN,
        46 => Key::KeyM, 47 => Key::Dot, 48 => Key::Tab, 49 => Key::Space, 50 => Key::BackQuote,
        51 => Key::Backspace, 53 => Key::Escape, 54 => Key::MetaRight, 55 => Key::MetaLeft,
        56 => Key::ShiftLeft, 57 => Key::CapsLock, 58 => Key::Alt, 59 => Key::ControlLeft,
        60 => Key::ShiftRight, 61 => Key::AltGr, 62 => Key::ControlRight, 63 => Key::Function,
        96 => Key::F5, 97 => Key::F6, 98 => Key::F7, 99 => Key::F3, 100 => Key::F8, 101 => Key::F9,
        103 => Key::F11, 109 => Key::F10, 111 => Key::F12, 118 => Key::F4, 120 => Key::F2, 122 => Key::F1,
        115 => Key::Home, 116 => Key::PageUp, 117 => Key::Delete, 119 => Key::End, 121 => Key::PageDown,
        123 => Key::LeftArrow, 124 => Key::RightArrow, 125 => Key::DownArrow, 126 => Key::UpArrow,
        other => Key::Unknown(other.clamp(0, u32::MAX as i64) as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn trackpad_scroll_sounds_only_now_and_then() {
        let start = Instant::now();
        // 10ms마다 온 스크롤 100개에서 난 소리 수
        let count = |moved, momentum| { let mut scroll = Scroll::default(); (0..100).filter(|i| scroll.update(moved, momentum, start + Duration::from_millis(i * 10))).count() };
        assert_eq!(count(30, false), 13, "빨리 밀어도 0.075초에 한 번까지");
        assert_eq!(count(1, false), 5, "천천히 밀면 거리만큼만");
        assert_eq!(count(30, true), 0, "관성");
    }

    #[test]
    fn pen_motion_follows_speed_and_direction() {
        let (mut pens, start) = (Pens::default(), Instant::now());
        // 2mm가 100인 타블렛에서 오른쪽으로 초속 40mm(20), 이어서 아래로 초속 20mm(10)
        for i in 0..200u32 { pens.update(1, true, Some((i * 10, 0)), [100; 2], start + Duration::from_millis(i as u64 * 5)); }
        let right = pens.velocity();
        for i in 0..200u32 { pens.update(1, true, Some((1990, i * 5)), [100; 2], start + Duration::from_millis(1000 + i as u64 * 5)); }
        let down = pens.velocity();
        assert!((right[0] - 20.0).abs() < 0.5 && right[1] == 0.0, "{right:?}");
        assert!(down[0].abs() < 0.5 && (down[1] - 10.0).abs() < 0.5, "{down:?}");
    }

    /// (이벤트 종류, 좌표, 시각 ms)를 차례로 넣고 난 소리들을 모은다.
    fn sounds(events: &[(u32, (f64, f64), u64)]) -> Vec<EventType> {
        let (mut pen, start) = (Pen { stroke: [11, 7].map(|side| side * FINE as u32), pens: Pens::default() }, Instant::now());
        events.iter().filter_map(|&(kind, (x, y), ms)| pen.convert(kind, CGPoint { x, y }, start + Duration::from_millis(ms))).collect()
    }

    #[test]
    fn pen_taps_once_and_strokes_until_it_stops_or_lifts() {
        const DOWN: u32 = LEFT_MOUSE_DOWN;
        const DRAG: u32 = LEFT_MOUSE_DRAGGED;
        const UP: u32 = LEFT_MOUSE_UP;
        // 콕 찍을 때 미끄러진 거리는 실제 기록(Huion)의 값이다.
        assert_eq!(sounds(&[(DOWN, (941.1, 617.1), 0), (DRAG, (939.2, 619.7), 100), (UP, (939.3, 620.0), 105)]), [EventType::Pen(32)]);
        // 긋다가 멈추면 끝나고, 멈춘 채 떼면 더 나지 않는다.
        assert_eq!(sounds(&[(DOWN, (0.0, 0.0), 0), (DRAG, (30.0, 0.0), 50), (DRAG, (90.0, 0.0), 360), (DRAG, (90.0, 0.0), 670)]), [32, 33, 34, 35].map(EventType::Pen));
        assert_eq!(sounds(&[(DOWN, (0.0, 0.0), 0), (DRAG, (30.0, 0.0), 50), (DRAG, (30.0, 0.0), 400), (UP, (30.0, 0.0), 900)]), [32, 33, 35].map(EventType::Pen));
        // 천천히 그어 좌표가 0.25초마다 바뀌어도 끊기지 않는다.
        assert_eq!(sounds(&[(DOWN, (0.0, 0.0), 0), (DRAG, (30.0, 0.0), 50), (DRAG, (30.0, 0.0), 290), (DRAG, (33.0, 0.0), 300), (DRAG, (33.0, 0.0), 540), (UP, (36.0, 0.0), 550)]), [32, 33, 34, 35].map(EventType::Pen));
        // 왼쪽 화면(음수 좌표)에서 경계를 넘어도 이어진다.
        assert_eq!(sounds(&[(DOWN, (-5.0, 9.0), 0), (DRAG, (5.0, 9.0), 10), (DRAG, (25.0, 9.0), 20), (UP, (25.0, 9.0), 30)]), [32, 33, 35].map(EventType::Pen));
    }
}
