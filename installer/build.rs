// 설치 프로그램 파일(탐색기, 작업 표시줄, 제어판)에 앱 아이콘을 넣는다. 제거 프로그램(uninstall.exe)도 이 파일을 복사한 것이라 같은 아이콘이 붙는다.
fn main() {
    println!("cargo:rerun-if-changed=../client/assets/icon/cloudroom-icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../client/assets/icon/cloudroom-icon.ico");
        resource.set("ProductName", "Cloudroom");
        resource.set("FileDescription", "Cloudroom 설치 프로그램");
        resource.compile().expect("아이콘 리소스를 넣지 못했습니다. (Windows SDK의 rc.exe가 필요합니다)");
    }
}
