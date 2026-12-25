# Cloudroom

여러 사람이 한 세션에 들어와 서로의 키보드·마우스 입력 소리를 공유하는 프로그램입니다.
서버와 데스크톱 클라이언트 모두 Rust로 만들었고, 데스크톱 화면은 GPUI를 사용합니다. Android 클라이언트는 Kotlin + Jetpack Compose를 사용합니다.
키보드의 입력은 열 단위만 인식하고 어떤 글자를 눌렀는지는 서버나 다른 사용자에게 전달되지 않습니다.

> 개발 대상은 GPUI 버전입니다. 옛 Tauri 버전(`client/`)은 지웠고 `Tauri` 브랜치에서만 볼 수 있습니다. 자세한 규칙은 [CLAUDE.md](CLAUDE.md)에 있습니다.

## 구성

- `app` GPUI 데스크톱 앱(화면, 트레이, 창 제목 줄, 설정). 실행 파일 이름은 `cloudroom-app`
- `core` 소리 엔진, 전역 입력 감지, 서버 연결, 업데이트, 설정·캐시·로그 파일 저장
- `logic` 화면과 무관한 상태와 규칙(세션, 채팅, 설정, 계정, 테마 팔레트)
- `server` Rust HTTP/WebSocket 서버, 계정 관리 및 세션 중계
- `installer` Windows 설치·제거 프로그램(작업공간과 따로 빌드)
- `tools/package` 배포 파일 생성 도구, `tools/clean` 빌드 폴더 정리 도구
- `assets` 소리 팩(`assets/sounds`), 단어 목록, 이모지(`assets/emoji_*`), 아이콘, 패치노트(`assets/changelog.yaml`). GPUI 앱은 빌드할 때 실행 파일 안에 넣고, 안드로이드는 Gradle로 가져갑니다
- `client-apk` Android 클라이언트. [사용법](client-apk/README.md) · [Windows 기능 이식 상태](client-apk/FEATURES.md)
- `tools/make_sounds.py`, `tools/make_icon.py` 리소스 생성 도구

## 서버 실행

```
docker compose up -d --build
```

- 컨테이너 내부 포트는 8080이며 Docker Compose는 호스트의 8008 포트를 사용합니다. 계정과 업데이트 파일은 컨테이너의 `/data`에 저장되며, `docker-compose.yml`의 `volumes`로 호스트 폴더에 연결합니다.
- 바인드 마운트를 쓰려면 호스트 폴더 소유자를 컨테이너 사용자(UID 1654)로 맞추세요: `chown -R 1654:1654 <호스트 데이터 폴더>`
- 확인: `http://서버:8008/health`

### nginx
```
location / {
    proxy_pass http://127.0.0.1:8008;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 3600s;
}
```

`http` 블록에 `map $http_upgrade $connection_upgrade { default upgrade; '' close; }`가 필요합니다. Compose는 8008 포트를 모든 인터페이스에 공개하며 `CLOUDROOM_TRUST_PROXY=1`로 설정되어 있습니다. 이 설정에서는 신뢰할 수 있는 리버스 프록시만 서버에 접근할 수 있도록 방화벽을 구성하세요. 프록시 없이 포트를 직접 공개할 경우 `CLOUDROOM_TRUST_PROXY=0`으로 바꾸세요. 프록시 뒤에서 `0`이면 모든 사용자가 같은 IP로 보여 가입이 시간당 10회로 묶입니다.

### 서버가 기억하는 것

- 세션(구름)과 사용자별 통계(머문 시간, 입력 횟수)는 서버 메모리에만 있고 파일로 저장하지 않습니다. 계정과 토큰만 `/data`의 `accounts.json`, `tokens.json`에 저장됩니다.
- 서버를 다시 켜면 접속자가 가진 **입장권(JWT)** 으로 방과 자리를 되살립니다. 입장권은 서버가 5분마다, 그리고 나갈 때 한 번 더 발급하며 클라이언트의 `cache`에 보관됩니다. 서명 키는 `/data/ticket.key`(또는 `CLOUDROOM_TICKET_SECRET`)입니다.
- 입장권은 **36시간** 유효합니다. 같은 구름에 다시 들어올 때 보내면, 서버를 다시 켜서 기록이 비었더라도 계정의 머문 시간과 입력 횟수를 이어 받습니다(그 방에 이 계정의 기록이 없을 때만). 자리와 방 설정을 되살리는 것은 발급 후 **30분 이내**의 입장권만 받습니다.
- 모든 인원이 나가 방이 닫히면 그 방의 통계는 사라집니다. 게스트의 통계는 접속마다 새로 시작합니다.
- 연결이 끊기면 자리를 15분, 직접 나가면 5분 동안 맡아 둡니다.

### 환경 변수

- `CLOUDROOM_MAX_ROOM_SIZE` 세션당 최대 인원
- `CLOUDROOM_MAX_ROOMS` 동시 세션 수
- `CLOUDROOM_MAX_CONNECTIONS` 동시 접속 수
- `CLOUDROOM_TRUST_PROXY` 0 또는 1
- `CLOUDROOM_TICKET_SECRET` 입장권 서명 키(32자 이상). 없으면 `ticket.key` 파일을 만들어 씁니다
- `CLOUDROOM_DATA` 계정(`accounts.json`)과 업데이트 파일(`downloads/`)을 저장하는 폴더. 기본값은 서버 실행 파일 옆 `data/`이며 Docker 이미지에서는 `/data`

## 개발

Rust와 Windows에서는 MSVC(**C++를 사용한 데스크톱 개발**, Windows SDK)가 필요합니다. Linux에서는 C 컴파일러와 라이브러리의 개발 패키지가 필요합니다(Ubuntu 기준).

```sh
sudo apt install build-essential pkg-config libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev
```

```sh
cargo run -p cloudroom-app                              # 앱 실행
cargo test -p cloudroom-logic -p cloudroom-server       # 화면 없이 도는 시험
cargo test -p cloudroom-app --lib                       # 화면 부품 시험
cargo run -p cloudroom-app --example gallery_session    # 화면 부품을 따로 띄워 보는 예제(gallery_*)
cargo run -q -p cloudroom-clean                         # 빌드 폴더에서 더 쓰이지 않는 파일만 정리 (--dry-run으로 미리 보기)
```

- 설정, 로그, 캐시 위치를 바꿔 돌리려면 `CLOUDROOM_HOME=<폴더>`를 줍니다. 실제 사용자의 데이터를 건드리지 않고 시험할 때 씁니다.
- 디버그 빌드는 디버그 정보를 줄여(줄 번호만 유지) 빌드 폴더가 커지는 것을 막습니다. 디스크가 부족하면 `cargo run -q -p cloudroom-clean`을 먼저 실행하세요.
- 현재 git 해시가 설정 화면의 버전 위에 표시되고, 해시에 커서를 올리면 빌드 시각이 보이는 개발 빌드는 `cargo run -p cloudroom-package -- dev`로 만들어 바로 실행합니다. 배포 파일은 만들지 않습니다.

## 앱이 쓰는 폴더 (Windows)

| 위치 | 내용 |
|---|---|
| `%LOCALAPPDATA%\Cloudroom` | 설치 폴더(`Cloudroom.exe`, `uninstall.exe`). 업데이트가 교체하는 곳 |
| `%LOCALAPPDATA%\CloudroomData` | 사용자 데이터. `settings.json`(설정), `cache\cache`(채팅 기록, 입장권, 재입장 정보), `logs\` |

설치와 업데이트, 제거가 사용자 데이터를 건드리지 않도록 두 폴더를 나눴습니다. 예전 버전이 설치 폴더 아래에 두던 데이터는 처음 실행할 때 `CloudroomData`로 옮깁니다. 로그인 토큰은 설정 파일이 아니라 운영체제 보안 저장소에 둡니다.

## 배포용 빌드

도구는 `tools/package`이며, 앱을 `dist` 프로필(release + LTO)로 빌드해 묶습니다. Linux에서만 `dpkg-deb`와 `rpmbuild`(Ubuntu의 `rpm` 패키지)가 필요합니다.

```sh
cargo run -p cloudroom-package -- win --out release   # Windows
cargo run -p cloudroom-package -- mac --out release   # macOS
cargo run -p cloudroom-package -- linux --out release # Linux
```

- 버전은 `app/Cargo.toml`의 `version`입니다. 올려야 새 업데이트로 받아 갑니다.
- 결과물(Windows): `Cloudroom64Setup.exe`(설치와 자동 업데이트에 함께 씀), `client-version.json`(버전, sha256, 파일 이름).
- 앱은 brotli 품질 9로 압축해 설치 프로그램 뒤에 붙입니다. 앱이 실행 파일 하나라 변경분만 받는 업데이트는 하지 않고 늘 전체를 받습니다.
- macOS는 ad-hoc 서명(또는 `CLOUDROOM_SIGN_APP_IDENTITY`와 `CLOUDROOM_NOTARY_PROFILE`로 개발자 서명·공증)으로 `Cloudroom.dmg`, `Cloudroom.app.tar.gz`, `client-version-mac.json`을 만듭니다. 전역 입력 감지를 위해 **시스템 설정 > 개인정보 보호 및 보안**의 **손쉬운 사용**(또는 **입력 모니터링**) 허용이 필요합니다.
- 결과물(Linux, x86_64): `Cloudroom-linux-x64.tar.gz`, `.deb`, `.rpm`(모두 설치와 업데이트에 함께 씀), `client-version-linux.json`(세 파일의 sha256과 주소). Linux에서 만들어야 합니다.
- Linux 실행 파일은 빌드한 배포판보다 glibc가 오래된 배포판에서 켜지지 않습니다. 배포할 파일은 Ubuntu 22.04 컨테이너에서 만듭니다(glibc 2.35 이상에서 켜짐).

### Windows에서 Linux 배포 파일 만들기

```sh
cargo xtask linux
```

- 마지막 커밋을 VMware 가상 머신으로 보내 컨테이너에서 빌드하고 `dist/linux`로 가져옵니다. **커밋하지 않은 변경은 들어가지 않습니다.**
- 결과물: `Cloudroom-<버전>-linux-x86_64`의 `.tar.gz`, `.deb`, `.rpm`. `upload/`에는 같은 파일을 서버에 올릴 이름(`Cloudroom-linux-x64.*`)으로 `client-version-linux.json`과 함께 둡니다.
- 가상 머신이 꺼져 있으면 켜고, 끝나면(실패해도) 다시 끕니다. 원래 켜져 있었으면 그대로 둡니다. 도중에 Ctrl+C로 멈추면 끄지 못합니다.
- 가상 머신에는 `podman`과 `rsync`, SSH 키로 하는 접속이 필요합니다. 위치는 환경 변수 `CLOUDROOM_VM`(vmx 파일), `CLOUDROOM_VM_USER`, `CLOUDROOM_VM_KEY`(SSH 키), `CLOUDROOM_VMRUN`(vmrun.exe)으로 바꿉니다.
- 가상 머신의 `~/cloudroom-release`에 소스와 빌드 폴더를 남겨 다음 빌드를 빠르게 합니다.

Linux PC에서 바로 만들려면 저장소에서 `bash tools/linux-release/build.sh`를 실행합니다. 결과는 `~/cloudroom-release/out`에 생깁니다.

### 설치와 제거 (Windows)

- `Cloudroom64Setup.exe`는 `installer/`의 설치 프로그램 뒤에 압축한 앱을 붙인 파일입니다. 실행하면 [설치] 버튼이 있는 작은 창이 나오고, 끝나면 [실행]이 나옵니다. 관리자 권한은 필요 없고 `%LOCALAPPDATA%\Cloudroom`에 설치하며 시작 메뉴와 바탕 화면에 바로 가기를 만듭니다.
- 새 파일을 옆에 풀어 확인한 뒤 바꿔치기하고, 실패하면 이전 파일로 되돌립니다. 업데이트(`/P /UPDATE /R`)는 묻지 않고 진행한 뒤 앱을 다시 켭니다. 사용자가 지운 바로 가기는 다시 만들지 않습니다.
- 옛 설치(NSIS, Velopack)가 있는 PC에도 덮어 설치되며, Velopack이 남긴 `Update.exe`, `current`, `packages`와 등록 정보는 지웁니다. 사용자 데이터는 보존합니다.
- 제거 프로그램은 설치 폴더의 `uninstall.exe`(설치 프로그램 본체의 복사본)입니다. "설정 파일 삭제"를 고르면 `CloudroomData`와 로그인 토큰까지 지웁니다.
- 시험할 때는 `/D=<폴더>\Cloudroom /NOSYSTEM /KEEP`을 주면 실제 설치, 레지스트리, 바로 가기를 건드리지 않고 그 폴더에 설치합니다.

### 설치와 제거 (Linux)

세 가지 중 하나로만 설치합니다. 방식을 바꿀 때는 먼저 설치한 것을 제거하세요.

```sh
sudo apt install ./Cloudroom-linux-x64.deb                           # Ubuntu, Debian (제거: sudo apt remove cloudroom)
sudo dnf install ./Cloudroom-linux-x64.rpm                           # Fedora (제거: sudo dnf remove cloudroom)
sudo zypper install --allow-unsigned-rpm ./Cloudroom-linux-x64.rpm   # openSUSE (제거: sudo zypper remove cloudroom)
```

```sh
tar -xzf Cloudroom-linux-x64.tar.gz && Cloudroom/install.sh          # 그 밖의 배포판, 또는 관리자 권한 없이 설치
~/.local/share/Cloudroom-app/install.sh --uninstall                  # 제거 (--purge를 더하면 설정, 기록, 로그인 토큰까지 삭제)
```

- `.deb`와 `.rpm`은 `/usr/bin/cloudroom`에 설치합니다. 켤 때 자동으로 업데이트하지 않고, 업데이트 팝업에서 [업데이트]를 누르면 관리자 암호를 묻고 같은 종류의 새 파일을 설치합니다. 제거해도 사용자 데이터는 남습니다.
- `install.sh`는 관리자 권한이 필요 없고 `~/.local/share/Cloudroom-app`(`XDG_DATA_HOME`이 있으면 그 아래)에 설치하며 앱 목록에 등록합니다. 사용자 데이터는 옆의 `CloudroomData`에 둡니다.
- `install.sh`로 설치한 앱의 업데이트는 새 파일이 이 컴퓨터에서 실행되는지 확인한 뒤 실행 파일만 바꿉니다. 프로그램 폴더에 쓸 수 없으면 바꾸지 않고 오류를 표시합니다.

## 업데이트
- 서버의 데이터 폴더(`CLOUDROOM_DATA`)의 `downloads/`로 빌드 결과를 올립니다.
  - Windows: `client-version.json`, `downloads/Cloudroom64Setup.exe`
  - macOS: `client-version-mac.json`, `downloads/Cloudroom.app.tar.gz`(자동 업데이트), `downloads/Cloudroom.dmg`(새로 설치용, `/download-mac`으로 받을 수 있음)
  - Linux: `client-version-linux.json`, `downloads/Cloudroom-linux-x64.tar.gz`(`/download-linux`로 받을 수 있음), `downloads/Cloudroom-linux-x64.deb`(`/download-linux-deb`), `downloads/Cloudroom-linux-x64.rpm`(`/download-linux-rpm`)
- 앱은 버전 JSON을 확인해 새 버전이 있으면 파일 전체를 받아 sha256을 확인하고, 바꿔치기한 뒤 다시 켭니다.
- ad-hoc 서명이라 macOS는 업데이트 후 입력 모니터링 권한이 풀릴 수 있습니다. 권한이 없으면 안내 팝업이 뜨고, "허용"을 눌러 시스템 설정에서 Cloudroom을 켜면 됩니다.

### Velopack에서 옮겨 오기 (한 번만)

0.2.1까지는 Velopack으로 업데이트해서, 그 앱들은 `downloads/velopack/`만 확인합니다. Velopack을 뺀 첫 버전을 낼 때 그 버전을 Velopack 패키지로도 **한 번** 만들어 함께 올립니다. 이 패키지로 업데이트한 앱은 켜지자마자 같은 버전의 새 설치 파일을 받아 스스로 옮겨 가고, Velopack 파일을 지웁니다.

```sh
mkdir release/bridge && cp target/dist/cloudroom-app.exe release/bridge/Cloudroom.exe
vpk pack -u Cloudroom -v <버전> -e Cloudroom.exe --packTitle Cloudroom --shortcuts Desktop,StartMenuRoot --delta None -p release/bridge -o release/velopack   # Windows
vpk pack -u Cloudroom -v <버전> -p target/dist/bundle/Cloudroom.app --packTitle Cloudroom -o release/velopack                                            # macOS
```

- `client-version.json`과 `Cloudroom64Setup.exe`(macOS는 `client-version-mac.json`과 `Cloudroom.app.tar.gz`)를 **먼저** 올리고, `velopack/*`를 나중에 올립니다. 같은 버전이 서버에 있어야 옮겨 갑니다.
- 그 뒤 버전은 Velopack 패키지를 만들지 않습니다. 오래 켜지 않은 앱을 위해 서버의 `downloads/velopack/`는 그대로 둡니다.

## 화면과 설정

- 창 제목 줄은 앱이 직접 그립니다(Windows). 테마 색을 따르고 최소화·닫기가 있으며, 최대화는 지원하지 않아 비활성으로 표시합니다.
- 테마: 구름, 파스텔, 먹구름 등. 시스템 설정에 따르거나 밝은/어두운 테마를 따로 정할 수 있습니다.
- 글꼴(표시 탭 아래): Apple 산돌고딕 Neo, 프리텐다드, 나눔바른고딕. 설치되어 있지 않은 글꼴은 흐리게 표시되고 고를 수 없으며, 한 번도 바꾸지 않았다면 설치된 글꼴 중 가장 왼쪽 것을 씁니다.
- 이모지는 화면 크기의 2배로 직접 그려 줄여 보이므로 가장자리가 부드럽습니다.
- 24시간제를 켜고 끄면 이미 받은 채팅의 시각도 바로 바뀝니다.
- 창이 숨겨지면(트레이 등) 10분마다, 창이 보이는 동안은 켠 지 1분 뒤 한 번 쓰지 않는 메모리를 시스템에 돌려줍니다.

## 소리 설정

- 소리 > 장치: 키보드, 마우스, 타블렛마다 음량과 소리 팩을 고릅니다. 내가 고른 팩은 서버를 통해 같은 세션 사람들에게 전해지고, 상대의 소리는 그 사람이 고른 팩으로 들립니다. "타인의 소리를 내가 선택한 소리로 듣기"를 켜면 상대의 선택을 무시하고 내 팩으로 들립니다.
- 소리 > 효과: 가상 서라운드가 켜져 있으면 세션 사람들이 가상 사무실의 4x4 자리에 무작위로 앉고(청취자는 가운데), 소리가 좌우 위치와 거리에 따라 달라지며 약한 잔향이 붙습니다. 채널 밸런스를 켜면 "다른 사용자와의 최대 거리"로 소리가 좌우로 얼마나 쏠릴지 정합니다. "가까이" 끝은 55:45, "멀리" 끝은 90:10입니다.
- 출력 장치 선택은 앱 내장 오디오 엔진을 사용합니다. 고른 장치가 빠지면 그전에 직접 고른 장치로, 없으면 기본 출력 장치로 소리를 내고, 장치가 돌아오면 되돌아갑니다. 장치 변경은 시스템 알림으로 압니다(Windows, macOS).
- 서버는 한 사람이 보내는 입력 이벤트를 초당 10개로 제한합니다. 세션 최대 인원 기본값은 16명입니다.
- 전역 키보드·마우스 감지는 클라이언트에서 처리합니다.

## 소리 팩

`assets/sounds` 아래에 장치별 폴더(`Device_Keyboard`, `Device_Mouse`, `Device_Pen`)를 두고, 그 안에 팩 폴더를 만듭니다. 팩 폴더에는 표시 이름을 담은 `pack.json`이 있어야 목록에 나타납니다.

```
sounds/Device_Keyboard/01_Plastic/pack.json        {"name": {"ko": "플라스틱", "en": "Plastic"}}
sounds/Device_Keyboard/01_Plastic/plastic_alpha_R1.wav
sounds/Device_Keyboard/02_Thocky/thocky_mod_shift_hold.wav
sounds/Device_Mouse/01_Plastic/plastic_left_1.wav
sounds/Device_Mouse/02_Rubber/rubber_left_1.wav
sounds/Device_Pen/01_Paper/paper_pen_tap_1.wav
```

- 폴더 이름 앞의 숫자(`01_`)는 목록 순서이고, 팩 이름(`plastic`)은 폴더 이름에서 숫자를 뺀 값입니다.
- 파일 이름은 `(팩이름)_(종류)_(숫자).wav`이며 숫자는 생략할 수 있습니다. 같은 종류의 번호 변형은 무작위로 재생합니다.
- 키보드 종류: `alpha_R1`~`alpha_R4`, `mod_space`, `mod_backspace`, `mod_tab`, `mod_enter`, `mod_caps`, `mod_esc`(또는 `escape`), `mod_shift`, `mod_ctrl`, `mod_alt`. 마우스 종류: `left`, `middle`, `right`, `wheel`, `side_back`, `side_forward`. 펜 종류: `pen_tap`, `pen_stroke`.
- hold: Shift, Ctrl, Alt와 마우스 left, middle, right는 누를 때 `_hold`, 뗄 때 `_release` 파일을 씁니다(예: `thocky_mod_shift_hold`, `thocky_mod_shift_release`). `_hold`만 있는 옛 이름은 `_hold_down`으로 읽고, hold 파일이 없으면 일반 소리를 누를 때 한 번만 냅니다.
- 형식은 PCM WAV(8·16·24·32비트, 샘플레이트 무관)이며, 모노는 모노로, 2채널 이상은 앞의 2채널만 스테레오로 읽습니다. 재생할 때 출력 장치의 샘플레이트에 맞춰 보간합니다.
- 기본 팩들은 16비트 44100Hz WAV로 만들었습니다
- 새 파일 이름은 `tools/make_sounds.py`로 Prototype 소리를 만들 때도 같은 규칙을 따릅니다. 이미 있는 파일은 덮어쓰지 않습니다.

## 버저닝
- 서버: `server/Cargo.toml`의 `version`
- 앱: `app/Cargo.toml`의 `version` (배포 도구가 이 값을 읽습니다)

### 패치노트

`assets/changelog.yaml`의 `changelog` 목록은 최신 버전부터 작성합니다. 제목 필드는 `tagline`, `date`, `version` 순으로 쓰며 각 필드는 생략할 수 있습니다. 화면에서도 이 순서로 표시하고, 생략한 필드의 공간은 남기지 않습니다.

```yaml
changelog:
  - tagline: "<패치 요약>"
    date: "<날짜"
    version: "v<버전>"
    showAfterLaunch: true
    versions:
      - number: "<변경 사항 제목>"
        items:
          - "변경 내용을 작성합니다. 긴 문장은 자동으로 줄바꿈됩니다."
```

업데이트 후 실행 시에는 실행 중인 앱 버전과 일치하고 `showAfterLaunch: true`인 항목만 표시합니다. 자동 표시할 항목에는 `version`을 작성해야 합니다. 설정의 버전 버튼은 전체 기록을 탐색하며, 현재 읽는 버전과 앞뒤 최대 3개씩만 화면 요소로 렌더링합니다.

패치노트 파싱은 `logic/src/changelog.rs`의 시험(`cargo test -p cloudroom-logic`)이 `assets/changelog.yaml`을 읽어 검사합니다.

## TODO
- 키보드(플라스틱) 사운드 파일 잡음 제거 재작업
- alt+tab 조합 입력 시 tab 소리가 나지않는 현상 고치기(저수준 키보드 훅 추가하지 않으면 어려운 것으로 보임)
- macOS 채팅 알림을 Discord처럼 표시하기: 보낸 사람의 아바타를 크게, 앱 아이콘을 우측 하단에 표시. 커뮤니케이션 알림(`INSendMessageIntent` + `UNUserNotificationCenter`)이 필요하며, Apple Developer 서명과 Communication Notifications entitlement, macOS 12 이상이 필요함

## TODO??
- 서버??
- 친구 목록??

## LICENSE
- 이모지: [Twemoji](https://github.com/jdecked/twemoji) © Twitter, Inc. [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 라이선스, [Noto Emoji](https://github.com/googlefonts/noto-emoji) © Google Inc. [SIL OFL 1.1](https://openfontlicense.org/open-font-license-official-text/) 라이선스
  `assets/emoji_profile`, `assets/emoji_system`에 포함되어 있으며 사용자의 프로필 아이콘으로 사용됨.
