fn main() {
    // 개발 빌드(npm run build:dev)가 넘기는 git 해시가 바뀌면 다시 빌드한다.
    for name in ["CLOUDROOM_BUILD_HASH", "CLOUDROOM_BUILD_COMMIT_TIME", "CLOUDROOM_BUILD_TIME"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    tauri_build::build()
}
