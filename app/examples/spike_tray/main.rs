// Linux는 tray-icon을 쓰지 않아 돌리지 않는다.
#[cfg(not(target_os = "linux"))]
mod tray;

fn main() {
    #[cfg(not(target_os = "linux"))]
    tray::main();
}
