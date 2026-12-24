// Linux 전역 입력. /dev/input을 직접 읽어 Wayland와 X11에서 똑같이 동작하고, 장치를 독점(grab)하지 않는다.
// 읽을 권한이 없을 때 X11에서는 XInput2로 대신 받는다. Wayland에는 대신할 방법이 없다.
use crate::input::Pens;
use std::{error::Error, ffi::OsString, fs::{self, File, OpenOptions}, io::{self, Read}, os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::OpenOptionsExt}}};

pub struct Event { pub event_type: EventType }

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventType { KeyPress(Key), KeyRelease(Key), ButtonPress(Button), ButtonRelease(Button), Wheel, Pen(u8) }

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Button { Left, Middle, Right, Unknown(u8) }

/// 커널 키 코드(linux/input-event-codes.h). 이름은 rdev와 같다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key(pub u16);

macro_rules! keys { ($($name:ident = $code:literal),* $(,)?) => { #[allow(non_upper_case_globals)] impl Key { $(pub const $name: Key = Key($code);)* } } }
keys! {
    Escape = 1, Num1 = 2, Num2 = 3, Num3 = 4, Num4 = 5, Num5 = 6, Num6 = 7, Num7 = 8, Num8 = 9, Num9 = 10, Num0 = 11, Minus = 12, Equal = 13, Backspace = 14,
    Tab = 15, KeyQ = 16, KeyW = 17, KeyE = 18, KeyR = 19, KeyT = 20, KeyY = 21, KeyU = 22, KeyI = 23, KeyO = 24, KeyP = 25, LeftBracket = 26, RightBracket = 27, Return = 28,
    ControlLeft = 29, KeyA = 30, KeyS = 31, KeyD = 32, KeyF = 33, KeyG = 34, KeyH = 35, KeyJ = 36, KeyK = 37, KeyL = 38, SemiColon = 39, Quote = 40,
    ShiftLeft = 42, KeyZ = 44, KeyX = 45, KeyC = 46, KeyV = 47, KeyB = 48, KeyN = 49, KeyM = 50, Comma = 51, Dot = 52, Slash = 53, ShiftRight = 54,
    Alt = 56, Space = 57, CapsLock = 58, ControlRight = 97, AltGr = 100, MetaLeft = 125, MetaRight = 126,
}

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const BTN_TOUCH: u16 = 0x14A;
const EVIOCSMASK: u32 = 0x4010_4593;

/// 한 장치의 펜 상태. 터치패드와 터치스크린도 BTN_TOUCH를 보내므로 펜이 가까이 있을 때만 접촉으로 본다.
#[derive(Default)]
struct Pen {
    near: bool,
    tip: bool,
    /// 알려 온 가로·세로 위치. 커널은 바뀐 축만 알린다.
    position: [Option<i32>; 2],
    /// 긋기로 볼 이동 거리.
    stroke: [u32; 2],
    pens: Pens,
}

impl Pen {
    fn convert(&mut self, kind: u16, code: u16, value: i32) -> Option<EventType> {
        match (kind, code) {
            (EV_KEY, 0x140..=0x144) => self.near = value != 0,
            (EV_KEY, BTN_TOUCH) => self.tip = value != 0,
            (EV_ABS, 0 | 1) => self.position[usize::from(code)] = Some(value),
            (EV_SYN, 0) => {
                let position = self.position[0].zip(self.position[1]).map(|(x, y)| (x as u32, y as u32));
                return self.pens.update(1, self.near && self.tip, position, self.stroke, std::time::Instant::now()).map(EventType::Pen);
            }
            // 고해상도 휠(11, 12)은 같은 움직임을 한 번 더 알리는 것이라 쓰지 않는다.
            (EV_REL, REL_WHEEL | REL_HWHEEL) => return Some(EventType::Wheel),
            (EV_KEY, 1..=0xFF) => return pressed(value, Key(code), EventType::KeyPress, EventType::KeyRelease),
            (EV_KEY, 0x110..=0x116) => {
                let button = match code { 0x110 => Button::Left, 0x111 => Button::Right, 0x112 => Button::Middle, 0x113 | 0x116 => Button::Unknown(4), 0x114 | 0x115 => Button::Unknown(5), _ => return None };
                return pressed(value, button, EventType::ButtonPress, EventType::ButtonRelease);
            }
            _ => {}
        }
        None
    }
}

// 2는 누르고 있을 때의 자동 반복이다.
fn pressed<T>(value: i32, input: T, press: fn(T) -> EventType, release: fn(T) -> EventType) -> Option<EventType> {
    match value { 0 => Some(release(input)), 1 => Some(press(input)), _ => None }
}

struct Device { name: OsString, file: File, pen: Pen }

impl Device {
    fn open(name: OsString) -> Option<Self> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(format!("/dev/input/{}", name.display())).ok()?;
        let stroke = [0, 1].map(|axis| stroke_distance(&file, axis));
        let device = Self { name, file, pen: Pen { stroke, ..Default::default() } };
        device.watch_position(false);
        device.mask(EV_REL, 1 << REL_WHEEL | 1 << REL_HWHEEL);
        Some(device)
    }

    // 커널이 걸러 주지 않으면 마우스가 움직일 때마다 스레드가 깨어난다. 실패해도 깨어나는 횟수만 늘어난다.
    fn mask(&self, kind: u16, codes: u64) {
        let mask = libc::input_mask { type_: kind.into(), codes_size: 8, codes_ptr: &raw const codes as u64 };
        unsafe { libc::ioctl(self.file.as_raw_fd(), EVIOCSMASK as _, &mask) };
    }

    // 위치는 펜이 가까이 있을 때만 필요하다.
    fn watch_position(&self, on: bool) {
        self.mask(EV_SYN, 1 << EV_KEY | 1 << EV_REL | u64::from(on) << EV_ABS);
    }

    /// 쌓인 입력을 읽는다. 장치가 사라졌으면 false.
    fn read(&mut self, callback: &mut impl FnMut(Event)) -> bool {
        let mut events = [unsafe { std::mem::zeroed::<libc::input_event>() }; 64];
        let read = unsafe { libc::read(self.file.as_raw_fd(), events.as_mut_ptr().cast(), size_of_val(&events)) };
        if read < 0 { return matches!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted); }
        for event in &events[..read as usize / size_of::<libc::input_event>()] {
            let before = self.pen.near;
            if let Some(event_type) = self.pen.convert(event.type_, event.code, event.value) { callback(Event { event_type }); }
            if before != self.pen.near { self.watch_position(self.pen.near); }
        }
        read > 0
    }
}

/// 긋기로 볼 이동 거리. 장치가 해상도(1mm의 좌표 수)를 알리지 않으면 좌표 범위로 정한다.
fn stroke_distance(file: &File, axis: u32) -> u32 {
    let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
    // EVIOCGABS(axis)
    if unsafe { libc::ioctl(file.as_raw_fd(), (0x8018_4540 + axis) as _, &mut info) } < 0 { return 0; }
    if info.resolution > 0 { (f64::from(info.resolution) * crate::input::PEN_STROKE_MM) as u32 } else { info.maximum.abs_diff(info.minimum) / crate::input::PEN_STROKE_PART }
}

fn device_names() -> impl Iterator<Item = OsString> {
    fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|entry| entry.file_name()).filter(|name| name.as_bytes().starts_with(b"event"))
}

// 게임패드는 권한 없이도 읽히므로 하나라도 못 읽으면 권한이 없는 것으로 본다.
fn devices_readable() -> bool {
    device_names().all(|name| std::ffi::CString::new([b"/dev/input/", name.as_bytes()].concat()).is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::R_OK) } == 0))
}

fn x11_only() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    set("DISPLAY") && !set("WAYLAND_DISPLAY")
}

pub fn has_input_access() -> bool { devices_readable() || x11_only() }

// uaccess는 로그인해서 화면을 쓰고 있는 사용자에게만 읽기 권한을 준다. 73-seat-late.rules보다 앞 번호여야 한다.
const GRANT: &str = r#"echo 'SUBSYSTEM=="input", KERNEL=="event*", TAG+="uaccess"' > /etc/udev/rules.d/70-cloudroom-input.rules && udevadm control --reload && udevadm trigger --settle --subsystem-match=input"#;

/// 암호를 한 번 묻고 권한 규칙을 설치한다. 묻는 창을 닫았으면 false.
pub fn request_input_access() -> Result<bool, String> {
    let output = std::process::Command::new("pkexec").args(["sh", "-c", GRANT]).output().map_err(|e| e.to_string())?;
    match output.status.code() {
        Some(0) if has_input_access() => Ok(true),
        Some(126) => Ok(false),
        _ => Err(format!("{}: {}", output.status, String::from_utf8_lossy(&output.stderr).trim())),
    }
}

pub fn listen(callback: impl FnMut(Event)) -> Result<(), Box<dyn Error>> {
    if !devices_readable() && x11_only() { listen_x11(callback) } else { listen_devices(callback) }
}

fn listen_devices(mut callback: impl FnMut(Event)) -> Result<(), Box<dyn Error>> {
    // 새 장치(CREATE)와 권한 변경(ATTRIB)을 알림으로 받는다.
    let watch = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if watch < 0 { return Err(io::Error::last_os_error().into()); }
    let mut watch = unsafe { File::from_raw_fd(watch) };
    if unsafe { libc::inotify_add_watch(watch.as_raw_fd(), c"/dev/input".as_ptr(), libc::IN_CREATE | libc::IN_ATTRIB) } < 0 { return Err(io::Error::last_os_error().into()); }
    let mut devices = Vec::<Device>::new();
    let mut rescan = true;
    loop {
        if rescan {
            let before = devices.len();
            for name in device_names() {
                if !devices.iter().any(|device| device.name == name) { devices.extend(Device::open(name)); }
            }
            if devices.len() != before { crate::diagnostic_log(format!("Linux input devices open: {}", devices.len())); }
        }
        let mut fds: Vec<_> = std::iter::once(&watch).chain(devices.iter().map(|device| &device.file)).map(|file| libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted { return Err(error.into()); }
            rescan = false;
            continue;
        }
        // 뽑힌 장치를 먼저 지워야 같은 이름으로 다시 꽂힌 장치를 연다.
        let mut ready = fds[1..].iter().map(|fd| fd.revents != 0);
        devices.retain_mut(|device| ready.next() != Some(true) || device.read(&mut callback));
        rescan = fds[0].revents != 0;
        while rescan && watch.read(&mut [0; 4096]).is_ok() {}
    }
}

fn listen_x11(mut callback: impl FnMut(Event)) -> Result<(), Box<dyn Error>> {
    use x11rb::{connection::Connection, protocol::{Event as X, xinput::{ConnectionExt, Device, EventMask, XIEventMask}}};
    crate::diagnostic_log("no access to /dev/input; listening with XInput2");
    let (connection, screen) = x11rb::connect(None)?;
    connection.xinput_xi_query_version(2, 2)?.reply()?;
    let mask = XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE;
    connection.xinput_xi_select_events(connection.setup().roots[screen].root, &[EventMask { deviceid: u8::from(Device::ALL_MASTER).into(), mask: vec![mask] }])?.check()?;
    loop {
        let event_type = match connection.wait_for_event()? {
            X::XinputRawKeyPress(event) => x11_key(event.detail).map(EventType::KeyPress),
            X::XinputRawKeyRelease(event) => x11_key(event.detail).map(EventType::KeyRelease),
            X::XinputRawButtonPress(event) => x11_button(event.detail, true),
            X::XinputRawButtonRelease(event) => x11_button(event.detail, false),
            _ => None,
        };
        if let Some(event_type) = event_type { callback(Event { event_type }); }
    }
}

// X 키 코드는 커널 키 코드보다 8 크다.
fn x11_key(detail: u32) -> Option<Key> { u16::try_from(detail.checked_sub(8)?).ok().map(Key) }

fn x11_button(detail: u32, down: bool) -> Option<EventType> {
    let button = match detail {
        1 => Button::Left,
        2 => Button::Middle,
        3 => Button::Right,
        4..=7 => return down.then_some(EventType::Wheel),
        8 => Button::Unknown(4),
        9 => Button::Unknown(5),
        _ => return None,
    };
    Some(if down { EventType::ButtonPress(button) } else { EventType::ButtonRelease(button) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(events: &[(u16, u16, i32)]) -> Vec<EventType> {
        let mut pen = Pen { stroke: [100; 2], ..Default::default() };
        events.iter().filter_map(|&(kind, code, value)| pen.convert(kind, code, value)).collect()
    }

    #[test]
    fn keys_and_buttons_are_converted_without_repeats() {
        assert_eq!(convert(&[(EV_KEY, 30, 1), (EV_KEY, 30, 2), (EV_KEY, 30, 0)]), [EventType::KeyPress(Key::KeyA), EventType::KeyRelease(Key::KeyA)]);
        let buttons = [(0x110, Button::Left), (0x111, Button::Right), (0x112, Button::Middle), (0x113, Button::Unknown(4)), (0x114, Button::Unknown(5)), (0x115, Button::Unknown(5)), (0x116, Button::Unknown(4))];
        for (code, button) in buttons { assert_eq!(convert(&[(EV_KEY, code, 1), (EV_KEY, code, 0)]), [EventType::ButtonPress(button), EventType::ButtonRelease(button)]); }
        // 게임패드 버튼, 마우스 이동, 스캔 코드.
        assert_eq!(convert(&[(EV_KEY, 0x130, 1), (EV_REL, 0, 5), (4, 4, 30)]), []);
    }

    #[test]
    fn hi_res_wheel_is_ignored() {
        assert_eq!(convert(&[(EV_REL, 11, 120), (EV_REL, REL_WHEEL, 1), (EV_REL, 12, 120), (EV_REL, REL_HWHEEL, -1)]), [EventType::Wheel, EventType::Wheel]);
    }

    #[test]
    fn pen_taps_then_strokes_once_per_contact() {
        let (near, down, up, x, y, far, sync) = ((EV_KEY, 0x140, 1), (EV_KEY, BTN_TOUCH, 1), (EV_KEY, BTN_TOUCH, 0), (EV_ABS, 0, 9), (EV_ABS, 1, 5), (EV_ABS, 0, 109), (EV_SYN, 0, 0));
        assert_eq!(convert(&[near, x, y, sync, down, x, sync, sync, x, sync, far, sync, x, sync, up, sync, down, sync]), [EventType::Pen(32), EventType::Pen(33), EventType::Pen(35), EventType::Pen(32)]);
        // 콕 찍을 때의 떨림은 긋기가 아니고, 앞 접촉의 위치와도 견주지 않는다.
        assert_eq!(convert(&[near, x, y, down, sync, (EV_ABS, 0, 60), sync, up, sync, far, sync, down, sync, far, sync]), [EventType::Pen(32), EventType::Pen(32)]);
        // 터치패드와 터치스크린.
        assert_eq!(convert(&[(EV_KEY, 0x145, 1), down, x, sync, x, sync]), []);
    }

    #[test]
    fn x11_codes_match_kernel_codes() {
        assert_eq!((x11_key(38), x11_key(7)), (Some(Key::KeyA), None));
        assert_eq!((x11_button(6, true), x11_button(6, false), x11_button(8, true)), (Some(EventType::Wheel), None, Some(EventType::ButtonPress(Button::Unknown(4)))));
    }
}
