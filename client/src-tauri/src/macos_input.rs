// macOS global input listener built directly on a CGEventTap.
//
// rdev 0.5.3's macOS listener converts every key event into a character string via
// TSMGetInputSourceProperty, which recent macOS versions only allow on the main thread
// (dispatch_assert_queue -> SIGTRAP). Tauri owns the main thread, so the listener has to
// run elsewhere; this tap only reads keycodes/buttons/flags and never touches TSM.
// Events are still delivered as rdev types so input.rs mapping stays shared with Linux.
use rdev::{Button, Event, EventType, Key, ListenError};
use std::{ffi::c_void, ptr, time::SystemTime};

type CFTypeRef = *mut c_void;
type CGEventTapCallBack = unsafe extern "C" fn(CFTypeRef, u32, CFTypeRef, *mut c_void) -> CFTypeRef;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, events_of_interest: u64, callback: CGEventTapCallBack, user_info: *mut c_void) -> CFTypeRef;
    fn CGEventTapEnable(tap: CFTypeRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CFTypeRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CFTypeRef) -> u64;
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
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const FLAGS_CHANGED: u32 = 12;
const SCROLL_WHEEL: u32 = 22;
const OTHER_MOUSE_DOWN: u32 = 25;
const OTHER_MOUSE_UP: u32 = 26;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

const FIELD_MOUSE_BUTTON_NUMBER: u32 = 3;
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
    callback: Box<dyn FnMut(Event)>,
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
        FLAGS_CHANGED, SCROLL_WHEEL, OTHER_MOUSE_DOWN, OTHER_MOUSE_UP,
    ]
    .iter()
    .fold(0u64, |mask, event_type| mask | (1u64 << event_type));
    // Leaked on purpose: the tap callback may run until the process exits.
    let context = Box::into_raw(Box::new(TapContext { tap: ptr::null_mut(), callback: Box::new(callback) }));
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
    for converted in unsafe { convert(event_type, event) }.into_iter().flatten() {
        (context.callback)(Event { time: SystemTime::now(), name: None, event_type: converted });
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
        SCROLL_WHEEL => {
            let continuous = unsafe { CGEventGetIntegerValueField(event, FIELD_SCROLL_IS_CONTINUOUS) } != 0;
            if continuous {
                log_trackpad_scroll(event);
            }
            single(EventType::Wheel {
            delta_x: unsafe { CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS_2) },
            delta_y: unsafe { CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS_1) },
            })
        }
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
