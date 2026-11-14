//! GPUI 클라이언트의 배포 파일을 만든다. 옛 Tauri 클라이언트의 Node 스크립트(make-mac-release, make-version, dev-build)를 대신한다.
//!
//!   cargo run -p cloudroom-package -- mac [--out 폴더] [--skip-build]
//!   cargo run -p cloudroom-package -- win [--out 폴더] [--skip-build] [--app exe] [--stub exe] [--no-delta]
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

/// 버전 JSON (client-version.json, client-version-mac.json). 키 순서와 들여쓰기는 옛 스크립트와 같다.
fn version_json(version: &str, sha256: &str, file: &str, dmg: Option<&str>) -> String {
    let mut text = format!("{{\n  \"version\": {},\n  \"sha256\": {},\n  \"url\": {}", quoted(version), quoted(sha256), quoted(&format!("downloads/{file}")));
    if let Some(dmg) = dmg {
        text.push_str(&format!(",\n  \"dmg\": {}", quoted(&format!("downloads/{dmg}"))));
    }
    text.push_str("\n}\n");
    text
}

fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// 설치 파일: [설치 프로그램 본체][압축한 앱][메타 JSON][메타 길이 u32][매직 8바이트].
fn setup_bytes(stub: &[u8], app: &[u8], version: &str, kind: &str) -> Result<Vec<u8>> {
    let mut packed = Vec::new();
    {
        // 품질 9, 창 크기 24. 품질 11은 24MB를 누르는 데 40초 이상(디버그 프로필에서는 수 분) 걸리는데 결과는 1.7%밖에 작지 않다.
        // (Velopack Setup.exe 안의 패키지는 이미 압축되어 있어 더 줄일 것이 거의 없다)
        println!("설치 파일 본체를 압축하는 중입니다...");
        let mut writer = brotli::CompressorWriter::new(&mut packed, 1 << 16, 9, 24);
        writer.write_all(app).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    let meta = serde_json::json!({ "version": version, "raw_len": app.len(), "sha256": sha256_hex(app), "payload_len": packed.len(), "kind": kind }).to_string();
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
    /// Windows: 변경분(delta) 없이 전체 패키지만 만든다. 실행 파일 이름이 바뀌는 버전(예: cloudroom.exe에서 Cloudroom.exe)을 올릴 때 쓴다.
    /// 변경분은 파일을 이름으로 맞춰 고치는데, 이름이 대소문자만 다르면 새 파일이 만들어지지 않고 옛 파일만 지워질 수 있다.
    no_delta: bool,
    app: Option<PathBuf>,
    stub: Option<PathBuf>,
}

fn options(args: &[String]) -> Result<Options> {
    // 따로 정하지 않으면 release 폴더에 둔다.
    let out = std::env::var_os("CLOUDROOM_RELEASE_DIR").map(PathBuf::from).unwrap_or_else(|| root().join("release"));
    let mut options = Options { out, skip_build: false, no_delta: false, app: None, stub: None };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().map(PathBuf::from).ok_or_else(|| format!("{name} 뒤에 경로가 필요합니다."));
        match arg.as_str() {
            "--out" => options.out = value("--out")?,
            "--app" => options.app = Some(value("--app")?),
            "--stub" => options.stub = Some(value("--stub")?),
            "--skip-build" => options.skip_build = true,
            "--no-delta" => options.no_delta = true,
            other => return Err(format!("모르는 옵션: {other}")),
        }
    }
    Ok(options)
}

/// macOS 서명에 쓰는 값. 모두 없으면 서명 없이(ad-hoc) 묶는다.
struct SigningIdentities {
    app: Option<String>,
    install: Option<String>,
    notary_profile: Option<String>,
}

/// macOS용 `vpk pack`의 인자. `.app` 폴더를 그대로 넣으면 Velopack이 번들을 그대로 복사한다.
fn vpk_pack_args(version: &str, app: &Path, out: &Path, identities: &SigningIdentities) -> Vec<String> {
    let mut args = vec![
        "pack".to_owned(), "-u".into(), APP_NAME.into(), "-v".into(), version.into(),
        "-p".into(), app.to_string_lossy().into_owned(), "-o".into(), out.to_string_lossy().into_owned(),
        "--packTitle".into(), APP_NAME.into(),
    ];
    if let Some(identity) = identities.app.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--signAppIdentity".to_owned(), identity.to_owned()]);
    }
    if let Some(identity) = identities.install.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--signInstallIdentity".to_owned(), identity.to_owned()]);
    }
    if let Some(profile) = identities.notary_profile.as_deref().filter(|value| !value.is_empty()) {
        args.extend(["--notaryProfile".to_owned(), profile.to_owned()]);
    }
    args
}

/// vpk가 만든 폴더에서 Portable.zip을 찾는다.
fn find_portable_zip(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.filter_map(std::result::Result::ok).map(|entry| entry.path()).find(|path| {
        path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with("Portable.zip"))
    })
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
    // 서명 인증서 없이 ad-hoc 서명만 한다. 공증은 하지 않는다. (CLOUDROOM_SIGN_APP_IDENTITY 등을 주면 아래 vpk가 정식으로 서명한다)
    run(Command::new("codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app))?;

    fs::create_dir_all(&options.out).map_err(io)?;
    // Velopack 패키지를 만들고, 그 안의 .app(업데이트 도구가 들어 있는 번들)을 이후 DMG와 자동 업데이트 묶음에 쓴다.
    // 옛 업데이터(.app.tar.gz를 받아 번들을 통째로 바꿈)가 이 번들로 교체하면 그 앱은 그때부터 Velopack으로 업데이트한다.
    let velopack = options.out.join("velopack");
    if let Some(feed) = std::env::var("CLOUDROOM_VELOPACK_FEED").ok().filter(|feed| !feed.trim().is_empty()) {
        let downloaded = Command::new("vpk").current_dir(root()).args(["download", "http", "--url", feed.trim(), "-o"]).arg(&velopack).status();
        if !matches!(downloaded, Ok(status) if status.success()) {
            println!("이전 릴리스를 내려받지 못했습니다. 변경분(delta) 없이 전체 패키지만 만듭니다: {feed}");
        }
    }
    if velopack.join(format!("{APP_NAME}-{version}-osx-full.nupkg")).exists() {
        println!("same version again: replacing {}", velopack.display());
        fs::remove_dir_all(&velopack).map_err(io)?;
    }
    let identities = SigningIdentities {
        app: std::env::var("CLOUDROOM_SIGN_APP_IDENTITY").ok(),
        install: std::env::var("CLOUDROOM_SIGN_INSTALL_IDENTITY").ok(),
        notary_profile: std::env::var("CLOUDROOM_NOTARY_PROFILE").ok(),
    };
    run(Command::new("vpk").current_dir(root()).args(vpk_pack_args(&version, &app, &velopack, &identities)))?;
    let portable = find_portable_zip(&velopack).ok_or("vpk가 만든 Portable.zip을 찾지 못했습니다.")?;
    let unpacked = stage.join("velopack-app");
    let _ = fs::remove_dir_all(&unpacked);
    fs::create_dir_all(&unpacked).map_err(io)?;
    run(Command::new("ditto").args(["-x", "-k"]).arg(&portable).arg(&unpacked))?;
    let app = fs::read_dir(&unpacked)
        .map_err(io)?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or("Portable.zip 안에서 .app을 찾지 못했습니다.")?;
    if identities.app.is_none() {
        // vpk가 번들에 파일을 더했으므로 ad-hoc 서명을 다시 한다.
        run(Command::new("codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app))?;
    }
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
    // Velopack이 만든 번들(위의 `app`)을 담는다.
    let bundle_dir = app.parent().ok_or("번들 위치를 알 수 없습니다.")?;
    let bundle_name = app.file_name().ok_or("번들 이름을 알 수 없습니다.")?;
    run(Command::new("tar").env("COPYFILE_DISABLE", "1").arg("-czf").arg(&archive).arg("-C").arg(bundle_dir).arg(bundle_name))?;
    let archive_sha = sha256_hex(&fs::read(&archive).map_err(io)?);
    fs::write(options.out.join("client-version-mac.json"), version_json(&version, &archive_sha, &archive_name, Some(&dmg_name))).map_err(io)?;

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
    // 앱을 Velopack 패키지로 묶고, 그 Setup.exe를 설치 파일에 넣는다. 옛 업데이터가 받는 파일은 여전히 이 Cloudroom64Setup.exe 하나이다.
    // 패키지(.nupkg), releases.win.json, RELEASES는 Velopack 업데이트용으로 `velopack` 폴더에 남는다.
    let stage = options.out.join("velopack-stage");
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(io)?;
    fs::copy(&app_path, stage.join("Cloudroom.exe")).map_err(|e| format!("{}: {e}", app_path.display()))?;
    let velopack = options.out.join("velopack");
    // 변경분(delta)은 이전 버전의 full.nupkg가 있어야 만들어진다. 서버의 피드 주소(CLOUDROOM_VELOPACK_FEED, 예: https://서버/downloads/velopack/)를
    // 주면 묶기 전에 서버에 올라가 있는 릴리스를 먼저 내려받는다. 처음 올리는 경우처럼 받을 것이 없으면 건너뛴다.
    if let Some(feed) = std::env::var("CLOUDROOM_VELOPACK_FEED").ok().filter(|feed| !feed.trim().is_empty()) {
        let downloaded = Command::new("vpk").current_dir(root()).args(["download", "http", "--url", feed.trim(), "-o"]).arg(&velopack).status();
        match downloaded {
            Ok(status) if status.success() => {}
            _ => println!("이전 릴리스를 내려받지 못했습니다. 변경분(delta) 없이 전체 패키지만 만듭니다: {feed}"),
        }
    }
    // vpk는 같은 버전을 다시 묶지 않는다. 같은 버전을 다시 만드는 경우(시험 빌드)에는 이전 묶음을 지우고 새로 만든다.
    // 버전을 올려 만들 때는 이전 패키지가 남아 있어야 vpk가 변경분(delta)을 만들 수 있으므로 지우지 않는다.
    if velopack.join(format!("Cloudroom-{version}-full.nupkg")).exists() {
        println!("same version again: replacing {}", velopack.display());
        fs::remove_dir_all(&velopack).map_err(io)?;
    }
    let mut pack = Command::new("vpk");
    pack.current_dir(root()).args(["pack", "-u", "Cloudroom", "-v", &version, "-e", "Cloudroom.exe", "--packTitle", "Cloudroom", "--shortcuts", "Desktop,StartMenuRoot", "-p"]).arg(&stage).arg("-o").arg(&velopack);
    if options.no_delta {
        pack.args(["--delta", "None"]);
    }
    run(&mut pack)?;
    let _ = fs::remove_dir_all(&stage);
    let velopack_setup = velopack.join("Cloudroom-win-Setup.exe");
    let setup = setup_bytes(&read(&stub_path)?, &read(&velopack_setup)?, &version, "velopack")?;
    let name = "Cloudroom64Setup.exe";
    fs::write(options.out.join(name), &setup).map_err(io)?;
    let sha = sha256_hex(&setup);
    fs::write(options.out.join("client-version.json"), version_json(&version, &sha, name, None)).map_err(io)?;
    println!("version : {version}");
    println!("setup   : {name}");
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
        Some("dev") => dev(),
        _ => Err("쓰는 법: cloudroom-package <mac|win|dev> [--out 폴더] [--skip-build] [--app 파일] [--stub 파일] [--no-delta]".to_owned()),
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
        assert_eq!(version_json("0.1.10", "ab", "Cloudroom64Setup.exe", None), "{\n  \"version\": \"0.1.10\",\n  \"sha256\": \"ab\",\n  \"url\": \"downloads/Cloudroom64Setup.exe\"\n}\n");
        let mac: serde_json::Value = serde_json::from_str(&version_json("0.1.10", "ab", "Cloudroom.app.tar.gz", Some("Cloudroom.dmg"))).unwrap();
        assert_eq!(mac["url"], "downloads/Cloudroom.app.tar.gz");
        assert_eq!(mac["dmg"], "downloads/Cloudroom.dmg");
    }

    /// installer/src/payload.rs의 locate와 extract가 하는 대로 끝에서부터 읽어 본다.
    #[test]
    fn setup_file_reads_back_the_way_the_installer_reads_it() {
        let stub = b"MZ-stub-bytes".to_vec();
        let app: Vec<u8> = (0..200_000u32).flat_map(|n| (n % 251).to_le_bytes()).collect();
        let setup = setup_bytes(&stub, &app, "0.1.10", "velopack").unwrap();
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
    fn the_macos_vpk_command_packs_the_app_bundle_and_adds_signing_only_when_given() {
        let none = SigningIdentities { app: None, install: None, notary_profile: None };
        let args = vpk_pack_args("0.2.0", Path::new("/x/Cloudroom.app"), Path::new("/out/velopack"), &none);
        assert_eq!(&args[..5], ["pack", "-u", "Cloudroom", "-v", "0.2.0"]);
        assert!(args.windows(2).any(|pair| pair == ["-p", "/x/Cloudroom.app"]));
        assert!(!args.iter().any(|arg| arg.starts_with("--sign") || arg == "--notaryProfile"));
        let signed = SigningIdentities { app: Some("Developer ID Application: A".into()), install: Some("Developer ID Installer: A".into()), notary_profile: Some("cr".into()) };
        let args = vpk_pack_args("0.2.0", Path::new("/x/Cloudroom.app"), Path::new("/out"), &signed);
        for expected in [["--signAppIdentity", "Developer ID Application: A"], ["--signInstallIdentity", "Developer ID Installer: A"], ["--notaryProfile", "cr"]] {
            assert!(args.windows(2).any(|pair| pair == expected), "{expected:?}");
        }
    }

    #[test]
    fn the_portable_zip_is_found_by_its_name() {
        let dir = std::env::temp_dir().join(format!("cloudroom-portable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cloudroom-osx-Portable.zip"), "z").unwrap();
        fs::write(dir.join("Cloudroom-0.2.0-osx-full.nupkg"), "n").unwrap();
        assert_eq!(find_portable_zip(&dir).unwrap().file_name().unwrap(), "Cloudroom-osx-Portable.zip");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plist_names_the_bundle_like_the_old_client() {
        let plist = info_plist("0.1.10");
        for expected in ["<string>com.cloudroom.desktop</string>", "<key>CFBundleExecutable</key><string>cloudroom</string>", "<key>CFBundleShortVersionString</key><string>0.1.10</string>"] {
            assert!(plist.contains(expected), "{expected}");
        }
    }
}
