//! 소리와 이모지 파일을 실행 파일에 넣을 표를 만든다. (Windows 설치 파일에는 exe 하나만 들어간다)
use std::{fmt::Write as _, fs, path::{Path, PathBuf}};

/// 폴더를 재귀로 훑어 파일 경로를 모은다.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() { walk(&path, out) } else { out.push(path) }
    }
}

/// root 아래 파일 가운데 확장자가 맞는 것을 (root 기준 경로, 절대 경로)로 이름순으로 돌려준다.
fn files(root: &Path, extensions: &[&str]) -> Vec<(String, PathBuf)> {
    let mut all = Vec::new();
    walk(root, &mut all);
    let mut found: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter(|path| path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e))))
        .filter_map(|path| {
            let rel = path.strip_prefix(root).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            Some((rel, path))
        })
        .collect();
    found.sort();
    found
}

fn table(out: &mut String, name: &str, entries: &[(String, PathBuf)]) {
    writeln!(out, "pub static {name}: &[(&str, &[u8])] = &[").unwrap();
    for (rel, path) in entries {
        writeln!(out, "    ({rel:?}, include_bytes!({:?})),", path.display().to_string()).unwrap();
    }
    writeln!(out, "];").unwrap();
}

fn main() {
    let client = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../client").canonicalize().expect("client 폴더");
    let sounds = client.join("resources/sounds");
    let mut out = String::new();
    table(&mut out, "SOUNDS", &files(&sounds, &["wav", "json"]));
    println!("cargo:rerun-if-changed={}", sounds.display());
    for (name, folder) in [("EMOJI_SYSTEM", "emoji_system"), ("EMOJI_PROFILE", "emoji_profile"), ("EMOJI_PROFILE_CUSTOM", "emoji_profile_custom")] {
        let dir = client.join("assets").join(folder);
        table(&mut out, name, &files(&dir, &["svg", "png"]));
        println!("cargo:rerun-if-changed={}", dir.display());
    }
    fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded.rs"), out).unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    windows_resources(&client);
}

/// Windows 실행 파일에 아이콘과 매니페스트를 넣는다. 옛 클라이언트에서는 tauri-build가 하던 일이다.
/// Windows SDK의 rc.exe가 필요하다 (설치 프로그램도 같다). 다른 플랫폼에서는 아무 일도 하지 않는다.
#[cfg(windows)]
fn windows_resources(client: &Path) {
    let icon = client.join("assets/icon/cloudroom-icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon.display().to_string());
    resource.set("ProductName", "Cloudroom");
    resource.set("FileDescription", "Cloudroom");
    // 화면 배율마다 선명하게 그리고, 새 모양의 공용 컨트롤을 쓴다.
    resource.set_manifest(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#,
    );
    resource.compile().expect("아이콘 리소스를 넣지 못했습니다. (Windows SDK의 rc.exe가 필요합니다)");
}

#[cfg(not(windows))]
fn windows_resources(_: &Path) {}
