//! 시스템의 출력 장치가 바뀔 때만 소리 스레드를 깨운다.
use crate::audio::Wake;
use std::sync::mpsc::Sender;

#[cfg(windows)]
pub use windows_events::watch;
#[cfg(target_os = "macos")]
pub use mac_events::watch;

/// 기본 출력이 바뀌는 것은 PipeWire가 스트림을 옮겨 처리하므로, 사운드 카드를 꽂고 빼는 것만 본다. 앱이 끝날 때까지 듣는다.
#[cfg(target_os = "linux")]
pub fn watch(wake: Sender<Wake>) {
    watch_server(wake.clone());
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if unsafe { libc::inotify_add_watch(fd, c"/dev/snd".as_ptr(), libc::IN_CREATE | libc::IN_DELETE) } < 0 {
        crate::diagnostic_log(format!("audio device events unavailable: {}", std::io::Error::last_os_error()));
        return;
    }
    let _ = std::thread::Builder::new().name("cloudroom-audio-events".into()).spawn(move || {
        let mut events = [0u8; 4096];
        while unsafe { libc::read(fd, events.as_mut_ptr().cast(), events.len()) } > 0 && wake.send(Wake::DevicesChanged).is_ok() {}
    });
}

/// PipeWire가 다시 켜지면 스트림은 오류도 없이 멈춘다. 소켓에 연결만 해 두면 서버가 끝날 때 연결이 끊겨 알 수 있다.
#[cfg(target_os = "linux")]
fn watch_server(wake: Sender<Wake>) {
    use std::{io::Read, os::unix::net::UnixStream, time::Duration};
    let Some(socket) = std::env::var_os("XDG_RUNTIME_DIR").map(|dir| std::path::Path::new(&dir).join("pipewire-0")) else { return };
    let _ = std::thread::Builder::new().name("cloudroom-audio-server".into()).spawn(move || {
        let connect = || UnixStream::connect(&socket).ok();
        let mut server = connect();
        while let Some(mut connection) = server {
            while connection.read(&mut [0; 256]).is_ok_and(|read| read > 0) {}
            if wake.send(Wake::ServerLost).is_err() { return; }
            // 서버가 다시 켜지는 동안에만 잠깐 되풀이한다.
            server = (0..20).find_map(|_| { std::thread::sleep(Duration::from_millis(500)); connect() });
        }
    });
}

#[cfg(windows)]
mod windows_events {
    use super::{Sender, Wake};
    use windows::Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE},
        System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
    };
    use windows::core::{implement, Result, PCWSTR};

    /// 시스템의 스레드에서 불린다. 여기서 장치를 다루면 멈출 수 있어 소리 스레드에 넘기기만 한다.
    #[implement(IMMNotificationClient)]
    struct Listener(Sender<Wake>);

    impl Listener {
        fn wake(&self) -> Result<()> {
            let _ = self.0.send(Wake::DevicesChanged);
            Ok(())
        }
    }

    impl IMMNotificationClient_Impl for Listener_Impl {
        /// 꽂거나 빼거나, 켜거나 끌 때.
        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
            self.wake()
        }
        fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
            self.wake()
        }
        fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
            self.wake()
        }
        fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
            if flow == eRender && role == eConsole { self.wake() } else { Ok(()) }
        }
        fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
            Ok(())
        }
    }

    /// 돌려준 값을 들고 있는 동안 알림이 온다.
    pub struct Watch(IMMDeviceEnumerator, IMMNotificationClient);

    impl Drop for Watch {
        fn drop(&mut self) {
            let _ = unsafe { self.0.UnregisterEndpointNotificationCallback(&self.1) };
        }
    }

    pub fn watch(wake: Sender<Wake>) -> Option<Watch> {
        let register = || unsafe {
            // 소리 스레드가 끝날 때까지 쓰므로 되돌리지 않는다.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let listener: IMMNotificationClient = Listener(wake).into();
            devices.RegisterEndpointNotificationCallback(&listener)?;
            Result::Ok(Watch(devices, listener))
        };
        register().inspect_err(|error| crate::diagnostic_log(format!("audio device events unavailable: {error}"))).ok()
    }

    /// 시스템의 오디오 서비스가 있어야 한다.
    #[test]
    #[ignore]
    fn only_output_changes_wake_the_audio_thread() {
        use windows::Win32::Media::Audio::{eCapture, eMultimedia, DEVICE_STATE_UNPLUGGED};
        let (wake, woken) = std::sync::mpsc::channel();
        let watch = watch(wake).expect("알림을 등록한다");
        let (listener, id) = (&watch.1, windows::core::w!("장치"));
        let count = || woken.try_iter().count();
        unsafe {
            listener.OnDefaultDeviceChanged(eRender, eConsole, id).unwrap();
            assert_eq!(count(), 1, "기본 출력 장치");
            listener.OnDefaultDeviceChanged(eCapture, eConsole, id).unwrap();
            listener.OnDefaultDeviceChanged(eRender, eMultimedia, id).unwrap();
            assert_eq!(count(), 0, "마이크와 다른 용도의 기본 장치는 넘긴다");
            listener.OnDeviceStateChanged(id, DEVICE_STATE_UNPLUGGED).unwrap();
            assert_eq!(count(), 1, "장치를 뺄 때");
        }
    }
}

#[cfg(target_os = "macos")]
mod mac_events {
    use super::{Sender, Wake};
    use std::ffi::c_void;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    type Listener = extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectAddPropertyListener(object: u32, address: *const Address, listener: Listener, data: *mut c_void) -> i32;
    }

    const SYSTEM_OBJECT: u32 = 1;
    /// kAudioHardwarePropertyDefaultOutputDevice와 kAudioHardwarePropertyDevices.
    const SELECTORS: [&[u8; 4]; 2] = [b"dOut", b"dev#"];

    extern "C" fn changed(_: u32, _: u32, _: *const Address, data: *mut c_void) -> i32 {
        let wake = unsafe { &*data.cast::<Sender<Wake>>() };
        let _ = wake.send(Wake::DevicesChanged);
        0
    }

    /// 앱이 끝날 때까지 듣는다.
    pub fn watch(wake: Sender<Wake>) {
        let data = Box::into_raw(Box::new(wake)).cast::<c_void>();
        for selector in SELECTORS {
            let address = Address { selector: u32::from_be_bytes(*selector), scope: u32::from_be_bytes(*b"glob"), element: 0 };
            let status = unsafe { AudioObjectAddPropertyListener(SYSTEM_OBJECT, &address, changed, data) };
            if status != 0 {
                crate::diagnostic_log(format!("audio device events unavailable: {status}"));
            }
        }
    }
}
