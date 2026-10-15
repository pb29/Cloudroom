// 설치 프로그램 파일(탐색기, 작업 표시줄, 제어판)에 앱 아이콘을 넣는다. 제거 프로그램(uninstall.exe)도 이 파일을 복사한 것이라 같은 아이콘이 붙는다.
// 파일 크기를 줄이려고 64px, 128px 크기(압축되지 않은 큰 이미지)는 빼고 넣는다. 이 크기는 거의 쓰이지 않는다.
use std::{fs, path::PathBuf};

const SOURCE: &str = "../client/assets/icon/cloudroom-icon.ico";

#[cfg_attr(not(windows), allow(dead_code))]
fn trimmed_icon(source: &[u8]) -> Option<Vec<u8>> {
    let count = u16::from_le_bytes(source.get(4..6)?.try_into().ok()?) as usize;
    let mut kept: Vec<(&[u8], &[u8])> = Vec::new();
    for index in 0..count {
        let entry = source.get(6 + index * 16..22 + index * 16)?;
        let width = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let size = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        if matches!(width, 64 | 128) {
            continue;
        }
        kept.push((entry, source.get(offset..offset + size)?));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&source[..4]);
    out.extend_from_slice(&(kept.len() as u16).to_le_bytes());
    let mut offset = 6 + kept.len() * 16;
    for (entry, data) in &kept {
        out.extend_from_slice(&entry[..12]);
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &kept {
        out.extend_from_slice(data);
    }
    Some(out)
}

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let source = fs::read(SOURCE).expect("아이콘 파일을 읽지 못했습니다.");
        let icon = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("installer.ico");
        fs::write(&icon, trimmed_icon(&source).unwrap_or(source)).expect("아이콘 파일을 쓰지 못했습니다.");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(icon.to_str().unwrap());
        resource.set("ProductName", "Cloudroom");
        resource.set("FileDescription", "Cloudroom 설치 프로그램");
        resource.compile().expect("아이콘 리소스를 넣지 못했습니다. (Windows SDK의 rc.exe가 필요합니다)");
    }
}
