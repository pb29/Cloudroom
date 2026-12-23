#[cfg(target_os = "macos")]
use rdev::{Button, Event, EventType, Key};
#[cfg(target_os = "linux")]
use crate::linux_input::{Button, Event, EventType, Key, listen};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, sync::{LazyLock, Mutex}};
#[cfg(not(windows))]
use std::{sync::Arc, time::{Duration, Instant}};
use crate::shim::{AppHandle, Emitter};
#[cfg(not(windows))]
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::OnceLock;
// rdev's macOS listener calls main-thread-only keyboard layout APIs off the main thread and aborts.
#[cfg(target_os = "macos")]
use crate::macos_input::listen;

// 마우스 클릭 소리: 짧게 누르면 일반 클릭 소리 하나만, 이 시간 넘게 누르고 있으면 누름(hold)·뗌(release) 소리를 각각 낸다.
const HOLD_AFTER_MS: u64 = 150;
type ClickEmit = std::sync::Arc<dyn Fn(u8) + Send + Sync>;

// 버튼 번호 -> (누른 순번, hold 소리를 이미 냈는지)
static CLICKS: LazyLock<Mutex<HashMap<u8, (u64, bool)>>> = LazyLock::new(Default::default);

// 일반·hold·release 소리가 모두 있는 입력의 일반 소리 번호. 프런트엔드가 선택한 사운드팩에 맞춰 알려 준다.
// 여기에 없는 입력은 기다리지 않고 누르는 즉시 일반 소리를 내고, 뗄 때는 소리를 내지 않는다.
static SPLIT_CLICKS: LazyLock<Mutex<HashSet<u8>>> = LazyLock::new(Default::default);

pub fn set_split_clicks(kinds: Vec<u8>) {
    if let Ok(mut set) = SPLIT_CLICKS.lock() {
        *set = kinds.into_iter().collect();
    }
}

fn click_press(button: u8, click_kind: u8, hold_kind: u8, emit: ClickEmit) {
    if !SPLIT_CLICKS.lock().is_ok_and(|set| set.contains(&click_kind)) {
        emit(click_kind);
        return;
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Ok(mut map) = CLICKS.lock() else { return };
    map.insert(button, (seq, false));
    drop(map);
    let _ = std::thread::Builder::new().name("cloudroom-mouse-hold".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(HOLD_AFTER_MS));
        let Ok(mut map) = CLICKS.lock() else { return };
        if map.get(&button) == Some(&(seq, false)) {
            map.insert(button, (seq, true));
            drop(map);
            emit(hold_kind);
        }
    });
}

fn click_release(button: u8, click_kind: u8, release_kind: u8, emit: ClickEmit) {
    let state = CLICKS.lock().ok().and_then(|mut map| map.remove(&button));
    match state {
        Some((_, true)) => emit(release_kind),
        Some((_, false)) => emit(click_kind),
        None => {}
    }
}

#[cfg(windows)]
struct PenDeviceState {
    preparsed: HashMap<usize, Vec<u32>>,
    contacts: HashMap<usize, PenContact>,
    pressed_keys: HashSet<u32>,
    pressed_mouse: HashSet<u16>,
    // SendInput으로 합성된 Ctrl이 눌려 있는지(가로 휠 -> Ctrl+Tab 판별용)
    injected_ctrl: bool,
    app: AppHandle,
}

#[cfg(windows)]
#[derive(Default)]
struct PenContact {
    touching: bool,
    stroke_emitted: bool,
    position: Option<(u32, u32)>,
}

#[cfg(windows)]
static PEN_DEVICE_STATE: OnceLock<Mutex<PenDeviceState>> = OnceLock::new();

#[cfg(windows)]
/// Registers keyboard, mouse, and digitizer pen devices so Windows delivers raw input to `hwnd`.
///
/// # Safety
/// `hwnd` must be a valid window handle owned by this process; the registration lasts for the life of the process and every WM_INPUT for the registered usages is delivered to that window.
pub unsafe fn register_raw_input(hwnd: windows_sys::Win32::Foundation::HWND, app: AppHandle) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};

    let _ = PEN_DEVICE_STATE.set(Mutex::new(PenDeviceState {
        preparsed: HashMap::new(),
        contacts: HashMap::new(),
        pressed_keys: HashSet::new(),
        pressed_mouse: HashSet::new(),
        injected_ctrl: false,
        app,
    }));
    // Background input is observed with Raw Input; no low-level keyboard hook
    // runs in the game's input path and no NOLEGACY flag suppresses game input.
    let devices = [
        RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }, // keyboard
        RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }, // mouse
        RAWINPUTDEVICE { usUsagePage: 0x0D, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }, // digitizer pen
    ];
    let registered = unsafe {
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        )
    };
    if registered == 0 {
        crate::diagnostic_log(format!(
            "Windows pen Raw Input registration failed: {}",
            std::io::Error::last_os_error()
        ));
    } else {
        crate::diagnostic_log("Windows Raw Input registered for keyboard, mouse, and digitizer pen with RIDEV_INPUTSINK");
    }
}

#[cfg(windows)]
/// Handles one WM_INPUT message for the devices registered by `register_raw_input`.
///
/// # Safety
/// `lparam` must come from a WM_INPUT message sent to the window that registered via `register_raw_input`, and the raw input handle it carries must still be valid.
pub unsafe fn handle_raw_input(lparam: windows_sys::Win32::Foundation::LPARAM) {
    use windows_sys::Win32::{
        Devices::HumanInterfaceDevice::{HidP_GetUsages, HidP_GetUsageValue, HidP_Input},
        UI::Input::{
            GetRawInputData, GetRawInputDeviceInfoW, RAWINPUT, RIDI_PREPARSEDDATA, RID_INPUT,
            RIM_TYPEHID,
        },
    };

    let Some(state_lock) = PEN_DEVICE_STATE.get() else { return };
    let mut byte_count = 0u32;
    let header_size = std::mem::size_of::<windows_sys::Win32::UI::Input::RAWINPUTHEADER>() as u32;
    let raw_handle = lparam as windows_sys::Win32::UI::Input::HRAWINPUT;
    let queried = unsafe { GetRawInputData(raw_handle, RID_INPUT, std::ptr::null_mut(), &mut byte_count, header_size) };
    if queried == u32::MAX || byte_count < header_size {
        return;
    }
    let mut aligned = vec![0usize; (byte_count as usize).div_ceil(std::mem::size_of::<usize>())];
    let read = unsafe {
        GetRawInputData(
            raw_handle,
            RID_INPUT,
            aligned.as_mut_ptr().cast(),
            &mut byte_count,
            header_size,
        )
    };
    if read == u32::MAX || read < header_size {
        return;
    }
    let raw = unsafe { &*aligned.as_ptr().cast::<RAWINPUT>() };
    let device_id = raw.header.hDevice as usize;
    if raw.header.dwType == windows_sys::Win32::UI::Input::RIM_TYPEKEYBOARD {
        if read < header_size + std::mem::size_of::<windows_sys::Win32::UI::Input::RAWKEYBOARD>() as u32 { return; }
        let key = unsafe { raw.data.keyboard };
        if key.VKey == 0xFF { return; } // Windows marks untranslatable scan codes this way.
        let released = key.Flags & 0x01 != 0; // RI_KEY_BREAK
        let key_identity = (u32::from(key.MakeCode) << 16)
            | (u32::from(key.VKey) << 8)
            | u32::from(key.Flags & 0x06);
        // SendInput 등으로 합성된 키 입력은 Raw Input의 hDevice가 NULL이다.
        // 마우스 드라이버가 가로 휠을 Ctrl(+Shift)+Tab으로 바꿔 보내는 경우가 이에 해당한다.
        let injected = device_id == 0;
        let is_modifier = matches!(key.VKey, 0x10 | 0xA0 | 0xA1 | 0x11 | 0xA2 | 0xA3 | 0x12 | 0xA4 | 0xA5);
        let is_ctrl = matches!(key.VKey, 0x11 | 0xA2 | 0xA3);
        let (kind, app) = {
            let mut state = match state_lock.lock() { Ok(state) => state, Err(_) => return };
            let kind = if injected {
                if is_ctrl { state.injected_ctrl = !released; }
                if is_modifier {
                    None // 합성된 Shift/Ctrl/Alt는 키보드 소리를 내지 않는다.
                } else if released {
                    state.pressed_keys.remove(&key_identity);
                    None
                } else if !state.pressed_keys.insert(key_identity) {
                    None
                } else if key.VKey == 0x09 && state.injected_ctrl {
                    Some(2) // 가로 휠: 일반 휠과 같은 소리
                } else {
                    Some(raw_key_down_kind(key.VKey)).filter(|kind| *kind != 49)
                }
            } else if released {
                if !state.pressed_keys.remove(&key_identity) { return; }
                if let Some((click_kind, release_kind)) = modifier_kinds(key.VKey) {
                    // Shift/Ctrl/Alt: 짧게 눌렀다 뗐으면 일반 소리 하나, 오래 눌렀으면 release 소리를 낸다.
                    click_release((key.VKey as u8) ^ 0x80, click_kind, release_kind, key_click_emit(&state.app));
                }
                None
            } else if state.pressed_keys.insert(key_identity) {
                if let Some((click_kind, _)) = modifier_kinds(key.VKey) {
                    click_press((key.VKey as u8) ^ 0x80, click_kind, raw_key_down_kind(key.VKey), key_click_emit(&state.app));
                    None
                } else {
                    Some(raw_key_down_kind(key.VKey))
                }
            } else {
                None
            };
            (kind, state.app.clone())
        };
        // 원인 파악용: 합성 입력이거나 매핑 안 된 키(kind 49)는 키 정보를 로그로 남긴다.
        if !released && (injected || kind == Some(49)) {
            let (vk, make, kflags) = (key.VKey, key.MakeCode, key.Flags);
            crate::input_log(format!(
                "raw key vk=0x{vk:02X} make=0x{make:02X} flags=0x{kflags:02X} device={device_id:#x} injected={injected} -> kind={kind:?}"
            ));
        }
        if let Some(kind) = kind {
            emit_input(&app, kind);
        }
        return;
    }
    if raw.header.dwType == windows_sys::Win32::UI::Input::RIM_TYPEMOUSE {
        if read < header_size + std::mem::size_of::<windows_sys::Win32::UI::Input::RAWMOUSE>() as u32 { return; }
        let mouse = unsafe { raw.data.mouse };
        let buttons = unsafe { mouse.Anonymous.Anonymous };
        let flags = buttons.usButtonFlags;
        let mut kinds = Vec::with_capacity(4);
        let mut state = match state_lock.lock() { Ok(state) => state, Err(_) => return };
        let click_emit = key_click_emit(&state.app);
        for (button, down_flag, up_flag, click_kind, hold_kind, release_kind) in [
            (0u16, 0x0001u16, 0x0002u16, 0u8, 11u8, 8u8), // left
            (1, 0x0010, 0x0020, 1, 12, 9), // middle
            (3, 0x0004, 0x0008, 3, 13, 10), // right
        ] {
            if flags & down_flag != 0 && state.pressed_mouse.insert(button) {
                click_press(button as u8, click_kind, hold_kind, click_emit.clone());
            }
            if flags & up_flag != 0 && state.pressed_mouse.remove(&button) {
                click_release(button as u8, click_kind, release_kind, click_emit.clone());
            }
        }
        if flags & 0x0040 != 0 { kinds.push(4); } // XBUTTON1/back
        if flags & 0x0100 != 0 { kinds.push(5); } // XBUTTON2/forward
        if flags & (0x0400 | 0x0800) != 0 { kinds.push(2); } // wheel
        let app = state.app.clone();
        drop(state);
        for kind in kinds {
            emit_input(&app, kind);
        }
        return;
    }
    if raw.header.dwType != RIM_TYPEHID {
        return;
    }
    let hid = unsafe { raw.data.hid };
    if hid.dwSizeHid == 0 || hid.dwCount == 0 {
        return;
    }
    let mut state = match state_lock.lock() {
        Ok(state) => state,
        Err(_) => return,
    };
    if let std::collections::hash_map::Entry::Vacant(e) = state.preparsed.entry(device_id) {
        let mut size = 0u32;
        let queried = unsafe {
            GetRawInputDeviceInfoW(raw.header.hDevice, RIDI_PREPARSEDDATA, std::ptr::null_mut(), &mut size)
        };
        if queried == u32::MAX || size == 0 {
            return;
        }
        let mut preparsed = vec![0u32; (size as usize).div_ceil(std::mem::size_of::<u32>())];
        let read = unsafe {
            GetRawInputDeviceInfoW(
                raw.header.hDevice,
                RIDI_PREPARSEDDATA,
                preparsed.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if read == u32::MAX {
            return;
        }
        e.insert(preparsed);
        crate::diagnostic_log("Windows pen Raw Input device descriptor loaded");
    }
    let preparsed = match state.preparsed.get(&device_id) {
        Some(bytes) => bytes.as_ptr() as isize,
        None => return,
    };
    let report_bytes = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!(hid.bRawData),
            (hid.dwSizeHid as usize).saturating_mul(hid.dwCount as usize),
        )
    };
    let report_size = hid.dwSizeHid as usize;
    let mut emitted_kinds = Vec::new();
    for report in report_bytes.chunks_exact(report_size) {
        let mut usages = [0u16; 64];
        let mut usage_count = usages.len() as u32;
        let usage_status = unsafe {
            HidP_GetUsages(
                HidP_Input,
                0x0D,
                0,
                usages.as_mut_ptr(),
                &mut usage_count,
                preparsed,
                report.as_ptr() as *mut u8,
                report.len() as u32,
            )
        };
        if usage_status != 0 {
            continue;
        }
        // Digitizer usage 0x42 is Tip Switch. In-range (0x32) alone is hover,
        // so it must not trigger a tap or stroke sound.
        let touching = usages[..(usage_count as usize).min(usages.len())].contains(&0x42);
        let read_position = |page: u16, usage: u16| -> Option<u32> {
            let mut value = 0u32;
            let status = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    page,
                    0,
                    usage,
                    &mut value,
                    preparsed,
                    report.as_ptr() as *const u8,
                    report.len() as u32,
                )
            };
            (status == 0).then_some(value)
        };
        let read_point = |page: u16| read_position(page, 0x30).zip(read_position(page, 0x31));
        let position = read_point(0x0D).or_else(|| read_point(0x01));
        let mut emitted_kind = None;
        let contact = state.contacts.entry(device_id).or_default();
        if !touching {
            *contact = PenContact::default();
        } else if !contact.touching {
            *contact = PenContact { touching: true, stroke_emitted: false, position };
            emitted_kind = Some(32);
        } else {
            let moved = position.zip(contact.position).is_some_and(|(current, previous)| current != previous);
            if moved && !contact.stroke_emitted {
                contact.stroke_emitted = true;
                emitted_kind = Some(33);
            }
            contact.position = position.or(contact.position);
        }
        if let Some(kind) = emitted_kind {
            emitted_kinds.push(kind);
            crate::input_log(if kind == 32 {
                "Windows pen tip contact detected (kind 32)"
            } else {
                "Windows pen stroke detected (kind 33)"
            });
        }
    }
    let app = state.app.clone();
    drop(state);
    for kind in emitted_kinds {
        emit_input(&app, kind);
    }
}


/// "키보드 문자열 무작위 입력"가 켜져 있을 때 쓰는 소리 종류. 어느 열의 키인지와 무관하게 R1~R4(40~43) 중 하나를 무작위로 고른다.
/// 이 함수는 눌린 키가 무엇인지 전혀 보지 않는다.
fn random_alpha_kind() -> u8 {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    40 + (random % 4) as u8
}

fn random_alpha_rows_enabled() -> bool {
    crate::RANDOM_ALPHA_ROWS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
fn is_alpha_vk(vk: u16) -> bool {
    matches!(vk, 0x41..=0x5A | 0x30..=0x39 | 0xBA..=0xBF | 0xDB | 0xDD | 0xDE)
}

#[cfg(windows)]
fn raw_key_down_kind(vk: u16) -> u8 {
    if !random_alpha_rows_enabled() && is_alpha_vk(vk) {
        return random_alpha_kind();
    }
    match vk {
        0x09 => 17, // Tab
        0x14 => 18, // Caps Lock
        0x10 | 0xA0 | 0xA1 => 19, // Shift
        0x11 | 0xA2 | 0xA3 => 20, // Ctrl
        0x12 | 0xA4 | 0xA5 => 21, // Alt
        0x0D => 22, // Enter
        0x1B => 23, // Escape
        0x20 => 44, // Space
        0x08 => 45, // Backspace
        0x5A | 0x58 | 0x43 | 0x56 | 0x42 | 0x4E | 0x4D | 0xBC | 0xBE | 0xBF => 40,
        0x41 | 0x53 | 0x44 | 0x46 | 0x47 | 0x48 | 0x4A | 0x4B | 0x4C | 0xBA | 0xDE => 41,
        0x51 | 0x57 | 0x45 | 0x52 | 0x54 | 0x59 | 0x55 | 0x49 | 0x4F | 0x50 | 0xDB | 0xDD => 42,
        0x30..=0x39 | 0xBB | 0xBD => 43,
        _ => 49,
    }
}

// Shift/Ctrl/Alt의 (일반 소리, release 소리). 이 키가 아니면 None.
#[cfg(windows)]
fn modifier_kinds(vk: u16) -> Option<(u8, u8)> {
    match vk {
        0x10 | 0xA0 | 0xA1 => Some((24, 46)),
        0x11 | 0xA2 | 0xA3 => Some((25, 47)),
        0x12 | 0xA4 | 0xA5 => Some((26, 48)),
        _ => None,
    }
}

#[cfg(windows)]
fn key_click_emit(app: &AppHandle) -> ClickEmit {
    let app = app.clone();
    std::sync::Arc::new(move |kind| { emit_input(&app, kind); })
}

// JS(WebView)로 보내는 입력 이벤트. 소리 재생과 서버 전송은 Rust가 먼저 처리하고,
// 처리한 항목은 표시해서 JS가 화면 갱신만 하게 한다. (Rust가 아직 못 맡는 상황이면 표시가 꺼져 있어 JS가 예전처럼 처리한다)
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutgoingInput {
    kind: u8,
    velocity: u8,
    sound_done: bool,
    send_done: bool,
}

fn emit_input(app: &AppHandle, kind: u8) {
    let flags = crate::soundcore::on_local_input(app, kind, 255);
    // 소리와 서버 전송을 Rust가 모두 처리했고 창이 보이지 않으면, 화면 표시용 이벤트로 WebView를 깨울 필요가 없다.
    if flags.sound_done && flags.send_done && !crate::window_shown() {
        return;
    }
    if let Err(error) = app.emit("global-input", OutgoingInput { kind, velocity: 255, sound_done: flags.sound_done, send_done: flags.send_done }) {
        crate::diagnostic_log(format!("failed to emit global-input: {error}"));
    }
}

#[cfg(not(windows))]
enum HookOutput {
    Input(u8),
    Log(String),
}

#[cfg(windows)]
pub fn start(_app: AppHandle) {
    crate::diagnostic_log("Windows low-level keyboard/mouse hook disabled; background Raw Input will handle devices after window setup");
}

#[cfg(not(windows))]
pub fn start(app: AppHandle) {
    crate::diagnostic_log("input hook thread starting");
    #[cfg(target_os = "macos")]
    crate::diagnostic_log(format!("macOS Input Monitoring access: {}", crate::macos_input::has_input_access()));
    #[cfg(target_os = "linux")]
    crate::diagnostic_log(format!("Linux input access: {}", crate::linux_input::has_input_access()));
    let (output_tx, output_rx) = mpsc::channel::<HookOutput>();
    let dispatch_app = app.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("cloudroom-input-dispatch".into())
        .spawn(move || {
            while let Ok(output) = output_rx.recv() {
                match output {
                    HookOutput::Input(kind) => emit_input(&dispatch_app, kind),
                    HookOutput::Log(message) => crate::input_log(message),
                }
            }
        })
    {
        crate::diagnostic_log(format!("failed to start input dispatch thread: {error}"));
        return;
    }
    let spawn_result = std::thread::Builder::new()
        .name("cloudroom-global-input".into())
        .spawn(move || {
            let pressed = Arc::new(Mutex::new(HashSet::<String>::new()));
            let pressed_events = Arc::clone(&pressed);
            let output_tx = output_tx.clone();
            let mut callback_started = false;
            let mut last_logged = HashMap::<String, Instant>::new();
            let mut mouse_presses = HashSet::<String>::new();
            let result = listen(move |event: Event| {
                let interesting_event = matches!(&event.event_type,
                    EventType::KeyPress(_) | EventType::KeyRelease(_) |
                    EventType::ButtonPress(_) | EventType::ButtonRelease(_) | EventType::Wheel { .. });
                if interesting_event && !callback_started {
                    callback_started = true;
                    let _ = output_tx.send(HookOutput::Log("input hook callback is receiving keyboard/mouse events".into()));
                }
                match &event.event_type {
                    EventType::ButtonPress(button) => {
                        if let (Some(_down_kind), Some(hold_kind), Some(_)) =
                            (mouse_down(*button), mouse_hold(*button), mouse_release(*button))
                        {
                            // 반복되는 눌림은 무시하고, 처음 눌렀을 때만 짧은 클릭인지 길게 누르는 건지 가린다.
                            if mouse_presses.insert(format!("button:{button:?}")) {
                                click_press(mouse_hold_index(*button), mouse_down(*button).unwrap_or(0), hold_kind, click_emit(&output_tx));
                            }
                        }
                    }
                    _ => {}
                }
                let defer_mouse_down = matches!(&event.event_type, EventType::ButtonPress(button)
                    if mouse_presses.contains(&format!("button:{button:?}")));
                let mut click_released = false;
                if let EventType::ButtonRelease(button) = &event.event_type {
                    if mouse_presses.remove(&format!("button:{button:?}")) {
                        if let (Some(click_kind), Some(release_kind)) = (mouse_down(*button), mouse_release(*button)) {
                            click_release(mouse_hold_index(*button), click_kind, release_kind, click_emit(&output_tx));
                            click_released = true;
                        }
                    }
                }
                if click_released {
                    // 클릭 소리는 위에서 이미 냈다.
                } else if let Some((kind, down, key_id)) = classify(&event.event_type) {
                    let should_emit = if let Some(key_id) = key_id {
                        if let Ok(mut keys) = pressed_events.lock() {
                            if down { keys.insert(key_id) } else { keys.remove(&key_id) }
                        } else { false }
                    } else { true };
                    if should_emit {
                        if let Some((id, click_kind, hold_kind, release_kind)) = modifier_event(&event.event_type) {
                            // Shift/Ctrl/Alt: 짧게 누르면 일반 소리 하나, 오래 누르면 hold·release를 각각 낸다.
                            if down {
                                click_press(id, click_kind, hold_kind, click_emit(&output_tx));
                            } else {
                                click_release(id, click_kind, release_kind, click_emit(&output_tx));
                            }
                        } else if let Some(kind) = kind.filter(|_| !(defer_mouse_down && down)) {
                            let label = format!("kind:{kind}");
                            let now = Instant::now();
                            if last_logged.get(&label).map_or(true, |last| now.duration_since(*last) >= Duration::from_millis(100)) {
                                last_logged.insert(label, now);
                                let _ = output_tx.send(HookOutput::Log(format!("input hook recognized {} as sound kind {kind}", event_class(&event.event_type))));
                            }
                            let _ = output_tx.send(HookOutput::Input(kind));
                        }
                    }
                } else if interesting_event {
                    let event_name = event_class(&event.event_type);
                    let label = format!("unmapped:{event_name}");
                    let now = Instant::now();
                    if last_logged.get(&label).map_or(true, |last| now.duration_since(*last) >= Duration::from_millis(500)) {
                        last_logged.insert(label, now);
                        let _ = output_tx.send(HookOutput::Log(format!("input hook has no sound mapping for {event_name}")));
                    }
                }
            });
            if let Err(error) = result {
                crate::diagnostic_log(format!("global input hook stopped with error: {error:?}"));
                let _ = app.emit("global-input-error", format!("{error:?}"));
            } else {
                crate::diagnostic_log("global input hook stopped normally");
            }
        });
    if let Err(error) = spawn_result {
        crate::diagnostic_log(format!("failed to start global input hook thread: {error}"));
    }
}

#[cfg(not(windows))]
fn event_class(event: &EventType) -> &'static str {
    match event {
        EventType::KeyPress(_) => "key press",
        EventType::KeyRelease(_) => "key release",
        EventType::ButtonPress(_) => "mouse button press",
        EventType::ButtonRelease(_) => "mouse button release",
        EventType::Wheel { .. } => "mouse wheel",
        _ => "other input",
    }
}

#[cfg(not(windows))]
fn classify(event: &EventType) -> Option<(Option<u8>, bool, Option<String>)> {
    let (kind, down) = match event {
        EventType::KeyPress(key) => (Some(key_down(*key)?), true),
        EventType::KeyRelease(key) => (key_up(*key), false),
        EventType::ButtonPress(button) => (Some(mouse_down(*button)?), true),
        EventType::ButtonRelease(button) => (mouse_release(*button), false),
        EventType::Wheel { .. } => return Some((Some(2), true, None)),
        #[cfg(target_os = "linux")]
        EventType::Pen(kind) => return Some((Some(*kind), true, None)),
        #[cfg(target_os = "macos")]
        _ => return None,
    };
    let id = match event {
        EventType::KeyPress(key) | EventType::KeyRelease(key) => Some(format!("key:{key:?}")),
        EventType::ButtonPress(button) | EventType::ButtonRelease(button) => Some(format!("button:{button:?}")),
        _ => None,
    };
    Some((kind, down, id))
}

#[cfg(not(windows))]
fn is_alpha_key(key: Key) -> bool {
    matches!(key,
        Key::KeyA | Key::KeyB | Key::KeyC | Key::KeyD | Key::KeyE | Key::KeyF | Key::KeyG | Key::KeyH | Key::KeyI
        | Key::KeyJ | Key::KeyK | Key::KeyL | Key::KeyM | Key::KeyN | Key::KeyO | Key::KeyP | Key::KeyQ | Key::KeyR
        | Key::KeyS | Key::KeyT | Key::KeyU | Key::KeyV | Key::KeyW | Key::KeyX | Key::KeyY | Key::KeyZ
        | Key::Comma | Key::Dot | Key::Slash | Key::SemiColon | Key::Quote | Key::LeftBracket | Key::RightBracket
        | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9
        | Key::Num0 | Key::Equal | Key::Minus)
}

#[cfg(not(windows))]
fn key_down(key: Key) -> Option<u8> {
    if !random_alpha_rows_enabled() && is_alpha_key(key) {
        return Some(random_alpha_kind());
    }
    Some(match key {
        Key::Tab => 17,
        Key::CapsLock => 18,
        Key::ShiftLeft | Key::ShiftRight => 19,
        Key::ControlLeft | Key::ControlRight => 20,
        Key::MetaLeft | Key::MetaRight if cfg!(target_os = "macos") => 20, // macOS Command도 Ctrl 소리를 쓴다. Linux의 Super는 Windows 키처럼 나머지 키 소리를 쓴다
        Key::Alt | Key::AltGr => 21,
        Key::Return => 22,
        Key::Escape => 23,
        Key::Space => 44,
        Key::Backspace => 45,
        Key::KeyZ | Key::KeyX | Key::KeyC | Key::KeyV | Key::KeyB | Key::KeyN | Key::KeyM
        | Key::Comma | Key::Dot | Key::Slash => 40,
        Key::KeyA | Key::KeyS | Key::KeyD | Key::KeyF | Key::KeyG | Key::KeyH | Key::KeyJ
        | Key::KeyK | Key::KeyL | Key::SemiColon | Key::Quote => 41,
        Key::KeyQ | Key::KeyW | Key::KeyE | Key::KeyR | Key::KeyT | Key::KeyY | Key::KeyU
        | Key::KeyI | Key::KeyO | Key::KeyP | Key::LeftBracket | Key::RightBracket => 42,
        Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7
        | Key::Num8 | Key::Num9 | Key::Num0 | Key::Equal | Key::Minus => 43,
        // Includes OS keys, arrows, navigation keys, and keys outside the named sound map.
        _ => 49,
    })
}

#[cfg(not(windows))]
fn key_up(key: Key) -> Option<u8> {
    match key {
        Key::ShiftLeft | Key::ShiftRight => Some(46),
        Key::ControlLeft | Key::ControlRight => Some(47),
        Key::MetaLeft | Key::MetaRight if cfg!(target_os = "macos") => Some(47),
        Key::Alt | Key::AltGr => Some(48),
        _ => None,
    }
}

#[cfg(not(windows))]
fn mouse_down(button: Button) -> Option<u8> {
    match button {
        Button::Left => Some(0),
        Button::Middle => Some(1),
        Button::Right => Some(3),
        Button::Unknown(4) => Some(4),
        Button::Unknown(5) => Some(5),
        _ => None,
    }
}

// Shift/Ctrl/Alt(와 macOS Command)의 (누름 식별 번호, 일반 소리, hold 소리, release 소리). 번호는 마우스 버튼(0~5)과 겹치지 않게 100부터 쓴다.
#[cfg(not(windows))]
fn modifier_sounds(key: Key) -> Option<(u8, u8, u8, u8)> {
    Some(match key {
        Key::ShiftLeft => (100, 24, 19, 46),
        Key::ShiftRight => (101, 24, 19, 46),
        Key::ControlLeft => (102, 25, 20, 47),
        Key::ControlRight => (103, 25, 20, 47),
        Key::MetaLeft if cfg!(target_os = "macos") => (104, 25, 20, 47),
        Key::MetaRight if cfg!(target_os = "macos") => (105, 25, 20, 47),
        Key::Alt => (106, 26, 21, 48),
        Key::AltGr => (107, 26, 21, 48),
        _ => return None,
    })
}

#[cfg(not(windows))]
fn modifier_event(event: &EventType) -> Option<(u8, u8, u8, u8)> {
    match event {
        EventType::KeyPress(key) | EventType::KeyRelease(key) => modifier_sounds(*key),
        _ => None,
    }
}

#[cfg(not(windows))]
fn mouse_hold_index(button: Button) -> u8 {
    match button { Button::Left => 0, Button::Middle => 1, Button::Right => 3, _ => 255 }
}

#[cfg(not(windows))]
fn click_emit(output_tx: &mpsc::Sender<HookOutput>) -> ClickEmit {
    let tx = Mutex::new(output_tx.clone());
    Arc::new(move |kind| { if let Ok(tx) = tx.lock() { let _ = tx.send(HookOutput::Input(kind)); } })
}

#[cfg(not(windows))]
fn mouse_release(button: Button) -> Option<u8> {
    match button {
        Button::Left => Some(8),
        Button::Middle => Some(9),
        Button::Right => Some(10),
        _ => None,
    }
}

#[cfg(not(windows))]
fn mouse_hold(button: Button) -> Option<u8> {
    match button {
        Button::Left => Some(11),
        Button::Middle => Some(12),
        Button::Right => Some(13),
        _ => None,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    #[test]
    fn linux_keys_map_to_sound_kinds() {
        crate::RANDOM_ALPHA_ROWS.store(true, std::sync::atomic::Ordering::Relaxed);
        // 커널 키 코드: 1, Q, A, Z, Tab, CapsLock, Shift, Ctrl, Alt, Enter, Esc, Space, Backspace, F1
        for (code, kind) in [(2, 43), (16, 42), (30, 41), (44, 40), (15, 17), (58, 18), (54, 19), (97, 20), (100, 21), (28, 22), (1, 23), (57, 44), (14, 45), (59, 49), (125, 49)] {
            assert_eq!(key_down(Key(code)), Some(kind), "{code}");
        }
        assert!(matches!(classify(&EventType::Wheel), Some((Some(2), true, None))) && matches!(classify(&EventType::Pen(32)), Some((Some(32), true, None))));
    }
}
