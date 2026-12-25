#[cfg(target_os = "macos")]
use rdev::{Button, Key};
#[cfg(target_os = "linux")]
use crate::linux_input::{Button, Event, EventType, Key, listen};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, sync::{LazyLock, Mutex}};
#[cfg(not(windows))]
use std::{sync::Arc, time::{Duration, Instant}};
use crate::shim::{AppHandle, Emitter};
use crate::soundcore::{PEN_STROKE, PEN_STROKE_END, PEN_STROKE_ON};
#[cfg(not(windows))]
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::OnceLock;
// rdev's macOS listener calls main-thread-only keyboard layout APIs off the main thread and aborts.
#[cfg(target_os = "macos")]
use crate::macos_input::{Event, EventType, listen};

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
    // 장치별 보고서 설명과, 긋기로 볼 가로·세로 이동 거리
    preparsed: HashMap<usize, (Vec<u32>, [u32; 2])>,
    pens: Pens,
    // 마우스 장치별로, 타블렛의 펜이 마우스로 보이는 장치인지
    pen_mice: HashMap<usize, bool>,
    pressed_keys: HashSet<u32>,
    pressed_mouse: HashSet<u16>,
    // SendInput으로 합성된 Ctrl이 눌려 있는지(가로 휠 -> Ctrl+Tab 판별용)
    injected_ctrl: bool,
    app: AppHandle,
}

/// 펜의 움직임을 재는 단위(mm). 속도는 이것을 1로 보고, 긋기로 볼 거리는 이것의 배수로 정한다.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) const PEN_STROKE_MM: f64 = 2.0;
/// 실제 크기를 모를 때는 좌표 범위의 이만큼(1/64)을 쓴다.
pub(crate) const PEN_STROKE_PART: u32 = 64;

/// 좌표 범위와 HID가 알리는 실제 길이(단위, 10의 지수)로 긋기로 볼 거리를 구한다.
#[cfg(windows)]
fn stroke_distance(range: u32, physical: i32, units: u32, exponent: u32) -> u32 {
    let unit = match units { 0x11 => 10.0, 0x13 => 25.4, _ => 0.0 }; // cm, inch
    let mm = f64::from(physical) * unit * 10f64.powi((exponent as i32 & 0xF ^ 8) - 8);
    if mm > 10.0 { (f64::from(range) * PEN_STROKE_MM / mm) as u32 } else { range / PEN_STROKE_PART }
}

/// 소식이 이만큼 끊긴 접촉은 끝난 것으로 본다. 닿아 있는 펜은 가만히 있어도 계속 보고한다.
const PEN_STALE: std::time::Duration = std::time::Duration::from_secs(1);
/// 긋는 중이라고 알리는 간격과, 이만큼 움직이지 않으면 멈춘 것으로 보는 시간.
const PEN_TELL: std::time::Duration = std::time::Duration::from_millis(300);
/// 천천히 그으면 좌표가 드문드문 바뀌므로, 짧게 잡으면 다른 사람에게 소리가 끊겨 들린다.
const PEN_STOPPED: std::time::Duration = std::time::Duration::from_millis(300);
/// 마우스 모드의 펜에 붙이는 장치 번호.
const PEN_AS_MOUSE: usize = 0;

struct PenContact {
    device: usize,
    start: Option<(u32, u32)>,
    stroked: bool,
    seen: std::time::Instant,
    /// 긋기로 본 뒤: 마지막으로 움직인 때, 긋는 중이라고 마지막으로 알린 때(멈췄으면 None).
    moved: std::time::Instant,
    told: Option<std::time::Instant>,
}

/// 닿은 펜의 움직임. 긋기로 볼 거리(약 2mm)를 1로 본 초속을 0.04초쯤 고르게 해서 소리 엔진에 알린다.
#[derive(Default)]
struct PenMotion { last: Option<((u32, u32), std::time::Instant)>, velocity: [f32; 2] }

impl PenMotion {
    fn update(&mut self, position: Option<(u32, u32)>, stroke: [u32; 2], now: std::time::Instant) {
        // 좌표를 모르면 보통 속도로 긋는 것으로 본다.
        let Some(to) = position else { return crate::mixer::PEN_MOTION.set([25.0, 0.0]) };
        if let Some((from, then)) = self.last.replace((to, now)) {
            let passed = now.duration_since(then).as_secs_f32().max(0.0002);
            let follow = 1.0 - (-passed / 0.04).exp();
            let moved = [to.0 as f32 - from.0 as f32, to.1 as f32 - from.1 as f32];
            for axis in 0..2 { self.velocity[axis] += (moved[axis] / stroke[axis].max(1) as f32 / passed - self.velocity[axis]) * follow; }
        }
        crate::mixer::PEN_MOTION.set(self.velocity);
    }
}

/// 지금 닿아 있는 펜. 한 펜을 드라이버가 여러 장치로 알릴 수 있어서, 먼저 알린 장치만 따른다.
#[derive(Default)]
pub(crate) struct Pens {
    contact: Option<PenContact>,
    motion: PenMotion,
    // 펜 장치가 마지막으로 알린 때(띄운 상태 포함)
    reported: Option<std::time::Instant>,
}

impl Pens {
    /// 펜 상태 하나를 받아 낼 소리를 돌려준다. 닿을 때 32, 그 뒤 처음 `stroke`(약 2mm)의 1.25배를 움직였을 때 33, 긋는 동안 34, 멈추거나 떼면 35.
    pub(crate) fn update(&mut self, device: usize, touching: bool, position: Option<(u32, u32)>, stroke: [u32; 2], now: std::time::Instant) -> Option<u8> {
        // 펜 장치가 직접 알리는 동안에는 펜을 뗄 때 Windows가 덧붙이는 마우스 클릭을 무시한다.
        if device != PEN_AS_MOUSE {
            self.reported = Some(now);
        } else if self.reported.is_some_and(|at| now.duration_since(at) <= PEN_STALE) {
            return None;
        }
        // Linux는 펜이 가만히 있으면 알리지 않는다.
        self.contact.take_if(|contact| cfg!(windows) && now.duration_since(contact.seen) > PEN_STALE);
        let Some(contact) = &mut self.contact else {
            self.motion = PenMotion { last: position.map(|position| (position, now)), ..Default::default() };
            self.contact = touching.then_some(PenContact { device, start: position, stroked: false, seen: now, moved: now, told: None });
            return touching.then_some(32);
        };
        if contact.device != device { return None; }
        if !touching {
            return self.contact.take().and_then(|contact| contact.told).map(|_| PEN_STROKE_END);
        }
        contact.seen = now;
        // 맥은 가로세로 좌표의 실제 길이가 같다.
        self.motion.update(position, if cfg!(target_os = "macos") { [stroke[0]; 2] } else { stroke }, now);
        contact.start = contact.start.or(position);
        // 콕 찍을 때도 2mm쯤은 미끄러져서 2.5mm부터 긋기로 본다. 긋는 중에는 조금만 움직여도 이어지고, 기준점이 펜을 따라간다.
        // 멈춘 뒤에는 누르고 있는 손이 밀리거나 떼면서 미끄러져도 소리가 반복되지 않게 1mm부터 다시 긋기로 본다.
        let stroke = stroke.map(|distance| if !contact.stroked { distance * 5 / 4 } else if contact.told.is_none() { distance / 2 } else { (distance / 8).max(1) });
        let moved = contact.start.zip(position).is_some_and(|(from, to)| from.0.abs_diff(to.0) >= stroke[0] || from.1.abs_diff(to.1) >= stroke[1]);
        if moved { (contact.start, contact.moved) = (position, now); }
        if !contact.stroked {
            if !moved { return None; }
            (contact.stroked, contact.told) = (true, Some(now));
            return Some(PEN_STROKE);
        }
        match contact.told {
            Some(_) if now.duration_since(contact.moved) > PEN_STOPPED => { contact.told = None; Some(PEN_STROKE_END) }
            Some(told) if now.duration_since(told) < PEN_TELL => None,
            None if !moved => None,
            _ => { contact.told = Some(now); Some(PEN_STROKE_ON) }
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn velocity(&self) -> [f32; 2] { self.motion.velocity }

    /// 펜이 마우스인 척 만든 클릭을 누르고 있는지.
    #[cfg(windows)]
    fn is_mouse_down(&self) -> bool {
        self.contact.as_ref().is_some_and(|contact| contact.device == PEN_AS_MOUSE)
    }
}

/// 장치 이름에서 같은 기기인지 가르는 부분. 한 기기가 나눠 내놓는 장치의 번호(MI_, COL)는 뺀다.
#[cfg(windows)]
fn hardware_id(name: &str) -> Option<String> {
    let id = name.split('#').nth(1)?.to_uppercase();
    let end = ["&MI_", "&COL"].iter().filter_map(|part| id.find(part)).min().unwrap_or(id.len());
    Some(id[..end].to_owned())
}

/// 이 마우스 장치가 펜 장치도 가진 기기(타블렛)의 것인지.
#[cfg(windows)]
fn is_pen_mouse(device_id: usize) -> bool {
    use windows_sys::Win32::UI::Input::{GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICEINFO, RIDI_DEVICENAME, RID_DEVICE_INFO, RIM_TYPEHID};
    let id_of = |device: usize| {
        let (mut name, mut length) = ([0u16; 512], 512u32);
        let read = unsafe { GetRawInputDeviceInfoW(device as _, RIDI_DEVICENAME, name.as_mut_ptr().cast(), &mut length) };
        (read != u32::MAX).then(|| hardware_id(&String::from_utf16_lossy(&name[..(read as usize).min(name.len())]))).flatten()
    };
    let is_pen = |device: usize| {
        let mut info: RID_DEVICE_INFO = unsafe { std::mem::zeroed() };
        let mut size = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
        info.cbSize = size;
        let read = unsafe { GetRawInputDeviceInfoW(device as _, RIDI_DEVICEINFO, (&raw mut info).cast(), &mut size) };
        read != u32::MAX && matches!(unsafe { (info.Anonymous.hid.usUsagePage, info.Anonymous.hid.usUsage) }, (0x0D, 0x01 | 0x02))
    };
    let Some(id) = id_of(device_id) else { return false };
    let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) };
    let mut devices: Vec<RAWINPUTDEVICELIST> = vec![unsafe { std::mem::zeroed() }; count as usize];
    let read = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) };
    if read == u32::MAX { return false; }
    devices.iter().take(read as usize).any(|device| device.dwType == RIM_TYPEHID && is_pen(device.hDevice as usize) && id_of(device.hDevice as usize).as_ref() == Some(&id))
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
        pens: Pens::default(),
        pen_mice: HashMap::new(),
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
        RAWINPUTDEVICE { usUsagePage: 0x0D, usUsage: 0x01, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }, // external digitizer (pen tablet)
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

/// WM_INPUT으로 읽은 `read` 바이트에서 HID 보고들과 보고 하나의 크기를 꺼낸다.
// RAWHID는 보고의 첫 바이트까지만 담는 구조체라, 복사하면 그 뒤가 잘린다. 읽어 온 버퍼에서 바로 꺼낸다.
#[cfg(windows)]
fn hid_reports(buffer: &[usize], read: usize) -> Option<(&[u8], usize)> {
    use windows_sys::Win32::UI::Input::{RAWHID, RAWINPUT};
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), std::mem::size_of_val(buffer).min(read)) };
    let hid = bytes.get(std::mem::offset_of!(RAWINPUT, data)..)?;
    let number = |at: usize| Some(u32::from_ne_bytes(hid.get(at..at + 4)?.try_into().ok()?) as usize);
    let (size, count) = (number(std::mem::offset_of!(RAWHID, dwSizeHid))?, number(std::mem::offset_of!(RAWHID, dwCount))?);
    let reports = hid.get(std::mem::offset_of!(RAWHID, bRawData)..)?.get(..size.checked_mul(count)?)?;
    (!reports.is_empty()).then_some((reports, size))
}

#[cfg(windows)]
/// Handles one WM_INPUT message for the devices registered by `register_raw_input`.
///
/// # Safety
/// `lparam` must come from a WM_INPUT message sent to the window that registered via `register_raw_input`, and the raw input handle it carries must still be valid.
pub unsafe fn handle_raw_input(lparam: windows_sys::Win32::Foundation::LPARAM) {
    use windows_sys::Win32::{
        Devices::HumanInterfaceDevice::{HidP_GetSpecificValueCaps, HidP_GetUsages, HidP_GetUsageValue, HidP_Input, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS},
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
        // 마우스 모드의 펜. Huion은 장치 없이 MOUSE_VIRTUAL_DESKTOP을 붙여 보내고, 와콤은 타블렛에 딸린 마우스 장치가 절대 좌표(MOUSE_MOVE_ABSOLUTE)로 보낸다.
        let from_pen = if device_id == 0 { mouse.usFlags & 0x02 != 0 } else { mouse.usFlags & 0x01 != 0 && *state.pen_mice.entry(device_id).or_insert_with(|| is_pen_mouse(device_id)) };
        if from_pen && (flags & 0x0003 != 0 || state.pens.is_mouse_down()) {
            // 누르는 순간의 좌표는 커서가 있던 자리라서, 쓰면 새 자리를 콕 찍기만 해도 멀리 그은 것으로 보인다.
            let position = (mouse.usFlags & 0x01 != 0 && flags & 0x0001 == 0).then_some((mouse.lLastX as u32, mouse.lLastY as u32));
            let kind = state.pens.update(PEN_AS_MOUSE, flags & 0x0002 == 0, position, [0x10000 / PEN_STROKE_PART; 2], std::time::Instant::now());
            let app = state.app.clone();
            drop(state);
            if let Some(kind) = kind { emit_input(&app, kind); }
            return;
        }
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
    let Some((report_bytes, report_size)) = hid_reports(&aligned, read as usize) else { return };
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
        let stroke = [0x30, 0x31].map(|usage| {
            let mut caps: HIDP_VALUE_CAPS = unsafe { std::mem::zeroed() };
            let found = unsafe { HidP_GetSpecificValueCaps(HidP_Input, 0x01, 0, usage, &mut caps, &mut 1, preparsed.as_ptr() as isize) } == HIDP_STATUS_SUCCESS;
            let range = caps.LogicalMax.saturating_sub(caps.LogicalMin);
            if found && range > 0 { stroke_distance(range as u32, caps.PhysicalMax.saturating_sub(caps.PhysicalMin), caps.Units, caps.UnitsExp) } else { 512 }
        });
        e.insert((preparsed, stroke));
        crate::diagnostic_log("Windows pen Raw Input device descriptor loaded");
    }
    let (preparsed, stroke) = match state.preparsed.get(&device_id) {
        Some((bytes, stroke)) => (bytes.as_ptr() as isize, *stroke),
        None => return,
    };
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
        if usage_status != HIDP_STATUS_SUCCESS {
            continue;
        }
        // Digitizer usage 0x42 is Tip Switch. In-range (0x32) alone is hover,
        // so it must not trigger a tap or stroke sound.
        let touching = usages[..(usage_count as usize).min(usages.len())].contains(&0x42);
        let read_position = |usage: u16| -> Option<u32> {
            let mut value = 0u32;
            let status = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    0x01,
                    0,
                    usage,
                    &mut value,
                    preparsed,
                    report.as_ptr() as *const u8,
                    report.len() as u32,
                )
            };
            (status == HIDP_STATUS_SUCCESS).then_some(value)
        };
        let position = read_position(0x30).zip(read_position(0x31));
        if let Some(kind) = state.pens.update(device_id, touching, position, stroke, std::time::Instant::now()) {
            emitted_kinds.push(kind);
            crate::input_log(format!("Windows pen: kind {kind}"));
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
    /// 소리 없이 입력이 있었다는 것만 알린다. (자리비움 판단)
    #[cfg(target_os = "macos")]
    Quiet,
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
                    #[cfg(target_os = "macos")]
                    HookOutput::Quiet => crate::soundcore::note_input(&dispatch_app),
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
                    #[cfg(target_os = "macos")]
                    EventType::Scroll => { let _ = output_tx.send(HookOutput::Quiet); }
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
        EventType::Pen(kind) => return Some((Some(*kind), true, None)),
        #[cfg(target_os = "macos")]
        EventType::Scroll => return None,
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

#[cfg(all(test, windows))]
mod pen_tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn hid_reports_are_read_whole() {
        // 머리(24바이트) 뒤에 12바이트짜리 보고 두 개.
        let mut bytes = vec![0u8; 24];
        bytes.extend([12u32, 2].iter().flat_map(|number| number.to_ne_bytes()));
        bytes.extend(1..=24u8);
        let buffer: Vec<usize> = bytes.as_chunks::<8>().0.iter().map(|chunk| usize::from_ne_bytes(*chunk)).collect();
        assert_eq!(hid_reports(&buffer, 56), Some((&(1..=24u8).collect::<Vec<_>>()[..], 12)));
        // 덜 읽은 보고는 쓰지 않는다.
        assert_eq!(hid_reports(&buffer, 55), None);
        assert_eq!(hid_reports(&buffer, 24), None);
    }

    #[test]
    fn pen_without_a_landing_position_measures_from_the_next_one() {
        let (mut pens, now) = (Pens::default(), std::time::Instant::now());
        assert_eq!(pens.update(PEN_AS_MOUSE, true, None, [1024; 2], now), Some(32));
        assert_eq!(pens.update(PEN_AS_MOUSE, true, Some((40000, 30000)), [1024; 2], now), None);
        assert_eq!(pens.update(PEN_AS_MOUSE, true, Some((41000, 30000)), [1024; 2], now), None);
        assert_eq!(pens.update(PEN_AS_MOUSE, true, Some((41280, 30000)), [1024; 2], now), Some(33));
    }

    #[test]
    fn stroke_distance_is_two_millimetres() {
        // 와콤 147.2x92mm, Huion 8x5인치, 크기를 알리지 않는 장치
        assert_eq!([stroke_distance(32767, 14720, 0x11, 13), stroke_distance(32767, 9200, 0x11, 13)], [445, 712]);
        assert_eq!([stroke_distance(32767, 8000, 0x13, 13), stroke_distance(32767, 0, 0, 0)], [322, 511]);
    }

    #[test]
    fn pen_taps_once_and_strokes_only_after_moving() {
        let (mut pens, now) = (Pens::default(), std::time::Instant::now());
        // 콕 찍기: 띄운 채로는 조용하고, 닿을 때 한 번만 난다. 손이 조금 떨려도 긋기가 아니다.
        assert_eq!(pens.update(7, false, Some((500, 500)), [256; 2], now), None);
        assert_eq!(pens.update(7, true, Some((500, 500)), [256; 2], now), Some(32));
        assert_eq!(pens.update(7, true, Some((583, 366)), [256; 2], now), None);
        assert_eq!(pens.update(7, true, Some((790, 220)), [256; 2], now), None);
        assert_eq!(pens.update(7, false, Some((583, 366)), [256; 2], now), None);
        // 긋기: 충분히 움직인 순간 한 번만 난다.
        assert_eq!(pens.update(7, true, Some((500, 500)), [256; 2], now), Some(32));
        assert_eq!(pens.update(7, true, Some((900, 500)), [256; 2], now), Some(33));
        assert_eq!(pens.update(7, true, Some((2000, 500)), [256; 2], now), None);
        // 긋는 동안 0.3초마다 알리고, 멈추면 끝났다가 다시 움직이면 이어진다. 떼면 끝난다.
        let at = |ms| now + std::time::Duration::from_millis(ms);
        assert_eq!(pens.update(7, true, Some((3000, 500)), [256; 2], at(290)), None);
        assert_eq!(pens.update(7, true, Some((3100, 500)), [256; 2], at(310)), Some(34));
        assert_eq!(pens.update(7, true, Some((3101, 500)), [256; 2], at(600)), None);
        assert_eq!(pens.update(7, true, Some((3101, 500)), [256; 2], at(620)), Some(35));
        assert_eq!(pens.update(7, true, Some((3101, 500)), [256; 2], at(700)), None);
        assert_eq!(pens.update(7, true, Some((3200, 500)), [256; 2], at(705)), None);
        assert_eq!(pens.update(7, true, Some((3300, 500)), [256; 2], at(710)), Some(34));
        assert_eq!(pens.update(7, false, Some((3300, 500)), [256; 2], at(720)), Some(35));
    }

    #[test]
    fn devices_of_one_tablet_share_a_hardware_id() {
        let id = |name| hardware_id(name).unwrap();
        // 와콤의 마우스와 펜 장치
        assert_eq!(id(r"\\?\HID#VID_056A&PID_00DE&Col01#7&27e07ac9&0&0000#{378de44c}"), id(r"\\?\HID#VID_056A&PID_00DE&Col05#7&27e07ac9&0&0004#{4d1e55b2}"));
        assert_eq!(id(r"\\?\HID#VID_046D&PID_C548&MI_01&Col01#9&14cfa939&0&0000#{378de44c}"), "VID_046D&PID_C548");
        assert_eq!(hardware_id(""), None);
    }

    #[test]
    fn one_pen_reported_by_two_devices_sounds_once() {
        let (mut pens, now) = (Pens::default(), std::time::Instant::now());
        assert_eq!(pens.update(7, true, None, [256; 2], now), Some(32));
        assert_eq!(pens.update(PEN_AS_MOUSE, true, None, [512; 2], now), None);
        assert_eq!(pens.update(PEN_AS_MOUSE, false, None, [512; 2], now), None);
        assert_eq!(pens.update(7, false, None, [256; 2], now), None);
        // 펜을 뗀 뒤 Windows가 덧붙이는 클릭도 조용하고, 펜 장치가 말이 없으면 마우스 모드의 펜으로 본다.
        assert_eq!(pens.update(PEN_AS_MOUSE, true, None, [512; 2], now), None);
        assert_eq!(pens.update(PEN_AS_MOUSE, true, None, [512; 2], now + 2 * PEN_STALE), Some(32));
        assert_eq!(pens.update(PEN_AS_MOUSE, false, None, [512; 2], now + 2 * PEN_STALE), None);
        // 떼는 소식 없이 사라진 장치가 다음 펜을 막지 않는다.
        assert_eq!(pens.update(7, true, None, [256; 2], now), Some(32));
        assert_eq!(pens.update(8, true, None, [256; 2], now + 2 * PEN_STALE), Some(32));
    }
}
