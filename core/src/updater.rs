use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::{Path, PathBuf}, process::Command, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub sha256: String,
    pub url: String,
}

/// 서버의 버전 정보. Linux에는 .deb와 .rpm도 있다.
#[derive(Deserialize)]
struct Remote {
    version: String,
    sha256: String,
    url: String,
    deb: Option<RemoteFile>,
    rpm: Option<RemoteFile>,
}

#[derive(Deserialize)]
struct RemoteFile {
    sha256: String,
    url: String,
}

impl Remote {
    /// 이 앱이 설치된 방식에 맞는 파일. 서버에 그 종류가 없으면 None.
    fn pick(self, package: Option<Package>) -> Option<UpdateInfo> {
        let file = match package {
            None => RemoteFile { sha256: self.sha256, url: self.url },
            Some(Package::Deb) => self.deb?,
            Some(Package::Rpm) => self.rpm?,
        };
        Some(UpdateInfo { version: self.version, sha256: file.sha256, url: file.url })
    }
}

/// 앱을 설치한 Linux 패키지의 종류.
#[derive(Clone, Copy)]
enum Package { Deb, Rpm }

/// .deb나 .rpm으로 설치한 앱인지. install.sh로 설치한 앱과 다른 운영체제에서는 None.
fn installed_package() -> Option<Package> {
    // 실행 중에 파일이 바뀌면 이름이 "cloudroom (deleted)"가 되므로 폴더만 본다.
    let packaged = cfg!(target_os = "linux") && std::env::current_exe().is_ok_and(|exe| exe.parent() == Some(Path::new("/usr/bin")));
    packaged.then(|| if Path::new("/var/lib/dpkg/info/cloudroom.list").exists() { Package::Deb } else { Package::Rpm })
}

/// 업데이트할 때 관리자 암호를 물어야 하는지.
pub fn asks_password() -> bool {
    installed_package().is_some()
}

// Windows는 client-version.json, macOS는 client-version-mac.json, Linux는 client-version-linux.json을 받는다.
const VERSION_ENDPOINT: &str = if cfg!(windows) { "api/version" } else if cfg!(target_os = "macos") { "api/version-mac" } else { "api/version-linux" };

pub fn base_url(server_url: &str) -> Result<reqwest::Url, String> {
    let address = server_url.trim();
    let address = if address.contains("://") {
        address.to_owned()
    } else if address.starts_with("localhost") || address.starts_with("127.0.0.1") || address.starts_with("[::1]") {
        format!("http://{address}")
    } else {
        format!("https://{address}")
    };
    let mut base = reqwest::Url::parse(&address).map_err(|_| "invalid_server_url".to_owned())?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err("invalid_server_url".into());
    }
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    Ok(base)
}

fn version_parts(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect()
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    let remote = version_parts(remote);
    let current = version_parts(current);
    let length = remote.len().max(current.len());
    for index in 0..length {
        let left = remote.get(index).copied().unwrap_or(0);
        let right = current.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

/// 0.2.1까지 쓰던 Velopack이 설치한 자리에서 실행 중인지. (Windows는 `current` 폴더 옆, macOS는 번들 안에 업데이트 도구가 있다)
fn installed_by_velopack() -> bool {
    std::env::current_exe().is_ok_and(|exe| in_velopack_layout(&exe))
}

fn in_velopack_layout(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else { return false };
    dir.join("UpdateMac").exists() || dir.ends_with("current") && dir.with_file_name("Update.exe").exists()
}

/// 옮겨 온 뒤 남은 Velopack 파일을 지운다. 설치 프로그램이 이미 지우지만, 그때 다른 프로그램이 붙잡고 있던 것까지 확실히 지운다.
fn remove_velopack_files() {
    if installed_by_velopack() { return; }
    #[cfg(windows)]
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent).filter(|dir| dir.join("uninstall.exe").exists()) {
        let _ = fs::remove_file(dir.join("Update.exe"));
        let _ = fs::remove_dir_all(dir.join("current"));
        let _ = fs::remove_dir_all(dir.join("packages"));
    }
    #[cfg(target_os = "macos")]
    if let Some(dirs) = directories::BaseDirs::new() {
        let _ = fs::remove_dir_all(dirs.cache_dir().join("velopack/Cloudroom"));
    }
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub async fn check(server_url: &str, current: &str) -> Result<Option<UpdateInfo>, String> {
    let base = base_url(server_url)?;
    let endpoint = base.join(VERSION_ENDPOINT).map_err(|_| "invalid_server_url".to_owned())?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).build().map_err(|e| e.to_string())?;
    let response = client.get(endpoint).send().await.map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("http_{}", response.status().as_u16()));
    }
    let Some(remote) = response.json::<Remote>().await.map_err(|e| e.to_string())?.pick(installed_package()) else { return Ok(None) };
    if !valid_sha256(&remote.sha256) {
        return Err("invalid_sha256".into());
    }
    // Velopack으로 설치된 앱은 같은 버전이라도 새 설치 방식으로 한 번 다시 설치해 옮겨 온다.
    if !is_newer(&remote.version, current) && !(installed_by_velopack() && remote.version == current) {
        return Ok(None);
    }
    let url = base.join(remote.url.trim()).map_err(|_| "invalid_download_url".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("invalid_download_url".into());
    }
    Ok(Some(UpdateInfo { version: remote.version, sha256: remote.sha256.to_ascii_lowercase(), url: url.to_string() }))
}

pub async fn download(info: &UpdateInfo, destination: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    if !valid_sha256(&info.sha256) {
        return Err("invalid_sha256".into());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client.get(&info.url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("http_{}", response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(0);
    let mut file = fs::File::create(destination).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    let mut reported = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if received - reported >= 256 * 1024 {
            reported = received;
            progress(received, total);
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    progress(received, total.max(received));
    if received == 0 {
        return Err("empty_download".into());
    }
    if to_hex(&hasher.finalize()) != info.sha256.to_ascii_lowercase() {
        return Err("sha256_mismatch".into());
    }
    Ok(())
}

fn staging_directory() -> PathBuf {
    #[cfg(target_os = "linux")]
    if installed_package().is_some() && let Some(dirs) = directories::BaseDirs::new() { return dirs.cache_dir().join("Cloudroom-update"); }
    // install.sh로 설치한 앱은 실행 파일을 rename으로 바꾸므로 같은 파일 시스템인 프로그램 폴더 안에 받는다.
    #[cfg(target_os = "linux")]
    if let Ok(exe) = std::env::current_exe() { return exe.with_file_name(".update"); }
    std::env::temp_dir().join("Cloudroom-update")
}

#[cfg(windows)]
const PACKAGE_SUFFIX: &str = ".exe";
#[cfg(windows)]
const PACKAGE_FALLBACK: &str = "Cloudroom-setup.exe";
#[cfg(not(windows))]
const PACKAGE_SUFFIX: &str = ".tar.gz";
#[cfg(not(windows))]
const PACKAGE_FALLBACK: &str = "Cloudroom-update.tar.gz";

pub fn staging_path(url: &str) -> Result<PathBuf, String> {
    let directory = staging_directory();
    fs::create_dir_all(&directory).map_err(|e| if cfg!(target_os = "linux") { format!("프로그램 폴더에 쓸 수 없어 업데이트하지 못했습니다. ({}: {e})", directory.display()) } else { e.to_string() })?;
    let name = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.path_segments().and_then(|mut segments| segments.next_back().map(str::to_owned)))
        .map(|segment| segment.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect::<String>())
        .filter(|segment| segment.to_ascii_lowercase().ends_with(PACKAGE_SUFFIX))
        .unwrap_or_else(|| PACKAGE_FALLBACK.to_owned());
    Ok(directory.join(name))
}

#[cfg(windows)]
pub fn run_installer(installer: &Path) -> Result<(), String> {
    Command::new(installer)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("installer_failed: {e}"))
}

/// 받은 tar.gz를 풀고 그 폴더를 돌려준다.
#[cfg(not(windows))]
fn unpack(archive: &Path) -> Result<PathBuf, String> {
    let unpacked = staging_directory().join("unpacked");
    let _ = fs::remove_dir_all(&unpacked);
    fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let extracted = Command::new("/usr/bin/tar").arg("-xzf").arg(archive).arg("-C").arg(&unpacked).status().map_err(|e| format!("extract_failed: {e}"))?;
    if extracted.success() { Ok(unpacked) } else { Err("extract_failed".into()) }
}

/// 이 프로세스가 끝나면 셸 명령 `open`으로 새 앱을 연다.
#[cfg(not(windows))]
fn relaunch(open: &str) -> Result<(), String> {
    let script = format!("while kill -0 {} 2>/dev/null; do sleep 0.2; done; {open}", std::process::id());
    Command::new("/bin/sh").arg("-c").arg(script).spawn().map(|_| ()).map_err(|e| format!("relaunch_failed: {e}"))
}

// Linux: 받은 tar.gz의 실행 파일로 실행 중인 파일을 덮고(실행 중이어도 rename으로는 덮을 수 있다), 이 프로세스가 끝나면 새 앱을 연다.
#[cfg(target_os = "linux")]
pub fn run_installer(archive: &Path) -> Result<(), String> {
    if let Some(package) = installed_package() { return install_package(package, archive); }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // 개발 빌드(cloudroom-app)이거나, 실행 중에 파일이 바뀌어 경로가 "cloudroom (deleted)"인 경우를 거른다.
    if !exe.ends_with("cloudroom") {
        return Err("설치한 Cloudroom이 아니거나 이미 바뀌었습니다. Cloudroom을 다시 실행해 주세요.".into());
    }
    let fresh = unpack(archive)?.join("Cloudroom/cloudroom");
    // glibc가 오래되었거나 CPU가 달라 실행되지 않는 파일로는 바꾸지 않는다.
    if !Command::new(&fresh).arg("--update-check").status().is_ok_and(|status| status.success()) {
        return Err("새 버전을 이 컴퓨터에서 실행할 수 없어 업데이트하지 않았습니다.".into());
    }
    fs::rename(&fresh, &exe).map_err(|e| format!("install_failed: {e}"))?;
    relaunch(&format!("exec {}", shell_quote(&exe)))
}

/// 관리자 암호를 묻고 받은 패키지를 설치한 뒤, 이 프로세스가 끝나면 새 앱을 연다.
#[cfg(target_os = "linux")]
fn install_package(package: Package, file: &Path) -> Result<(), String> {
    let sha = to_hex(&Sha256::digest(fs::read(file).map_err(|e| e.to_string())?));
    let (name, install) = match package {
        Package::Deb => ("cloudroom.deb", r#"DEBIAN_FRONTEND=noninteractive apt-get install -y -o DPkg::Lock::Timeout=60 "$f""#),
        Package::Rpm => ("cloudroom.rpm", r#"if command -v dnf; then dnf install -y "$f"; elif command -v zypper; then zypper --non-interactive install --allow-unsigned-rpm "$f"; else rpm -U --replacepkgs "$f"; fi"#),
    };
    // 암호를 묻는 사이에 파일이 바뀌었을 수 있어, 관리자만 쓸 수 있는 폴더로 옮긴 뒤 해시를 다시 확인한다.
    let script = format!(r#"set -e; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT; f=$d/{name}; cp "$1" "$f"; echo "$2  $f" | sha256sum -c --quiet; {install}"#);
    let output = Command::new("pkexec").args(["sh", "-c", &script, "sh"]).arg(file).arg(sha).output().map_err(|e| format!("install_failed: {e}"))?;
    match output.status.code() {
        Some(0) => relaunch("exec /usr/bin/cloudroom"),
        Some(126) => Err("암호 입력을 취소해 업데이트하지 않았습니다.".into()),
        _ => Err(format!("install_failed: {}", String::from_utf8_lossy(&output.stderr).trim())),
    }
}

// macOS: 받은 .app.tar.gz를 풀어 실행 중인 .app 번들과 바꾸고, 이 프로세스가 끝나면 새 앱을 연다.
// 번들 폴더에 쓸 권한이 없으면(/Applications에 일반 사용자 계정 등) 관리자 암호를 물어 다시 시도한다.
#[cfg(target_os = "macos")]
pub fn run_installer(archive: &Path) -> Result<(), String> {
    let bundle = current_bundle()?;
    let fresh = fs::read_dir(unpack(archive)?)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app") && path.join("Contents").join("MacOS").is_dir())
        .ok_or("invalid_archive")?;
    let _ = Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&fresh).status();

    let old = bundle.with_extension("app.old");
    let (app, old, new) = (shell_quote(&bundle), shell_quote(&old), shell_quote(&fresh));
    let swap = format!("rm -rf {old} && mv {app} {old} && if mv {new} {app}; then rm -rf {old}; else mv {old} {app}; exit 1; fi");
    let swapped = Command::new("/bin/sh").arg("-c").arg(&swap).status().is_ok_and(|status| status.success());
    if !swapped {
        let script = format!("do shell script \"{}\" with administrator privileges", swap.replace('\\', "\\\\").replace('"', "\\\""));
        let elevated = Command::new("/usr/bin/osascript").arg("-e").arg(script).status().map_err(|e| format!("install_failed: {e}"))?;
        if !elevated.success() {
            return Err("install_failed".into());
        }
    }

    relaunch(&format!("open {app}"))
}

#[cfg(target_os = "macos")]
fn current_bundle() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = exe.ancestors().nth(3).filter(|path| path.extension().is_some_and(|ext| ext == "app")).ok_or("not_an_app_bundle")?;
    // 격리된 채로 실행하면 macOS가 앱을 읽기 전용 임시 위치(App Translocation)에서 연다. 거기서는 교체할 수 없다.
    if bundle.to_string_lossy().contains("/AppTranslocation/") || bundle.starts_with("/Volumes") {
        return Err("Cloudroom을 응용 프로그램 폴더로 옮긴 뒤 다시 실행해 주세요.".into());
    }
    Ok(bundle.to_path_buf())
}

#[cfg(not(windows))]
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

pub fn startup_housekeeping() {
    let _ = fs::remove_dir_all(staging_directory());
    remove_velopack_files();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.0.02", "0.0.1"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn packaged_apps_get_their_own_kind_of_file() {
        let remote = |text: &str| serde_json::from_str::<Remote>(text).unwrap();
        let old = r#"{"version":"1.0","sha256":"a","url":"x.tar.gz"}"#;
        let new = r#"{"version":"1.0","sha256":"a","url":"x.tar.gz","deb":{"sha256":"b","url":"x.deb"},"rpm":{"sha256":"c","url":"x.rpm"}}"#;
        let picked = |text, package| remote(text).pick(package).map(|info| (info.sha256, info.url));
        let pair = |sha: &str, url: &str| Some((sha.to_owned(), url.to_owned()));
        assert_eq!(picked(new, None), pair("a", "x.tar.gz"));
        assert_eq!(picked(new, Some(Package::Deb)), pair("b", "x.deb"));
        assert_eq!(picked(new, Some(Package::Rpm)), pair("c", "x.rpm"));
        assert_eq!(picked(old, None), pair("a", "x.tar.gz"));
        assert_eq!(picked(old, Some(Package::Deb)), None);
    }

    #[test]
    fn only_the_velopack_layout_is_moved_over() {
        let root = std::env::temp_dir().join(format!("cloudroom-layout-{}", std::process::id()));
        fs::create_dir_all(root.join("current")).unwrap();
        let (inside, outside) = (root.join("current/Cloudroom.exe"), root.join("Cloudroom.exe"));
        assert!(!in_velopack_layout(&inside));
        fs::write(root.join("Update.exe"), "x").unwrap();
        assert!(in_velopack_layout(&inside) && !in_velopack_layout(&outside));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(windows)]
    fn staging_name_comes_from_url() {
        let path = staging_path("https://example.com/downloads/Cloudroom_0.0.4_x64-setup.exe").unwrap();
        assert_eq!(path.file_name().unwrap(), "Cloudroom_0.0.4_x64-setup.exe");
        let fallback = staging_path("https://example.com/downloads/payload").unwrap();
        assert_eq!(fallback.file_name().unwrap(), "Cloudroom-setup.exe");
    }

    #[test]
    #[cfg(not(windows))]
    fn staging_name_comes_from_url() {
        let path = staging_path("https://example.com/downloads/Cloudroom.app.tar.gz").unwrap();
        assert_eq!(path.file_name().unwrap(), "Cloudroom.app.tar.gz");
        let fallback = staging_path("https://example.com/downloads/Cloudroom64Setup.exe").unwrap();
        assert_eq!(fallback.file_name().unwrap(), "Cloudroom-update.tar.gz");
    }

    #[tokio::test]
    async fn downloads_and_verifies() {
        use std::io::{Read, Write as _};
        let body = vec![7u8; 700_000];
        let expected = to_hex(&Sha256::digest(&body));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = body.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut stream = stream.unwrap();
                let mut buffer = [0u8; 2048];
                let n = stream.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..n]).to_string();
                if request.starts_with("GET /api/version") {
                    let json = format!("{{\"version\":\"9.0.0\",\"sha256\":\"{expected}\",\"url\":\"downloads/setup.exe\"}}");
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", json.len(), json);
                } else {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len());
                    let _ = stream.write_all(&served);
                }
            }
        });
        let server = format!("127.0.0.1:{port}");
        let info = check(&server, "0.1.0").await.unwrap().unwrap();
        assert_eq!(info.version, "9.0.0");
        let target = std::env::temp_dir().join(format!("dl-{port}.bin"));
        download(&info, &target, |_, _| {}).await.unwrap();
        assert_eq!(fs::read(&target).unwrap().len(), 700_000);
        let mut wrong = info.clone();
        wrong.sha256 = "0".repeat(64);
        assert_eq!(download(&wrong, &target, |_, _| {}).await.unwrap_err(), "sha256_mismatch");
        let _ = fs::remove_file(&target);
    }
}
