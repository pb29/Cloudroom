//! GPUI 클라이언트의 배포 파일을 만든다. 옛 Tauri 클라이언트의 Node 스크립트(make-mac-release, make-version, dev-build)를 대신한다.
//!
//!   cargo run -p cloudroom-package -- mac [--out 폴더] [--skip-build]
//!   cargo run -p cloudroom-package -- win [--out 폴더] [--skip-build] [--app exe] [--stub exe]
//!   cargo run -p cloudroom-package -- linux [--out 폴더] [--skip-build] [--app 파일]
//!   cargo run -p cloudroom-package -- dev
//!
//! 파일 이름과 버전 JSON의 모양은 옛 것과 같다. 서버의 downloads 폴더에 그대로 올린다.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

/// 설치 파일 끝의 표식 (installer/src/payload.rs의 MAGIC).
const MAGIC: &[u8; 8] = b"CRSETUP1";
/// 번들 식별자와 이름. 옛 클라이언트와 같아야 설정과 권한, 업데이트가 이어진다.
const BUNDLE_ID: &str = "com.cloudroom.desktop";
const APP_NAME: &str = "Cloudroom";
/// 번들 안의 실행 파일 이름 (옛 CFBundleExecutable).
const MAC_EXECUTABLE: &str = "cloudroom";
const MAC_ICON: &str = "cloudroom-icon-macos.icns";

type Result<T> = std::result::Result<T, String>;

/// 저장소 뿌리.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("저장소 폴더")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Cargo.toml의 [package] version.
fn package_version(cargo_toml: &str) -> Option<String> {
    let package = cargo_toml.split("[package]").nth(1)?;
    let package = package.split("\n[").next()?;
    package.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "version").then(|| value.trim().trim_matches('"').to_owned())
    })
}

fn app_version() -> Result<String> {
    let text = fs::read_to_string(root().join("app/Cargo.toml")).map_err(|e| e.to_string())?;
    package_version(&text).ok_or_else(|| "app/Cargo.toml에서 version을 찾지 못했습니다.".to_owned())
}

/// 명령을 돌리고 실패하면 무엇이 실패했는지 돌려준다.
fn run(command: &mut Command) -> Result<()> {
    let shown = format!("{command:?}");
    let status = command.status().map_err(|e| format!("{shown}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{shown}: {status}")) }
}

/// 앱을 배포용(dist 프로필: release에 LTO와 strip을 더한 것)으로 빌드한다. `env`는 개발 빌드의 해시 같은 값을 넘길 때 쓴다.
fn build_app(env: &[(&str, String)]) -> Result<()> {
    let mut cargo = Command::new("cargo");
    cargo.current_dir(root()).args(["build", "--profile", "dist", "-p", "cloudroom-app"]);
    for (key, value) in env {
        cargo.env(key, value);
    }
    run(&mut cargo)
}

/// macOS 앱 번들의 Info.plist.
fn info_plist(version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>English</string>
    <key>CFBundleDisplayName</key><string>{APP_NAME}</string>
    <key>CFBundleExecutable</key><string>{MAC_EXECUTABLE}</string>
    <key>CFBundleIconFile</key><string>{MAC_ICON}</string>
    <key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>{APP_NAME}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>LSMinimumSystemVersion</key><string>10.15.7</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
"#
    )
}

/// 버전 JSON (client-version.json, client-version-mac.json, client-version-linux.json). 키 순서와 들여쓰기는 옛 스크립트와 같다.
/// `more`는 그 플랫폼에만 있는 항목(이름, JSON 값)이다.
fn version_json(version: &str, sha256: &str, file: &str, more: &[(&str, String)]) -> String {
    let mut text = format!("{{\n  \"version\": {},\n  \"sha256\": {},\n  \"url\": {}", quoted(version), quoted(sha256), quoted(&format!("downloads/{file}")));
    for (name, value) in more {
        text.push_str(&format!(",\n  \"{name}\": {value}"));
    }
    text.push_str("\n}\n");
    text
}

fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// 설치 파일: [설치 프로그램 본체][압축한 앱][메타 JSON][메타 길이 u32][매직 8바이트].
fn setup_bytes(stub: &[u8], app: &[u8], version: &str) -> Result<Vec<u8>> {
    let mut packed = Vec::new();
    {
        // 품질 9, 창 크기 24. 품질 11은 12% 작지만(35MB가 11.2MB 대신 9.8MB) 세 배 넘게 걸린다.
        println!("설치 파일 본체를 압축하는 중입니다...");
        let mut writer = brotli::CompressorWriter::new(&mut packed, 1 << 16, 9, 24);
        writer.write_all(app).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    let meta = serde_json::json!({ "version": version, "raw_len": app.len(), "sha256": sha256_hex(app), "payload_len": packed.len() }).to_string();
    let mut out = Vec::with_capacity(stub.len() + packed.len() + meta.len() + 12);
    out.extend_from_slice(stub);
    out.extend_from_slice(&packed);
    out.extend_from_slice(meta.as_bytes());
    out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    out.extend_from_slice(MAGIC);
    Ok(out)
}

/// 명령줄 옵션.
struct Options {
    out: PathBuf,
    skip_build: bool,
    app: Option<PathBuf>,
    stub: Option<PathBuf>,
}

fn options(args: &[String]) -> Result<Options> {
    // 따로 정하지 않으면 release 폴더에 둔다.
    let out = std::env::var_os("CLOUDROOM_RELEASE_DIR").map(PathBuf::from).unwrap_or_else(|| root().join("release"));
    let mut options = Options { out, skip_build: false, app: None, stub: None };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().map(PathBuf::from).ok_or_else(|| format!("{name} 뒤에 경로가 필요합니다."));
        match arg.as_str() {
            "--out" => options.out = value("--out")?,
            "--app" => options.app = Some(value("--app")?),
            "--stub" => options.stub = Some(value("--stub")?),
            "--skip-build" => options.skip_build = true,
            other => return Err(format!("모르는 옵션: {other}")),
        }
    }
    Ok(options)
}

/// `CLOUDROOM_SIGN_APP_IDENTITY`가 있으면 그 인증서로, 없으면 서명 없이(ad-hoc) 서명하는 `codesign`의 인자.
fn sign_args(identity: Option<&str>) -> Vec<&str> {
    match identity {
        Some(identity) => vec!["--force", "--deep", "--options", "runtime", "--timestamp", "--sign", identity],
        None => vec!["--force", "--deep", "--sign", "-"],
    }
}

/// macOS: Cloudroom.app을 조립해 ad-hoc 서명하고, Cloudroom.dmg(새로 설치용), Cloudroom.app.tar.gz(자동 업데이트용), client-version-mac.json을 만든다.
fn mac(options: &Options) -> Result<()> {
    let version = app_version()?;
    if !options.skip_build {
        build_app(&[])?;
    }
    let binary = options.app.clone().unwrap_or_else(|| root().join("target/dist/cloudroom-app"));
    if !binary.is_file() {
        return Err(format!("{}을 찾지 못했습니다.", binary.display()));
    }
    let stage = root().join("target/dist/bundle");
    let app = stage.join(format!("{APP_NAME}.app"));
    let _ = fs::remove_dir_all(&stage);
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(app.join("Contents/MacOS")).map_err(io)?;
    fs::create_dir_all(app.join("Contents/Resources")).map_err(io)?;
    fs::copy(&binary, app.join("Contents/MacOS").join(MAC_EXECUTABLE)).map_err(io)?;
    fs::copy(root().join("assets/icon").join(MAC_ICON), app.join("Contents/Resources").join(MAC_ICON)).map_err(io)?;
    fs::write(app.join("Contents/Info.plist"), info_plist(&version)).map_err(io)?;
    fs::write(app.join("Contents/PkgInfo"), "APPL????").map_err(io)?;
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    run(Command::new("codesign").args(sign_args(variable("CLOUDROOM_SIGN_APP_IDENTITY").as_deref())).arg(&app))?;
    if let Some(profile) = variable("CLOUDROOM_NOTARY_PROFILE") {
        // 공증은 압축한 파일로만 신청할 수 있고, 받은 증표는 번들에 붙인다.
        let zip = stage.join("notary.zip");
        run(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip))?;
        run(Command::new("xcrun").args(["notarytool", "submit", "--wait", "--keychain-profile", &profile]).arg(&zip))?;
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(&app))?;
    }

    fs::create_dir_all(&options.out).map_err(io)?;
    // DMG: 앱과 응용 프로그램 폴더 바로가기를 넣는다.
    let dmg_stage = stage.join("dmg");
    fs::create_dir_all(&dmg_stage).map_err(io)?;
    run(Command::new("cp").arg("-R").arg(&app).arg(&dmg_stage))?;
    run(Command::new("ln").args(["-s", "/Applications"]).arg(dmg_stage.join("Applications")))?;
    let dmg_name = format!("{APP_NAME}.dmg");
    let dmg = options.out.join(&dmg_name);
    run(Command::new("hdiutil").args(["create", "-volname", APP_NAME, "-fs", "HFS+", "-format", "UDZO", "-ov", "-srcfolder"]).arg(&dmg_stage).arg(&dmg))?;

    // 자동 업데이트는 .app을 통째로 바꾼다. 맥의 숨은 파일(._*)이 들어가지 않게 한다.
    let archive_name = format!("{APP_NAME}.app.tar.gz");
    let archive = options.out.join(&archive_name);
    run(Command::new("tar").env("COPYFILE_DISABLE", "1").arg("-czf").arg(&archive).arg("-C").arg(&stage).arg(format!("{APP_NAME}.app")))?;
    let archive_sha = sha256_hex(&fs::read(&archive).map_err(io)?);
    fs::write(options.out.join("client-version-mac.json"), version_json(&version, &archive_sha, &archive_name, &[("dmg", quoted(&format!("downloads/{dmg_name}")))])).map_err(io)?;

    println!("version : {version}");
    println!("app     : {}", app.display());
    println!("dmg     : {dmg_name} ({})", sha256_hex(&fs::read(&dmg).map_err(io)?));
    println!("update  : {archive_name} ({archive_sha})");
    println!("output  : {}", options.out.display());
    Ok(())
}

/// Windows: 앱을 압축해 설치 프로그램 본체 뒤에 붙인 Cloudroom64Setup.exe와 client-version.json을 만든다.
fn win(options: &Options) -> Result<()> {
    let version = app_version()?;
    if !options.skip_build && options.app.is_none() {
        build_app(&[])?;
    }
    if !options.skip_build && options.stub.is_none() {
        // 설치 프로그램은 따로 떨어진 workspace다.
        run(Command::new("cargo").current_dir(root()).args(["build", "--release", "--manifest-path", "installer/Cargo.toml"]))?;
    }
    let app_path = options.app.clone().unwrap_or_else(|| root().join("target/dist/cloudroom-app.exe"));
    let stub_path = options.stub.clone().unwrap_or_else(|| root().join("installer/target/release/cloudroom-installer.exe"));
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&options.out).map_err(io)?;
    let setup = setup_bytes(&read(&stub_path)?, &read(&app_path)?, &version)?;
    let name = "Cloudroom64Setup.exe";
    fs::write(options.out.join(name), &setup).map_err(io)?;
    let sha = sha256_hex(&setup);
    fs::write(options.out.join("client-version.json"), version_json(&version, &sha, name, &[])).map_err(io)?;
    println!("version : {version}");
    println!("setup   : {name}");
    println!("sha256  : {sha}");
    println!("output  : {}", options.out.display());
    Ok(())
}

/// Linux: 실행 파일, 아이콘, 설치 스크립트를 묶은 Cloudroom-linux-x64.tar.gz(설치와 자동 업데이트에 함께 씀)와 client-version-linux.json을 만든다.
fn linux(options: &Options) -> Result<()> {
    let version = app_version()?;
    if !options.skip_build && options.app.is_none() {
        build_app(&[])?;
    }
    let binary = options.app.clone().unwrap_or_else(|| root().join("target/dist/cloudroom-app"));
    let stage = root().join("target/dist/linux");
    let folder = stage.join(APP_NAME);
    let _ = fs::remove_dir_all(&stage);
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&folder).map_err(io)?;
    fs::create_dir_all(&options.out).map_err(io)?;
    // Windows에서 커밋한 스크립트에는 실행 권한이 없으므로 여기서 준다.
    run(Command::new("install").args(["-m", "755"]).arg(&binary).arg(folder.join("cloudroom")))?;
    run(Command::new("install").args(["-m", "755"]).arg(root().join("tools/package/linux/install.sh")).arg(&folder))?;
    fs::copy(root().join("assets/icon/cloudroom-icon.png"), folder.join("cloudroom.png")).map_err(io)?;
    let name = "Cloudroom-linux-x64.tar.gz";
    let archive = options.out.join(name);
    run(Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&stage).arg(APP_NAME))?;
    let sha = sha256_hex(&fs::read(&archive).map_err(io)?);
    let base = "Cloudroom-linux-x64";
    run(Command::new("bash").arg(root().join("tools/package/linux/pack.sh")).arg(&folder).arg(&version).arg(options.out.join(base)))?;
    // 패키지로 설치한 앱은 같은 종류의 파일로 업데이트한다.
    let mut packages = Vec::new();
    for kind in ["deb", "rpm"] {
        let file = format!("{base}.{kind}");
        let sha = sha256_hex(&fs::read(options.out.join(&file)).map_err(io)?);
        packages.push((kind, format!("{{ \"sha256\": {}, \"url\": {} }}", quoted(&sha), quoted(&format!("downloads/{file}")))));
    }
    fs::write(options.out.join("client-version-linux.json"), version_json(&version, &sha, name, &packages)).map_err(io)?;
    println!("version : {version}");
    println!("archive : {name}, {base}.deb, {base}.rpm");
    println!("sha256  : {sha}");
    println!("output  : {}", options.out.display());
    Ok(())
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").current_dir(root()).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 개발용 빌드: 지금 git 해시를 넣어 배포용으로 빌드하고 바로 실행한다. 배포 파일은 만들지 않는다.
fn dev() -> Result<()> {
    let head = git(&["rev-parse", "--short=7", "HEAD"]).ok_or("git 해시를 읽지 못했습니다.")?;
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|status| !status.is_empty());
    let hash = format!("{head}{}", if dirty { "-dirty" } else { "" });
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    println!("build hash: {hash}");
    let mut env = vec![("CLOUDROOM_BUILD_HASH", hash), ("CLOUDROOM_BUILD_TIME", now.to_string())];
    if let Some(time) = git(&["log", "-1", "--format=%ct"]) {
        env.push(("CLOUDROOM_BUILD_COMMIT_TIME", time));
    }
    build_app(&env)?;
    let exe = root().join("target/dist").join(if cfg!(windows) { "cloudroom-app.exe" } else { "cloudroom-app" });
    println!("실행: {}", exe.display());
    Command::new(exe).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("mac") => options(&args[1..]).and_then(|o| mac(&o)),
        Some("win") => options(&args[1..]).and_then(|o| win(&o)),
        Some("linux") => options(&args[1..]).and_then(|o| linux(&o)),
        Some("dev") => dev(),
        _ => Err("쓰는 법: cloudroom-package <mac|win|linux|dev> [--out 폴더] [--skip-build] [--app 파일] [--stub 파일]".to_owned()),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn version_comes_from_the_package_table() {
        let toml = "[workspace]\nversion = \"9\"\n[package]\nname = \"x\"\nversion = \"0.1.10\"\n\n[dependencies]\nversion = \"3\"\n";
        assert_eq!(package_version(toml).as_deref(), Some("0.1.10"));
        assert_eq!(app_version().unwrap().split('.').count(), 3);
    }

    #[test]
    fn version_json_keeps_the_old_shape() {
        assert_eq!(version_json("0.1.10", "ab", "Cloudroom64Setup.exe", &[]), "{\n  \"version\": \"0.1.10\",\n  \"sha256\": \"ab\",\n  \"url\": \"downloads/Cloudroom64Setup.exe\"\n}\n");
        let mac: serde_json::Value = serde_json::from_str(&version_json("0.1.10", "ab", "Cloudroom.app.tar.gz", &[("dmg", quoted("downloads/Cloudroom.dmg"))])).unwrap();
        assert_eq!(mac["url"], "downloads/Cloudroom.app.tar.gz");
        assert_eq!(mac["dmg"], "downloads/Cloudroom.dmg");
    }

    /// installer/src/payload.rs의 locate와 extract가 하는 대로 끝에서부터 읽어 본다.
    #[test]
    fn setup_file_reads_back_the_way_the_installer_reads_it() {
        let stub = b"MZ-stub-bytes".to_vec();
        let app: Vec<u8> = (0..200_000u32).flat_map(|n| (n % 251).to_le_bytes()).collect();
        let setup = setup_bytes(&stub, &app, "0.1.10").unwrap();
        let total = setup.len();
        assert_eq!(&setup[total - 8..], MAGIC);
        let json_len = u32::from_le_bytes(setup[total - 12..total - 8].try_into().unwrap()) as usize;
        let json_start = total - 12 - json_len;
        let meta: serde_json::Value = serde_json::from_slice(&setup[json_start..total - 12]).unwrap();
        assert_eq!(meta["version"], "0.1.10");
        assert_eq!(meta["raw_len"], app.len());
        assert_eq!(meta["sha256"], sha256_hex(&app));
        let payload_len = meta["payload_len"].as_u64().unwrap() as usize;
        let offset = json_start - payload_len;
        assert_eq!(&setup[..offset], &stub[..]);
        let mut unpacked = Vec::new();
        brotli_decompressor::Decompressor::new(&setup[offset..json_start], 256 * 1024).read_to_end(&mut unpacked).unwrap();
        assert_eq!(unpacked, app);
    }

    #[test]
    fn macos_signing_uses_the_hardened_runtime_only_with_an_identity() {
        assert_eq!(sign_args(None), ["--force", "--deep", "--sign", "-"]);
        let signed = sign_args(Some("Developer ID Application: A"));
        assert!(signed.windows(2).any(|pair| pair == ["--options", "runtime"]) && signed.ends_with(&["--sign", "Developer ID Application: A"]));
    }

    #[test]
    fn plist_names_the_bundle_like_the_old_client() {
        let plist = info_plist("0.1.10");
        for expected in ["<string>com.cloudroom.desktop</string>", "<key>CFBundleExecutable</key><string>cloudroom</string>", "<key>CFBundleShortVersionString</key><string>0.1.10</string>"] {
            assert!(plist.contains(expected), "{expected}");
        }
    }
}
