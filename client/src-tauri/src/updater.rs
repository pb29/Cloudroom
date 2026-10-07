use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::{Path, PathBuf}, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub sha256: String,
    pub url: String,
}

#[derive(Deserialize)]
struct RemoteVersion {
    version: String,
    sha256: String,
    url: String,
}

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

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub async fn check(server_url: &str, current: &str) -> Result<Option<UpdateInfo>, String> {
    let base = base_url(server_url)?;
    let endpoint = base.join("api/version").map_err(|_| "invalid_server_url".to_owned())?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).build().map_err(|e| e.to_string())?;
    let response = client.get(endpoint).send().await.map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("http_{}", response.status().as_u16()));
    }
    let remote: RemoteVersion = response.json().await.map_err(|e| e.to_string())?;
    if !valid_sha256(&remote.sha256) {
        return Err("invalid_sha256".into());
    }
    if !is_newer(&remote.version, current) {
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
    std::env::temp_dir().join("Cloudroom-update")
}

pub fn staging_path(url: &str) -> Result<PathBuf, String> {
    let directory = staging_directory();
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let name = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.path_segments().and_then(|mut segments| segments.next_back().map(str::to_owned)))
        .map(|segment| segment.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect::<String>())
        .filter(|segment| segment.to_ascii_lowercase().ends_with(".exe"))
        .unwrap_or_else(|| "Cloudroom-setup.exe".to_owned());
    Ok(directory.join(name))
}

pub fn run_installer(installer: &Path) -> Result<(), String> {
    std::process::Command::new(installer)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("installer_failed: {e}"))
}

pub fn startup_housekeeping() {
    let _ = fs::remove_dir_all(staging_directory());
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
    fn staging_name_comes_from_url() {
        let path = staging_path("https://example.com/downloads/Cloudroom_0.0.4_x64-setup.exe").unwrap();
        assert_eq!(path.file_name().unwrap(), "Cloudroom_0.0.4_x64-setup.exe");
        let fallback = staging_path("https://example.com/downloads/payload").unwrap();
        assert_eq!(fallback.file_name().unwrap(), "Cloudroom-setup.exe");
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
