//! Windows 쪽 플랫폼 셸: 창 숨기기와 보이기, 크기 비율 제한, 최대화 막기, 원시 입력 전달, 작업표시줄 깜빡임, 중복 실행 막기.
//! 옛 Tauri 클라이언트(client/src-tauri/src/lib.rs)의 constrain_live_resize, flash_taskbar, set_window_icons와
//! tauri-plugin-single-instance의 Windows 구현을 옮겼다. 비율 계산은 어느 플랫폼에서나 시험할 수 있게 밖에 둔다.

/// 창 비율(제목 표시줄 포함)의 범위. macOS 쪽(core/src/macos_window.rs)과 같다.
pub const MIN_ASPECT: f64 = 930.0 / 810.0;
pub const MAX_ASPECT: f64 = 951.0 / 641.0;

/// WM_SIZING의 wParam: 끌고 있는 가장자리.
pub const EDGE_LEFT: u32 = 1;
pub const EDGE_RIGHT: u32 = 2;
pub const EDGE_TOP: u32 = 3;
pub const EDGE_TOPLEFT: u32 = 4;
pub const EDGE_TOPRIGHT: u32 = 5;
pub const EDGE_BOTTOM: u32 = 6;
pub const EDGE_BOTTOMLEFT: u32 = 7;
pub const EDGE_BOTTOMRIGHT: u32 = 8;

/// 끌고 있는 창 사각형 (left, top, right, bottom)을 비율 범위 안으로 맞춘다. 끄는 가장자리의 반대쪽은 움직이지 않는다.
pub fn clamp_sizing(rect: (i32, i32, i32, i32), edge: u32) -> (i32, i32, i32, i32) {
    let (mut left, mut top, mut right, mut bottom) = rect;
    let width = f64::from((right - left).max(1));
    let height = f64::from((bottom - top).max(1));
    let ratio = width / height;
    if (MIN_ASPECT..=MAX_ASPECT).contains(&ratio) {
        return rect;
    }
    let horizontal = matches!(edge, EDGE_LEFT | EDGE_RIGHT);
    let vertical = matches!(edge, EDGE_TOP | EDGE_BOTTOM);
    let corner = matches!(edge, EDGE_TOPLEFT | EDGE_TOPRIGHT | EDGE_BOTTOMLEFT | EDGE_BOTTOMRIGHT);
    if horizontal || (corner && ratio < MIN_ASPECT) {
        let bounded = if ratio < MIN_ASPECT { (height * MIN_ASPECT).ceil() } else { (height * MAX_ASPECT).floor() } as i32;
        if matches!(edge, EDGE_LEFT | EDGE_TOPLEFT | EDGE_BOTTOMLEFT) { left = right - bounded } else { right = left + bounded }
    } else if vertical || corner {
        let bounded = if ratio < MIN_ASPECT { (width / MIN_ASPECT).floor() } else { (width / MAX_ASPECT).ceil() } as i32;
        if matches!(edge, EDGE_TOP | EDGE_TOPLEFT | EDGE_TOPRIGHT) { top = bottom - bounded } else { bottom = top + bounded }
    }
    (left, top, right, bottom)
}

#[cfg(windows)]
pub use native::*;

#[cfg(windows)]
mod native {
    use super::clamp_sizing;
    use std::sync::{atomic::{AtomicUsize, Ordering}, OnceLock};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Security::{DuplicateTokenEx, SecurityImpersonation, TokenPrimary, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Threading::{CreateMutexW, CreateProcessWithTokenW, OpenProcess, OpenProcessToken, ReleaseMutex, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW}},
        UI::{
            Shell::{DefSubclassProc, ExtractIconExW, RemoveWindowSubclass, SetWindowSubclass, IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, ShellExecuteExW, SHELLEXECUTEINFOW},
            WindowsAndMessaging::{
                AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, FlashWindowEx, GetShellWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic,
                RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, SW_SHOWNORMAL, FLASHWINFO, FLASHW_STOP, FLASHW_TIMERNOFG, FLASHW_TRAY, GWL_STYLE, HTCAPTION,
                SC_MAXIMIZE, SW_HIDE, SW_RESTORE, SW_SHOW, WM_COPYDATA, WM_NCDESTROY, WM_NCLBUTTONDBLCLK, WM_SETICON, WM_SIZING, WM_SYSCOMMAND, WNDCLASSEXW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_OVERLAPPED,
            },
        },
    };

    const WM_INPUT: u32 = 0x00FF;
    /// tauri-plugin-single-instance가 쓰는 표식. 옛 클라이언트와 서로 알아보게 같은 값을 쓴다.
    const SINGLE_INSTANCE_DATA: usize = 1542;
    const SUBCLASS_ID: usize = 1;

    /// WM_INPUT을 받을 함수. `install`에서 한 번 정한다.
    static RAW_INPUT: AtomicUsize = AtomicUsize::new(0);
    /// 다른 인스턴스가 켜졌을 때 부를 함수.
    static ON_SECOND_INSTANCE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// 창을 숨기거나 다시 보이고 앞으로 가져온다.
    ///
    /// # Safety
    ///
    /// `hwnd`는 이 프로세스가 만든 유효한 창 핸들이다.
    pub unsafe fn set_visible(hwnd: HWND, visible: bool) {
        unsafe {
            if !visible {
                ShowWindow(hwnd, SW_HIDE);
                return;
            }
            ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(hwnd);
        }
    }

    /// 작업표시줄 버튼을 깜빡이거나 멈춘다. 창이 앞으로 오면 저절로 멈춘다.
    pub fn flash(hwnd: HWND, on: bool) {
        let info = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd, dwFlags: if on { FLASHW_TRAY | FLASHW_TIMERNOFG } else { FLASHW_STOP }, uCount: u32::MAX, dwTimeout: 0 };
        unsafe { FlashWindowEx(&info) };
    }

    /// 실행 파일에 든 아이콘을 창에 지정한다.
    fn set_window_icons(hwnd: HWND) {
        use std::os::windows::ffi::OsStrExt;
        let Ok(exe) = std::env::current_exe() else { return };
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        let (mut large, mut small) = (std::ptr::null_mut(), std::ptr::null_mut());
        unsafe {
            ExtractIconExW(path.as_ptr(), 0, &mut large, &mut small, 1);
            if !small.is_null() { SendMessageW(hwnd, WM_SETICON, 0, small as isize); }
            if !large.is_null() { SendMessageW(hwnd, WM_SETICON, 1, large as isize); }
        }
    }

    unsafe extern "system" fn subclass_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        unsafe {
            match message {
                WM_INPUT => {
                    let handler = RAW_INPUT.load(Ordering::Relaxed);
                    if handler != 0 {
                        let handler: unsafe fn(LPARAM) = std::mem::transmute(handler);
                        handler(lparam);
                    }
                }
                WM_NCDESTROY => {
                    RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
                }
                // 최대화는 메뉴, 단축키, 제목 표시줄 더블클릭 어느 길로도 하지 않는다.
                WM_SYSCOMMAND if (wparam & 0xFFF0) == SC_MAXIMIZE as usize => return 0,
                WM_NCLBUTTONDBLCLK if wparam == HTCAPTION as usize => return 0,
                WM_SIZING if lparam != 0 => {
                    let rect = &mut *(lparam as *mut RECT);
                    let (left, top, right, bottom) = clamp_sizing((rect.left, rect.top, rect.right, rect.bottom), wparam as u32);
                    if (left, top, right, bottom) != (rect.left, rect.top, rect.right, rect.bottom) {
                        (rect.left, rect.top, rect.right, rect.bottom) = (left, top, right, bottom);
                        return 1;
                    }
                }
                _ => {}
            }
            DefSubclassProc(hwnd, message, wparam, lparam)
        }
    }

    /// 창에 크기 제한과 최대화 막기를 걸고, WM_INPUT을 `raw_input`으로 넘긴다. 창을 만든 스레드에서 한 번 부른다.
    ///
    /// # Safety
    ///
    /// `hwnd`는 이 프로세스가 만든 유효한 창 핸들이다.
    pub unsafe fn install(hwnd: HWND, raw_input: unsafe fn(LPARAM)) {
        RAW_INPUT.store(raw_input as usize, Ordering::Relaxed);
        unsafe {
            SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
            // GPUI는 크기를 바꿀 수 있는 창에 늘 최대화 버튼을 단다.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_MAXIMIZEBOX as isize));
        }
        set_window_icons(hwnd);
    }

    /// 이 프로세스가 첫 인스턴스라는 표식. 끝날 때 `release`를 부른다.
    pub struct Claim {
        mutex: isize,
        target: isize,
    }

    unsafe extern "system" fn target_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            if message == WM_COPYDATA {
                let data = lparam as *const COPYDATASTRUCT;
                if !data.is_null() && (*data).dwData == SINGLE_INSTANCE_DATA && let Some(callback) = ON_SECOND_INSTANCE.get() {
                    callback();
                }
                return 1;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }

    /// 중복 실행을 막는다. `id`는 번들 식별자. 두 번째 인스턴스가 켜지면 첫 인스턴스에서 `on_second`가 불린다.
    /// 이미 켜져 있으면 그쪽에 알리고 None을 돌려준다. 부른 쪽은 바로 끝내야 한다.
    /// 창 이름과 뮤텍스 이름은 tauri-plugin-single-instance와 같아서 옛 클라이언트와도 서로 막는다.
    pub fn claim(id: &str, on_second: impl Fn() + Send + Sync + 'static) -> Option<Claim> {
        let (class_name, window_name, mutex_name) = (wide(&format!("{id}-sic")), wide(&format!("{id}-siw")), wide(&format!("{id}-sim")));
        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let hwnd = FindWindowW(class_name.as_ptr(), window_name.as_ptr());
                if !hwnd.is_null() {
                    // 앞으로 나올 권리를 첫 인스턴스에 넘긴다.
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    if pid != 0 {
                        AllowSetForegroundWindow(pid);
                    }
                    let cwd = std::env::current_dir().unwrap_or_default();
                    let data = format!("{}|{}\0", cwd.to_str().unwrap_or_default(), std::env::args().collect::<Vec<_>>().join("|"));
                    let copy = COPYDATASTRUCT { dwData: SINGLE_INSTANCE_DATA, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
                    SendMessageW(hwnd, WM_COPYDATA, 0, &copy as *const _ as LPARAM);
                }
                if !mutex.is_null() {
                    CloseHandle(mutex);
                }
                return None;
            }
            let _ = ON_SECOND_INSTANCE.set(Box::new(on_second));
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(target_proc),
                hInstance: GetModuleHandleW(std::ptr::null()),
                lpszClassName: class_name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&class);
            // 보이지 않고 눌리지 않는 창. 메시지만 받는다.
            let target = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                0, 0, 0, 0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            Some(Claim { mutex: mutex as isize, target: target as isize })
        }
    }

    /// 첫 인스턴스가 끝날 때 뮤텍스와 알림 창을 돌려준다.
    pub fn release(claim: &Claim) {
        unsafe {
            ReleaseMutex(claim.mutex as _);
            CloseHandle(claim.mutex as _);
            DestroyWindow(claim.target as _);
        }
    }

    /// 지금 프로세스가 관리자 권한(승격된 토큰)으로 도는지.
    pub fn is_elevated() -> bool {
        // 안전: 매개변수가 없는 조회다.
        unsafe { IsUserAnAdmin() != 0 }
    }

    /// 앱을 다시 켠다(--relaunch). `target_admin`가 지금 권한과 다르면 동의를 받는다:
    /// 관리자로는 runas verb가 UAC 창을 열고, 일반으로는 explorer의 토큰을 빌려 연다.
    /// 권한이 같으면 지금 토큰을 물려받은 채로 그냥 다시 켠다.
    pub fn relaunch(target_admin: bool, extra_args: &[String]) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut args = vec!["--relaunch".to_owned()];
        args.extend(extra_args.iter().cloned());
        if target_admin && !is_elevated() {
            shell_execute(&exe, Some("runas"), &args.join(" "))?;
        } else if !target_admin && is_elevated() {
            spawn_as_shell_user(&exe, &args.join(" "))?;
        } else {
            std::process::Command::new(&exe).args(&args).spawn().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// 관리자에서 일반 권한으로 켠다: 바탕 화면을 그리는 explorer의 토큰으로 프로세스를 만든다.
    /// explorer.exe에 경로를 넘기는 방법은 인자를 붙이면 앱을 켜지 않고 폴더만 연다.
    fn spawn_as_shell_user(exe: &std::path::Path, params: &str) -> Result<(), String> {
        let mut command = wide(&format!("\"{}\" {params}", exe.display()));
        let startup = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut started = PROCESS_INFORMATION::default();
        let (mut pid, mut token, mut primary) = (0, std::ptr::null_mut(), std::ptr::null_mut());
        // 안전: 넘기는 포인터는 모두 이 함수의 지역 변수이고, 연 핸들은 끝에서 닫는다. 널 핸들로 부른 함수는 실패만 한다.
        unsafe {
            GetWindowThreadProcessId(GetShellWindow(), &mut pid);
            let shell = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            let access = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
            let ok = OpenProcessToken(shell, TOKEN_DUPLICATE, &mut token) != 0
                && DuplicateTokenEx(token, access, std::ptr::null(), SecurityImpersonation, TokenPrimary, &mut primary) != 0
                && CreateProcessWithTokenW(primary, 0, std::ptr::null(), command.as_mut_ptr(), 0, std::ptr::null(), std::ptr::null(), &startup, &mut started) != 0;
            let error = GetLastError();
            for handle in [shell, token, primary, started.hProcess, started.hThread] {
                if !handle.is_null() { CloseHandle(handle); }
            }
            if ok { Ok(()) } else { Err(format!("일반 권한으로 다시 시작하지 못했습니다. (오류 {error})")) }
        }
    }

    /// ShellExecuteExW로 파일을 연다. `verb`가 있으면(runas 등) 동의 창에서 답할 때까지 기다린다.
    fn shell_execute(file: &std::path::Path, verb: Option<&str>, params: &str) -> Result<(), String> {
        let (file_wide, verb_wide, params_wide) = (wide(&file.display().to_string()), verb.map(wide), wide(params));
        // 안전: 구조체는 zeroed로 만들고 모든 필드를 채운다(Default가 추가 feature에 묶여 있다).
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = verb_wide.as_ref().map_or(std::ptr::null(), |text| text.as_ptr());
        info.lpFile = file_wide.as_ptr();
        info.lpParameters = params_wide.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        // 안전: ShellExecuteExW는 부르는 동안 info의 포인터를 쓴다.
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            let error = unsafe { GetLastError() };
            return Err(if error == ERROR_CANCELLED { "관리자 권한 동의를 얻지 못했어요.".to_owned() } else { format!("다시 시작하지 못했습니다. (오류 {error})") });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(r: (i32, i32, i32, i32)) -> f64 {
        f64::from(r.2 - r.0) / f64::from(r.3 - r.1)
    }

    #[core::prelude::v1::test]
    fn rect_inside_the_range_is_kept() {
        assert_eq!(clamp_sizing((0, 0, 951, 720), EDGE_RIGHT), (0, 0, 951, 720));
    }

    #[core::prelude::v1::test]
    fn dragging_the_right_edge_too_far_limits_the_width() {
        let r = clamp_sizing((100, 100, 1700, 820), EDGE_RIGHT);
        assert_eq!((r.0, r.1, r.3), (100, 100, 820));
        assert!((ratio(r) - MAX_ASPECT).abs() < 0.01);
    }

    #[core::prelude::v1::test]
    fn dragging_the_left_edge_keeps_the_right_side() {
        let r = clamp_sizing((0, 0, 1600, 720), EDGE_LEFT);
        assert_eq!(r.2, 1600);
        assert!((ratio(r) - MAX_ASPECT).abs() < 0.01);
    }

    #[core::prelude::v1::test]
    fn dragging_the_bottom_edge_too_far_limits_the_height() {
        let r = clamp_sizing((0, 0, 951, 1300), EDGE_BOTTOM);
        assert_eq!((r.0, r.1, r.2), (0, 0, 951));
        assert!((ratio(r) - MIN_ASPECT).abs() < 0.01);
    }

    #[core::prelude::v1::test]
    fn dragging_the_top_edge_keeps_the_bottom_side() {
        let r = clamp_sizing((0, 0, 951, 400), EDGE_TOP);
        assert_eq!(r.3, 400);
        assert!((ratio(r) - MAX_ASPECT).abs() < 0.01);
    }

    #[core::prelude::v1::test]
    fn a_tall_corner_drag_widens_and_a_wide_one_raises() {
        let tall = clamp_sizing((0, 0, 700, 900), EDGE_BOTTOMRIGHT);
        assert_eq!(tall.3, 900);
        assert!(tall.2 > 700);
        let wide = clamp_sizing((0, 0, 1600, 700), EDGE_BOTTOMRIGHT);
        assert_eq!(wide.2, 1600);
        assert!(wide.3 > 700);
    }
}
