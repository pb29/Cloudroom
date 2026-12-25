//! 개발 PC에서 쓰는 명령 모음.
//!
//!   cargo xtask linux    Windows에서 가상 머신으로 Linux 배포 파일을 만든다
mod linux;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["linux"] => linux::run(),
        _ => Err("쓰는 법: cargo xtask linux".to_owned()),
    };
    if let Err(error) = result {
        eprintln!("오류: {error}");
        std::process::exit(1);
    }
}
