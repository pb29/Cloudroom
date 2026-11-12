//! 빌드 폴더(target)에서 **확실히 더 쓰이지 않는 파일만** 지운다. 빌드 시간에 영향을 주는 파일은 건드리지 않는다.
//!
//!   cargo run -q -p cloudroom-clean              지운다
//!   cargo run -q -p cloudroom-clean -- --dry-run  지우지 않고 무엇을 지울지만 보여 준다
//!   cargo run -q -p cloudroom-clean -- --quiet    지운 것이 없으면 아무것도 출력하지 않는다
//!
//! 지우는 기준은 "지금의 어떤 빌드도 다시 쓸 수 없다"가 증명되는 경우뿐이다.
//!  1. deps의 빌드 결과 중 크레이트 버전이 Cargo.lock에 없는 것 (의존성을 올리거나 내린 뒤에 남은 옛 버전).
//!  2. deps의 빌드 결과 중 작업공간 소스 파일이 사라진 것 (없어지거나 이름이 바뀐 크레이트, 예제, 시험).
//!  3. incremental의 폴더 중 이름이 가리키는 크레이트나 대상이 더 이상 없는 것.
//! 같은 크레이트가 기능이나 프로필이 달라 여러 벌 있는 것은 어느 쪽이 쓰이는지 알 수 없으므로 지우지 않는다.
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// 지울 것 하나. 크기는 지운 뒤 얼마나 줄었는지 알리는 데 쓴다.
struct Item {
    path: PathBuf,
    bytes: u64,
    why: String,
}

fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if meta.is_file() || meta.file_type().is_symlink() {
        return meta.len();
    }
    fs::read_dir(path).map(|entries| entries.flatten().map(|entry| dir_size(&entry.path())).sum()).unwrap_or(0)
}

/// Cargo.lock에서 "이름-버전" 모음과 크레이트 이름(밑줄 표기) 모음을 읽는다.
pub fn read_lock(text: &str) -> (HashSet<String>, HashSet<String>) {
    let (mut versions, mut names) = (HashSet::new(), HashSet::new());
    let mut name: Option<String> = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("name = \"") {
            name = value.strip_suffix('"').map(str::to_owned);
        } else if let Some(value) = line.strip_prefix("version = \"") {
            if let (Some(name), Some(version)) = (name.as_ref(), value.strip_suffix('"')) {
                versions.insert(format!("{name}-{version}"));
                names.insert(name.replace('-', "_"));
            }
        }
    }
    (versions, names)
}

/// 빌드 결과 파일 이름에서 (단위 이름, 해시)를 뽑는다. 예: libserde-0123456789abcdef.rlib -> ("serde", "0123456789abcdef")
pub fn unit_of(file_name: &str) -> Option<(String, String)> {
    let stem = file_name.split('.').next()?;
    let (name, hash) = stem.rsplit_once('-')?;
    if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let name = name.strip_prefix("lib").filter(|rest| !rest.is_empty()).unwrap_or(name);
    Some((name.to_owned(), hash.to_owned()))
}

/// 의존 정보(.d)에서 레지스트리 크레이트의 "이름-버전" 폴더를 찾는다.
pub fn registry_component(dep_info: &str) -> Option<String> {
    let normalized = dep_info.replace('\\', "/");
    let at = normalized.find("registry/src/")?;
    let rest = &normalized[at + "registry/src/".len()..];
    let mut parts = rest.split('/');
    parts.next()?; // index.crates.io-... 같은 레지스트리 폴더
    let component = parts.next()?;
    (!component.is_empty()).then(|| component.to_owned())
}

/// 의존 정보(.d)에서 첫 소스 파일 경로(.rs)를 찾는다. 빌드 폴더 안의 생성 파일은 건너뛴다.
pub fn first_source(dep_info: &str, target_dir: &Path) -> Option<PathBuf> {
    let target = target_dir.to_string_lossy().replace('\\', "/");
    for token in dep_info.split_whitespace() {
        let token = token.trim_end_matches(':');
        if !token.ends_with(".rs") {
            continue;
        }
        let normalized = token.replace('\\', "/");
        if normalized.starts_with(&target) || normalized.contains("/target/") {
            continue;
        }
        return Some(PathBuf::from(token));
    }
    None
}

/// 프로필 폴더(예: target/debug, target/x86_64-pc-windows-msvc/dist)를 모두 찾는다.
fn profile_dirs(target: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(target) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.join("deps").is_dir() && path.join(".fingerprint").is_dir() {
            found.push(path);
        } else if let Ok(inner) = fs::read_dir(&path) {
            for sub in inner.flatten() {
                let sub = sub.path();
                if sub.join("deps").is_dir() && sub.join(".fingerprint").is_dir() {
                    found.push(sub);
                }
            }
        }
    }
    found
}

/// deps 안에서 지울 단위를 모은다.
fn stale_units(profile: &Path, target: &Path, lock_versions: &HashSet<String>) -> Vec<Item> {
    let deps = profile.join("deps");
    let mut files_by_unit: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut dep_infos: Vec<(String, PathBuf)> = Vec::new();
    let Ok(entries) = fs::read_dir(&deps) else { return Vec::new() };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((unit, hash)) = unit_of(&name) else { continue };
        let key = format!("{unit}-{hash}");
        if name.ends_with(".d") {
            dep_infos.push((key.clone(), entry.path()));
        }
        files_by_unit.entry(key).or_default().push(entry.path());
    }
    let mut stale = Vec::new();
    for (key, dep_path) in dep_infos {
        let Ok(text) = fs::read_to_string(&dep_path) else { continue };
        let why = if let Some(component) = registry_component(&text) {
            (!lock_versions.contains(&component)).then(|| format!("{component}는 Cargo.lock에 없다"))
        } else {
            first_source(&text, target).filter(|source| !source.exists()).map(|source| format!("소스가 없다: {}", source.display()))
        };
        let Some(why) = why else { continue };
        let hash = key.rsplit('-').next().unwrap_or_default().to_owned();
        let mut paths = files_by_unit.remove(&key).unwrap_or_default();
        // 같은 해시의 fingerprint 폴더(이름은 하이픈 표기일 수 있다)도 함께 지운다.
        if let Ok(entries) = fs::read_dir(profile.join(".fingerprint")) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().ends_with(&format!("-{hash}")) {
                    paths.push(entry.path());
                }
            }
        }
        let bytes = paths.iter().map(|path| dir_size(path)).sum();
        stale.push(Item { path: deps.join(&key), bytes, why });
        for path in paths {
            stale.push(Item { path, bytes: 0, why: String::new() });
        }
    }
    stale
}

/// incremental에서 이름이 가리키는 크레이트나 대상이 없는 폴더를 모은다.
fn stale_incremental(profile: &Path, known: &HashSet<String>) -> Vec<Item> {
    let mut stale = Vec::new();
    let Ok(entries) = fs::read_dir(profile.join("incremental")) else { return stale };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((krate, _)) = name.rsplit_once('-') else { continue };
        if known.contains(krate) || krate.starts_with("build_script_") {
            continue;
        }
        stale.push(Item { bytes: dir_size(&entry.path()), path: entry.path(), why: format!("`{krate}` 크레이트나 대상이 더 없다") });
    }
    stale
}

fn workspace() -> Result<(PathBuf, PathBuf, HashSet<String>), String> {
    let output = Command::new("cargo").args(["metadata", "--format-version", "1", "--no-deps"]).output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let root = PathBuf::from(meta["workspace_root"].as_str().ok_or("workspace_root")?);
    let target = PathBuf::from(meta["target_directory"].as_str().ok_or("target_directory")?);
    let mut targets = HashSet::new();
    for package in meta["packages"].as_array().into_iter().flatten() {
        for t in package["targets"].as_array().into_iter().flatten() {
            if let Some(name) = t["name"].as_str() {
                targets.insert(name.replace('-', "_"));
            }
        }
    }
    Ok((root, target, targets))
}

fn mib(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1_048_576.0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dry_run, quiet) = (args.iter().any(|a| a == "--dry-run"), args.iter().any(|a| a == "--quiet"));
    let (root, target, targets) = match workspace() {
        Ok(found) => found,
        Err(error) => {
            eprintln!("cloudroom-clean: {error}");
            std::process::exit(1);
        }
    };
    let Ok(lock_text) = fs::read_to_string(root.join("Cargo.lock")) else {
        eprintln!("cloudroom-clean: Cargo.lock을 읽지 못해 아무것도 지우지 않았습니다.");
        std::process::exit(1);
    };
    let (versions, names) = read_lock(&lock_text);
    // Cargo.lock이 비었거나 읽은 것이 이상하면 모든 것이 쓸모없어 보일 수 있으므로 지우지 않는다.
    if versions.len() < 10 {
        eprintln!("cloudroom-clean: Cargo.lock에서 읽은 크레이트가 너무 적어 아무것도 지우지 않았습니다.");
        std::process::exit(1);
    }
    let mut known = names;
    known.extend(targets);
    let mut removed = 0u64;
    let mut count = 0usize;
    for profile in profile_dirs(&target) {
        let mut items = stale_units(&profile, &target, &versions);
        items.extend(stale_incremental(&profile, &known));
        for item in items {
            if !item.why.is_empty() {
                count += 1;
                removed += item.bytes;
                if !quiet || dry_run {
                    println!("{} {} ({}): {}", if dry_run { "지울 것:" } else { "지움:" }, item.path.display(), mib(item.bytes), item.why);
                }
            }
            if !dry_run {
                let _ = if item.path.is_dir() { fs::remove_dir_all(&item.path) } else { fs::remove_file(&item.path) };
            }
        }
    }
    if count == 0 {
        if !quiet {
            println!("정리할 것이 없습니다. (Cargo.lock에 없는 옛 버전, 소스가 사라진 단위, 주인 없는 incremental 폴더가 없습니다)");
        }
    } else {
        println!("{}{}개, {}", if dry_run { "지울 수 있는 것 " } else { "정리한 것 " }, count, mib(removed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudroom-clean-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lock_gives_name_version_pairs_and_names() {
        let (versions, names) = read_lock("[[package]]\nname = \"serde\"\nversion = \"1.0.228\"\n\n[[package]]\nname = \"gpui-kit\"\nversion = \"0.9.0\"\n");
        assert!(versions.contains("serde-1.0.228") && versions.contains("gpui-kit-0.9.0"));
        assert!(names.contains("gpui_kit"));
    }

    #[test]
    fn unit_names_are_read_from_build_outputs() {
        assert_eq!(unit_of("libserde-0123456789abcdef.rlib"), Some(("serde".into(), "0123456789abcdef".into())));
        assert_eq!(unit_of("gpui_base-0123456789abcdef.d"), Some(("gpui_base".into(), "0123456789abcdef".into())));
        assert_eq!(unit_of("host-0123456789abcdef.pdb"), Some(("host".into(), "0123456789abcdef".into())));
        assert_eq!(unit_of("cloudroom_app.pdb"), None);
        assert_eq!(unit_of("libx-short.rlib"), None);
    }

    #[test]
    fn registry_folder_is_found_with_either_slash() {
        let unix = "deps/x.rmeta: /home/u/.cargo/registry/src/index.crates.io-1949/serde-1.0.228/src/lib.rs";
        let windows = r"deps\x.rmeta: C:\Users\u\.cargo\registry\src\index.crates.io-1949\serde-1.0.228\src\lib.rs";
        assert_eq!(registry_component(unix).as_deref(), Some("serde-1.0.228"));
        assert_eq!(registry_component(windows).as_deref(), Some("serde-1.0.228"));
        assert_eq!(registry_component("deps/x.rmeta: src/lib.rs"), None);
    }

    /// 가짜 profile 폴더를 만들어, 지울 것만 지워지는지 본다.
    #[test]
    fn only_units_that_nothing_can_use_are_removed() {
        let root = scratch("units");
        let target = root.join("target");
        let profile = target.join("debug");
        let deps = profile.join("deps");
        fs::create_dir_all(&deps).unwrap();
        fs::create_dir_all(profile.join(".fingerprint").join("old-crate-aaaaaaaaaaaaaaaa")).unwrap();
        let live_source = root.join("lib.rs");
        fs::write(&live_source, "").unwrap();
        let reg = "C:/Users/u/.cargo/registry/src/index.crates.io-1949";
        let unit = |name: &str, hash: &str, dep: String| {
            fs::write(deps.join(format!("{name}-{hash}.d")), dep).unwrap();
            fs::write(deps.join(format!("lib{name}-{hash}.rlib")), vec![0u8; 1000]).unwrap();
        };
        unit("serde", "1111111111111111", format!("x: {reg}/serde-1.0.228/src/lib.rs"));
        unit("old_crate", "aaaaaaaaaaaaaaaa", format!("x: {reg}/old-crate-0.1.0/src/lib.rs"));
        unit("mine", "2222222222222222", format!("x: {}", live_source.display()));
        unit("gone", "3333333333333333", format!("x: {}", root.join("removed/src/lib.rs").display()));
        let versions: HashSet<String> = ["serde-1.0.228".to_owned()].into();
        for item in stale_units(&profile, &target, &versions) {
            let _ = if item.path.is_dir() { fs::remove_dir_all(&item.path) } else { fs::remove_file(&item.path) };
        }
        let left: HashSet<String> = fs::read_dir(&deps).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(left.contains("libserde-1111111111111111.rlib"), "버전이 Cargo.lock에 있는 것은 남아야 한다");
        assert!(left.contains("libmine-2222222222222222.rlib"), "소스가 있는 작업공간 크레이트는 남아야 한다");
        assert!(!left.iter().any(|n| n.contains("old_crate")), "Cargo.lock에 없는 버전은 지워져야 한다");
        assert!(!left.iter().any(|n| n.contains("gone")), "소스가 사라진 단위는 지워져야 한다");
        assert!(!profile.join(".fingerprint").join("old-crate-aaaaaaaaaaaaaaaa").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn two_variants_of_the_same_live_crate_are_both_kept() {
        let root = scratch("variants");
        let target = root.join("target");
        let profile = target.join("debug");
        let deps = profile.join("deps");
        fs::create_dir_all(&deps).unwrap();
        fs::create_dir_all(profile.join(".fingerprint")).unwrap();
        for hash in ["1111111111111111", "2222222222222222"] {
            fs::write(deps.join(format!("tokio-{hash}.d")), "x: C:/u/.cargo/registry/src/index.crates.io-1949/tokio-1.0.0/src/lib.rs").unwrap();
            fs::write(deps.join(format!("libtokio-{hash}.rlib")), "x").unwrap();
        }
        let versions: HashSet<String> = ["tokio-1.0.0".to_owned()].into();
        assert!(stale_units(&profile, &target, &versions).is_empty(), "기능이 달라 여러 벌인 것은 어느 쪽이 쓰이는지 모르므로 지우면 안 된다");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn incremental_keeps_known_targets_and_build_scripts() {
        let root = scratch("incr");
        let profile = root.join("debug");
        for name in ["cloudroom_core-abc", "host-def", "build_script_build-123", "removed_example-456"] {
            fs::create_dir_all(profile.join("incremental").join(name)).unwrap();
        }
        let known: HashSet<String> = ["cloudroom_core".to_owned(), "host".to_owned()].into();
        let stale = stale_incremental(&profile, &known);
        assert_eq!(stale.len(), 1);
        assert!(stale[0].path.ends_with("removed_example-456"));
        let _ = fs::remove_dir_all(&root);
    }
}
