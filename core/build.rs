use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    // 업데이트가 비교하는 버전은 앱의 버전이다. core의 버전과 다르면 같은 버전을 끝없이 다시 받게 되므로 app/Cargo.toml에서 읽는다.
    println!("cargo:rerun-if-changed=../app/Cargo.toml");
    let manifest = std::fs::read_to_string("../app/Cargo.toml").expect("app/Cargo.toml");
    let version = manifest.lines().find_map(|line| line.strip_prefix("version = ")).expect("app version").trim_matches('"');
    println!("cargo:rustc-env=CLOUDROOM_VERSION={version}");
    // 개발 빌드가 넘기는 git 해시가 바뀌면 다시 빌드한다.
    for name in ["CLOUDROOM_BUILD_HASH", "CLOUDROOM_BUILD_COMMIT_TIME", "CLOUDROOM_BUILD_TIME"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    // 디버그로 빌드할 때는 환경 변수가 없어도 git에서 직접 읽어 넣는다. 정식(release) 빌드에는 넣지 않는다.
    if std::env::var("PROFILE").as_deref() == Ok("debug") && std::env::var_os("CLOUDROOM_BUILD_HASH").is_none() {
        if let Some(head) = git(&["rev-parse", "--short=7", "HEAD"]) {
            let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|status| !status.is_empty());
            println!("cargo:rustc-env=CLOUDROOM_BUILD_HASH={head}{}", if dirty { "-dirty" } else { "" });
            if let Some(time) = git(&["log", "-1", "--format=%ct"]) {
                println!("cargo:rustc-env=CLOUDROOM_BUILD_COMMIT_TIME={time}");
            }
            if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
                println!("cargo:rustc-env=CLOUDROOM_BUILD_TIME={}", now.as_secs());
            }
        }
        println!("cargo:rerun-if-changed=src");
        println!("cargo:rerun-if-changed=../.git/HEAD");
        println!("cargo:rerun-if-changed=../.git/index");
    }
}
