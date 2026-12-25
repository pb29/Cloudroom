//! 마지막 커밋을 VMware 가상 머신으로 보내 Ubuntu 22.04 컨테이너에서 빌드하고, 배포 파일을 dist/linux로 가져온다.
//!
//! 환경 변수로 바꿀 수 있는 것: CLOUDROOM_VM(vmx 파일), CLOUDROOM_VM_USER, CLOUDROOM_VM_KEY(SSH 키), CLOUDROOM_VMRUN(vmrun.exe).
//! 가상 머신에는 podman과 rsync가 있어야 하고, SSH 키로 접속할 수 있어야 한다.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const VMX: &str = r"H:\VMware\eris-linux\eris-linux.vmx";
const VM_USER: &str = "eris";
const VM_KEY: &str = r"H:\VMware\keys\eris-vm";
const VMRUN: &str = r"C:\Program Files\VMware\VMware Workstation\vmrun.exe";
const LEASES: &str = r"C:\ProgramData\VMware\vmnetdhcp.leases";
/// GPUI 서브모듈. git archive는 서브모듈을 담지 않아서 따로 묶는다.
const GPUI: &str = "vendor/gpui-Cloudroom";
/// 가상 머신의 홈 아래 작업 폴더. 다음 빌드가 빨라지도록 소스와 target을 남겨 둔다.
const REMOTE: &str = "cloudroom-release";
/// 앱의 자동 업데이트와 서버가 쓰는 파일 이름.
const UPLOAD: &str = "Cloudroom-linux-x64";
/// 만드는 파일의 종류.
const KINDS: [&str; 3] = ["tar.gz", "deb", "rpm"];
const UPLOAD_JSON: &str = "client-version-linux.json";
/// 가상 머신이 켜져 접속될 때까지 기다리는 시간.
const BOOT: Duration = Duration::from_secs(180);

type Result<T> = std::result::Result<T, String>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("저장소 폴더").to_owned()
}

fn setting(name: &str, default: &str) -> String {
    env::var(name).ok().filter(|value| !value.is_empty()).unwrap_or_else(|| default.to_owned())
}

/// 명령을 돌리고 출력을 돌려준다.
fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command.stdin(Stdio::null()).output().map_err(|e| format!("{name}: {e}"))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if out.status.success() { Ok(text(&out.stdout)) } else { Err(format!("{name}: {} {}", text(&out.stdout), text(&out.stderr))) }
}

/// 출력을 그대로 보여 주며 명령을 돌린다.
fn show(command: &mut Command, what: &str) -> Result<()> {
    let status = command.stdin(Stdio::null()).status().map_err(|e| format!("{what}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{what} 실패 ({status})")) }
}

fn git(folder: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(folder);
    git
}

/// Cargo.toml의 [package] version.
fn package_version(cargo_toml: &str) -> Option<&str> {
    let package = cargo_toml.split("[package]").nth(1)?.split("\n[").next()?;
    package.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "version").then(|| value.trim().trim_matches('"'))
    })
}

fn file_name(version: &str, kind: &str) -> String {
    format!("Cloudroom-{version}-linux-x86_64.{kind}")
}

/// vmx 파일에 적힌 첫 네트워크 카드의 MAC 주소.
fn mac_address(vmx: &str) -> Option<String> {
    ["ethernet0.address", "ethernet0.generatedAddress"].iter().find_map(|name| {
        vmx.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            (key.trim().eq_ignore_ascii_case(name) && !value.is_empty()).then(|| value.to_lowercase())
        })
    })
}

/// DHCP 기록에서 이 MAC 주소가 가장 최근에 받은 주소.
fn leased_address(leases: &str, mac: &str) -> Option<String> {
    let mut found: Option<(String, String)> = None;
    for block in leases.split("\nlease ").skip(1) {
        let block = block.split('}').next()?;
        let field = |name: &str| block.lines().find_map(|line| Some(line.trim().strip_prefix(name)?.trim_end_matches(';').trim().to_owned()));
        if !field("hardware ethernet ").is_some_and(|value| value.eq_ignore_ascii_case(mac)) { continue; }
        // "5 2026/12/25 01:46:39"에서 요일을 뺀 시각. 글자 순서가 시간 순서와 같다.
        let starts = field("starts ").and_then(|value| Some(value.split_once(' ')?.1.to_owned())).unwrap_or_default();
        if found.as_ref().is_none_or(|(latest, _)| *latest <= starts) {
            found = block.split_whitespace().next().map(|address| (starts, address.to_owned()));
        }
    }
    found.map(|(_, address)| address)
}

/// 가상 머신 하나. 이 명령이 켰으면 끝날 때(실패해도) 끈다.
struct Vm { vmrun: String, vmx: String, user: String, key: PathBuf, tools: PathBuf, address: String, started: bool }

impl Vm {
    fn open() -> Result<Self> {
        // Git for Windows에 든 ssh와 scp. git --exec-path는 <Git>/mingw64/libexec/git-core이다.
        let exec = PathBuf::from(output(Command::new("git").arg("--exec-path"))?);
        let tools = exec.ancestors().map(|folder| folder.join("usr/bin")).find(|bin| bin.join("ssh.exe").is_file() && bin.join("scp.exe").is_file())
            .ok_or("Git for Windows의 ssh.exe와 scp.exe를 찾지 못했습니다.")?;
        let mut vm = Self {
            vmrun: setting("CLOUDROOM_VMRUN", VMRUN), vmx: setting("CLOUDROOM_VM", VMX), user: setting("CLOUDROOM_VM_USER", VM_USER),
            key: setting("CLOUDROOM_VM_KEY", VM_KEY).into(), tools, address: String::new(), started: false,
        };
        for (what, path) in [("vmrun(CLOUDROOM_VMRUN)", Path::new(&vm.vmrun)), ("가상 머신(CLOUDROOM_VM)", Path::new(&vm.vmx)), ("SSH 키(CLOUDROOM_VM_KEY)", &vm.key)] {
            if !path.is_file() { return Err(format!("{what} 파일이 없습니다: {}", path.display())); }
        }
        if vm.is_running()? {
            println!("가상 머신: 이미 켜져 있어 끝나도 끄지 않습니다.");
        } else {
            println!("가상 머신: 켜는 중 (끝나면 다시 끕니다)");
            output(Command::new(&vm.vmrun).args(["-T", "ws", "start", &vm.vmx, "nogui"]))?;
            vm.started = true;
        }
        vm.connect()?;
        Ok(vm)
    }

    fn is_running(&self) -> Result<bool> {
        Ok(output(Command::new(&self.vmrun).arg("list"))?.lines().any(|line| line.trim().eq_ignore_ascii_case(&self.vmx)))
    }

    /// 접속되는 주소를 찾을 때까지 기다린다.
    fn connect(&mut self) -> Result<()> {
        let mac = fs::read_to_string(&self.vmx).ok().and_then(|text| mac_address(&text));
        let start = Instant::now();
        println!("가상 머신: 접속을 기다리는 중 (최대 {}초)", BOOT.as_secs());
        let mut last = "주소를 찾지 못했습니다.".to_owned();
        while start.elapsed() < BOOT {
            let leased = mac.as_ref().and_then(|mac| leased_address(&fs::read_to_string(LEASES).ok()?, mac));
            let asked = || output(Command::new(&self.vmrun).args(["-T", "ws", "getGuestIPAddress", &self.vmx])).ok().filter(|text| text.parse::<std::net::Ipv4Addr>().is_ok());
            for find in [&(|| leased.clone()) as &dyn Fn() -> Option<String>, &asked] {
                let Some(address) = find() else { continue };
                self.address = address;
                match output(&mut self.ssh("true")) {
                    Ok(_) => { println!("가상 머신: {}에 접속했습니다.", self.address); return Ok(()); }
                    Err(error) => last = error,
                }
            }
            sleep(Duration::from_secs(3));
        }
        Err(format!("{}초 동안 가상 머신에 접속하지 못했습니다. {last}", BOOT.as_secs()))
    }

    fn remote(&self, tool: &str) -> Command {
        let mut command = Command::new(self.tools.join(tool));
        // 이 가상 머신만 적는 known_hosts를 키 옆에 둔다.
        command.arg("-i").arg(&self.key).arg("-o").arg(format!("UserKnownHostsFile={}", self.key.with_file_name("known_hosts").display().to_string().replace('\\', "/")));
        for option in ["BatchMode=yes", "IdentitiesOnly=yes", "StrictHostKeyChecking=accept-new", "ConnectTimeout=6", "ServerAliveInterval=15", "LogLevel=ERROR"] {
            command.args(["-o", option]);
        }
        command
    }

    fn ssh(&self, script: &str) -> Command {
        let mut ssh = self.remote("ssh.exe");
        ssh.arg(format!("{}@{}", self.user, self.address)).arg(script);
        ssh
    }

    /// `folder`의 파일을 보내거나(`from`이 이름, `to`가 원격) 가져온다. scp는 "C:"를 컴퓨터 이름으로 읽어서 폴더로 옮겨 가 이름만 쓴다.
    fn scp(&self, folder: &Path, from: &[&str], to: &str) -> Result<()> {
        let place = |path: &str| path.strip_prefix('@').map_or(path.to_owned(), |path| format!("{}@{}:{REMOTE}/{path}", self.user, self.address));
        show(self.remote("scp.exe").current_dir(folder).arg("-q").args(from.iter().map(|path| place(path))).arg(place(to)), "파일 옮기기")
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        if !self.started { return; }
        println!("가상 머신: 끄는 중");
        // VMware Tools가 없으면 vmrun으로는 부드럽게 끌 수 없어서 먼저 안에서 끈다.
        if self.address.is_empty() || output(&mut self.ssh("sudo -n systemctl poweroff")).is_err() {
            let _ = output(Command::new(&self.vmrun).args(["-T", "ws", "stop", &self.vmx, "soft"]));
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) {
            if self.is_running() == Ok(false) { return; }
            sleep(Duration::from_secs(2));
        }
        eprintln!("가상 머신이 꺼지지 않았습니다. 직접 꺼 주세요: {}", self.vmx);
    }
}

/// 마지막 커밋과 그 커밋이 가리키는 GPUI를 `folder`에 묶는다.
fn pack(folder: &Path) -> Result<()> {
    let root = root();
    println!("소스: {}", output(git(&root).args(["log", "-1", "--format=%h %s"]))?);
    if !output(git(&root).args(["status", "--porcelain"]))?.is_empty() {
        println!("주의: 커밋하지 않은 변경은 빌드에 들어가지 않습니다.");
    }
    let gpui = output(git(&root).args(["rev-parse", &format!("HEAD:{GPUI}")]))?;
    for (at, commit, prefix, name) in [(root.clone(), "HEAD", String::new(), "source.tar"), (root.join(GPUI), &gpui, format!("{GPUI}/"), "gpui.tar")] {
        output(git(&at).args(["-c", "core.autocrlf=false", "-c", "core.eol=lf", "archive", "--format=tar"]).arg(format!("--prefix={prefix}")).arg("-o").arg(folder.join(name)).arg(commit))
            .map_err(|error| format!("{error}\n(서브모듈이 없으면 git submodule update --init)"))?;
    }
    Ok(())
}

pub fn run() -> Result<()> {
    if !cfg!(windows) { return Err("Windows에서 쓰는 명령입니다. Linux에서는 tools/linux-release/build.sh를 보세요.".to_owned()); }
    let start = Instant::now();
    let io = |e: std::io::Error| e.to_string();
    // 버전도 빌드할 커밋에서 읽는다.
    let manifest = output(git(&root()).args(["show", "HEAD:app/Cargo.toml"]))?;
    let version = package_version(&manifest).ok_or("app/Cargo.toml에서 version을 찾지 못했습니다.")?;
    let (work, out) = (root().join("target/xtask-linux"), root().join("dist/linux"));
    let upload = out.join("upload");
    fs::create_dir_all(&work).map_err(io)?;
    pack(&work)?;

    let vm = Vm::open()?;
    output(&mut vm.ssh(&format!("mkdir -p {REMOTE}")))?;
    vm.scp(&work, &["source.tar", "gpui.tar"], "@")?;
    show(&mut vm.ssh(&format!("set -e; cd {REMOTE}; rm -rf incoming; mkdir incoming; for f in source gpui; do tar -xf $f.tar -C incoming; rm $f.tar; done; bash incoming/tools/linux-release/build.sh")), "빌드")?;
    vm.scp(&work, &["@out/*"], ".")?;

    fs::create_dir_all(&upload).map_err(io)?;
    for kind in KINDS {
        let file = format!("{UPLOAD}.{kind}");
        fs::copy(work.join(&file), out.join(file_name(version, kind))).map_err(io)?;
        fs::rename(work.join(&file), upload.join(&file)).map_err(io)?;
    }
    fs::rename(work.join(UPLOAD_JSON), upload.join(UPLOAD_JSON)).map_err(io)?;
    let _ = fs::remove_dir_all(&work);
    println!("배포 파일: {}\n서버에 올릴 파일: {}\n걸린 시간: {}초", out.join(file_name(version, "{tar.gz,deb,rpm}")).display(), upload.display(), start.elapsed().as_secs());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASE_FILE: &str = "# 설명\n\nlease 192.168.18.128 {\n\tstarts 4 2026/12/24 23:00:00;\n\thardware ethernet 00:0c:29:c5:d2:d8;\n}\nlease 192.168.18.129 {\n\tstarts 5 2026/12/25 09:00:00;\n\thardware ethernet 00:0c:29:de:46:96;\n\tclient-hostname \"other\";\n}\nlease 192.168.18.131 {\n\tstarts 5 2026/12/25 01:46:39;\n\thardware ethernet 00:0C:29:C5:D2:D8;\n}\nlease 192.168.18.130 {\n\tstarts 3 2026/12/23 01:00:00;\n\thardware ethernet 00:0c:29:c5:d2:d8;\n}\n";

    #[test]
    fn the_latest_lease_of_the_same_card_wins() {
        assert_eq!(leased_address(LEASE_FILE, "00:0c:29:c5:d2:d8").as_deref(), Some("192.168.18.131"));
        assert_eq!(leased_address(LEASE_FILE, "00:0c:29:de:46:96").as_deref(), Some("192.168.18.129"));
        assert_eq!(leased_address(LEASE_FILE, "00:0c:29:00:00:00"), None);
        assert_eq!(leased_address(&LEASE_FILE.replace('\n', "\r\n"), "00:0c:29:c5:d2:d8").as_deref(), Some("192.168.18.131"));
        assert_eq!(leased_address("", "00:0c:29:c5:d2:d8"), None);
    }

    #[test]
    fn mac_address_prefers_the_one_set_by_hand() {
        let generated = "ethernet0.present = \"TRUE\"\r\nethernet0.generatedAddress = \"00:0C:29:c5:d2:d8\"\r\nethernet0.generatedAddressOffset = \"0\"\r\n";
        assert_eq!(mac_address(generated).as_deref(), Some("00:0c:29:c5:d2:d8"));
        assert_eq!(mac_address(&format!("{generated}ethernet0.address = \"00:50:56:00:00:01\"\n")).as_deref(), Some("00:50:56:00:00:01"));
        assert_eq!(mac_address("displayName = \"x\"\n"), None);
    }

    #[test]
    fn files_are_named_after_the_app_version() {
        let toml = "[workspace]\nversion = \"9\"\n[package]\nname = \"x\"\nversion = \"0.1.10\"\n\n[dependencies]\nversion = \"3\"\n";
        assert_eq!(package_version(toml).map(|version| file_name(version, "deb")).as_deref(), Some("Cloudroom-0.1.10-linux-x86_64.deb"));
        assert_eq!(package_version("[package]\nname = \"x\"\n"), None);
    }
}
